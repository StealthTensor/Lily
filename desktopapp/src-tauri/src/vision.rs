//! Screen context for the vision mode.
//!
//! Wayland gives no way for a client to read the screen on its own, and the
//! portal deliberately prompts on every capture -- verified: it prompts even
//! with `interactive: false`. The blueprint imagined this happening silently on
//! every dictation, which the platform does not permit and should not: an app
//! that could read your screen unprompted is a keylogger with extra steps.
//!
//! So capture is an explicit act. The user says "/see ..." and approves the
//! grab, once per question.

use ashpd::desktop::screenshot::Screenshot;
use base64::Engine;
use image::imageops::FilterType;
use std::path::PathBuf;

/// Long edge of the image sent to the model. Full resolution costs tokens and
/// upload time without helping: text on screen is still legible at this size,
/// and the model down-samples anyway.
const MAX_EDGE: u32 = 1280;
const JPEG_QUALITY: u8 = 78;

/// Asks the portal for a screenshot. Returns the file the portal wrote.
///
/// This blocks until the user answers the permission prompt, which is expected
/// rather than a hang.
async fn capture() -> Result<PathBuf, String> {
    let response = Screenshot::request()
        .interactive(false)
        .modal(true)
        .send()
        .await
        .map_err(|e| format!("screenshot request failed: {e}"))?
        .response()
        .map_err(|e| format!("screenshot was refused: {e}"))?;

    // The portal hands back a file:// URI. Parsing it properly matters: the
    // path is percent-encoded, so a screenshot saved somewhere with a space in
    // the name would not open if the prefix were merely stripped.
    url::Url::parse(response.uri().as_str())
        .map_err(|e| format!("portal returned an unparseable URI: {e}"))?
        .to_file_path()
        .map_err(|()| "portal returned a URI that is not a local file".to_string())
}

/// Captures the screen and encodes it for the chat API.
///
/// Returns a `data:` URL, since the portal writes to a local file that Groq
/// obviously cannot fetch.
pub async fn capture_as_data_url() -> Result<String, String> {
    let path = capture().await?;

    // Decoding and re-encoding is CPU work on a full-screen image, so it is
    // kept off the async runtime.
    let encoded = tokio::task::spawn_blocking(move || -> Result<String, String> {
        let image = image::open(&path).map_err(|e| format!("could not read capture: {e}"))?;

        // The portal's file is ours to clean up; leaving full screenshots in
        // the temp directory is a privacy leak in itself.
        let _ = std::fs::remove_file(&path);

        let (width, height) = (image.width(), image.height());
        let scaled = if width.max(height) > MAX_EDGE {
            let ratio = f64::from(MAX_EDGE) / f64::from(width.max(height));
            image.resize(
                (f64::from(width) * ratio) as u32,
                (f64::from(height) * ratio) as u32,
                FilterType::Lanczos3,
            )
        } else {
            image
        };

        let mut buffer = std::io::Cursor::new(Vec::new());
        scaled
            .to_rgb8()
            .write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(
                &mut buffer,
                JPEG_QUALITY,
            ))
            .map_err(|e| format!("could not encode capture: {e}"))?;

        Ok(base64::engine::general_purpose::STANDARD.encode(buffer.into_inner()))
    })
    .await
    .map_err(|e| format!("encoding task failed: {e}"))??;

    Ok(format!("data:image/jpeg;base64,{encoded}"))
}

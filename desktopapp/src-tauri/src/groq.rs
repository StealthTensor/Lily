//! Groq API calls.
//!
//! These run in the Rust process rather than the webview so the API key never
//! crosses into JavaScript, where any injected script could read it.

use crate::settings::Preferences;
use serde::Deserialize;
use std::path::Path;
use std::time::Duration;

const TRANSCRIBE_URL: &str = "https://api.groq.com/openai/v1/audio/transcriptions";
const CHAT_URL: &str = "https://api.groq.com/openai/v1/chat/completions";
const TRANSCRIBE_MODEL: &str = "whisper-large-v3";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
struct TranscriptionResponse {
    text: String,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: ChatMessage,
}

#[derive(Deserialize)]
struct ChatMessage {
    content: String,
}

/// Groq returns errors as `{"error": {"message": ...}}`. Surfacing that message
/// is far more useful than a bare status code, especially for the common cases
/// of an invalid key or an exhausted rate limit.
#[derive(Deserialize)]
struct ApiError {
    error: ApiErrorBody,
}

#[derive(Deserialize)]
struct ApiErrorBody {
    message: String,
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|e| format!("could not build HTTP client: {e}"))
}

async fn read_body_or_error(response: reqwest::Response) -> Result<String, String> {
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|e| format!("could not read response: {e}"))?;

    if status.is_success() {
        return Ok(body);
    }
    // Prefer Groq's own message; fall back to the status if the body is not the
    // shape we expect (e.g. an HTML error page from a proxy).
    Err(match serde_json::from_str::<ApiError>(&body) {
        Ok(parsed) => parsed.error.message,
        Err(_) => format!("Groq returned {status}"),
    })
}

pub async fn transcribe(
    api_key: &str,
    audio_path: &Path,
    prefs: &Preferences,
) -> Result<String, String> {
    let bytes = tokio::fs::read(audio_path)
        .await
        .map_err(|e| format!("could not read recording: {e}"))?;

    // A WAV header alone is 44 bytes. Anything at or below that means capture
    // produced nothing, and Groq would reject it with a less obvious error.
    if bytes.len() <= 44 {
        return Err("Recording was empty. Is the microphone muted?".to_string());
    }

    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name("audio.wav")
        .mime_str("audio/wav")
        .map_err(|e| e.to_string())?;

    let mut form = reqwest::multipart::Form::new()
        .text("model", TRANSCRIBE_MODEL)
        .part("file", part);

    if let Some(language) = prefs.language.as_deref().filter(|l| !l.is_empty()) {
        form = form.text("language", language.to_string());
    }

    let response = client()?
        .post(TRANSCRIBE_URL)
        .bearer_auth(api_key)
        .multipart(form)
        .send()
        .await
        .map_err(|e| format!("transcription request failed: {e}"))?;

    let body = read_body_or_error(response).await?;
    let parsed: TranscriptionResponse =
        serde_json::from_str(&body).map_err(|e| format!("unexpected transcription reply: {e}"))?;

    Ok(parsed.text.trim().to_string())
}

/// What the user asked Lily to do with the dictated text.
#[derive(Debug, PartialEq)]
pub enum Mode {
    /// Adversarial expansion of a rough thought.
    Grill,
    /// Treat the leading words as an instruction to apply to the rest.
    Command,
    /// Turn the dictation into a shell command. The result is only ever
    /// proposed to the user; nothing is executed without confirmation.
    Run,
    /// Answer a question about what is currently on screen.
    See,
}

impl Mode {
    /// Detects a leading `/grill` or `/cmd` marker and strips it, returning the
    /// remaining text. Whisper often transcribes these as "slash grill" or
    /// punctuates them, so several spellings are accepted.
    pub fn detect(text: &str) -> Option<(Mode, String)> {
        let trimmed = text.trim_start();
        let lower = trimmed.to_lowercase();
        const GRILL: [&str; 3] = ["/grill", "slash grill", "/ grill"];
        const COMMAND: [&str; 4] = ["/cmd", "slash cmd", "/ cmd", "slash command"];
        const RUN: [&str; 3] = ["/run", "slash run", "/ run"];
        const SEE: [&str; 3] = ["/see", "slash see", "/ see"];

        for prefix in GRILL {
            if lower.starts_with(prefix) {
                return Some((Mode::Grill, strip(trimmed, prefix.len())));
            }
        }
        for prefix in COMMAND {
            if lower.starts_with(prefix) {
                return Some((Mode::Command, strip(trimmed, prefix.len())));
            }
        }
        for prefix in RUN {
            if lower.starts_with(prefix) {
                return Some((Mode::Run, strip(trimmed, prefix.len())));
            }
        }
        for prefix in SEE {
            if lower.starts_with(prefix) {
                return Some((Mode::See, strip(trimmed, prefix.len())));
            }
        }
        None
    }

    /// Whether the result of this mode is a shell command awaiting approval
    /// rather than text to paste.
    pub fn is_proposal(&self) -> bool {
        matches!(self, Mode::Run)
    }

    fn prompt(&self, text: &str, prefs: &Preferences) -> String {
        // Only imposed when the user has actually described their voice;
        // otherwise the model invents one.
        let tone = prefs.tone_profile.trim();
        let tone_line = if tone.is_empty() {
            String::new()
        } else {
            format!("\n\nMatch this author's voice: {tone}")
        };

        match self {
            Mode::Grill => format!(
                "You are an adversarial editor. The user dictated the following raw thought. \
                 Expand on it, challenge its assumptions, and make it rigorous. \
                 Output ONLY the final polished text, with no preamble or commentary.{tone_line}\n\n{text}"
            ),
            Mode::Command => format!(
                "You are an expert editor. The text below begins with an instruction, \
                 followed by the text to apply it to. Carry out the instruction. \
                 Output ONLY the resulting text, with no preamble or commentary.{tone_line}\n\n{text}"
            ),
            // Never reaches the text model; handled by the vision path.
            Mode::See => text.to_string(),
            Mode::Run => format!(
                "Translate the following request into a single POSIX shell command \
                 for a Linux desktop. Output ONLY the command, on one line, with no \
                 explanation, no commentary and no code fences. If the request cannot \
                 be expressed as one command, output exactly: UNSUPPORTED\n\n{text}"
            ),
        }
    }
}

fn strip(text: &str, prefix_len: usize) -> String {
    text[prefix_len..]
        .trim_start_matches([':', ',', '.', ' '])
        .trim()
        .to_string()
}

pub async fn enhance(
    api_key: &str,
    mode: &Mode,
    text: &str,
    prefs: &Preferences,
) -> Result<String, String> {
    let response = client()?
        .post(CHAT_URL)
        .bearer_auth(api_key)
        .json(&serde_json::json!({
            "model": prefs.enhance_model,
            "messages": [{ "role": "user", "content": mode.prompt(text, prefs) }],
            "temperature": 0.3,
        }))
        .send()
        .await
        .map_err(|e| format!("enhancement request failed: {e}"))?;

    let body = read_body_or_error(response).await?;
    let parsed: ChatResponse =
        serde_json::from_str(&body).map_err(|e| format!("unexpected reply: {e}"))?;

    parsed
        .choices
        .into_iter()
        .next()
        .map(|c| c.message.content.trim().to_string())
        .ok_or_else(|| "Groq returned no choices".to_string())
}

/// Groq's vision model. Separate from the text model because the chat model the
/// user picks for rewrites may not accept images at all.
const VISION_MODEL: &str = "qwen/qwen3.6-27b";

/// Answers a question about what is on screen.
pub async fn see(api_key: &str, question: &str, image_data_url: &str) -> Result<String, String> {
    let question = if question.trim().is_empty() {
        "Describe what is on screen, briefly."
    } else {
        question
    };

    let response = client()?
        .post(CHAT_URL)
        .bearer_auth(api_key)
        .json(&serde_json::json!({
            "model": VISION_MODEL,
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "text", "text": format!(
                        "{question}\n\nAnswer in at most three sentences. \
                         No preamble, no restating the question."
                    ) },
                    { "type": "image_url", "image_url": { "url": image_data_url } },
                ],
            }],
            "temperature": 0.3,
        }))
        .send()
        .await
        .map_err(|e| format!("vision request failed: {e}"))?;

    let body = read_body_or_error(response).await?;
    let parsed: ChatResponse =
        serde_json::from_str(&body).map_err(|e| format!("unexpected reply: {e}"))?;

    parsed
        .choices
        .into_iter()
        .next()
        .map(|c| c.message.content.trim().to_string())
        .ok_or_else(|| "Groq returned no choices".to_string())
}

/// One exchange in a /grill session.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Turn {
    pub question: String,
    pub answer: String,
}

/// Either the next question to put to the user, or the finished text.
#[derive(Debug, serde::Serialize)]
pub struct GrillStep {
    pub question: Option<String>,
    pub text: Option<String>,
}

#[derive(Deserialize)]
struct GrillReply {
    question: Option<String>,
    #[serde(alias = "final")]
    text: Option<String>,
}

/// How many questions may be asked before the model has to produce the text.
/// Left open-ended, /grill will interrogate indefinitely and never deliver.
const MAX_GRILL_TURNS: usize = 3;

/// Runs one step of an interrogation.
///
/// Blueprint's /grill mode asks follow-up questions to draw out a rough thought
/// before writing it up, rather than rewriting the first thing it hears.
pub async fn grill(
    api_key: &str,
    seed: &str,
    history: &[Turn],
    prefs: &Preferences,
) -> Result<GrillStep, String> {
    let transcript = history
        .iter()
        .map(|turn| format!("Q: {}\nA: {}", turn.question, turn.answer))
        .collect::<Vec<_>>()
        .join("\n");

    let tone = prefs.tone_profile.trim();
    let tone_line = if tone.is_empty() {
        String::new()
    } else {
        format!("\nMatch this author's voice: {tone}")
    };

    // Force the write-up on the last turn, otherwise the model keeps finding
    // one more thing to ask.
    let instruction = if history.len() >= MAX_GRILL_TURNS {
        "You have asked enough. Write the final text now."
    } else {
        "Ask ONE short question that would most sharpen this, or, if it is \
         already clear enough, write the final text."
    };

    let prompt = format!(
        "You are an adversarial editor drawing out a rough thought.\n\n\
         The user's original thought:\n{seed}\n\n\
         {}\n\n{instruction}\n\n\
         Reply with JSON only, in exactly one of these shapes:\n\
         {{\"question\": \"...\"}} or {{\"text\": \"...\"}}\n\
         The final text must contain no preamble or commentary.{tone_line}",
        if transcript.is_empty() {
            "No questions asked yet.".to_string()
        } else {
            format!("So far:\n{transcript}")
        }
    );

    let response = client()?
        .post(CHAT_URL)
        .bearer_auth(api_key)
        .json(&serde_json::json!({
            "model": prefs.enhance_model,
            "messages": [{ "role": "user", "content": prompt }],
            "temperature": 0.4,
            "response_format": { "type": "json_object" },
        }))
        .send()
        .await
        .map_err(|e| format!("grill request failed: {e}"))?;

    let body = read_body_or_error(response).await?;
    let parsed: ChatResponse =
        serde_json::from_str(&body).map_err(|e| format!("unexpected reply: {e}"))?;
    let content = parsed
        .choices
        .into_iter()
        .next()
        .map(|c| c.message.content)
        .ok_or_else(|| "Groq returned no choices".to_string())?;

    let reply: GrillReply = serde_json::from_str(content.trim())
        .map_err(|e| format!("could not read the reply: {e}"))?;

    // A blank question would strand the session with nothing to answer.
    let question = reply.question.filter(|q| !q.trim().is_empty());
    let text = reply.text.filter(|t| !t.trim().is_empty());

    match (question, text) {
        (_, Some(text)) if history.len() >= MAX_GRILL_TURNS => Ok(GrillStep {
            question: None,
            text: Some(text),
        }),
        (Some(question), _) => Ok(GrillStep {
            question: Some(question),
            text: None,
        }),
        (None, Some(text)) => Ok(GrillStep {
            question: None,
            text: Some(text),
        }),
        (None, None) => Err("Nothing came back.".to_string()),
    }
}

/// The weekly review: what the AI made of the week's usage, and the limit it
/// suggests. The suggestion is only ever a proposal; applying it is a separate
/// act by the user.
#[derive(Debug, Deserialize, serde::Serialize)]
pub struct Review {
    pub summary: String,
    pub suggested_limit_minutes: u32,
}

/// Builds the usage digest handed to the model.
///
/// Sends only application names and durations. Window titles are deliberately
/// left out: they leak document names, URLs and message contents, and none of
/// that is needed to reason about how long was spent where.
pub fn usage_digest(totals: &[(String, i64)]) -> String {
    totals
        .iter()
        .filter(|(_, seconds)| *seconds >= 60)
        .map(|(app, seconds)| format!("{app}: {} min", seconds / 60))
        .collect::<Vec<_>>()
        .join("\n")
}

pub async fn weekly_review(
    api_key: &str,
    digest: &str,
    current_limit: u32,
    prefs: &Preferences,
) -> Result<Review, String> {
    if digest.trim().is_empty() {
        return Err("Not enough tracked time yet for a review.".to_string());
    }

    let prompt = format!(
        "Here is one week of desktop application usage.\n\n{digest}\n\n\
         The user's current daily limit for distracting apps is {current_limit} minutes.\n\n\
         Reply with JSON only, no code fences, in exactly this shape:\n\
         {{\"summary\": \"...\", \"suggested_limit_minutes\": <integer>}}\n\n\
         The summary must be at most two sentences, specific about which apps \
         dominated, and direct. Do not be encouraging or add pleasantries. \
         Suggest a limit that is a realistic step from the current one, not a \
         drastic cut."
    );

    let response = client()?
        .post(CHAT_URL)
        .bearer_auth(api_key)
        .json(&serde_json::json!({
            "model": prefs.enhance_model,
            "messages": [{ "role": "user", "content": prompt }],
            "temperature": 0.4,
            // Ask the API to guarantee parseable JSON rather than hoping the
            // model honours the instruction.
            "response_format": { "type": "json_object" },
        }))
        .send()
        .await
        .map_err(|e| format!("review request failed: {e}"))?;

    let body = read_body_or_error(response).await?;
    let parsed: ChatResponse =
        serde_json::from_str(&body).map_err(|e| format!("unexpected reply: {e}"))?;

    let content = parsed
        .choices
        .into_iter()
        .next()
        .map(|c| c.message.content)
        .ok_or_else(|| "Groq returned no choices".to_string())?;

    serde_json::from_str::<Review>(content.trim())
        .map_err(|e| format!("could not read the review: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_lists_apps_with_minutes() {
        let totals = vec![("vivaldi".to_string(), 7200), ("kate".to_string(), 1800)];
        assert_eq!(usage_digest(&totals), "vivaldi: 120 min\nkate: 30 min");
    }

    #[test]
    fn digest_drops_sub_minute_noise() {
        let totals = vec![("vivaldi".to_string(), 7200), ("blip".to_string(), 30)];
        assert_eq!(usage_digest(&totals), "vivaldi: 120 min");
    }

    #[test]
    fn digest_never_includes_window_titles() {
        // Titles carry document names, URLs and message text. The digest takes
        // only app names, so there is nothing to leak.
        let totals = vec![("vivaldi".to_string(), 600)];
        let digest = usage_digest(&totals);
        assert!(!digest.contains("http"));
        assert_eq!(digest, "vivaldi: 10 min");
    }

    #[test]
    fn detects_grill_prefix_and_strips_it() {
        let (mode, rest) = Mode::detect("/grill we should rewrite the parser").unwrap();
        assert!(matches!(mode, Mode::Grill));
        assert_eq!(rest, "we should rewrite the parser");
    }

    #[test]
    fn detects_spoken_prefix_from_whisper() {
        let (mode, rest) = Mode::detect("slash command, make this formal").unwrap();
        assert!(matches!(mode, Mode::Command));
        assert_eq!(rest, "make this formal");
    }

    #[test]
    fn is_case_insensitive() {
        assert!(Mode::detect("/GRILL something").is_some());
    }

    #[test]
    fn returns_none_for_plain_dictation() {
        assert!(Mode::detect("just some ordinary dictation").is_none());
    }

    #[test]
    fn does_not_match_prefix_appearing_mid_sentence() {
        assert!(Mode::detect("I told him /grill was the mode").is_none());
    }
}

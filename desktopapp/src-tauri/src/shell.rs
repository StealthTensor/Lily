//! Running a shell command that the user has approved.
//!
//! Blueprint calls this Action Mode: speaking a request instead of typing it.
//! Speech recognition is not reliable enough to act on directly -- a
//! misheard word in a command is a different command -- so nothing here ever
//! runs automatically. The model only ever produces a *proposal*, which the
//! overlay shows verbatim and the user has to confirm.

use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

/// Long enough for ordinary desktop commands, short enough that a command
/// waiting on input cannot hang the app forever.
const RUN_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_OUTPUT_CHARS: usize = 400;

/// What the model returns when the request cannot be expressed as one command.
pub const UNSUPPORTED: &str = "UNSUPPORTED";

/// Strips anything the model wrapped around the command despite being told not
/// to. Code fences and a leading `$` are the two habits that survive the
/// instruction most often.
pub fn clean_proposal(raw: &str) -> Option<String> {
    let mut text = raw.trim();

    if text.starts_with("```") {
        text = text.trim_start_matches("```");
        // Drop a language tag such as ```sh or ```bash.
        if let Some(rest) = text.split_once('\n') {
            text = rest.1;
        }
        text = text.trim_end_matches("```").trim();
    }

    let text = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .trim_start_matches("$ ")
        .trim();

    if text.is_empty() || text.eq_ignore_ascii_case(UNSUPPORTED) {
        return None;
    }
    Some(text.to_string())
}

/// Runs an approved command and returns its combined output.
///
/// Uses `sh -c` because the proposals are shell syntax -- pipes and
/// redirections included -- not a bare program with arguments.
pub async fn run(command: &str) -> Result<String, String> {
    if command.trim().is_empty() {
        return Err("Nothing to run.".to_string());
    }

    let child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();

    let output = match tokio::time::timeout(RUN_TIMEOUT, child).await {
        Err(_) => return Err(format!("Timed out after {}s.", RUN_TIMEOUT.as_secs())),
        Ok(Err(e)) => return Err(format!("Could not run: {e}")),
        Ok(Ok(output)) => output,
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}{stderr}");
    let trimmed = combined.trim();

    if !output.status.success() {
        let code = output
            .status
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "signal".to_string());
        return Err(if trimmed.is_empty() {
            format!("Exited {code}.")
        } else {
            format!("Exited {code}: {}", truncate(trimmed))
        });
    }

    Ok(if trimmed.is_empty() {
        "Done.".to_string()
    } else {
        truncate(trimmed)
    })
}

/// The overlay is a few lines tall, so long output has to be cut somewhere.
fn truncate(text: &str) -> String {
    if text.chars().count() <= MAX_OUTPUT_CHARS {
        return text.to_string();
    }
    let kept: String = text.chars().take(MAX_OUTPUT_CHARS).collect();
    format!("{kept}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_code_fences_the_model_adds_anyway() {
        assert_eq!(
            clean_proposal("```sh\nls -la /tmp\n```").as_deref(),
            Some("ls -la /tmp")
        );
    }

    #[test]
    fn strips_a_leading_prompt_marker() {
        assert_eq!(clean_proposal("$ df -h").as_deref(), Some("df -h"));
    }

    #[test]
    fn keeps_a_plain_command_untouched() {
        assert_eq!(clean_proposal("  df -h  ").as_deref(), Some("df -h"));
    }

    #[test]
    fn rejects_the_unsupported_marker() {
        assert_eq!(clean_proposal("UNSUPPORTED"), None);
        assert_eq!(clean_proposal("unsupported"), None);
    }

    #[test]
    fn rejects_empty_output() {
        assert_eq!(clean_proposal("   \n  "), None);
    }

    #[test]
    fn takes_only_the_first_command_when_the_model_rambles() {
        // Guards against a multi-line reply smuggling in a second command the
        // user never saw before approving.
        assert_eq!(
            clean_proposal("echo hi\nrm -rf /").as_deref(),
            Some("echo hi")
        );
    }

    #[tokio::test]
    async fn returns_output_of_a_successful_command() {
        assert_eq!(run("echo hello").await.unwrap(), "hello");
    }

    #[tokio::test]
    async fn reports_a_failing_command_with_its_exit_code() {
        let err = run("exit 3").await.unwrap_err();
        assert!(err.contains('3'), "expected exit code in {err:?}");
    }

    #[tokio::test]
    async fn reports_success_with_no_output_as_done() {
        assert_eq!(run("true").await.unwrap(), "Done.");
    }

    #[tokio::test]
    async fn refuses_an_empty_command() {
        assert!(run("   ").await.is_err());
    }
}

use std::io::{self, Read};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::util::redact_text;
use super::process_tree::CapturedProcess;

const MAX_OUTPUT: usize = 20_000;

#[derive(Debug, Clone)]
pub struct CommandResult {
    pub command: String,
    pub cwd: String,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
    pub timed_out: bool,
}

fn drain(mut pipe: impl Read) -> io::Result<String> {
    let mut kept = Vec::with_capacity(MAX_OUTPUT);
    let mut total = 0usize;
    let mut buffer = [0u8; 8192];
    loop {
        let count = match pipe.read(&mut buffer) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 { break; }
        total = total.saturating_add(count);
        let take = count.min(MAX_OUTPUT - kept.len());
        kept.extend_from_slice(&buffer[..take]);
    }
    let truncated = total > kept.len();
    let mut text = String::from_utf8_lossy(&kept).into_owned();
    if truncated {
        // Do not persist a token/private block cut in half at the capture limit.
        let boundary = text.rfind(char::is_whitespace).unwrap_or(0);
        text.truncate(boundary);
    }
    text = redact_text(&text);
    if truncated { text.push_str("\n...[output truncated]"); }
    Ok(text)
}

pub fn run_captured(command: &str, cwd: Option<&Path>, timeout_secs: Option<u64>) -> CommandResult {
    let started = Instant::now();
    let mut result = CommandResult {
        command: redact_text(command),
        cwd: redact_text(&cwd.map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| ".".into())),
        exit_code: None, stdout: String::new(), stderr: String::new(), duration_ms: 0, timed_out: false,
    };
    let run = (|| -> io::Result<()> {
        let mut child = CapturedProcess::spawn(command, cwd)?;
        let stdout = child.stdout.take().ok_or_else(|| io::Error::other("stdout pipe unavailable"))?;
        let stderr = child.stderr.take().ok_or_else(|| io::Error::other("stderr pipe unavailable"))?;
        let out_reader = std::thread::spawn(move || drain(stdout));
        let err_reader = std::thread::spawn(move || drain(stderr));
        // Bounded timed waiting is intentional: std::process has no portable
        // deadline wait. Pipes are drained independently, never polled here.
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => {
                    if timeout_secs.map(|seconds| started.elapsed() >= Duration::from_secs(seconds)).unwrap_or(false) {
                        result.timed_out = true;
                        child.terminate();
                        break child.wait();
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => {
                    child.terminate();
                    let _ = child.wait();
                    break Err(e);
                }
            }
        };
        // Descendants may still hold the pipes after the shell exits.
        child.terminate();
        result.stdout = out_reader.join().map_err(|_| io::Error::other("stdout reader failed"))??;
        result.stderr = err_reader.join().map_err(|_| io::Error::other("stderr reader failed"))??;
        result.exit_code = Some(status?);
        Ok(())
    })();
    if let Err(e) = run {
        // Never echo command content or OS errors containing sensitive paths.
        result.stderr.push_str(&format!("\ncommand capture failed ({:?})", e.kind()));
        result.exit_code = None;
    }
    result.duration_ms = started.elapsed().as_millis() as u64;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_exit_code_and_output() {
        let r = run_captured("echo hello-agenttrail", None, Some(10));
        assert_eq!(r.exit_code, Some(0), "synthetic echo: stdout={:?}, stderr={:?}", r.stdout, r.stderr);
        assert!(r.stdout.contains("hello-agenttrail"));
        assert!(!r.timed_out);
        assert_eq!(run_captured("exit 7", None, Some(10)).exit_code, Some(7));
    }

    #[test]
    fn drains_both_pipes_beyond_capacity() {
        #[cfg(windows)]
        let command = "for /L %i in (1,1,6000) do @(echo 012345678901234567890123456789& echo 012345678901234567890123456789 1>&2)";
        #[cfg(not(windows))]
        let command = "i=0; while [ $i -lt 6000 ]; do echo 012345678901234567890123456789; echo 012345678901234567890123456789 >&2; i=$((i+1)); done";
        let r = run_captured(command, None, Some(20));
        assert!(!r.timed_out);
        assert_eq!(r.exit_code, Some(0), "{}", r.stderr);
        assert!(r.stdout.contains("[output truncated]"), "synthetic loop: stdout={:?}, stderr={:?}", r.stdout, r.stderr);
        assert!(r.stderr.contains("[output truncated]"), "synthetic loop stderr missing");
        assert!(r.stdout.len() < MAX_OUTPUT + 100);
    }

    #[test]
    fn truncation_handles_unicode_and_split_sensitive_data() {
        let output = ("é🔒 ".repeat(10_000)).into_bytes();
        let captured = drain(output.as_slice()).unwrap();
        assert!(captured.contains("[output truncated]"));
        let partial = format!("hello {}", "X".repeat(MAX_OUTPUT * 2));
        let captured = drain(partial.as_bytes()).unwrap();
        assert!(!captured.contains("XXXX"));
    }

    #[test]
    fn timeout_terminates_pipe_holding_descendants() {
        #[cfg(windows)]
        let command = "ping -n 30 127.0.0.1 >NUL";
        #[cfg(not(windows))]
        let command = "sleep 30 & wait";
        let started = Instant::now();
        let r = run_captured(command, None, Some(1));
        assert!(r.timed_out, "synthetic timeout: exit={:?}, stdout={:?}, stderr={:?}", r.exit_code, r.stdout, r.stderr);
        assert!(started.elapsed() < Duration::from_secs(8));
    }

    #[test]
    fn redacts_secrets_in_output() {
        let token = ["ghp_", &"Z".repeat(30)].concat();
        let r = run_captured(&format!("echo {token}"), None, Some(10));
        assert_eq!(r.exit_code, Some(0));
        assert!(!r.stdout.contains(&token));
        assert!(!r.command.contains(&token));
    }
}

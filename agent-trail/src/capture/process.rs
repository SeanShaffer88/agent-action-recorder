use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use crate::util::redact_text;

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

pub fn shell_command(command: &str) -> Command {
    #[cfg(windows)]
    {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    }
}

pub fn run_captured(command: &str, cwd: Option<&Path>, timeout_secs: Option<u64>) -> CommandResult {
    let started = Instant::now();
    let cwd_str = cwd.map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| ".".to_string());
    let mut child = match shell_command(command)
        .current_dir(cwd.unwrap_or_else(|| Path::new(".")))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return CommandResult {
                command: command.to_string(),
                cwd: cwd_str,
                exit_code: None,
                stdout: String::new(),
                stderr: format!("failed to spawn: {e}"),
                duration_ms: started.elapsed().as_millis() as u64,
                timed_out: false,
            };
        }
    };
    let pid = child.id();
    let _ = pid;
    let timed_out = if let Some(secs) = timeout_secs {
        let deadline = started + std::time::Duration::from_secs(secs);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break false,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        break true;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(_) => break false,
            }
        }
    } else {
        match child.wait() {
            Ok(_) => false,
            Err(_) => false,
        }
    };
    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr);
    }
    let exit_code = child.try_wait().ok().flatten().map(|s| s.code().unwrap_or(-1));
    let max = 20_000usize;
    if stdout.len() > max {
        stdout = format!("{}...[truncated {} bytes]", &stdout[..max], stdout.len() - max);
    }
    if stderr.len() > max {
        stderr = format!("{}...[truncated {} bytes]", &stderr[..max], stderr.len() - max);
    }
    CommandResult {
        command: command.to_string(),
        cwd: cwd_str,
        exit_code,
        stdout: redact_text(&stdout),
        stderr: redact_text(&stderr),
        duration_ms: started.elapsed().as_millis() as u64,
        timed_out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_exit_code_and_output() {
        let r = run_captured("echo hello-agenttrail", None, Some(10));
        assert_eq!(r.exit_code, Some(0));
        assert!(r.stdout.contains("hello-agenttrail"));
        assert!(!r.timed_out);
    }

    #[test]
    fn captures_failure() {
        let r = run_captured("exit 7", None, Some(10));
        assert_eq!(r.exit_code, Some(7));
    }

    #[test]
    fn redacts_secrets_in_output() {
        let r = run_captured("echo sk-abcdefghijklmnop123456", None, Some(10));
        assert!(!r.stdout.contains("sk-abcdefghijklmnop123456"));
    }
}

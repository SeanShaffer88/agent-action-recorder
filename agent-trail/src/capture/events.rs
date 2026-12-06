use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::util::{format_unix_ms_iso8601, unix_millis_now};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionKind {
    File,
    Command,
    Process,
    Gui,
    Note,
    Checkpoint,
}

impl ActionKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ActionKind::File => "file",
            ActionKind::Command => "command",
            ActionKind::Process => "process",
            ActionKind::Gui => "gui",
            ActionKind::Note => "note",
            ActionKind::Checkpoint => "checkpoint",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionEvent {
    pub event_id: String,
    pub session_id: String,
    pub seq: u64,
    pub timestamp_ms: u64,
    pub timestamp: String,
    pub kind: ActionKind,
    pub summary: String,
    #[serde(default)]
    pub details: Value,
}

impl ActionEvent {
    pub fn new(session_id: &str, seq: u64, kind: ActionKind, summary: impl Into<String>, details: Value) -> Self {
        let timestamp_ms = unix_millis_now();
        ActionEvent {
            event_id: format!("{:012x}", (timestamp_ms as u64) ^ (seq.wrapping_mul(0x9e37_79b9_7f4a_7c15))),
            session_id: session_id.to_string(),
            seq,
            timestamp_ms,
            timestamp: format_unix_ms_iso8601(timestamp_ms),
            kind,
            summary: crate::util::redact_text(&summary.into()),
            details,
        }
    }

    pub fn file(session_id: &str, seq: u64, path: &str, op: &str, diff: Option<String>, extra: Value) -> Self {
        let mut details = extra;
        details["path"] = json!(path);
        details["op"] = json!(op);
        if let Some(d) = diff {
            details["diff"] = json!(d);
        }
        let summary = format!("file.{op} {path}");
        ActionEvent::new(session_id, seq, ActionKind::File, summary, details)
    }

    pub fn command(
        session_id: &str,
        seq: u64,
        command: &str,
        cwd: &str,
        exit_code: Option<i32>,
        stdout: &str,
        stderr: &str,
        duration_ms: u64,
    ) -> Self {
        let details = json!({
            "command": command,
            "cwd": cwd,
            "exit_code": exit_code,
            "stdout": stdout,
            "stderr": stderr,
            "duration_ms": duration_ms,
        });
        ActionEvent::new(session_id, seq, ActionKind::Command, format!("$ {command}"), details)
    }

    pub fn process(session_id: &str, seq: u64, name: &str, pid: u32, argv: &[String]) -> Self {
        let details = json!({ "name": name, "pid": pid, "argv": argv });
        ActionEvent::new(session_id, seq, ActionKind::Process, format!("spawn {name} (pid {pid})"), details)
    }

    pub fn gui(session_id: &str, seq: u64, event: &str, target: &str, text: Option<&str>) -> Self {
        let mut details = json!({ "event": event, "target": target });
        if let Some(t) = text {
            details["text"] = json!(crate::util::redact_text(t));
        }
        ActionEvent::new(session_id, seq, ActionKind::Gui, format!("gui.{event} on {target}"), details)
    }

    pub fn note(session_id: &str, seq: u64, message: &str) -> Self {
        ActionEvent::new(session_id, seq, ActionKind::Note, message, json!({}))
    }

    pub fn checkpoint(session_id: &str, seq: u64, label: &str, snapshot_id: &str, file_count: usize) -> Self {
        let details = json!({ "label": label, "snapshot_id": snapshot_id, "file_count": file_count });
        ActionEvent::new(session_id, seq, ActionKind::Checkpoint, format!("checkpoint '{label}' ({snapshot_id})"), details)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionHeader {
    pub record_type: String,
    pub session_id: String,
    pub name: String,
    pub agent: String,
    pub started_at: String,
    pub started_ms: u64,
    #[serde(default)]
    pub workspace: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionEnd {
    pub record_type: String,
    pub session_id: String,
    pub ended_at: String,
    pub action_count: u64,
}

pub fn session_header(session_id: &str, name: &str, agent: &str, workspace: Option<&str>) -> SessionHeader {
    let ms = unix_millis_now();
    SessionHeader {
        record_type: "session".to_string(),
        session_id: session_id.to_string(),
        name: name.to_string(),
        agent: agent.to_string(),
        started_at: format_unix_ms_iso8601(ms),
        started_ms: ms,
        workspace: workspace.map(|w| w.to_string()),
    }
}

pub fn session_end(session_id: &str, action_count: u64) -> SessionEnd {
    SessionEnd {
        record_type: "session_end".to_string(),
        session_id: session_id.to_string(),
        ended_at: format_unix_ms_iso8601(unix_millis_now()),
        action_count,
    }
}

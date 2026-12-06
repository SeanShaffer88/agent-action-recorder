use std::fs;
use std::path::Path;

use crate::capture::events::ActionKind;
use crate::timeline::SessionSummary;

pub fn export_markdown(session: &SessionSummary, out: &Path) -> std::io::Result<()> {
    let meta = session.header.as_ref();
    let mut md = String::new();
    md.push_str(&format!("# AgentTrail Audit Trail: {}\n\n", meta.map(|h| h.name.as_str()).unwrap_or("session")));
    if let Some(h) = meta {
        md.push_str(&format!("- Session ID: `{}`\n", h.session_id));
        md.push_str(&format!("- Agent: {}\n", h.agent));
        md.push_str(&format!("- Started: {}\n", h.started_at));
        if let Some(w) = &h.workspace {
            md.push_str(&format!("- Workspace: `{w}`\n"));
        }
    }
    md.push_str(&format!("- Actions: {}\n\n", session.events.len()));
    md.push_str("## Timeline\n\n| # | Timestamp | Kind | Summary |\n|---|-----------|------|---------|\n");
    for ev in &session.events {
        md.push_str(&format!("| {} | {} | {} | {} |\n", ev.seq, ev.timestamp, ev.kind.as_str(), escape_md(&ev.summary)));
    }
    md.push_str("\n## Details\n");
    for ev in &session.events {
        md.push_str(&format!("\n### [{}] {}: {}\n\n", ev.seq, ev.kind.as_str(), escape_md(&ev.summary)));
        match ev.kind {
            ActionKind::Command => {
                md.push_str(&format!("- exit_code: {:?}\n", ev.details.get("exit_code").and_then(|v| v.as_i64())));
                md.push_str(&format!("- duration_ms: {:?}\n", ev.details.get("duration_ms").and_then(|v| v.as_u64())));
                if let Some(cwd) = ev.details.get("cwd").and_then(|v| v.as_str()) {
                    md.push_str(&format!("- cwd: `{cwd}`\n"));
                }
                for (label, key) in [("stdout", "stdout"), ("stderr", "stderr")] {
                    if let Some(v) = ev.details.get(key).and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                        md.push_str(&format!("\n#### {label}\n```\n{}\n```\n", v));
                    }
                }
            }
            ActionKind::File => {
                if let Some(d) = ev.details.get("diff").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                    md.push_str(&format!("\n```diff\n{d}\n```\n"));
                }
            }
            ActionKind::Gui => {
                if let Some(t) = ev.details.get("text").and_then(|v| v.as_str()) {
                    md.push_str(&format!("- text: {t}\n"));
                }
            }
            _ => {}
        }
    }
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out, md)
}

fn escape_md(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

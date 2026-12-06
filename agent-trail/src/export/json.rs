use std::fs;
use std::path::Path;

use crate::timeline::SessionSummary;

pub fn export_json(session: &SessionSummary, out: &Path) -> std::io::Result<()> {
    let payload = serde_json::json!({
        "meta": session.header,
        "source_file": session.path,
        "actions": session.events,
    });
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out, serde_json::to_string_pretty(&payload)?)
}

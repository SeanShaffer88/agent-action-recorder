use std::fs;
use std::path::Path;

use crate::capture::events::ActionKind;
use crate::timeline::SessionSummary;

pub fn export_html(session: &SessionSummary, out: &Path) -> std::io::Result<()> {
    let meta = session.header.as_ref();
    let name = meta.map(|h| h.name.as_str()).unwrap_or("session");
    let mut rows = String::new();
    let mut sections = String::new();
    for ev in &session.events {
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            ev.seq,
            esc(&ev.timestamp),
            esc(ev.kind.as_str()),
            esc(&ev.summary)
        ));
        sections.push_str(&format!(
            "<section><h3>[{}] {} {}</h3><p class='meta'>{} · <code>{}</code></p>",
            ev.seq,
            esc(ev.kind.as_str()),
            esc(&ev.summary),
            esc(&ev.timestamp),
            esc(&ev.event_id)
        ));
        match ev.kind {
            ActionKind::Command => {
                sections.push_str(&format!(
                    "<p>exit_code: {:?} · duration_ms: {:?}</p>",
                    ev.details.get("exit_code").and_then(|v| v.as_i64()),
                    ev.details.get("duration_ms").and_then(|v| v.as_u64())
                ));
                for key in ["stdout", "stderr"] {
                    if let Some(v) = ev.details.get(key).and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                        sections.push_str(&format!("<h4>{key}</h4><pre>{}</pre>", esc(v)));
                    }
                }
            }
            ActionKind::File => {
                if let Some(d) = ev.details.get("diff").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                    sections.push_str(&format!("<pre class='diff'>{}</pre>", esc(d)));
                }
            }
            _ => {}
        }
        sections.push_str("</section>");
    }
    let doc = format!(
        r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>AgentTrail: {name}</title>
<style>
body {{ font-family: 'Segoe UI', sans-serif; background: #282828; color: #ebdbb2; margin: 2rem auto; max-width: 980px; }}
h1, h3 {{ color: #fabd2f; }}
table {{ border-collapse: collapse; width: 100%; margin-bottom: 2rem; }}
th, td {{ border: 1px solid #504945; padding: 6px 10px; text-align: left; font-size: .9rem; }}
th {{ background: #3c3836; }}
section {{ border: 1px solid #504945; border-radius: 6px; padding: .5rem 1rem; margin-bottom: 1rem; background: #1d2021; }}
pre {{ background: #32302f; padding: .75rem; border-radius: 6px; overflow-x: auto; }}
pre.diff {{ background: #3c2f2f; }}
.meta {{ color: #a89984; font-size: .8rem; }}
a {{ color: #8ec07c; }}
</style></head><body>
<h1>AgentTrail Audit Trail: {name}</h1>
<ul>
<li>Session ID: <code>{}</code></li>
<li>Agent: {}</li>
<li>Started: {}</li>
<li>Actions: {}</li>
</ul>
<h2>Timeline</h2>
<table><tr><th>#</th><th>Timestamp</th><th>Kind</th><th>Summary</th></tr>{rows}</table>
<h2>Details</h2>
{sections}
</body></html>"#,
        meta.map(|h| esc(&h.session_id)).unwrap_or_default(),
        meta.map(|h| esc(&h.agent)).unwrap_or_else(|| "unknown".into()),
        meta.map(|h| esc(&h.started_at)).unwrap_or_default(),
        session.events.len(),
    );
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out, doc)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

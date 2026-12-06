pub mod html;
pub mod json;
pub mod markdown;
pub mod table;

use std::path::Path;

use crate::capture::events::ActionEvent;
use crate::timeline::SessionSummary;

pub fn export_session(session: &SessionSummary, format: &str, out: &Path) -> std::io::Result<()> {
    match format {
        "json" => json::export_json(session, out),
        "markdown" | "md" => markdown::export_markdown(session, out),
        "html" => html::export_html(session, out),
        other => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("unsupported export format: {other} (expected json|markdown|html)"),
        )),
    }
}

pub fn print_table(events: &[(String, ActionEvent)]) {
    table::print_table(events);
}

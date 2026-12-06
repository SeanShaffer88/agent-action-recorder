use crate::capture::events::ActionEvent;

pub fn print_table(events: &[(String, ActionEvent)]) {
    if events.is_empty() {
        println!("No events.");
        return;
    }
    println!("{:<5} {:<25} {:<10} {:<10} {}", "SEQ", "TIMESTAMP", "SESSION", "KIND", "SUMMARY");
    println!("{}", "-".repeat(100));
    for (session, ev) in events {
        let summary: String = ev.summary.chars().take(60).collect();
        println!(
            "{:<5} {:<25} {:<10} {:<10} {}",
            ev.seq,
            ev.timestamp,
            truncate(session, 10),
            ev.kind.as_str(),
            summary
        );
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max { s.to_string() } else { format!("{}…", &s[..max - 1]) }
}

use std::path::{Path, PathBuf};

use crate::capture::events::{ActionEvent, ActionKind, SessionHeader};
use crate::capture::recorder::{list_session_files, load_events};

#[derive(Debug, Clone)]
pub struct SessionSummary {
    pub path: PathBuf,
    pub header: Option<SessionHeader>,
    pub events: Vec<ActionEvent>,
}

pub fn load_all_sessions(dir: &Path) -> Vec<SessionSummary> {
    list_session_files(dir)
        .into_iter()
        .filter_map(|path| {
            let (header, events) = load_events(&path).ok()?;
            Some(SessionSummary { path, header, events })
        })
        .collect()
}

pub fn load_session(ref_name: &str, dir: &Path) -> Option<SessionSummary> {
    let direct = dir.join(ref_name);
    let candidates: Vec<PathBuf> = if direct.extension().map(|e| e == "jsonl").unwrap_or(false) && direct.is_file() {
        vec![direct]
    } else {
        list_session_files(dir)
            .into_iter()
            .filter(|p| {
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                name.contains(ref_name)
                    || load_events(p)
                        .ok()
                        .and_then(|(h, _)| h)
                        .map(|h| h.session_id.starts_with(ref_name) || h.name == ref_name)
                        .unwrap_or(false)
            })
            .collect()
    };
    let path = match candidates.len() {
        0 => return None,
        1 => candidates.into_iter().next().unwrap(),
        _ => return None,
    };
    let (header, events) = load_events(&path).ok()?;
    Some(SessionSummary { path, header, events })
}

#[derive(Debug, Default, Clone)]
pub struct Filter {
    pub kinds: Vec<ActionKind>,
    pub query: Option<String>,
    pub session: Option<String>,
}

impl Filter {
    pub fn matches(&self, ev: &ActionEvent, session_name: &str) -> bool {
        if let Some(s) = &self.session {
            if s != &session_name && !ev.session_id.starts_with(s.as_str()) {
                return false;
            }
        }
        if !self.kinds.is_empty() && !self.kinds.contains(&ev.kind) {
            return false;
        }
        if let Some(q) = &self.query {
            let q = q.to_lowercase();
            let hay = format!("{} {}", ev.summary, ev.details.to_string()).to_lowercase();
            if !hay.contains(&q) {
                return false;
            }
        }
        true
    }
}

pub fn timeline_events(sessions: &[SessionSummary], filter: &Filter) -> Vec<(String, ActionEvent)> {
    let mut out: Vec<(String, ActionEvent)> = Vec::new();
    for s in sessions {
        let name = s.header.as_ref().map(|h| h.name.clone()).unwrap_or_else(|| s.path.file_stem().unwrap_or_default().to_string_lossy().to_string());
        for ev in &s.events {
            if filter.matches(ev, &name) {
                out.push((name.clone(), ev.clone()));
            }
        }
    }
    out.sort_by_key(|(_, ev)| (ev.timestamp_ms, ev.seq));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::recorder::Recorder;
    use serde_json::json;

    #[test]
    fn events_sorted_and_filtered() {
        let dir = std::env::temp_dir().join(format!("agenttrail-tl-{}", crate::util::unix_millis_now()));
        let mut rec = Recorder::new(Some(dir.clone()), Some("s1"), "tester", None);
        rec.start().unwrap();
        rec.emit(ActionEvent::note(&rec.session_id, 0, "first note")).unwrap();
        rec.emit(ActionEvent::command(&rec.session_id, 0, "make build", "/ws", Some(0), "ok", "", 12)).unwrap();
        rec.emit(ActionEvent::gui(&rec.session_id, 0, "click", "#btn", None)).unwrap();
        rec.close().unwrap();

        let sessions = load_all_sessions(&dir);
        assert_eq!(sessions.len(), 1);
        let all = timeline_events(&sessions, &Filter::default());
        assert_eq!(all.len(), 3);
        assert!(all[0].1.timestamp_ms <= all[2].1.timestamp_ms);

        let only_cli = timeline_events(&sessions, &Filter { kinds: vec![ActionKind::Command], query: None, session: None });
        assert_eq!(only_cli.len(), 1);
        assert_eq!(only_cli[0].1.kind, ActionKind::Command);

        let q = timeline_events(&sessions, &Filter { kinds: vec![], query: Some("make".into()), session: None });
        assert_eq!(q.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = json!(1);
    }
}

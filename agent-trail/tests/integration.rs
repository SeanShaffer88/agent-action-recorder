use std::fs;
use std::path::PathBuf;

use agent_trail::capture::events::{ActionEvent, ActionKind};
use agent_trail::capture::process::run_captured;
use agent_trail::capture::recorder::{load_events, Recorder};
use agent_trail::capture::watcher::FileWatcher;
use agent_trail::export;
use agent_trail::snapshot::store::{create_checkpoint, load_manifest, rollback_to_checkpoint};
use agent_trail::timeline::{load_all_sessions, load_session, timeline_events, Filter};

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agenttrail-it-{tag}-{}", agent_trail::util::unix_millis_now()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn end_to_end_record_watch_export_rollback() {
    let tmp = tmpdir("e2e");
    let sessions = tmp.join("sessions");
    let ws = tmp.join("ws");
    fs::create_dir_all(&ws).unwrap();
    std::env::set_var("AGENTTRAIL_SNAPSHOT_DIR", tmp.join("snaps"));
    fs::write(ws.join("hello.txt"), "v1\n").unwrap();

    let mut rec = Recorder::new(Some(sessions.clone()), Some("e2e"), "test-agent", Some(ws.to_str().unwrap()));
    let path = rec.start().unwrap();

    let mut watcher = FileWatcher::new(&ws);
    watcher.snapshot();

    let result = run_captured("echo built-ok", Some(&ws), Some(10));
    rec.emit(ActionEvent::command(&rec.session_id, 1, &result.command, &result.cwd, result.exit_code, &result.stdout, &result.stderr, result.duration_ms)).unwrap();

    fs::write(ws.join("hello.txt"), "v1\nv2\n").unwrap();
    fs::write(ws.join("new.txt"), "fresh\n").unwrap();
    for change in watcher.poll_once() {
        let rel = change.path.strip_prefix(&ws).unwrap().to_string_lossy().to_string();
        rec.emit(ActionEvent::file(&rec.session_id, rec.action_count() + 1, &rel, change.op.as_str(), change.diff, serde_json::json!({}))).unwrap();
    }

    let manifest = create_checkpoint(&ws, "before-rollback", "snap-e2e").unwrap();
    rec.emit(ActionEvent::checkpoint(&rec.session_id, rec.action_count() + 1, "before-rollback", "snap-e2e", manifest.files.len())).unwrap();
    rec.close().unwrap();

    let (header, events) = load_events(&path).unwrap();
    assert!(header.is_some());
    assert!(events.len() >= 4);
    assert!(events.iter().any(|e| e.kind == ActionKind::Command && e.summary.contains("built-ok")));
    assert!(events.iter().any(|e| e.kind == ActionKind::File && e.details.get("diff").is_some()));
    assert!(events.iter().any(|e| e.kind == ActionKind::Checkpoint));

    let loaded = load_session("e2e", &sessions).expect("session resolvable by name");
    assert_eq!(loaded.events.len(), events.len());

    let all = timeline_events(&load_all_sessions(&sessions), &Filter::default());
    assert_eq!(all.len(), events.len());

    let md = tmp.join("audit.md");
    let js = tmp.join("audit.json");
    export::export_session(&loaded, "markdown", &md).unwrap();
    export::export_session(&loaded, "json", &js).unwrap();
    let md_text = fs::read_to_string(&md).unwrap();
    assert!(md_text.contains("AgentTrail Audit Trail: e2e"));
    assert!(md_text.contains("built-ok"));
    let js_text = fs::read_to_string(&js).unwrap();
    assert!(js_text.contains("\"actions\""));

    fs::write(ws.join("hello.txt"), "tampered\n").unwrap();
    fs::write(ws.join("rogue.txt"), "x\n").unwrap();
    let manifest = load_manifest("snap-e2e").unwrap();
    let report = rollback_to_checkpoint(&ws, &manifest).unwrap();
    assert!(report.ok());
    assert_eq!(fs::read_to_string(ws.join("hello.txt")).unwrap(), "v1\nv2\n");
    assert!(!ws.join("rogue.txt").exists());

    fs::remove_dir_all(&tmp).ok();
}

#[test]
fn event_ordering_preserved_across_sessions() {
    let tmp = tmpdir("order");
    let sessions = tmp.join("sessions");
    for name in ["s-a", "s-b"] {
        let mut rec = Recorder::new(Some(sessions.clone()), Some(name), "t", None);
        rec.start().unwrap();
        for i in 0..3 {
            rec.emit(ActionEvent::note(&rec.session_id, i, &format!("{name} note {i}"))).unwrap();
        }
        rec.close().unwrap();
    }
    let events = timeline_events(&load_all_sessions(&sessions), &Filter::default());
    assert_eq!(events.len(), 6);
    for w in events.windows(2) {
        assert!(w[0].1.timestamp_ms <= w[1].1.timestamp_ms);
    }
    fs::remove_dir_all(&tmp).ok();
}

#[test]
fn json_log_serialization_roundtrip() {
    let tmp = tmpdir("ser");
    let sessions = tmp.join("sessions");
    let mut rec = Recorder::new(Some(sessions), Some("ser"), "t", None);
    let path = rec.start().unwrap();
    rec.emit(ActionEvent::gui(&rec.session_id, 1, "type", "input#q", Some("sk-abcdefghijklmnop123456"))).unwrap();
    rec.close().unwrap();
    let (_, events) = load_events(&path).unwrap();
    assert_eq!(events.len(), 1);
    let text = events[0].details.get("text").and_then(|v| v.as_str()).unwrap();
    assert_eq!(text, "[REDACTED]");
    fs::remove_dir_all(&tmp).ok();
}

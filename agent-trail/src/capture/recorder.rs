use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::events::{session_end, session_header, ActionEvent, SessionEnd, SessionHeader};
use crate::util::unix_millis_now;

static SESSION_COUNTER: AtomicU64 = AtomicU64::new(0);

fn sanitized_json(value: &impl serde::Serialize) -> std::io::Result<String> {
    let mut value = serde_json::to_value(value)?;
    crate::util::redact_value(&mut value);
    Ok(serde_json::to_string(&value)?)
}

pub fn default_session_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("AGENTTRAIL_SESSION_DIR") {
        return PathBuf::from(dir);
    }
    std::env::var("USERPROFILE")
        .map(|p| PathBuf::from(p).join(".agenttrail").join("sessions"))
        .unwrap_or_else(|_| PathBuf::from(".agenttrail/sessions"))
}

pub fn slugify(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() { "session".to_string() } else { trimmed }
}

pub fn session_path_for(dir: &Path, name: &str, session_id: &str, started_ms: u64) -> PathBuf {
    let stamp = crate::util::format_unix_ms_iso8601(started_ms)
        .replace(['-', ':', '.'], "")
        .replace('T', "_");
    let stamp = stamp.trim_end_matches('Z').to_string();
    // Session names are user-controlled and can contain sensitive text.
    let _ = name;
    dir.join(format!("{stamp}_{session_id}.jsonl"))
}

pub struct Recorder {
    pub session_id: String,
    pub session_dir: PathBuf,
    pub session_name: String,
    pub agent: String,
    pub workspace: Option<String>,
    pub session_path: Option<PathBuf>,
    seq: Mutex<u64>,
    writer: Mutex<Option<BufWriter<File>>>,
}

impl Recorder {
    pub fn new(session_dir: Option<PathBuf>, session_name: Option<&str>, agent: &str, workspace: Option<&str>) -> Self {
        let session_id = format!("{:x}-{:x}-{:x}", unix_millis_now(), std::process::id(), SESSION_COUNTER.fetch_add(1, Ordering::Relaxed));
        Recorder {
            session_id,
            session_dir: session_dir.unwrap_or_else(default_session_dir),
            session_name: session_name.unwrap_or("session").to_string(),
            agent: agent.to_string(),
            workspace: workspace.map(|w| w.to_string()),
            session_path: None,
            seq: Mutex::new(0),
            writer: Mutex::new(None),
        }
    }

    pub fn start(&mut self) -> std::io::Result<PathBuf> {
        if self.session_path.is_some() {
            return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "session already started"));
        }
        std::fs::create_dir_all(&self.session_dir)?;
        let started_ms = unix_millis_now();
        let path = session_path_for(&self.session_dir, &self.session_name, &self.session_id, started_ms);
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&path)?;
        let mut writer = BufWriter::new(file);
        let header = session_header(&self.session_id, &self.session_name, &self.agent, self.workspace.as_deref());
        writeln!(writer, "{}", sanitized_json(&header)?)?;
        writer.flush()?;
        *self.writer.lock().unwrap() = Some(writer);
        self.session_path = Some(path.clone());
        Ok(path)
    }

    pub fn emit(&self, event: ActionEvent) -> std::io::Result<()> {
        let mut seq = self.seq.lock().unwrap();
        let mut event = event;
        if event.session_id != self.session_id {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "event belongs to another session"));
        }
        event.seq = *seq + 1;
        let line = sanitized_json(&event)?;
        let mut guard = self.writer.lock().unwrap();
        if guard.is_none() {
            return Err(std::io::Error::new(std::io::ErrorKind::NotConnected, "recorder not started"));
        }
        let w = guard.as_mut().unwrap();
        writeln!(w, "{line}")?;
        w.flush()?;
        *seq += 1;
        Ok(())
    }

    pub fn header(&self) -> SessionHeader {
        session_header(&self.session_id, &self.session_name, &self.agent, self.workspace.as_deref())
    }

    pub fn close(&self) -> std::io::Result<()> {
        // Same lock order as emit: seq, then writer.
        let seq = self.seq.lock().unwrap();
        let mut guard = self.writer.lock().unwrap();
        if let Some(w) = guard.as_mut() {
            let end = session_end(&self.session_id, *seq);
            writeln!(w, "{}", sanitized_json(&end)?)?;
            w.flush()?;
            guard.take();
        }
        Ok(())
    }

    pub fn action_count(&self) -> u64 {
        *self.seq.lock().unwrap()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

pub fn read_session_lines(path: &Path) -> std::io::Result<Vec<serde_json::Value>> {
    let content = std::fs::read_to_string(path)?;
    content.lines().enumerate().map(|(index, line)| {
        serde_json::from_str(line).map_err(|_| std::io::Error::new(
            std::io::ErrorKind::InvalidData, format!("invalid session JSON at line {}", index + 1)))
    }).collect()
}

pub fn load_events(path: &Path) -> std::io::Result<(Option<SessionHeader>, Vec<ActionEvent>)> {
    parse_session(path, false)
}

pub fn verify_session(path: &Path) -> std::io::Result<usize> {
    parse_session(path, true).map(|(_, events)| events.len())
}

fn bad_session() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid session structure, identity, sequence, or count")
}

fn parse_session(path: &Path, require_end: bool) -> std::io::Result<(Option<SessionHeader>, Vec<ActionEvent>)> {
    let mut header = None;
    let mut events = Vec::new();
    let mut ended = false;
    for record in read_session_lines(path)? {
        if ended { return Err(bad_session()); }
        match record.get("record_type").and_then(|v| v.as_str()) {
            Some("session") if header.is_none() && events.is_empty() => {
                let h: SessionHeader = serde_json::from_value(record).map_err(|_| bad_session())?;
                if h.session_id.is_empty() { return Err(bad_session()); }
                header = Some(h);
            }
            Some("session_end") => {
                let end: SessionEnd = serde_json::from_value(record).map_err(|_| bad_session())?;
                if header.as_ref().map(|h| &h.session_id) != Some(&end.session_id) || end.action_count != events.len() as u64 {
                    return Err(bad_session());
                }
                ended = true;
            }
            None => {
                let ev: ActionEvent = serde_json::from_value(record).map_err(|_| bad_session())?;
                if header.as_ref().map(|h| &h.session_id) != Some(&ev.session_id) || ev.seq != events.len() as u64 + 1 {
                    return Err(bad_session());
                }
                events.push(ev);
            }
            _ => return Err(bad_session()),
        }
    }
    if header.is_none() || (require_end && !ended) { return Err(bad_session()); }
    Ok((header, events))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> (PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("agenttrail-recorder-{}-{}", std::process::id(), SESSION_COUNTER.fetch_add(1, Ordering::Relaxed)));
        let mut rec = Recorder::new(Some(dir), Some("test"), "test", None);
        let path = rec.start().unwrap();
        rec.emit(ActionEvent::note(&rec.session_id, 0, "hello")).unwrap();
        rec.close().unwrap();
        let data = std::fs::read_to_string(&path).unwrap();
        (path, data)
    }

    #[test]
    fn verification_rejects_corrupt_missing_and_reordered_records() {
        let (path, data) = session();
        assert_eq!(verify_session(&path).unwrap(), 1);
        let lines: Vec<_> = data.lines().collect();
        for bad in [
            format!("{}\nnot-json\n{}\n", lines[0], lines[2]),
            format!("{}\n{}\n", lines[0], lines[1]),
            format!("{}\n{}\n", lines[1], lines[2]),
            format!("{}\n{}\n{}\n", lines[0], lines[0], lines[2]),
            format!("{}\n{}\n", lines[0], lines[2]),
            format!("{}\n{}\n{}\n", lines[0], lines[2], lines[1]),
            data.replace("\"seq\":1", "\"seq\":2"),
            data.replace("\"action_count\":1", "\"action_count\":9"),
            format!("{data}{{}}\n"),
        ] {
            std::fs::write(&path, bad).unwrap();
            assert!(verify_session(&path).is_err());
        }
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn persistence_scrubs_nested_details_and_metadata() {
        let dir = std::env::temp_dir().join(format!("agenttrail-redact-{}", SESSION_COUNTER.fetch_add(1, Ordering::Relaxed)));
        let marker = ["ghp_", &"X".repeat(30)].concat();
        let mut rec = Recorder::new(Some(dir.clone()), Some(&marker), &marker, None);
        let path = rec.start().unwrap();
        let mut ev = ActionEvent::command(&rec.session_id, 0, &marker, ".", Some(0), &marker, "", 0);
        ev.details["nested"] = serde_json::json!({"diff": marker, "password": "synthetic-sensitive-value", "array": [marker]});
        rec.emit(ev).unwrap();
        rec.close().unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(!content.contains(&marker));
        assert!(!content.contains("synthetic-sensitive-value"));
        assert!(!path.file_name().unwrap().to_string_lossy().contains(&marker));
        assert_eq!(verify_session(&path).unwrap(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn concurrent_close_and_emit_do_not_deadlock_or_append_after_footer() {
        let dir = std::env::temp_dir().join(format!("agenttrail-concurrent-{}-{}", std::process::id(), SESSION_COUNTER.fetch_add(1, Ordering::Relaxed)));
        let mut rec = Recorder::new(Some(dir.clone()), Some("concurrent"), "test", None);
        let path = rec.start().unwrap();
        let rec = std::sync::Arc::new(rec);
        let mut workers = Vec::new();
        for _ in 0..4 {
            let rec = rec.clone();
            workers.push(std::thread::spawn(move || {
                for _ in 0..100 {
                    if rec.emit(ActionEvent::note(&rec.session_id, 0, "note")).is_err() { break; }
                }
            }));
        }
        rec.close().unwrap();
        for worker in workers { worker.join().unwrap(); }
        assert!(verify_session(&path).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

pub fn list_session_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().map(|e| e == "jsonl").unwrap_or(false)).collect())
        .unwrap_or_default();
    files.sort();
    files.reverse();
    files
}

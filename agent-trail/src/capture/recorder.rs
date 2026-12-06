use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::events::{session_end, session_header, ActionEvent, SessionHeader};
use crate::util::unix_millis_now;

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
    dir.join(format!("{stamp}_{}_{}.jsonl", slugify(name), &session_id[..session_id.len().min(12)]))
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
        let session_id = format!("{:012x}", unix_millis_now() ^ 0xA5A5_5A5A_1234_5678u64);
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
        std::fs::create_dir_all(&self.session_dir)?;
        let started_ms = unix_millis_now();
        let path = session_path_for(&self.session_dir, &self.session_name, &self.session_id, started_ms);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let mut writer = BufWriter::new(file);
        let header = session_header(&self.session_id, &self.session_name, &self.agent, self.workspace.as_deref());
        writeln!(writer, "{}", serde_json::to_string(&header).unwrap_or_default())?;
        writer.flush()?;
        *self.writer.lock().unwrap() = Some(writer);
        self.session_path = Some(path.clone());
        Ok(path)
    }

    pub fn emit(&self, event: ActionEvent) -> std::io::Result<()> {
        let mut seq = self.seq.lock().unwrap();
        *seq += 1;
        let mut event = event;
        event.seq = *seq;
        let line = serde_json::to_string(&event).unwrap_or_default();
        let mut guard = self.writer.lock().unwrap();
        if guard.is_none() {
            return Err(std::io::Error::new(std::io::ErrorKind::NotConnected, "recorder not started"));
        }
        let w = guard.as_mut().unwrap();
        writeln!(w, "{line}")?;
        w.flush()
    }

    pub fn header(&self) -> SessionHeader {
        session_header(&self.session_id, &self.session_name, &self.agent, self.workspace.as_deref())
    }

    pub fn close(&self) -> std::io::Result<()> {
        let mut guard = self.writer.lock().unwrap();
        if let Some(mut w) = guard.take() {
            let end = session_end(&self.session_id, *self.seq.lock().unwrap());
            writeln!(w, "{}", serde_json::to_string(&end).unwrap_or_default())?;
            w.flush()?;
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
    Ok(content
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect())
}

pub fn load_events(path: &Path) -> std::io::Result<(Option<SessionHeader>, Vec<ActionEvent>)> {
    let mut header = None;
    let mut events = Vec::new();
    for record in read_session_lines(path)? {
        match record.get("record_type").and_then(|v| v.as_str()) {
            Some("session") => header = serde_json::from_value(record).ok(),
            Some("session_end") => {}
            _ => {
                if let Ok(ev) = serde_json::from_value::<ActionEvent>(record) {
                    events.push(ev);
                }
            }
        }
    }
    events.sort_by_key(|e| (e.timestamp_ms, e.seq));
    Ok((header, events))
}

pub fn list_session_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().map(|e| e == "jsonl").unwrap_or(false)).collect())
        .unwrap_or_default();
    files.sort();
    files.reverse();
    files
}

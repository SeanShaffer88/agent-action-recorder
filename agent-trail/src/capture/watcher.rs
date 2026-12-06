use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::time::Duration;

use super::events::ActionEvent;
use crate::snapshot::diff::unified_diff;
use crate::snapshot::store::is_ignored_dir;
use crate::util::fnv1a64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOp {
    Created,
    Modified,
    Deleted,
    Renamed,
}

impl FileOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            FileOp::Created => "create",
            FileOp::Modified => "modify",
            FileOp::Deleted => "delete",
            FileOp::Renamed => "rename",
        }
    }
}

#[derive(Debug, Clone)]
pub struct FileChange {
    pub path: PathBuf,
    pub op: FileOp,
    pub old_path: Option<PathBuf>,
    pub diff: Option<String>,
}

pub struct FileWatcher {
    pub root: PathBuf,
    state: BTreeMap<PathBuf, (u64, String)>,
    prev_contents: BTreeMap<PathBuf, String>,
}

impl FileWatcher {
    pub fn new(root: &Path) -> Self {
        FileWatcher {
            root: root.to_path_buf(),
            state: BTreeMap::new(),
            prev_contents: BTreeMap::new(),
        }
    }

    pub fn snapshot(&mut self) {
        self.state = self.scan();
        self.prev_contents.clear();
        for path in self.state.keys() {
            if let Ok(content) = std::fs::read_to_string(path) {
                if content.len() <= 1_000_000 {
                    self.prev_contents.insert(path.clone(), content);
                }
            }
        }
    }

    fn scan(&self) -> BTreeMap<PathBuf, (u64, String)> {
        let mut out = BTreeMap::new();
        let mut stack = vec![self.root.clone()];
        while let Some(dir) = stack.pop() {
            let rd = match std::fs::read_dir(&dir) {
                Ok(rd) => rd,
                Err(_) => continue,
            };
            for entry in rd.filter_map(|e| e.ok()) {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if path.is_dir() {
                    if !is_ignored_dir(&name) {
                        stack.push(path);
                    }
                } else if let Ok(meta) = entry.metadata() {
                    if let Ok(bytes) = std::fs::read(&path) {
                        out.insert(path, (meta.len(), fnv1a64(&bytes)));
                    }
                }
            }
        }
        out
    }

    pub fn poll_once(&mut self) -> Vec<FileChange> {
        let current = self.scan();
        let mut changes = Vec::new();
        for (path, (size, hash)) in &current {
            match self.state.get(path) {
                None => changes.push(self.make_change(path, FileOp::Created, None)),
                Some((old_size, old_hash)) => {
                    if old_size != size || old_hash != hash {
                        changes.push(self.make_change(path, FileOp::Modified, None));
                    }
                }
            }
        }
        for path in self.state.keys() {
            if !current.contains_key(path) {
                changes.push(FileChange {
                    path: path.clone(),
                    op: FileOp::Deleted,
                    old_path: None,
                    diff: None,
                });
            }
        }
        self.state = current;
        changes
    }

    fn make_change(&mut self, path: &PathBuf, op: FileOp, old_path: Option<PathBuf>) -> FileChange {
        let diff = match op {
            FileOp::Created | FileOp::Modified => {
                let before = self.prev_contents.get(path).cloned().unwrap_or_default();
                let after = std::fs::read_to_string(path).unwrap_or_default();
                if before != after && before.len() <= 1_000_000 && after.len() <= 1_000_000 {
                    let rel = path.strip_prefix(&self.root).unwrap_or(path);
                    Some(unified_diff(&before, &after, &format!("a/{}", rel.display()), &format!("b/{}", rel.display())))
                } else {
                    None
                }
            }
            _ => None,
        };
        if matches!(op, FileOp::Created | FileOp::Modified) {
            if let Ok(content) = std::fs::read_to_string(path) {
                if content.len() <= 1_000_000 {
                    self.prev_contents.insert(path.clone(), content);
                }
            }
        } else {
            self.prev_contents.remove(path);
        }
        FileChange {
            path: path.clone(),
            op,
            old_path,
            diff,
        }
    }

    pub fn emit_changes(&mut self, session_id: &str, start_seq: &mut u64, tx: &SyncSender<ActionEvent>) -> std::io::Result<()> {
        for change in self.poll_once() {
            *start_seq += 1;
            let rel = change.path.strip_prefix(&self.root).unwrap_or(&change.path).to_string_lossy().replace('\\', "/");
            let mut details = serde_json::json!({ "op": change.op.as_str() });
            if let Some(old) = &change.old_path {
                details["old_path"] = serde_json::json!(old.to_string_lossy());
            }
            let event = ActionEvent::file(session_id, *start_seq, &rel, change.op.as_str(), change.diff, details);
            tx.try_send(event).map_err(|_| std::io::Error::other("capture queue full or disconnected"))?;
        }
        Ok(())
    }
}

pub fn watch_blocking(root: &Path, session_id: &str, tx: SyncSender<ActionEvent>, interval: Duration) {
    let mut seq = 0u64;
    let mut watcher = FileWatcher::new(root);
    watcher.snapshot();
    loop {
        if watcher.emit_changes(session_id, &mut seq, &tx).is_err() { break; }
        std::thread::sleep(interval);
    }
}

#[cfg(windows)]
pub mod win32 {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_ACTION_ADDED, FILE_ACTION_REMOVED, FILE_ACTION_MODIFIED,
        FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_LIST_DIRECTORY, FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    };

    const BUF_LEN: usize = 64 * 1024;
    const NOTIFY_FILTER: u32 = 0x0000_000F;

    pub fn watch_directory_changes(root: &Path, mut on_change: impl FnMut(FileChange)) -> std::io::Result<()> {
        let wide: Vec<u16> = OsStr::new(root.as_os_str()).encode_wide().chain(Some(0)).collect();
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let mut buffer = vec![0u8; BUF_LEN];
        loop {
            let mut bytes_returned: u32 = 0;
            let ok = unsafe {
                ReadDirectoryChangesW(
                    handle,
                    buffer.as_mut_ptr() as *mut core::ffi::c_void,
                    BUF_LEN as u32,
                    1,
                    NOTIFY_FILTER,
                    &mut bytes_returned,
                    std::ptr::null_mut(),
                    None,
                )
            };
            if ok == 0 {
                let err = std::io::Error::last_os_error();
                unsafe { CloseHandle(handle) };
                return Err(err);
            }
            let mut offset = 0usize;
            loop {
                let info = unsafe { &*(buffer.as_ptr().add(offset) as *const FILE_NOTIFY_INFORMATION) };
                let name_len = (info.FileNameLength / 2) as usize;
                let name = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(info.FileName.as_ptr(), name_len) });
                let path = root.join(name);
                let op = match info.Action {
                    FILE_ACTION_ADDED => FileOp::Created,
                    FILE_ACTION_MODIFIED => FileOp::Modified,
                    FILE_ACTION_REMOVED => FileOp::Deleted,
                    FILE_ACTION_RENAMED_OLD_NAME | FILE_ACTION_RENAMED_NEW_NAME => FileOp::Renamed,
                    _ => FileOp::Modified,
                };
                on_change(FileChange { path, op, old_path: None, diff: None });
                if info.NextEntryOffset == 0 {
                    break;
                }
                offset += info.NextEntryOffset as usize;
            }
        }
    }
}

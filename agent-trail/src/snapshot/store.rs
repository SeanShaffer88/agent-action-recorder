use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::util::fnv1a64;

pub const MAX_SNAPSHOT_FILE_BYTES: u64 = 2 * 1024 * 1024;

pub fn is_ignored_dir(name: &str) -> bool {
    matches!(
        name,
        ".git" | "target" | "node_modules" | "__pycache__" | ".venv" | "venv" | ".idea" | ".vscode" | "dist" | "build"
    )
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FileEntry {
    pub hash: String,
    pub size: u64,
    pub snapshot_rel: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SnapshotManifest {
    pub snapshot_id: String,
    pub label: String,
    pub created_ms: u64,
    pub root: String,
    pub files: BTreeMap<String, FileEntry>,
}

pub fn snapshot_root(_dir: &Path) -> PathBuf {
    if let Ok(root) = std::env::var("AGENTTRAIL_SNAPSHOT_DIR") {
        return PathBuf::from(root);
    }
    std::env::var("USERPROFILE")
        .map(|p| PathBuf::from(p).join(".agenttrail").join("snapshots"))
        .unwrap_or_else(|_| PathBuf::from(".agenttrail/snapshots"))
}

pub fn scan_workspace(root: &Path) -> BTreeMap<String, (String, u64)> {
    let mut files = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rd = match fs::read_dir(&dir) {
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
            } else if path.is_file() {
                if let Ok(meta) = entry.metadata() {
                    if meta.len() <= MAX_SNAPSHOT_FILE_BYTES {
                        if let Ok(bytes) = fs::read(&path) {
                            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                            files.insert(rel, (fnv1a64(&bytes), meta.len()));
                        }
                    }
                }
            }
        }
    }
    files
}

pub fn create_checkpoint(root: &Path, label: &str, snapshot_id: &str) -> std::io::Result<SnapshotManifest> {
    let snap_dir = snapshot_root(&root).join(snapshot_id);
    fs::create_dir_all(&snap_dir)?;
    let scanned = scan_workspace(root);
    let mut files = BTreeMap::new();
    for (rel, (hash, size)) in &scanned {
        let dest = snap_dir.join(rel.replace('/', "__"));
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(root.join(rel), &dest)?;
        files.insert(
            rel.clone(),
            FileEntry {
                hash: hash.clone(),
                size: *size,
                snapshot_rel: dest.file_name().unwrap_or_default().to_string_lossy().to_string(),
            },
        );
    }
    let manifest = SnapshotManifest {
        snapshot_id: snapshot_id.to_string(),
        label: label.to_string(),
        created_ms: crate::util::unix_millis_now(),
        root: root.to_string_lossy().to_string(),
        files,
    };
    let manifest_path = snap_dir.join("manifest.json");
    fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)?;
    Ok(manifest)
}

pub fn load_manifest(snapshot_id: &str) -> std::io::Result<SnapshotManifest> {
    let path = snapshot_root(Path::new("")).join(snapshot_id).join("manifest.json");
    let data = fs::read_to_string(path)?;
    Ok(serde_json::from_str(&data)?)
}

pub fn rollback_to_checkpoint(root: &Path, manifest: &SnapshotManifest) -> std::io::Result<RollbackReport> {
    let snap_dir = snapshot_root(Path::new("")).join(&manifest.snapshot_id);
    let mut restored = 0usize;
    let mut deleted = 0usize;
    let mut errors = Vec::new();

    for (rel, entry) in &manifest.files {
        let dest = root.join(rel);
        if let Some(parent) = dest.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                errors.push(format!("mkdir {rel}: {e}"));
                continue;
            }
        }
        let src = snap_dir.join(&entry.snapshot_rel);
        match fs::copy(&src, &dest) {
            Ok(_) => restored += 1,
            Err(e) => errors.push(format!("restore {rel}: {e}")),
        }
    }

    let current = scan_workspace(root);
    for rel in current.keys() {
        if !manifest.files.contains_key(rel) {
            match fs::remove_file(root.join(rel)) {
                Ok(_) => deleted += 1,
                Err(e) => errors.push(format!("delete {rel}: {e}")),
            }
        }
    }

    Ok(RollbackReport {
        restored,
        deleted,
        errors,
    })
}

#[derive(Debug, Clone)]
pub struct RollbackReport {
    pub restored: usize,
    pub deleted: usize,
    pub errors: Vec<String>,
}

impl RollbackReport {
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn test_env(tmp: &Path) {
        env::set_var("AGENTTRAIL_SNAPSHOT_DIR", tmp.join("snaps"));
    }

    #[test]
    fn checkpoint_and_rollback_restores_state() {
        let tmp = std::env::temp_dir().join(format!("agenttrail-test-{}", crate::util::unix_millis_now()));
        let ws = tmp.join("ws");
        fs::create_dir_all(&ws).unwrap();
        test_env(&tmp);
        fs::write(ws.join("a.txt"), "original a\n").unwrap();
        fs::write(ws.join("b.txt"), "original b\n").unwrap();

        let manifest = create_checkpoint(&ws, "before-agent", "snap1").unwrap();
        assert_eq!(manifest.files.len(), 2);

        fs::write(ws.join("a.txt"), "tampered\n").unwrap();
        fs::remove_file(ws.join("b.txt")).unwrap();
        fs::write(ws.join("c.txt"), "new file\n").unwrap();

        let report = rollback_to_checkpoint(&ws, &manifest).unwrap();
        assert!(report.ok(), "errors: {:?}", report.errors);
        assert_eq!(report.restored, 2);
        assert_eq!(report.deleted, 1);
        assert_eq!(fs::read_to_string(ws.join("a.txt")).unwrap(), "original a\n");
        assert_eq!(fs::read_to_string(ws.join("b.txt")).unwrap(), "original b\n");
        assert!(!ws.join("c.txt").exists());

        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn ignored_dirs_not_snapshotted() {
        let tmp = std::env::temp_dir().join(format!("agenttrail-test2-{}", crate::util::unix_millis_now()));
        let ws = tmp.join("ws");
        fs::create_dir_all(ws.join(".git")).unwrap();
        fs::create_dir_all(ws.join("src")).unwrap();
        test_env(&tmp);
        fs::write(ws.join(".git").join("HEAD"), "ref").unwrap();
        fs::write(ws.join("src").join("main.rs"), "fn main() {}").unwrap();
        let scanned = scan_workspace(&ws);
        assert_eq!(scanned.len(), 1);
        assert!(scanned.contains_key("src/main.rs"));
        fs::remove_dir_all(&tmp).ok();
    }
}

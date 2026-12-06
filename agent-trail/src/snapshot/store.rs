use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::util::fnv1a64;

pub const MAX_SNAPSHOT_FILE_BYTES: u64 = 2 * 1024 * 1024;
static NEXT_TRANSACTION: AtomicU64 = AtomicU64::new(0);

pub fn is_ignored_dir(name: &str) -> bool {
    matches!(name, ".git" | "target" | "node_modules" | "__pycache__" | ".venv" | "venv" | ".idea" | ".vscode" | "dist" | "build")
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn validate_id(id: &str) -> io::Result<()> {
    if id.is_empty() || id == "." || id == ".." || id.len() > 100
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(invalid("checkpoint ID must contain only letters, digits, '-' or '_'"));
    }
    Ok(())
}

fn validate_relative(path: &str) -> io::Result<()> {
    if path.is_empty() || path.contains(['\\', ':']) || path.split('/').any(|s| {
        s.is_empty() || s == "." || s == ".." || s.ends_with(['.', ' '])
            || s.chars().any(|c| c.is_control() || "<>\"|?*".contains(c))
            || {
                let base = s.split('.').next().unwrap_or("").to_ascii_uppercase();
                matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$")
                    || (base.len() == 4 && (base.starts_with("COM") || base.starts_with("LPT"))
                        && matches!(base.as_bytes()[3], b'1'..=b'9'))
            }
    }) {
        return Err(invalid("unsafe checkpoint path"));
    }
    Ok(())
}

fn is_link(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions and other reparse points, not just symbolic links.
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

fn checked_join(root: &Path, relative: &str) -> io::Result<PathBuf> {
    validate_relative(relative)?;
    let mut path = root.to_path_buf();
    for part in relative.split('/') {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if is_link(&meta) => return Err(invalid("links/reparse points are not supported in checkpoints")),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(path)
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

// Fail closed: an unreadable, oversized, or linked file must never look deleted.
fn scan_checked(root: &Path) -> io::Result<BTreeMap<String, (String, u64)>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if is_link(&meta) {
                return Err(invalid("workspace contains a link/reparse point"));
            }
            if meta.is_dir() {
                if !is_ignored_dir(&entry.file_name().to_string_lossy()) {
                    stack.push(path);
                }
            } else if meta.is_file() {
                if meta.len() > MAX_SNAPSHOT_FILE_BYTES {
                    return Err(invalid("workspace file exceeds checkpoint limit (2 MiB); no changes applied"));
                }
                let rel = path.strip_prefix(root).map_err(|_| invalid("path outside workspace"))?
                    .to_str().ok_or_else(|| invalid("non-Unicode checkpoint path"))?.replace('\\', "/");
                validate_relative(&rel)?;
                let bytes = fs::read(path)?;
                files.insert(rel, (fnv1a64(&bytes), bytes.len() as u64));
            } else {
                return Err(invalid("workspace contains a non-regular file"));
            }
        }
    }
    Ok(files)
}

pub fn scan_workspace(root: &Path) -> io::Result<BTreeMap<String, (String, u64)>> {
    scan_checked(root)
}

fn workspace(root: &Path) -> io::Result<PathBuf> {
    if is_link(&fs::symlink_metadata(root)?) {
        return Err(invalid("workspace must not be a link/reparse point"));
    }
    let root = fs::canonicalize(root)?;
    if !root.is_dir() || root.parent().is_none() {
        return Err(invalid("workspace must be a directory, not a filesystem root"));
    }
    Ok(root)
}

fn storage(root: &Path) -> io::Result<PathBuf> {
    let path = snapshot_root(root);
    fs::create_dir_all(&path)?;
    if is_link(&fs::symlink_metadata(&path)?) {
        return Err(invalid("snapshot storage must not be a link/reparse point"));
    }
    let path = fs::canonicalize(path)?;
    if path.starts_with(root) || root.starts_with(&path) {
        return Err(invalid("snapshot storage and workspace must not contain each other"));
    }
    Ok(path)
}

fn unique_dir(parent: &Path, prefix: &str) -> io::Result<PathBuf> {
    for _ in 0..100 {
        let n = NEXT_TRANSACTION.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("{prefix}-{}-{}-{n}", std::process::id(), crate::util::unix_millis_now()));
        match private_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(invalid("cannot reserve transaction directory"))
}

fn private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    fs::create_dir(path)
}

fn verify_file(path: &Path, hash: &str, size: u64) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if is_link(&meta) || !meta.is_file() || meta.len() != size || size > MAX_SNAPSHOT_FILE_BYTES {
        return Err(invalid("checkpoint file type/size mismatch"));
    }
    if fnv1a64(&fs::read(path)?) != hash {
        return Err(invalid("checkpoint file checksum mismatch"));
    }
    Ok(())
}

pub fn create_checkpoint(root: &Path, label: &str, snapshot_id: &str) -> io::Result<SnapshotManifest> {
    validate_id(snapshot_id)?;
    let root = workspace(root)?;
    let storage = storage(&root)?;
    let final_dir = storage.join(snapshot_id);
    if final_dir.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "checkpoint already exists"));
    }
    let scanned = scan_checked(&root)?;
    let stage = unique_dir(&storage, ".checkpoint")?;
    let result = (|| {
        let mut files = BTreeMap::new();
        for (index, (rel, (hash, size))) in scanned.iter().enumerate() {
            // Numeric blob names cannot collide with user filenames or manifest.json.
            let snapshot_rel = format!("file-{index:08}");
            let dest = stage.join(&snapshot_rel);
            fs::copy(checked_join(&root, rel)?, &dest)?;
            verify_file(&dest, hash, *size)?;
            files.insert(rel.clone(), FileEntry { hash: hash.clone(), size: *size, snapshot_rel });
        }
        if scan_checked(&root)? != scanned {
            return Err(invalid("workspace changed during checkpoint; retry when idle"));
        }
        let manifest = SnapshotManifest {
            snapshot_id: snapshot_id.into(), label: label.into(),
            created_ms: crate::util::unix_millis_now(),
            root: root.to_string_lossy().into_owned(), files,
        };
        fs::write(stage.join("manifest.json"), serde_json::to_vec_pretty(&manifest)?)?;
        // Refuse replacing even an empty existing checkpoint.
        private_dir(&final_dir)?;
        if let Err(e) = fs::rename(stage.join("manifest.json"), final_dir.join("manifest.json")) {
            let _ = fs::remove_dir(&final_dir);
            return Err(e);
        }
        for entry in manifest.files.values() {
            if let Err(e) = fs::rename(stage.join(&entry.snapshot_rel), final_dir.join(&entry.snapshot_rel)) {
                let _ = fs::remove_dir_all(&final_dir);
                return Err(e);
            }
        }
        Ok(manifest)
    })();
    let _ = fs::remove_dir_all(&stage);
    result
}

pub fn load_manifest(snapshot_id: &str) -> io::Result<SnapshotManifest> {
    validate_id(snapshot_id)?;
    let base = fs::canonicalize(snapshot_root(Path::new("")))?;
    let path = checked_join(&base, &format!("{snapshot_id}/manifest.json"))?;
    let manifest: SnapshotManifest = serde_json::from_slice(&fs::read(path)?)?;
    if manifest.snapshot_id != snapshot_id {
        return Err(invalid("checkpoint ID does not match manifest"));
    }
    Ok(manifest)
}

fn preflight(root: &Path, manifest: &SnapshotManifest) -> io::Result<(PathBuf, BTreeMap<String, (String, u64)>)> {
    validate_id(&manifest.snapshot_id)?;
    if fs::canonicalize(&manifest.root)? != root {
        return Err(invalid("checkpoint belongs to a different workspace"));
    }
    let storage = storage(root)?;
    let snap_dir = checked_join(&storage, &manifest.snapshot_id)?;
    let mut blobs = BTreeSet::new();
    let mut names = BTreeSet::new();
    for (rel, entry) in &manifest.files {
        if rel.split('/').take(rel.split('/').count().saturating_sub(1)).any(is_ignored_dir) {
            return Err(invalid("checkpoint includes an excluded workspace directory"));
        }
        let _ = checked_join(root, rel)?;
        if !names.insert(rel.to_lowercase()) || !blobs.insert(entry.snapshot_rel.to_lowercase()) {
            return Err(invalid("ambiguous/colliding checkpoint paths"));
        }
        if entry.snapshot_rel.eq_ignore_ascii_case("manifest.json") {
            return Err(invalid("checkpoint blob collides with manifest"));
        }
        verify_file(&checked_join(&snap_dir, &entry.snapshot_rel)?, &entry.hash, entry.size)?;
    }
    let current = scan_checked(root)?;
    Ok((snap_dir, current))
}

pub fn validate_checkpoint(root: &Path, manifest: &SnapshotManifest) -> io::Result<()> {
    let root = workspace(root)?;
    preflight(&root, manifest).map(|_| ())
}

pub fn rollback_to_checkpoint(root: &Path, manifest: &SnapshotManifest) -> io::Result<RollbackReport> {
    let root = workspace(root)?;
    let (snap_dir, current) = preflight(&root, manifest)?;
    let recovery = unique_dir(&storage(&root)?, ".recovery")?;
    let result = (|| {
        fs::create_dir(recovery.join("before"))?;
        fs::create_dir(recovery.join("after"))?;
        // Keep a durable recovery map before touching the workspace.
        fs::write(recovery.join("recovery.json"), serde_json::to_vec_pretty(&serde_json::json!({
            "workspace": root, "before": current, "checkpoint": manifest
        }))?)?;
        for (index, (rel, (hash, size))) in current.iter().enumerate() {
            let backup = recovery.join("before").join(index.to_string());
            fs::copy(checked_join(&root, rel)?, &backup)?;
            verify_file(&backup, hash, *size)?;
        }
        for (index, entry) in manifest.files.values().enumerate() {
            let staged = recovery.join("after").join(index.to_string());
            fs::copy(checked_join(&snap_dir, &entry.snapshot_rel)?, &staged)?;
            verify_file(&staged, &entry.hash, entry.size)?;
        }
        if scan_checked(&root)? != current {
            return Err(invalid("workspace changed during rollback preparation"));
        }
        let apply = (|| -> io::Result<()> {
            for (index, rel) in manifest.files.keys().enumerate() {
                let dest = checked_join(&root, rel)?;
                if let Some(parent) = dest.parent() { fs::create_dir_all(parent)?; }
                fs::copy(recovery.join("after").join(index.to_string()), &dest)?;
            }
            // No deletions until every restore has succeeded.
            for rel in current.keys().filter(|rel| !manifest.files.contains_key(*rel)) {
                fs::remove_file(checked_join(&root, rel)?)?;
            }
            let expected: BTreeMap<_, _> = manifest.files.iter()
                .map(|(rel, e)| (rel.clone(), (e.hash.clone(), e.size))).collect();
            if scan_checked(&root)? != expected {
                return Err(invalid("workspace did not match checkpoint after restore"));
            }
            Ok(())
        })();
        if let Err(e) = apply {
            let mut errors = vec![format!("rollback failed: {e}")];
            for rel in manifest.files.keys().filter(|rel| !current.contains_key(*rel)) {
                match checked_join(&root, rel).and_then(fs::remove_file) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => errors.push(format!("cannot remove newly restored file: {e}")),
                }
            }
            for (index, rel) in current.keys().enumerate() {
                if let Err(e) = checked_join(&root, rel).and_then(|dest| {
                    if let Some(parent) = dest.parent() { fs::create_dir_all(parent)?; }
                    fs::copy(recovery.join("before").join(index.to_string()), dest).map(|_| ())
                }) {
                    errors.push(format!("cannot recover original file: {e}"));
                }
            }
            errors.push(format!("recovery data retained at {}", recovery.display()));
            return Ok(RollbackReport { restored: 0, deleted: 0, errors });
        }
        Ok(RollbackReport {
            restored: manifest.files.len(),
            deleted: current.keys().filter(|rel| !manifest.files.contains_key(*rel)).count(),
            errors: Vec::new(),
        })
    })();
    if result.as_ref().map(|r| r.ok()).unwrap_or(true) {
        let _ = fs::remove_dir_all(&recovery);
    }
    result
}

#[derive(Debug, Clone)]
pub struct RollbackReport {
    pub restored: usize,
    pub deleted: usize,
    pub errors: Vec<String>,
}

impl RollbackReport {
    pub fn ok(&self) -> bool { self.errors.is_empty() }
}

#[cfg(test)]
mod tests {
    use super::*;
    // All snapshot tests share the same process-global storage setting.
    pub(crate) static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn setup() -> (std::sync::MutexGuard<'static, ()>, PathBuf, PathBuf) {
        let guard = ENV_LOCK.lock().unwrap();
        let tmp = unique_dir(&std::env::temp_dir(), "agenttrail-snapshot-test").unwrap();
        let ws = tmp.join("ws");
        fs::create_dir(&ws).unwrap();
        std::env::set_var("AGENTTRAIL_SNAPSHOT_DIR", tmp.join("snaps"));
        (guard, tmp, ws)
    }

    #[test]
    fn collision_free_roundtrip() {
        let (_guard, tmp, ws) = setup();
        fs::create_dir(ws.join("a")).unwrap();
        fs::write(ws.join("a/b"), "nested").unwrap();
        fs::write(ws.join("a__b"), "flat").unwrap();
        fs::write(ws.join("manifest.json"), "user manifest").unwrap();
        let m = create_checkpoint(&ws, "before", "snap1").unwrap();
        fs::write(ws.join("a/b"), "changed").unwrap();
        fs::write(ws.join("new"), "new").unwrap();
        assert!(rollback_to_checkpoint(&ws, &m).unwrap().ok());
        assert_eq!(fs::read_to_string(ws.join("a/b")).unwrap(), "nested");
        assert_eq!(fs::read_to_string(ws.join("a__b")).unwrap(), "flat");
        assert_eq!(fs::read_to_string(ws.join("manifest.json")).unwrap(), "user manifest");
        assert!(!ws.join("new").exists());
        assert!(create_checkpoint(&ws, "again", "snap1").is_err());
        fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn corrupt_or_missing_backup_never_changes_workspace() {
        let (_guard, tmp, ws) = setup();
        fs::write(ws.join("a"), "before").unwrap();
        let m = create_checkpoint(&ws, "", "snap").unwrap();
        fs::write(ws.join("a"), "after").unwrap();
        fs::write(ws.join("extra"), "keep").unwrap();
        let blob = tmp.join("snaps/snap").join(&m.files["a"].snapshot_rel);
        fs::write(&blob, "broken").unwrap();
        assert!(rollback_to_checkpoint(&ws, &m).is_err());
        fs::remove_file(blob).unwrap();
        assert!(rollback_to_checkpoint(&ws, &m).is_err());
        assert_eq!(fs::read_to_string(ws.join("a")).unwrap(), "after");
        assert!(ws.join("extra").exists());
        fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn rejects_escaping_paths_wrong_workspace_and_ambiguous_legacy_blobs() {
        let (_guard, tmp, ws) = setup();
        fs::write(ws.join("a"), "before").unwrap();
        let m = create_checkpoint(&ws, "", "snap").unwrap();
        for bad in ["../outside", "/absolute", "C:/outside", "a\\..\\outside"] {
            let mut bad_m = m.clone();
            bad_m.files.insert(bad.into(), m.files["a"].clone());
            assert!(rollback_to_checkpoint(&ws, &bad_m).is_err());
        }
        let mut bad = m.clone();
        bad.files.insert("b".into(), m.files["a"].clone());
        assert!(rollback_to_checkpoint(&ws, &bad).is_err());
        let other = tmp.join("other");
        fs::create_dir(&other).unwrap();
        assert!(rollback_to_checkpoint(&other, &m).is_err());
        assert!(create_checkpoint(&ws, "", "../escape").is_err());
        fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn failed_restore_preserves_extra_files_and_recovers_originals() {
        let (_guard, tmp, ws) = setup();
        fs::write(ws.join("a"), "old").unwrap();
        fs::write(ws.join("z"), "old-z").unwrap();
        let m = create_checkpoint(&ws, "", "snap").unwrap();
        fs::write(ws.join("a"), "new").unwrap();
        fs::remove_file(ws.join("z")).unwrap();
        fs::create_dir(ws.join("z")).unwrap(); // Cannot copy a file over a directory.
        fs::write(ws.join("extra"), "keep").unwrap();
        let report = rollback_to_checkpoint(&ws, &m).unwrap();
        assert!(!report.ok());
        assert_eq!(fs::read_to_string(ws.join("a")).unwrap(), "new");
        assert!(ws.join("extra").exists());
        assert!(fs::read_dir(tmp.join("snaps")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with(".recovery")));
        fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn oversized_files_fail_closed() {
        let (_guard, tmp, ws) = setup();
        fs::write(ws.join("large"), vec![0; MAX_SNAPSHOT_FILE_BYTES as usize + 1]).unwrap();
        assert!(create_checkpoint(&ws, "", "snap").is_err());
        assert!(ws.join("large").exists());
        fs::remove_dir_all(tmp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape() {
        let (_guard, tmp, ws) = setup();
        std::os::unix::fs::symlink(&tmp, ws.join("link")).unwrap();
        assert!(create_checkpoint(&ws, "", "snap").is_err());
        fs::remove_dir_all(tmp).unwrap();
    }
}

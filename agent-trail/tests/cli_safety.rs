use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("agenttrail cli safety {} {}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join("workspace")).unwrap();
        Self(path)
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_agent-trail")).args(args)
            .env("AGENTTRAIL_SESSION_DIR", self.0.join("sessions"))
            .env("AGENTTRAIL_SNAPSHOT_DIR", self.0.join("snapshots"))
            .current_dir(&self.0).output().unwrap()
    }
    fn session(&self) -> PathBuf {
        fs::read_dir(self.0.join("sessions")).unwrap().next().unwrap().unwrap().path()
    }
    fn workspace(&self) -> PathBuf { self.0.join("workspace") }
}
impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
fn text(path: &Path) -> &str { path.to_str().unwrap() }
fn success(output: &Output) {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn run_options_are_not_executed_as_command_arguments() {
    let f = Fixture::new();
    let out = f.run(&["run", "echo command-ok", "--name", "not-an-argument", "--cwd", text(&f.workspace())]);
    success(&out);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("command-ok"));
    assert!(!stdout.contains("not-an-argument"));
    success(&f.run(&["verify", text(&f.session())]));
}

#[test]
fn record_flushes_and_closes_a_verifiable_session() {
    let f = Fixture::new();
    let out = f.run(&["record", "--workspace", text(&f.workspace()), "--", "echo", "record-ok"]);
    success(&out);
    let path = f.session();
    success(&f.run(&["verify", text(&path)]));
    let original = fs::read_to_string(&path).unwrap();
    let mut lines: Vec<_> = original.lines().collect();
    lines.insert(1, "{broken");
    fs::write(&path, lines.join("\n")).unwrap();
    assert!(!f.run(&["verify", text(&path)]).status.success());
}

#[test]
fn rollback_dry_run_and_apply_both_reject_corrupt_backup() {
    let f = Fixture::new();
    fs::write(f.workspace().join("file"), "before").unwrap();
    success(&f.run(&["record", "--workspace", text(&f.workspace()), "--", "echo", "ok"]));
    let session = f.session();
    success(&f.run(&["checkpoint", text(&session), "--label", "test", "--id", "safe"]));
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(f.0.join("snapshots/safe/manifest.json")).unwrap()).unwrap();
    let blob = manifest["files"]["file"]["snapshot_rel"].as_str().unwrap();
    fs::write(f.0.join("snapshots/safe").join(blob), "broken").unwrap();
    fs::write(f.workspace().join("file"), "after").unwrap();
    fs::write(f.workspace().join("extra"), "keep").unwrap();
    for apply in [false, true] {
        let mut args = vec!["rollback", text(&session), "--to", "safe"];
        if apply { args.push("--yes"); }
        assert!(!f.run(&args).status.success());
        assert_eq!(fs::read_to_string(f.workspace().join("file")).unwrap(), "after");
        assert!(f.workspace().join("extra").exists());
    }
}

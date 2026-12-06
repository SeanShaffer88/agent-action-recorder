use std::path::PathBuf;
use std::sync::mpsc::channel;

use crate::capture::events::{ActionEvent, ActionKind};
use crate::capture::gui_input::GuiEvent;
use crate::capture::process::run_captured;
use crate::capture::recorder::{default_session_dir, list_session_files, load_events, Recorder};
use crate::capture::watcher::FileWatcher;
use crate::export;
use crate::snapshot::store::{create_checkpoint, load_manifest, rollback_to_checkpoint, snapshot_root};
use crate::timeline::{self, Filter, SessionSummary};
use crate::util::unix_millis_now;

pub struct CliOptions {
    pub dir: PathBuf,
}

pub fn run(argv: &[String]) -> i32 {
    let args: Vec<String> = argv[1..].to_vec();
    if args.is_empty() {
        print_help();
        return 0;
    }
    let dir = default_session_dir();
    let opts = CliOptions { dir };
    let cmd = args[0].as_str();
    let rest = &args[1..];
    match cmd {
        "help" | "--help" | "-h" => {
            print_help();
            0
        }
        "record" => cmd_record(rest, &opts),
        "run" => cmd_run(rest, &opts),
        "watch" => cmd_watch(rest, &opts),
        "list" => cmd_list(rest, &opts),
        "show" => cmd_show(rest, &opts),
        "timeline" => cmd_timeline(rest, &opts),
        "replay" => cmd_replay(rest, &opts),
        "checkpoint" => cmd_checkpoint(rest, &opts),
        "rollback" => cmd_rollback(rest, &opts),
        "export" => cmd_export(rest, &opts),
        "verify" => cmd_verify(rest, &opts),
        "gui" => crate::ui::launch(),
        other => {
            eprintln!("unknown command: {other}");
            print_help();
            2
        }
    }
}

fn print_help() {
    println!(
        "AgentTrail — offline audit trail for AI agent actions

USAGE:
  agent-trail <COMMAND> [OPTIONS]

COMMANDS:
  record --name N [--workspace DIR] -- <cmd>   Record a command run + file changes in a new session
  run <cmd>                                    Run one command, recorded into a new session
  watch --workspace DIR [--name N]            Record file changes in a workspace (Ctrl-C to stop)
  list [--agent A] [--kind K]                 List sessions
  show <session> [--json]                     Show one session's events
  timeline [--kind cli,file] [--query Q]      Merged chronological event stream
  replay <session> [--from N] [--to N]        Step-by-step replay rendering (dry-run)
  checkpoint <session> --label L --id S       Snapshot the session workspace as a rollback point
  rollback <session> --to <checkpoint-id>     Restore workspace files from a checkpoint
  export <session> --format json|markdown|html -o FILE
  verify <session>                            Check session file integrity (JSONL parse + seq order)
  gui                                         Launch the desktop timeline UI (Windows)"
    );
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn split_after_ddash(args: &[String]) -> (Vec<String>, Option<String>) {
    if let Some(pos) = args.iter().position(|a| a == "--") {
        let cmd = args[pos + 1..].join(" ");
        (args[..pos].to_vec(), Some(cmd))
    } else {
        (args.to_vec(), None)
    }
}

fn cmd_record(args: &[String], opts: &CliOptions) -> i32 {
    let (flags, command) = split_after_ddash(args);
    let Some(command) = command else {
        eprintln!("record requires a command after '--'");
        return 2;
    };
    let name = flag_value(&flags, "--name").unwrap_or_else(|| "recording".into());
    let workspace = flag_value(&flags, "--workspace");
    let agent = flag_value(&flags, "--agent").unwrap_or_else(|| "agent".into());
    let ws_path = workspace.clone().map(PathBuf::from);

    let mut rec = Recorder::new(Some(opts.dir.clone()), Some(&name), &agent, workspace.as_deref());
    let path = match rec.start() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("failed to start session: {e}");
            return 1;
        }
    };
    eprintln!("[recording session {} -> {}]", rec.session_id, path.display());

    let (tx, rx) = channel::<ActionEvent>();
    let session_id = rec.session_id.clone();
    let ws_for_watcher = ws_path.clone();
    let watcher_handle = ws_for_watcher.map(|ws| {
        let tx2 = tx.clone();
        std::thread::spawn(move || {
            let mut seq = 1_000_000u64;
            let mut watcher = FileWatcher::new(&ws);
            watcher.snapshot();
            loop {
                watcher.emit_changes(&session_id, &mut seq, &tx2);
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        })
    });

    let (gui_tx, gui_rx) = channel::<GuiEvent>();
    let gui_enabled = has_flag(&flags, "--gui-input");
    if gui_enabled {
        let _ = crate::capture::gui_input::start_input_hooks(gui_tx);
    }

    let result = run_captured(&command, ws_path.as_deref(), flag_value(&flags, "--timeout").and_then(|t| t.parse().ok()));
    let seq = rec.action_count() + 1;
    let _ = rec.emit(ActionEvent::command(&rec.session_id, seq, &result.command, &result.cwd, result.exit_code, &result.stdout, &result.stderr, result.duration_ms));

    let mut seq = rec.action_count();
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(800);
    while std::time::Instant::now() < deadline {
        match rx.try_recv() {
            Ok(ev) => {
                seq += 1;
                let mut ev = ev;
                ev.seq = seq;
                let _ = rec.emit(ev);
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
    while let Ok(ev) = gui_rx.try_recv() {
        seq += 1;
        let r = ev.redacted();
        let _ = rec.emit(ActionEvent::gui(&rec.session_id, seq, &r.event, &r.target, r.text.as_deref()));
    }
    drop(watcher_handle);
    let _ = rec.close();
    print!("{}", result.stdout);
    eprint!("{}", result.stderr);
    eprintln!("[recorded in {}]", path.display());
    result.exit_code.unwrap_or(1)
}

fn cmd_run(args: &[String], opts: &CliOptions) -> i32 {
    if args.is_empty() {
        eprintln!("run requires a command");
        return 2;
    }
    let command = args.join(" ");
    let name = flag_value(args, "--name").unwrap_or_else(|| "run".into());
    let cwd = flag_value(args, "--cwd").map(PathBuf::from);
    let mut rec = Recorder::new(Some(opts.dir.clone()), Some(&name), "agent-trail-cli", None);
    let path = match rec.start() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("failed to start session: {e}");
            return 1;
        }
    };
    let result = run_captured(&command, cwd.as_deref(), flag_value(args, "--timeout").and_then(|t| t.parse().ok()));
    let _ = rec.emit(ActionEvent::command(&rec.session_id, 1, &result.command, &result.cwd, result.exit_code, &result.stdout, &result.stderr, result.duration_ms));
    let _ = rec.close();
    print!("{}", result.stdout);
    eprint!("{}", result.stderr);
    eprintln!("[recorded in {}]", path.display());
    result.exit_code.unwrap_or(1)
}

fn cmd_watch(args: &[String], opts: &CliOptions) -> i32 {
    let Some(ws) = flag_value(args, "--workspace") else {
        eprintln!("watch requires --workspace DIR");
        return 2;
    };
    let name = flag_value(args, "--name").unwrap_or_else(|| "watch".into());
    let mut rec = Recorder::new(Some(opts.dir.clone()), Some(&name), "agent-trail-watch", Some(&ws));
    let path = match rec.start() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("failed to start session: {e}");
            return 1;
        }
    };
    println!("Watching {ws} — recording to {}", path.display());
    let mut watcher = FileWatcher::new(&PathBuf::from(&ws));
    watcher.snapshot();
    let mut seq = 0u64;
    loop {
        let changes = watcher.poll_once();
        for change in changes {
            seq += 1;
            let rel = change.path.strip_prefix(&watcher.root).unwrap_or(&change.path).to_string_lossy().replace('\\', "/");
            let ev = ActionEvent::file(&rec.session_id, seq, &rel, change.op.as_str(), change.diff, serde_json::json!({}));
            println!("  {:<7} {}", change.op.as_str(), rel);
            let _ = rec.emit(ev);
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

fn cmd_list(args: &[String], opts: &CliOptions) -> i32 {
    let agent = flag_value(args, "--agent");
    let kind = flag_value(args, "--kind");
    let files = list_session_files(&opts.dir);
    if files.is_empty() {
        println!("No sessions found in {}", opts.dir.display());
        return 0;
    }
    println!("{:<14} {:<25} {:<16} {:<7} NAME", "SESSION ID", "STARTED", "AGENT", "COUNT");
    for f in files {
        if let Ok((header, events)) = load_events(&f) {
            if let Some(a) = &agent {
                if header.as_ref().map(|h| &h.agent) != Some(a) {
                    continue;
                }
            }
            if let Some(k) = &kind {
                let wanted = match k.as_str() {
                    "file" => ActionKind::File,
                    "command" | "cli" => ActionKind::Command,
                    "process" => ActionKind::Process,
                    "gui" => ActionKind::Gui,
                    "note" => ActionKind::Note,
                    "checkpoint" => ActionKind::Checkpoint,
                    _ => ActionKind::Note,
                };
                if !events.iter().any(|e| e.kind == wanted) {
                    continue;
                }
            }
            let h = header.as_ref();
            println!(
                "{:<14} {:<25} {:<16} {:<7} {}",
                h.map(|h| h.session_id.as_str()).unwrap_or("?"),
                h.map(|h| h.started_at.as_str()).unwrap_or("?"),
                h.map(|h| h.agent.as_str()).unwrap_or("?"),
                events.len(),
                h.map(|h| h.name.as_str()).unwrap_or("?")
            );
        }
    }
    0
}

fn resolve_session_arg(args: &[String], opts: &CliOptions) -> Option<SessionSummary> {
    let Some(name) = args.first() else {
        eprintln!("missing <session> argument");
        return None;
    };
    let session = timeline::load_session(name, &opts.dir).or_else(|| {
        let direct = PathBuf::from(name);
        if direct.is_file() {
            let (header, events) = load_events(&direct).ok()?;
            Some(SessionSummary { path: direct, header, events })
        } else {
            None
        }
    });
    if session.is_none() {
        eprintln!("no session matches '{name}' in {}", opts.dir.display());
    }
    session
}

fn cmd_show(args: &[String], opts: &CliOptions) -> i32 {
    let Some(session) = resolve_session_arg(args, opts) else { return 2 };
    if has_flag(args, "--json") {
        let payload = serde_json::json!({ "meta": session.header, "actions": session.events });
        println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
        return 0;
    }
    let h = session.header.as_ref();
    println!("Session: {} (id={}, agent={})", h.map(|h| h.name.as_str()).unwrap_or("?"), h.map(|h| h.session_id.as_str()).unwrap_or("?"), h.map(|h| h.agent.as_str()).unwrap_or("?"));
    println!("File: {}", session.path.display());
    println!();
    export::print_table(&session.events.iter().map(|e| (String::new(), e.clone())).collect::<Vec<_>>());
    0
}

fn cmd_timeline(args: &[String], opts: &CliOptions) -> i32 {
    let mut filter = Filter::default();
    if let Some(k) = flag_value(args, "--kind") {
        filter.kinds = k
            .split(',')
            .filter_map(|s| match s.trim() {
                "file" => Some(ActionKind::File),
                "command" | "cli" => Some(ActionKind::Command),
                "process" => Some(ActionKind::Process),
                "gui" => Some(ActionKind::Gui),
                "note" => Some(ActionKind::Note),
                "checkpoint" => Some(ActionKind::Checkpoint),
                _ => None,
            })
            .collect();
    }
    filter.query = flag_value(args, "--query");
    filter.session = flag_value(args, "--session");
    let sessions = timeline::load_all_sessions(&opts.dir);
    let events = timeline::timeline_events(&sessions, &filter);
    export::print_table(&events);
    0
}

fn cmd_replay(args: &[String], opts: &CliOptions) -> i32 {
    let Some(session) = resolve_session_arg(args, opts) else { return 2 };
    let from = flag_value(args, "--from").and_then(|v| v.parse::<u64>().ok());
    let to = flag_value(args, "--to").and_then(|v| v.parse::<u64>().ok());
    println!("# Replay (dry-run) of {}", session.path.display());
    for ev in &session.events {
        if from.map(|f| ev.seq < f).unwrap_or(false) || to.map(|t| ev.seq > t).unwrap_or(false) {
            continue;
        }
        println!("\n## [{}] {} {}", ev.seq, ev.kind.as_str(), ev.summary);
        if ev.kind == ActionKind::File {
            if let Some(d) = ev.details.get("diff").and_then(|v| v.as_str()) {
                println!("```diff\n{d}\n```");
            }
        } else if ev.kind == ActionKind::Command {
            println!("exit_code: {:?}", ev.details.get("exit_code").and_then(|v| v.as_i64()));
            if let Some(o) = ev.details.get("stdout").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                println!("```\n{o}\n```");
            }
        }
    }
    0
}

fn cmd_checkpoint(args: &[String], opts: &CliOptions) -> i32 {
    let Some(session) = resolve_session_arg(args, opts) else { return 2 };
    let Some(label) = flag_value(args, "--label") else {
        eprintln!("checkpoint requires --label");
        return 2;
    };
    let id = flag_value(args, "--id").unwrap_or_else(|| format!("snap-{}", unix_millis_now()));
    let ws = session
        .header
        .as_ref()
        .and_then(|h| h.workspace.clone())
        .or_else(|| flag_value(args, "--workspace"))
        .unwrap_or_else(|| ".".into());
    match create_checkpoint(&PathBuf::from(&ws), &label, &id) {
        Ok(manifest) => {
            let seq = session.events.len() as u64 + 1;
            println!("checkpoint {} '{}' with {} files", id, label, manifest.files.len());
            println!("snapshot dir: {}", snapshot_root(&PathBuf::from(&ws)).join(&id).display());
            println!("(record as event: seq {seq})");
            0
        }
        Err(e) => {
            eprintln!("checkpoint failed: {e}");
            1
        }
    }
}

fn cmd_rollback(args: &[String], opts: &CliOptions) -> i32 {
    let Some(session) = resolve_session_arg(args, opts) else { return 2 };
    let Some(id) = flag_value(args, "--to") else {
        eprintln!("rollback requires --to <checkpoint-id>");
        return 2;
    };
    let ws = session
        .header
        .as_ref()
        .and_then(|h| h.workspace.clone())
        .or_else(|| flag_value(args, "--workspace"))
        .unwrap_or_else(|| ".".into());
    let manifest = match load_manifest(&id) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("cannot load checkpoint {id}: {e}");
            return 2;
        }
    };
    if !has_flag(args, "--yes") {
        println!("dry-run: would restore {} files and delete files not in checkpoint '{}' in {}", manifest.files.len(), manifest.label, ws);
        println!("re-run with --yes to apply");
        return 0;
    }
    match rollback_to_checkpoint(&PathBuf::from(&ws), &manifest) {
        Ok(report) => {
            println!("rollback complete: {} restored, {} deleted, {} errors", report.restored, report.deleted, report.errors.len());
            for e in &report.errors {
                eprintln!("  error: {e}");
            }
            if report.ok() { 0 } else { 1 }
        }
        Err(e) => {
            eprintln!("rollback failed: {e}");
            1
        }
    }
}

fn cmd_export(args: &[String], opts: &CliOptions) -> i32 {
    let Some(session) = resolve_session_arg(args, opts) else { return 2 };
    let Some(format) = flag_value(args, "--format") else {
        eprintln!("export requires --format json|markdown|html");
        return 2;
    };
    let Some(out) = flag_value(args, "-o").or_else(|| flag_value(args, "--output")) else {
        eprintln!("export requires -o FILE");
        return 2;
    };
    match export::export_session(&session, &format, &PathBuf::from(&out)) {
        Ok(()) => {
            println!("exported {} audit trail to {out}", format);
            0
        }
        Err(e) => {
            eprintln!("export failed: {e}");
            1
        }
    }
}

fn cmd_verify(args: &[String], opts: &CliOptions) -> i32 {
    let Some(session) = resolve_session_arg(args, opts) else { return 2 };
    let mut last_seq = 0u64;
    let mut ok = true;
    for ev in &session.events {
        if ev.seq <= last_seq {
            eprintln!("seq order violation at seq {}", ev.seq);
            ok = false;
        }
        last_seq = ev.seq;
    }
    if ok {
        println!("{}: OK ({} events, seq order valid)", session.path.display(), session.events.len());
        0
    } else {
        1
    }
}

"""End-to-end demo: record a small agent workflow and inspect the audit trail.

Run with:  python examples/record_demo.py
Sessions are written to $AAR_SESSION_DIR or ~/.agent-action-recorder/sessions.
"""

import tempfile
from pathlib import Path

from agent_action_recorder import ActionRecorder, load_session


def main() -> None:
    workdir = Path(tempfile.mkdtemp(prefix="aar-demo-"))
    target = workdir / "notes.txt"
    target.write_text("draft v1\n", encoding="utf-8")

    with ActionRecorder(session_name="demo-workflow", agent="demo-agent") as rec:
        rec.note(f"working in {workdir}")
        rec.run("echo hello from the demo")
        target.write_text("draft v1\ndraft v2\n", encoding="utf-8")
        rec.log_file(str(target), "write", before="draft v1\n", after="draft v1\ndraft v2\n")
        rec.log_gui("click", target="#save-button", coords=(120, 340))
        rec.run("echo done")

    session = load_session(rec.session_path)
    print(f"Recorded {len(session['actions'])} actions in {rec.session_path}")
    for action in session["actions"]:
        print(f"  [{action.seq}] {action.kind:<5} {action.summary}")
    print("\nInspect it with:  aar show demo-workflow   |   aar replay demo-workflow")


if __name__ == "__main__":
    main()

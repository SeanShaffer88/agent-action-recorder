# Contributing

Thanks for your interest in agent-action-recorder.

## Development setup

```bash
git clone https://github.com/SeanShaffer88/agent-action-recorder.git
cd agent-action-recorder
pip install -e . pytest
pytest
```

## Guidelines

- Keep the library stdlib-only at runtime; add test/build tooling only as dev dependencies (`pip install .[dev]`).
- Run `ruff check .` and `pytest` before opening a PR; CI enforces both (plus the build check).
- Follow the existing style: src layout, dataclasses for models, argparse subcommands in `cli.py`.
- Every new feature needs tests in `tests/` and a line in `CHANGELOG.md` under an `Unreleased` section.
- Update `README.md` when user-facing behavior changes.
- Never commit real session files, tokens, or captured secrets; redaction tests must keep passing.

## Pull requests

- Open a draft PR from a `vibe/<short-slug>` branch against `main`.
- CI runs the test suite on Python 3.10-3.13 and builds/checks the distributions; keep it green.
- Fill in the PR description with a summary and the verification commands you ran.

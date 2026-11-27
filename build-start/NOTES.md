# Notes for the merger

- Issue U0.9 owns `.github/workflows/ci.yml`, `.github/workflows/hidden-gate.yml` (HOLDOUT_DEPLOY_KEY) and `.github/CODEOWNERS` (tests/**, factory/**, .claude/**, contracts/**). The install PR does not create them.
- After U0.9 merges: add `hidden-gate` to the required checks on `main` (with `factory-checks`, `ui-fidelity`, reviewer verdict).
- Ownership gate: `python3 build-start/check_owned_paths.py` must PASS before every merge.

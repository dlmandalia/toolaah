# Install UI fidelity gate

This folder is a drop-in. Copy its contents into the **build repo root** so these paths exist:

- `.claude/skills/kitchen-ui-fidelity-gate/SKILL.md`
- `.claude/commands/ui-fidelity.md`
- `tools/ui-fidelity/` (`fidelity.mjs`, `package.json`, `package-lock.json`, `fidelity.config.example.json`)

Then copy `ci/ui-fidelity.yml` to `.github/workflows/ui-fidelity.yml`.

## Once
1. `tools/ui-fidelity/fidelity.config.json` exists (edit it; the example is beside it). Set `prototypeBase` to the pinned prototype in this repo (now `design/prototype/screens`; mockup PNGs are in `design/prototype/original-mockups`). Set `appBase` to the built app (URL or file path). List every screen and state.
2. Pin the prototype by commit. Do not diff against a copy on a laptop.
3. `cd tools/ui-fidelity && npm ci`. In CI the workflow uses `mcr.microsoft.com/playwright:v1.65.1-noble` (browsers already present).
4. If the app is not static files, add a "start the built app" step in `.github/workflows/ui-fidelity.yml` before the gate (same host/port as `appBase`).
5. On Windows, do not run the gate on native Win32 Chrome. Use the same Linux container, WSL, or Docker image as CI, or font and antialias differences will fail identical UIs.

## Run
`node tools/ui-fidelity/fidelity.mjs tools/ui-fidelity/fidelity.config.json fidelity-out`

To check the gate against itself (prototype vs the same files): keep each screen's `app` as `/` or the html file, set `appBase` to the same folder as `prototypeBase`, and run from the **repo root**. The script turns a file-path `/` into that folder's `index.html`. Do not pre-resolve `/` with `path.resolve` — on Windows that becomes `C:\`.

Exit 0 = PASS, 1 = FAIL, 2 = setup error. CI uploads `fidelity-out/` (report + diff PNGs) and fails the PR on a non-zero exit.

A deliberate deviation needs this PR line, then the prototype updated and a re-run:
`UI-DEVIATION: <screen>/<breakpoint>/<state> — <what> — approved Dipen <YYYY-MM-DD> (<msg link>)`

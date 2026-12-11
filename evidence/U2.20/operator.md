# U2.20 operator note: Windows self-hosted runner (M33)

The runner runs `.github/workflows/ci-win-selfhosted.yml` on the PC. It is a Windows service with label `win-pc`, logged on as the local user `toolaah-ci`, which is not an administrator. `ops/ci-runner/register.ps1` installs it. Registering it, creating the user and the first live run are operator steps. They are not part of the build.

## Before you start
- Use PowerShell 7 (`pwsh`), elevated (Run as administrator).
- `git`, `cargo`, `cargo-nextest`, `node`, `npm` and `docker` must be on PATH, and Docker Desktop (WSL2 backend) must be installed so the `docker-users` group exists. If one is missing, the script names it and stops before it changes anything.
- The runner saves the PATH of the session that configures it into `C:\actions-runner-toolaah\.path`, and jobs use that PATH. The toolchains on that PATH must be readable and runnable by `toolaah-ci`.
- `toolaah-ci` joins `docker-users`, so the service user can control every container on the Docker engine, prod included. This is accepted only because PR and fork code never reach this runner: the workflow runs only on its nightly schedule or on manual dispatch.

## Register
1. Get a registration token on GitHub: repo `dlmandalia/toolaah`, Settings, Actions, Runners, New self-hosted runner, Windows. Copy only the token from the `--token` line. It is single-use and expires within an hour.
2. Optional: save the token in a file outside any repo checkout, e.g. `C:\Users\<you>\runner-token.txt`. The script refuses a token file inside a checkout. If you leave `-TokenFile` out, the script prompts for the token with hidden input.
3. In elevated pwsh, from the repo checkout:
   ```
   pwsh -File ops\ci-runner\register.ps1
   ```
   Parameters (all optional):
   - `-ServiceUser toolaah-ci`: the local user the service logs on as. If it is missing, the script creates it and prompts for its password with hidden input. If it already exists, the script prompts for its current password. The script fails if the user is in `Administrators`.
   - `-RunnerRoot C:\actions-runner-toolaah`: where the runner is installed. It must be outside any repo checkout.
   - `-TokenFile <path>`: the registration token file from step 2.
   - `-ReadyzUrl http://127.0.0.1:8080/readyz`: the prod core `/readyz` URL used by the workflow's readyz guard. It is written to `C:\toolaah-ci\readyz-url.txt`, which `toolaah-ci` can read but not write. Set it to the prod host port from `deploy/`.
   - `-RunnerName <name>`: the runner name on GitHub. The default is the computer name.
4. The script downloads `actions-runner-win-x64-2.338.2.zip`, checks it against the SHA-256 pinned in the script (it aborts on a mismatch), extracts it into the runner root and runs `config.cmd --unattended --labels win-pc --runasservice` with `toolaah-ci` as the logon account. Delete the token file afterwards.
5. Running the script again is safe. If the runner root already has a `.runner` file, it only sets the service to start automatically, starts it if needed, rewrites the readyz URL file and exits 0. To change the readyz URL, run the script again with `-ReadyzUrl`.

## Verify
- GitHub: Settings, Actions, Runners shows the runner as **Idle**, with labels `self-hosted`, `Windows`, `X64` and `win-pc`.
- PC: `Get-Service actions.runner.*` shows the service `Running` with StartType `Automatic`, and `(Get-CimInstance Win32_Service -Filter "Name LIKE 'actions.runner.%'").StartName` is `.\toolaah-ci`.
- `Get-Content C:\toolaah-ci\readyz-url.txt` prints the prod readyz URL, and `icacls C:\toolaah-ci` shows `toolaah-ci:(OI)(CI)(RX)` only.

## First manual run
1. Pick a time outside 10:00-19:00 IST. The time guard fails runs inside that window, manual runs included.
2. Make sure prod `/readyz` returns 200. The readyz guard fails the run otherwise.
3. GitHub: Actions, `ci-win-selfhosted`, Run workflow, branch `main`. Or run `gh workflow run ci-win-selfhosted.yml --ref main`.
4. Watch the run (`gh run watch`). The steps are: the two guards, checkout, nextest (`-j 4`), npm ci/test for `toolaah-ui` and `toolaah-wa-bridge`, then test compose up and down (project `toolaah-test`, with memory limits). The run should finish within the 30 min timeout.

## Remove the runner
1. Get a removal token on GitHub: Settings, Actions, Runners, select the runner, Remove. Copy the token.
2. In elevated pwsh:
   ```
   Set-Location C:\actions-runner-toolaah
   .\config.cmd remove
   ```
   When it prompts, paste the token. This unregisters the runner and removes its Windows service.
3. Optional clean-up: delete `C:\actions-runner-toolaah` and `C:\toolaah-ci`, remove `toolaah-ci` from `docker-users`, and remove the user with `Remove-LocalUser toolaah-ci`.

## Live run record
No live run is recorded yet. When the operator has registered the runner and a manual run is green, add the date, the run URL, the runner name and the duration here.

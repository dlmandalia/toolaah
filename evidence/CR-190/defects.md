# CR-190 defects (run of 2026-12-20, commit b1079e2d)

The run failed with 1 violation: `w3 delay: leak: processes 2 -> 1`. `evidence/U3.02b/` was not
written. The run was not repeated.

## D1. The Docker healthcheck exec is counted as a container process

- **Extra row:** PID 621098, PPID 601135, CMD
  `node -e fetch('http://127.0.0.1:8080/healthz').then(r=>process.exit(r.status===200?0:1),()=>process.exit(1))`,
  STIME 21:49, seen in the **delay baseline** `docker top` of `toolaah-cr174-w3-adapter`.
- **Adapter row:** PID 601161, PPID 601135, CMD `/usr/local/bin/toolaah-ai-adapter --config
  /etc/toolaah/site.toml --prompts /etc/toolaah/prompts --mock-fixtures /etc/toolaah/cr174-fixtures`.
- **Its source:** the `toolaah-ai-adapter` service `healthcheck` in `compose.test.yml` runs this
  `node -e fetch(...)` every 5 s (`interval: 5s`, `timeout: 5s`). The one-off W3 container is
  started with `docker compose run` from that service, so it has the same healthcheck. Docker runs
  it as an exec inside the container, and `docker top` lists it while it runs.
- **Not a child of the adapter:** its PPID (601135) is the adapter's own parent, not the adapter's
  PID (601161). It is not the reader's `cat` either. The new order puts `docker top` before
  `docker exec`, and no reading listed a `cat`.

### Readings (processes, from `run.log`)

| case | baseline | t+15 | 20 | 25 | 30 | 35 | 40 | 45 | 50 | 55 | 60 | 65 | 70 | 75 s |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| delay | **2** | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| hang | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |

After the run, the runner's own `docker top` (run before `docker exec`) showed 1 process: the
adapter, PID 601161. Threads were 17 and VmRSS 4864 KiB.

### Effect

- The baseline is a single reading, so a healthcheck exec that happens to be running at that moment
  raises it. The unchanged rule "processes equal to baseline" then fails on a clean container.
- The same thing can happen at any after-run reading. The readings and the healthcheck both run
  every 5 s, so they can stay in phase with each other. In that case the "last 3 readings" rule
  could also be met or missed only by chance.
- The adapter itself shows no leak in this run. Every after-run reading was 1, threads stayed 17,
  RSS grew by 256 KiB at most, and the permit check was ok in both cases.

### Not done here (out of CR-190 scope)

- No change to the baseline reading. Spec req 6 kept the baseline as one reading, and changing the
  rule after a failed run is not allowed.
- No row filter by CMD or PPID (spec: out of scope).
- No change to `compose.test.yml` (out of scope) and no rerun.

### Needed (for Lakshmana to decide)

This is **not an adapter fault**, so no product CR for `toolaah-ai-adapter` is indicated by this
run. A follow-up CR is needed for the U3.02b leak check. Some ways to fix it:

1. Start the one-off W3 container with its healthcheck turned off. The runner would use
   `docker run --no-healthcheck ...` with the same image, mounts and args, because
   `docker compose run` has no such flag. Or it could add a scratch-only compose override.
   Then `docker top` lists only processes of the adapter.
2. Or apply the settle-stable rule to the baseline as well, and choose a reading period that does not
   stay in phase with the 5 s healthcheck.

The earlier CR-174 failure, where the hang case read `1 -> 2` at 15 s and showed 1 again later, fits
D1. That run printed no rows, so this is likely but not proven.

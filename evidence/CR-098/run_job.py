#!/usr/bin/env python3
"""Run the `run:` steps of ci.yml job rust-pg-all locally, copied from the workflow (CR-098).

Usage: python3 evidence/CR-098/run_job.py [--root DIR] [--omit VAR]... [--only NAME]...

Reads `<root>/.github/workflows/ci.yml` (root defaults to the repo root holding this script), sets
the job's `env:` (minus any `--omit` variable) and runs each `run:` step in order with
`bash --noprofile --norc -e`, the GitHub Actions default shell on Linux, from the root. `--only`
limits the run to steps whose name starts with NAME. Like Actions it stops at the first failing
step and exits with its code. Prints one header and one footer per step (name, exit, seconds);
it never prints the env values.
"""
import argparse
import os
import subprocess
import sys
import time

import yaml

HERE = os.path.dirname(os.path.abspath(__file__))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=os.path.dirname(os.path.dirname(HERE)))
    ap.add_argument("--omit", action="append", default=[])
    ap.add_argument("--only", action="append", default=[])
    args = ap.parse_args()
    with open(os.path.join(args.root, ".github/workflows/ci.yml")) as f:
        job = yaml.safe_load(f)["jobs"]["rust-pg-all"]
    env = dict(os.environ)
    for k in list(job["env"]) + args.omit:
        env.pop(k, None)
    env.update({k: str(v) for k, v in job["env"].items() if k not in args.omit})
    print(f"run_job: rust-pg-all, env set: {sorted(k for k in job['env'] if k not in args.omit)}, "
          f"omitted: {sorted(args.omit)}", flush=True)
    for step in job["steps"]:
        if "run" not in step:
            continue
        name = step.get("name", step["run"])
        if args.only and not any(name.startswith(o) for o in args.only):
            continue
        print(f"##[step] {name}", flush=True)
        t0 = time.monotonic()
        rc = subprocess.run(["bash", "--noprofile", "--norc", "-e", "-c", step["run"]],
                            cwd=args.root, env=env).returncode
        print(f"##[step-end] {name}: exit {rc}, {time.monotonic() - t0:.0f} s", flush=True)
        if rc:
            return rc
    return 0


if __name__ == "__main__":
    sys.exit(main())

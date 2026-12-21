"""CR-201: summary.json from e2e.log and toolaah-core.log in this folder.

Run: python3 -I evidence/CR-201/summary.py [evidence dir]

- total / passed / failed / failed_tests: the `test pending_delivery::... ... ok|FAILED|Error`
  lines of the cargo run; a failing test's reason is its first `Error:` text, one line.
- quorum_lost: `QUORUM_LOST` occurrences in e2e.log plus toolaah-core.log.
- unexpected_503_504: e2e client errors that name a 503 or 504 status (`-> 503`, `-> 504`).
  A 503 a test asserts (timeout_3007_on_http_and_wa expects 503 / 3007) passes the test and is
  never printed, so it is not counted.
"""

import json
import os
import re
import sys

out = sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(os.path.abspath(__file__))
log = open(os.path.join(out, "e2e.log"), encoding="utf-8").read()
core_path = os.path.join(out, "toolaah-core.log")
core = open(core_path, encoding="utf-8").read() if os.path.exists(core_path) else ""


def field(name):
    m = re.search(rf"^{name}: (.*)$", log, re.M)
    return m.group(1).strip() if m else ""


tests = {}
for m in re.finditer(r"^test (pending_delivery::\S+) \.\.\. (.*)$", log, re.M):
    name, rest = m.group(1), m.group(2).strip()
    tests[name] = "ok" if rest == "ok" else rest
failed_tests = [
    {"name": n, "reason": r.split("\n")[0][:300]} for n, r in tests.items() if r != "ok"
]
result = re.search(r"^test result: \S+ (\d+) passed; (\d+) failed;", log, re.M)
passed = int(result.group(1)) if result else sum(r == "ok" for r in tests.values())
failed = int(result.group(2)) if result else len(failed_tests)
commit = re.search(r"^checkout: (\S+)", log, re.M)

summary = {
    "unit": "CR-201",
    "project": "toolaah-cr201",
    "commit": commit.group(1) if commit else "",
    "date": field("date"),
    "os": field("os"),
    "total": passed + failed,
    "passed": passed,
    "failed": failed,
    "failed_tests": failed_tests,
    "quorum_lost": log.count("QUORUM_LOST") + core.count("QUORUM_LOST"),
    "unexpected_503_504": len(re.findall(r"-> 50[34]\b", log)),
}
with open(os.path.join(out, "summary.json"), "w", encoding="utf-8") as f:
    json.dump(summary, f, indent=2)
    f.write("\n")
print(json.dumps(summary, indent=2))

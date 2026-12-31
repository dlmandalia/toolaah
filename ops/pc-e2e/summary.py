"""Writes evidence/CR-210/summary.json for ops/pc-e2e/run.sh (CR-210).

Usage: python3 -I ops/pc-e2e/summary.py DATA OUT STEP...

DATA has one record per line, "<dotted key>\t<kind>\t<value>": kind "j" is a JSON value and
kind "s" a plain string. A later record for the same key wins. The top-level keys below are always
present, so a run that stops early still has the full shape (null or {} where nothing was
measured); STEP... fixes the order of "steps", and a step with no record is "not_run".
"""

import json
import os
import sys

TOP = ("unit", "project", "commit", "date", "os", "steps", "core_exit", "boot", "ui", "import",
       "wa", "backup_restore", "restart", "teardown", "other_containers", "secret_grep")


def main(data_path, out_path, steps):
    doc = {k: {} for k in TOP}
    doc.update(unit="CR-210", core_exit=None, date=None, os=None)
    doc["steps"] = {s: {"result": "not_run"} for s in steps}
    with open(data_path, encoding="utf-8") as f:
        for line in f:
            key, kind, value = line.rstrip("\n").split("\t", 2)
            node = doc
            *path, last = key.split(".")
            for p in path:
                node = node.setdefault(p, {})
            node[last] = json.loads(value) if kind == "j" else value
    tmp = out_path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(doc, f, indent=2, ensure_ascii=False)
        f.write("\n")
    os.replace(tmp, out_path)


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2], sys.argv[3:])

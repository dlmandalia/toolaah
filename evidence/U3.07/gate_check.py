#!/usr/bin/env python3
"""U3.07 sweep gate (04-lld/03-w3.md §3, row U3.04-07).

Exit 0 only when every requirement in FR-91..FR-123 and the 21 active NFRs has
a PASS row in defects/sweep-91-123-nfr.md, or a D-nnn whose defects/D-nnn.md
has `fr:` equal to that id and `status: open`, and every defect id (table and
defects/D-4*.md files) is in D-400..D-499. Otherwise exit 1 and name the ids
that fail. Standard library only.
Usage: python3 evidence/U3.07/gate_check.py [repo root]
"""
import re
import sys
from pathlib import Path

ROOT = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[2]
SWEEP = ROOT / "defects" / "sweep-91-123-nfr.md"
DEFECTS = ROOT / "defects"
NFRS = [1, 2, 4, 5, 6, 7, 8, 10, 11, 13, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25]
REQS = [f"FR-{i}" for i in range(91, 124)] + [f"NFR-{i}" for i in NFRS]
HEADER = ["FR", "test id", "PASS/FAIL", "D-nnn"]
DEFECT_ID = re.compile(r"^D-(\d{3})$")


def in_block(did):
    m = DEFECT_ID.match(did)
    return bool(m) and 400 <= int(m.group(1)) <= 499


def table_rows(text):
    rows, seen_header = [], False
    for line in text.splitlines():
        line = line.strip()
        if not line.startswith("|"):
            continue
        cells = [c.strip() for c in line.strip("|").split("|")]
        if cells == HEADER:
            seen_header = True
            continue
        if not seen_header or set("".join(cells)) <= set("-: "):
            continue
        if len(cells) == 4:
            rows.append(cells)
    return seen_header, rows


def fields(path):
    out = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        m = re.match(r"^([a-z_]+):\s*(.*)$", line.strip())
        if m and m.group(1) not in out:
            out[m.group(1)] = m.group(2).strip()
    return out


def main():
    problems = []
    if not SWEEP.is_file():
        print(f"FAIL: {SWEEP.relative_to(ROOT)} missing")
        print("FAIL ids: " + " ".join(REQS))
        return 1
    seen_header, rows = table_rows(SWEEP.read_text(encoding="utf-8"))
    if not seen_header:
        problems.append("sweep table header is not `FR | test id | PASS/FAIL | D-nnn`")

    files = {}
    for p in sorted(DEFECTS.glob("D-*.md")):
        did = p.stem
        if not in_block(did):
            problems.append(f"{p.name}: defect id outside D-400..D-499")
            continue
        files[did] = fields(p)

    failed = []
    for req in REQS:
        mine = [r for r in rows if r[0] == req]
        if not mine:
            failed.append(req)
            problems.append(f"{req}: no row in the sweep table")
            continue
        if any(r[2] == "PASS" for r in mine):
            continue
        ok = False
        for r in mine:
            did = r[3]
            if not in_block(did):
                problems.append(f"{req}: D-nnn `{did}` outside D-400..D-499")
                continue
            f = files.get(did)
            if f is None:
                problems.append(f"{req}: {did} has no defects/{did}.md")
            elif f.get("fr") != req:
                problems.append(f"{req}: {did} has fr `{f.get('fr')}`")
            elif f.get("status") != "open":
                problems.append(f"{req}: {did} has status `{f.get('status')}`")
            else:
                ok = True
        if not ok:
            failed.append(req)

    for r in rows:
        if r[3] != "-" and not in_block(r[3]):
            problems.append(f"{r[0]}: table D-nnn `{r[3]}` outside D-400..D-499")

    if problems:
        for p in problems:
            print("FAIL: " + p)
        if failed:
            print("FAIL ids: " + " ".join(failed))
        return 1
    print(f"OK: {len(REQS)} requirements, {len(rows)} rows, {len(files)} defects")
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""U3.06 evidence: check the FR-61..FR-90 hidden-gate sweep and its defect files.

Usage: python3 evidence/U3.06/check_sweep.py [repo_root]
Stdlib only. Prints one PASS/FAIL line per check and exits non-zero on any
failure. Gate (04-lld/03-w3.md §3, U3.04-07): every FR in range has >= 1 PASS
or an open D-nnn.
"""
import glob
import os
import re
import sys

FRS = ["FR-%d" % n for n in range(61, 91)]
COLUMNS = ["FR", "test id", "PASS/FAIL", "D-nnn"]
FIELDS = ["id", "found_by", "fr", "test", "owner_module", "files", "hot_path",
          "symptom", "expected", "severity", "status"]
SEVERITIES = {"S1 gate", "S2", "S3"}
D_RE = re.compile(r"^D-3[0-9][0-9]$")

ROOT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ".")
SWEEP = os.path.join(ROOT, "defects", "sweep-61-90.md")
RESULTS = []


def check(name):
    def deco(fn):
        try:
            fn()
            RESULTS.append((name, None))
        except AssertionError as e:
            RESULTS.append((name, str(e) or "assertion failed"))
        except Exception as e:  # noqa: BLE001 - report any error as a FAIL line
            RESULTS.append((name, "%s: %s" % (type(e).__name__, e)))
        return fn
    return deco


def cells(line):
    return [c.strip().strip("`").strip() for c in line.strip().strip("|").split("|")]


def sweep_text():
    with open(SWEEP, encoding="utf-8") as f:
        return f.read()


def rows():
    """Return [(fr, test, result, d)] for every FR row of the sweep table."""
    out = []
    for line in sweep_text().splitlines():
        if re.match(r"^\| *FR-\d+ ", line):
            c = cells(line)
            assert len(c) == 4, "row has %d cells, want 4: %s" % (len(c), line)
            out.append(tuple(c))
    return out


def defect_path(d):
    return os.path.join(ROOT, "defects", d + ".md")


def fields(d):
    got = {}
    with open(defect_path(d), encoding="utf-8") as f:
        for line in f:
            m = re.match(r"^([a-z_]+): (.+)$", line.rstrip("\n"))
            if m and m.group(1) in FIELDS:
                got[m.group(1)] = m.group(2).strip()
    return got


def referenced():
    """Return {d: (fr, {non-PASS test ids})} in table order."""
    ref = {}
    for fr, test, result, d in rows():
        if d != "-":
            ref.setdefault(d, (fr, set()))[1].add(test)
    return ref


@check("a_sweep_exists_commit_and_columns")
def _():
    assert os.path.isfile(SWEEP), "missing defects/sweep-61-90.md"
    text = sweep_text()
    assert "U3.06" in text.split("|", 1)[0], "unit U3.06 not stated above the table"
    assert re.search(r"^commit: [0-9a-f]{40}\b", text, re.M), "no 'commit: <40-hex sha>' line"
    heads = [cells(l) for l in text.splitlines() if l.startswith("| FR ")]
    assert heads == [COLUMNS], "table header is not exactly %s" % " | ".join(COLUMNS)


@check("b_every_fr_61_90_has_a_row")
def _():
    have = {r[0] for r in rows()}
    missing = [fr for fr in FRS if fr not in have]
    assert not missing, "no row for %s" % ", ".join(missing)
    extra = sorted(have - set(FRS))
    assert not extra, "rows outside FR-61..FR-90: %s" % ", ".join(extra)
    order = [int(r[0][3:]) for r in rows()]
    assert order == sorted(order), "rows not in numeric FR order"


@check("c_every_fr_has_pass_or_open_defect")
def _():
    bad = []
    for fr in FRS:
        rs = [r for r in rows() if r[0] == fr]
        if any(r[2] == "PASS" for r in rs):
            continue
        ds = {r[3] for r in rs}
        if len(ds) != 1 or not os.path.isfile(defect_path(next(iter(ds)))):
            bad.append("%s: want one D-nnn with a file, got %s" % (fr, sorted(ds)))
        elif fields(next(iter(ds))).get("status") != "open":
            bad.append("%s: %s is not status: open" % (fr, next(iter(ds))))
    for fr, test, result, d in rows():
        assert result in ("PASS", "FAIL"), "%s %s: result %r" % (fr, test, result)
        if result == "PASS":
            assert d == "-", "%s %s: PASS row has %s, want -" % (fr, test, d)
        else:
            assert d != "-", "%s %s: FAIL row has no D-nnn" % (fr, test)
    assert not bad, "; ".join(bad)


@check("d_defects_in_block_with_all_fields")
def _():
    ref = referenced()
    assert len({v[0] for v in ref.values()}) == len(ref), "one FR maps to more than one defect"
    ids = list(ref)
    assert ids == sorted(ids), "defect ids not ascending in FR order"
    for d, (fr, tests) in ref.items():
        assert D_RE.match(d), "%s outside D-300..D-399" % d
        f = fields(d)
        missing = [k for k in FIELDS if k not in f]
        assert not missing, "%s: missing %s" % (d, ", ".join(missing))
        assert f["id"] == d, "%s: id is %s" % (d, f["id"])
        assert f["found_by"] == "U3.06", "%s: found_by is %s" % (d, f["found_by"])
        assert f["fr"] == fr, "%s: fr is %s, table says %s" % (d, f["fr"], fr)
        assert f["test"] in tests, "%s: test %s is not a non-PASS %s row" % (d, f["test"], fr)
        assert f["hot_path"] in ("yes", "no"), "%s: hot_path %s" % (d, f["hot_path"])
        assert f["severity"] in SEVERITIES, "%s: severity %s" % (d, f["severity"])
        assert f["status"] == "open", "%s: status %s" % (d, f["status"])


@check("e_no_unreferenced_d3xx_files")
def _():
    on_disk = {os.path.basename(p)[:-3] for p in glob.glob(os.path.join(ROOT, "defects", "D-3[0-9][0-9].md"))}
    extra = sorted(on_disk - set(referenced()))
    assert not extra, "not in the sweep table: %s" % ", ".join(extra)


def main():
    failed = 0
    for name, err in RESULTS:
        if err is None:
            print("PASS %s" % name)
        else:
            failed += 1
            print("FAIL %s: %s" % (name, err))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())

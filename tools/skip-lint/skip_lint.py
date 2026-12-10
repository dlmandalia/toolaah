#!/usr/bin/env python3
"""skip_means_fail: no pg test may print its own `SKIP` line (CR-098).

Usage: python3 tools/skip-lint/skip_lint.py [root]

Scans every `*.rs` file under `<root>/crates/*/tests/` (recursively). `root` defaults to the repo
root, found from this script's location, so the result does not depend on the working directory.
A hit is a `print!`, `println!`, `eprint!`, `eprintln!`, `write!` or `writeln!` call whose format
string starts with `SKIP` (after optional whitespace). Since CR-092 a pg test that has no database
goes through `require_pg::skip(...)`, which panics under `TOOLAAH_REQUIRE_PG=1`; a raw print of a
`SKIP` line followed by a return would still pass in require mode. Comments are not scanned.

Exit 0: no hit (prints one "ok" line with the file count). Exit 1: one or more hits, each printed
as `path:line: skip_means_fail: ...`. Exit 2: bad usage (extra arguments, root without `crates/`).
"""
import argparse
import os
import re
import sys

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

# The format string of a print macro, or the second argument of a write macro, starts with SKIP.
_STR = r'(?:b?r#*)?"\s*SKIP'
HIT = re.compile(
    r"\b(e?print(?:ln)?)!\s*[(\[{]\s*" + _STR
    + r"|\b(write(?:ln)?)!\s*[(\[{][^\";]*?,\s*" + _STR
)


def strip_comments(src):
    """`src` with every comment replaced by spaces (newlines kept, so offsets and lines hold)."""
    out = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            out.append(re.sub(r"[^\n]", " ", src[i:j]))
            i = j
        elif c == "r" and re.match(r'r#*"', src[i:i + 258]) and not (i and (src[i - 1].isalnum() or src[i - 1] == "_")):
            hashes = re.match(r"r(#*)\"", src[i:]).group(1)
            end = src.find('"' + hashes, i + len(hashes) + 2)
            j = n if end < 0 else end + 1 + len(hashes)
            out.append(src[i:j])
            i = j
        elif c == '"':
            j = i + 1
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            out.append(src[i:j + 1])
            i = j + 1
        elif c == "'":
            m = re.match(r"'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\'])'", src[i:i + 12])
            j = i + (len(m.group(0)) if m else 1)
            out.append(src[i:j])
            i = j
        else:
            out.append(c)
            i += 1
    return "".join(out)


def scan(path):
    """(line, macro) for each hit in one file."""
    with open(path, encoding="utf-8", errors="replace") as f:
        text = strip_comments(f.read())
    return [(text.count("\n", 0, m.start()) + 1, m.group(1) or m.group(2)) for m in HIT.finditer(text)]


def test_files(root):
    crates = os.path.join(root, "crates")
    for crate in sorted(os.listdir(crates)):
        tests = os.path.join(crates, crate, "tests")
        if not os.path.isdir(tests):
            continue
        for dirpath, dirnames, filenames in os.walk(tests):
            dirnames.sort()
            for name in sorted(filenames):
                if name.endswith(".rs"):
                    yield os.path.join(dirpath, name)


def main(argv):
    parser = argparse.ArgumentParser(description="skip_means_fail lint over crates/*/tests (CR-098)")
    parser.add_argument("root", nargs="?", default=REPO_ROOT, help="repo root (default: this checkout)")
    args = parser.parse_args(argv)
    root = os.path.abspath(args.root)
    if not os.path.isdir(os.path.join(root, "crates")):
        print(f"skip_lint: {root} has no crates/ directory", file=sys.stderr)
        return 2
    files = hits = 0
    for path in test_files(root):
        files += 1
        rel = os.path.relpath(path, root).replace(os.sep, "/")
        for line, macro in scan(path):
            hits += 1
            print(f"{rel}:{line}: skip_means_fail: {macro}! of a SKIP line; use require_pg::skip(...)")
    if hits:
        print(f"skip_lint: {hits} hit(s) in {files} files under crates/*/tests", file=sys.stderr)
        return 1
    print(f"skip_lint: ok, {files} files under crates/*/tests, no raw SKIP print")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

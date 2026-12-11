"""U2.56 evidence helper: turns the Rust `pub const NAME: &str = "...";` SQL texts into psql PREPAREs.

Run: python3 -I evidence/U2.56/sql/rust_consts.py <file.rs>... > prepared.sql
(run.sh calls it). Each statement becomes `PREPARE <name lowercased> AS <text>;`, so the psql checks
execute the exact strings the crate sends through `Tx::execute` / `Tx::fetch_i64`.
"""

import re
import sys

CONST = re.compile(r'pub const (\w+_SQL): &str =\s*"((?:[^"\\]|\\.)*)";', re.S)


def unescape(s: str) -> str:
    return s.replace('\\"', '"').replace("\\\\", "\\")


def main(paths: list[str]) -> None:
    for path in paths:
        with open(path, encoding="utf-8") as f:
            text = f.read()
        for name, body in CONST.findall(text):
            print(f"-- {name} from {path}")
            print(f"PREPARE {name.lower()} AS {unescape(body)};")


if __name__ == "__main__":
    main(sys.argv[1:])

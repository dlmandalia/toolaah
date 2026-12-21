"""CR-199 query check SQL for equiv.sh: the three due-scan constants as rewritten on this branch against
the same constants at the CR-199 base commit, run on trade_delivery_v_0216.

  python3 -I evidence/CR-199/queries.py <worktree> <base commit> <party ids, comma-separated> <dates, comma-separated>

Prints one SELECT per (constant, params). Each prints
  <constant> <params>|<old rows>|<old md5>|<new rows>|<new md5>
where md5 is over the rows as text in the query's own order. equiv.sh requires old = new on every line.
The constants are read with ops/bench/due_scan/due_scan.py extract_const, the parser the bench uses.
"""

import subprocess
import sys
from pathlib import Path


def main(argv):
    root, base, parties, dates = argv[1], argv[2], argv[3].split(","), argv[4].split(",")
    sys.path.insert(0, str(Path(root) / "ops" / "bench" / "due_scan"))
    import due_scan

    for name, rel, _types in due_scan.QUERIES:
        new = due_scan.extract_const((Path(root) / rel).read_text(encoding="utf-8"), name)
        old_src = subprocess.run(["git", "-C", root, "show", f"{base}:{rel}"], check=True,
                                 capture_output=True, text=True).stdout
        old = due_scan.extract_const(old_src, name)
        if old.count("FROM trade_delivery_v v") + old.count("JOIN trade_delivery_v v") != 1:
            raise SystemExit(f"{name}: base text does not read trade_delivery_v v once")
        old = old.replace("trade_delivery_v v", "trade_delivery_v_0216 v")
        params_list = [[d] for d in dates] if name == "DUE_SELL_TRADES" else [[int(p), d] for p in parties for d in dates]
        for params in params_list:
            def bind(sql):
                for i in range(len(params), 0, -1):
                    sql = sql.replace(f"${i}", due_scan.sql_literal(params[i - 1]))
                return sql

            label = f"{name} {params}".replace("'", "''")
            parts = []
            for sql in (bind(old), bind(new)):
                parts.append(f"(select count(*) from ({sql}) x)")
                parts.append(f"(select md5(coalesce(string_agg(x::text, ';'), '')) from ({sql}) x)")
            print(f"select '{label}' || '|' || " + " || '|' || ".join(parts) + ";")


if __name__ == "__main__":
    main(sys.argv)

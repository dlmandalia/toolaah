"""Tests for the CR-193 due-scan bench helper. Run: python3 -m unittest ops/bench/due_scan/test_due_scan.py"""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import due_scan  # noqa: E402


def phase(name, p99s):
    return {
        "name": name,
        "queries": {q: {"p99_ms": p, "n": 200, "result_ok": True} for q, p in p99s.items()},
    }


class ExtractTest(unittest.TestCase):
    def test_a_inline_snippet_with_continuations(self):
        src = (
            "/// doc\n"
            "const Q: &str = \"SELECT a, \\\n"
            "     b FROM t \\\n"
            "\t  WHERE x = $1 AND y = 'it''s'\";\n"
            "const OTHER: &str = \"x\";\n"
        )
        self.assertEqual(
            due_scan.extract_const(src, "Q"), "SELECT a, b FROM t WHERE x = $1 AND y = 'it''s'"
        )
        self.assertEqual(due_scan.extract_const(src, "OTHER"), "x")
        self.assertEqual(
            due_scan.extract_const('pub(crate) const P: &str =\n    "a\\"b\\\\";', "P"), 'a"b\\'
        )
        with self.assertRaises(due_scan.ExtractError):
            due_scan.extract_const(src, "MISSING")
        with self.assertRaises(due_scan.ExtractError):
            due_scan.extract_const('const Q: &str = "open', "Q")
        with self.assertRaises(due_scan.ExtractError):
            due_scan.extract_const('const Q: &str = "a\\qb";', "Q")

    def test_b_real_constants(self):
        found = {name: (rel, types, sql) for name, rel, types, sql in due_scan.queries()}
        self.assertEqual(set(found), {"DUE_SELL_TRADES", "CANDIDATES", "NOT_DUE_UNTIL"})
        for name, (rel, types, sql) in found.items():
            self.assertIn("promised_date", sql, name)
            self.assertNotIn("\n", sql, name)
            self.assertNotIn("  ", sql, name)
        self.assertIn("promised_date <= $1::date", found["DUE_SELL_TRADES"][2])
        self.assertNotIn("$2", found["DUE_SELL_TRADES"][2])
        for name in ("CANDIDATES", "NOT_DUE_UNTIL"):
            sql = found[name][2]
            self.assertIn("t.counterparty_id = $1", sql, name)
            self.assertNotIn("$3", sql, name)
        self.assertIn("promised_date <= $2::date", found["CANDIDATES"][2])
        self.assertIn("promised_date > $2::date", found["NOT_DUE_UNTIL"][2])


class PercentileTest(unittest.TestCase):
    def test_c_nearest_rank(self):
        values = list(range(200, 0, -1))  # 1..200, unsorted
        self.assertEqual(due_scan.nearest_rank(values, 50), 100)
        self.assertEqual(due_scan.nearest_rank(values, 95), 190)
        self.assertEqual(due_scan.nearest_rank(values, 99), 198)
        self.assertEqual(due_scan.nearest_rank(values, 100), 200)
        self.assertEqual(due_scan.nearest_rank([7.5, 1.0, 3.0], 50), 3.0)
        self.assertEqual(due_scan.nearest_rank([4.0], 99), 4.0)


class SummaryTest(unittest.TestCase):
    def test_d_final_pass(self):
        ok = {"DUE_SELL_TRADES": 12.0, "CANDIDATES": 50.0, "NOT_DUE_UNTIL": 3.0}
        over = dict(ok, CANDIDATES=50.001)
        s = due_scan.build_summary("16.4", {}, False, [phase("before", ok)])
        self.assertTrue(s["final_pass"])
        self.assertEqual(s["budget_p99_ms"], 50)
        self.assertTrue(s["budget_met"] and s["results_ok"])
        s = due_scan.build_summary("16.4", {}, False, [phase("before", over)])
        self.assertFalse(s["final_pass"])
        # A baseline over budget is still a clean recording: budget_met false, results_ok true.
        self.assertFalse(s["budget_met"])
        self.assertTrue(s["results_ok"])
        # Only the final phase gates: a slow before with a fast after passes, and the reverse fails.
        s = due_scan.build_summary("16.4", {}, True, [phase("before", over), phase("after", ok)])
        self.assertTrue(s["final_pass"])
        self.assertTrue(s["index_0227"])
        s = due_scan.build_summary("16.4", {}, True, [phase("before", ok), phase("after", over)])
        self.assertFalse(s["final_pass"])
        bad = phase("before", ok)
        bad["queries"]["NOT_DUE_UNTIL"]["result_ok"] = False
        s = due_scan.build_summary("16.4", {}, False, [bad])
        self.assertFalse(s["final_pass"])
        self.assertTrue(s["budget_met"])
        self.assertFalse(s["results_ok"])
        short = phase("before", ok)
        short["queries"]["CANDIDATES"]["n"] = 199
        self.assertFalse(due_scan.build_summary("16.4", {}, False, [short])["results_ok"])


if __name__ == "__main__":
    unittest.main()

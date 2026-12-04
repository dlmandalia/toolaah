"""U3.24 tests for latency_gate.py against fixture CSVs in a temp dir (standard library only).

Linux:   python3 -m unittest ops/bench/settle/test_latency_gate.py
Windows: python -m unittest ops\\bench\\settle\\test_latency_gate.py
"""
import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import latency_gate  # noqa: E402

SETTLE_COLUMNS = (
    "rep,config,txn,pool_ms,fence_ms,trade_f6_ms,alloc_ms,series_ms,settle_cte_ms,ask_cas_ms,"
    "claim_done_ms,head_rt1_ms,head_rt2_ms,under_head_ms,under_head_rts,commit_wait_ms,"
    "head_hold_ms,series_hold_ms,txn_ms"
)
GOOD = {
    "under_head_ms": "1.000",
    "under_head_rts": "2",
    "head_hold_ms": "40.000",
    "series_hold_ms": "45.000",
    "txn_ms": "50.000",
}
OUTAGE_OK = "PASS begin_3001_zero_writes\nPASS commit_3006_persisted_retry\n"


def settle_row(rep, config, txn, **over):
    v = dict(GOOD, **over)
    return (
        f"{rep},{config},{txn},1.000,0.100,0.300,0.400,0.200,0.500,0.100,0.100,0.200,0.200,"
        f"{v['under_head_ms']},{v['under_head_rts']},39.000,{v['head_hold_ms']},"
        f"{v['series_hold_ms']},{v['txn_ms']}"
    )


class GateTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, reps=10, configs=("single", "rev32"), per=5, saves=None, outage=OUTAGE_OK,
              raise_one=None):
        """Fixture run: `per` rows per config per rep; `raise_one` = (column, value) puts one
        row's column at value (with per*configs*reps = 100 rows, nearest-rank p99 is the 99th)."""
        rows = [SETTLE_COLUMNS]
        for rep in range(1, reps + 1):
            for config in configs:
                for txn in range(1, per + 1):
                    rows.append(settle_row(rep, config, txn))
        if raise_one:
            column, value = raise_one
            # Two rows at the value, so the 99th of 100 (nearest-rank p99) is that value.
            rows[1] = settle_row(1, configs[0], 1, **{column: value})
            rows[2] = settle_row(1, configs[0], 2, **{column: value})
        (self.dir / "settle.csv").write_text("\n".join(rows) + "\n", encoding="utf-8")
        burst = ["rep,kind,ms"]
        for rep in range(1, reps + 1):
            for i in range(20):
                ms = "100.000" if saves is None else saves
                burst.append(f"{rep},ui_save,{ms}")
            burst.append(f"{rep},reallot,120.000")
            burst += [f"{rep},settle,130.000", f"{rep},settle,140.000"]
        (self.dir / "burst.csv").write_text("\n".join(burst) + "\n", encoding="utf-8")
        (self.dir / "outage.txt").write_text(outage, encoding="utf-8")

    def gate(self, directory=None):
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            rc = latency_gate.main(["latency_gate.py", str(directory or self.dir)])
        return rc, out.getvalue()

    def test_nearest_rank(self):
        values = list(range(1, 101))
        self.assertEqual(latency_gate.nearest_rank(values, 99), 99)
        self.assertEqual(latency_gate.nearest_rank(values, 50), 50)
        self.assertEqual(latency_gate.nearest_rank(list(range(1, 11)), 99), 10)
        self.assertEqual(latency_gate.nearest_rank([5.0, 1.0, 3.0], 50), 3.0)
        self.assertEqual(latency_gate.nearest_rank(list(range(1, 1001)), 99), 990)

    def test_all_pass_writes_gate_txt(self):
        self.write()
        rc, out = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("RESULT: PASS", out)
        self.assertEqual((self.dir / "gate.txt").read_text(encoding="utf-8"), out)

    def boundary(self, column, limit):
        self.write(raise_one=(column, f"{limit}.000"))
        rc, out = self.gate()
        self.assertEqual(rc, 0, f"{column} p99 {limit}.000 must pass\n{out}")
        self.write(raise_one=(column, f"{limit}.001"))
        rc, out = self.gate()
        self.assertEqual(rc, 1, f"{column} p99 {limit}.001 must fail\n{out}")
        self.assertIn(f"FAIL {column} all p99 indicative {limit}.001 <= {limit}", out)

    def test_head_hold_boundary(self):
        self.boundary("head_hold_ms", 60)

    def test_txn_boundary(self):
        self.boundary("txn_ms", 150)

    def test_series_hold_boundary(self):
        self.boundary("series_hold_ms", 75)

    def test_under_head_boundary(self):
        self.boundary("under_head_ms", 5)

    def test_ui_save_boundary(self):
        self.write(saves="500.000")
        rc, out = self.gate()
        self.assertEqual(rc, 0, out)
        self.write(saves="500.001")
        rc, out = self.gate()
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL ui_save burst p99 indicative 500.001 <= 500", out)

    def test_three_rts_fails(self):
        self.write(raise_one=("under_head_rts", "3"))
        rc, out = self.gate()
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL under_head_rts == 2 on every row (2 of 100 differ)", out)

    def test_nine_reps_fails(self):
        self.write(reps=9)
        rc, out = self.gate()
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL reps 9 >= 10", out)

    def test_missing_rev32_fails(self):
        self.write(configs=("single",), per=10)
        rc, out = self.gate()
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL rev32 (32-reversal worst case) present n=0", out)

    def test_fail_outage_line_fails(self):
        self.write(outage=OUTAGE_OK + "FAIL commit_3006_not_persisted_retry: 2 settlements\n")
        rc, out = self.gate()
        self.assertEqual(rc, 1, out)
        self.assertIn("FAIL outage: FAIL commit_3006_not_persisted_retry", out)

    def test_indicative_below_1000(self):
        self.write()
        _, out = self.gate()
        self.assertIn("p99=1.000 (indicative)", out)
        self.assertIn("PASS head_hold_ms all p99 indicative", out)
        # n = 1,000 per config: the label goes.
        self.write(per=50, reps=10, configs=("single", "rev32"))
        _, out = self.gate()
        self.assertIn("PASS head_hold_ms all p99 40.000 <= 60 (n=1000)", out)
        self.assertNotIn("head_hold_ms all p99 indicative", out)

    def test_missing_file_exits_2(self):
        rc, _ = self.gate(self.dir / "nonexistent")
        self.assertEqual(rc, 2)
        self.write()
        (self.dir / "burst.csv").unlink()
        rc, _ = self.gate()
        self.assertEqual(rc, 2)
        self.assertFalse((self.dir / "gate.txt").exists())

    def test_usage_exits_2(self):
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(latency_gate.main(["latency_gate.py"]), 2)


if __name__ == "__main__":
    unittest.main()

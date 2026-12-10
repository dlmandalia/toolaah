# skip-lint

`skip_means_fail` lint (CR-098). Since CR-092 a pg test that finds no database calls
`require_pg::skip("SKIP pg: ...")` / `require_pg::skip("SKIP db: ...")`
(`crates/toolaah-db/tests/support/require_pg.rs`), which panics when `TOOLAAH_REQUIRE_PG=1`. A test
that prints its own `SKIP` line and returns would still pass in require mode; this lint finds such
prints.

## What it checks

- Every `*.rs` file under `crates/*/tests/` (recursively), from the repo root.
- A hit is a `print!`, `println!`, `eprint!`, `eprintln!`, `write!` or `writeln!` call whose format
  string starts with `SKIP` (after optional whitespace). Each hit prints as
  `path:line: skip_means_fail: ...`, with the path relative to the root.
- Not hits: `require_pg::skip(...)` calls, `SKIP` in comments (`//`, `//!`, `///`, `/* */`), and
  `SKIP` in a string that is not a print macro's format string (for example `SKIP LOCKED` in SQL).
- It does not check that a return follows the print: after CR-092 no print of a `SKIP` line is
  legitimate in `crates/*/tests`.

## Run

```bash
python3 tools/skip-lint/skip_lint.py [root]
python3 tools/skip-lint/test_skip_lint.py -v
```

- `root`: the tree to scan. Default: the repo root, found from the script's own location, so the
  result is the same from any working directory.
- Python 3 standard library only.
- The self-test runs the lint on the fixture trees in `fixtures/` (each laid out as
  `crates/<x>/tests/*.rs`): a raw `println!` and a raw `eprintln!` of a `SKIP` line fail;
  `require_pg::skip(...)`, a `SKIP` in a comment and `SKIP LOCKED` in a SQL string pass.

## Exit codes

- 0: no hit; prints one `skip_lint: ok, <n> files ...` line.
- 1: one or more hits.
- 2: bad usage (extra arguments, or a root with no `crates/` directory).

## Where it runs

`.github/workflows/ci.yml` job `rust-pg-all` runs the self-test and then the lint, after the
PostgreSQL preflight and before any `cargo test`. Either failure fails the job.

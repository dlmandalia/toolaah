# CR-118 defects: D-601 fixed for start-up steps 1-2 only (2026-12-12)

CR-118 (#775) replaces the U2.01 stub `app::load_config` in `crates/toolaah-core-bin/src/app.rs`
(which always exited 2) with the real steps 1 and 2: `config::load`, then `secrets::load`, then the
`SiteConfig` -> `StartConfig` mapping from `evidence/U2.01/defects.md` item 1. Loader errors keep their
own text and exit code (2 config, 3 secrets). New exit-2 cases: `http.port: required` (`[http]` or its
`port` absent; no default), `db.sync_mode: reserved` (`any1` / `any2`) and `db.url: format` (no `://`).
`StartConfig`'s `Debug` prints both URLs with `***` for the password, and `PgConnector` replaces both
passwords (as written and percent-decoded) with `***` in its errors before `connect_db` logs them or
puts them in the exit-5 message. Tests: `crates/toolaah-core-bin/tests/app_config.rs` (no Postgres
needed). Linux evidence: `linux.log`.

## D1: D-601 is fixed for steps 1-2 only; prod still exits, now later

With a valid `site.toml` and readable secret files the binary now gets past step 1 and 2. It then
stops later:

- no reachable Postgres: exit 5 at step 4 after 30 s (`database down for 30 s: ...`, password scrubbed);
- a reachable Postgres: exit 4 at step 6/7, because `run_prod` still passes `deps: None`
  (`Deps needs settings (M04), outbox (M21) and ledger (M02) impls; none is wired on this base`).

So the issue's second half (`/readyz` 200 from a booted prod binary, a real run recorded here) is not
done by this CR. No booted-binary run is recorded; the evidence for this slice is the test log only.

## D2: the left-out half and its blockers

Building the prod `DepPorts` / `Deps` in `run_prod` and removing the exit 4 cannot be done inside this
CR's owned paths (`app.rs`, `tests/app_config.rs`, `evidence/CR-118/**`):

- there is no production `Ledger` impl in any crate's `src` (`toolaah-ledger` exposes only
  `AppendStore` / `ReverseStore`);
- `toolaah-ledger` is not a dependency of `toolaah-core-bin` (`Cargo.toml` is not an owned path);
- even with real `DepPorts`, `StateBuilder::build(Mode::Prod)` in `state.rs` refuses every unset or
  mock port slot (04-lld/02-w2-core-bin §1 step 7), and the wire files set only part of them (`Read`
  among the missing, which the api router needs); the rest are listed in `evidence/U2.00z/remaining.md`.

Owner: a follow-up CR (not filed). G7 / U3.22 stays blocked on that wiring, not on config loading.

## D3: open question for the follow-up

The operator needs to say whether prod boot for G7 waits for every port slot to be wired (U2.00q and
the rest of `evidence/U2.00z/remaining.md`), or whether the step-7 rule in the LLD (prod refuses any
unset slot) is relaxed by a ruling.

## D4: choices made in this slice

- `http.port` absent is exit 2 `required`, not a default port: neither the schema nor the LLD gives one.
- `any1` / `any2` fail closed with exit 2 `db.sync_mode: reserved`: the LLD says "reserved for later"
  and gives no standby count. The rule names `reserved` and `format` are new to this CR.
- Listen is `0.0.0.0:<http.port>` (IPv4 only): Compose publishes an IPv4 port.
- A `db.url` with no user gets `toolaah_app`; `mon_url` keeps the query of `db.url` (e.g. `sslmode`).
- `evidence/U3.22/defects.md` (read-only here) is not edited; its D-601 row ("Core boots and serves
  `/readyz` 200") stays open until the D2 follow-up lands. Its `app.rs:241` pointer is now stale.

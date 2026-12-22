# CR-204 evidence (#962, D-684, G7 F-3)

`party_contact.number` is stored in the FR-74 `normalize_number` form, and
`contracts/sql/0231_party_contact_normalize.sql` rewrites existing rows the same way.

The logs were made by `run.sh` on WSL2 (Ubuntu 24.04, the Windows host) against a PostgreSQL 16.16
container:

    TOOLAAH_TEST_DB_URL=postgres://... bash evidence/CR-204/run.sh

| log | command |
| --- | --- |
| `party.log` | `cargo test -p toolaah-party` (no postgres feature) |
| `party-pg.log` | `cargo test -p toolaah-party --features postgres` with `TOOLAAH_TEST_DB_URL` set; the `pg` suite, including `contacts_normalize::*`, runs (no `SKIP pg`) |
| `wire-contacts.log` | `cargo test -p toolaah-core-bin --test wire_contacts` (crate unchanged) |

The Postgres URL is masked in every log.

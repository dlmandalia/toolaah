# CR-086 defects for the merger

Gaps found while building the DO collector (issue #677, ADR-026). None is fixed here: each is out of
CR-086's scope or needs a file outside its owned paths.

| item | why outside scope | owner |
|---|---|---|
| **(a)** Issue item 5, past-collector pick-suggestions: a read-only query or endpoint listing a party's past collectors (name + `****` + last 4) from `do_collector` joined to the DO's trades. It must never fill a DO: rule 9 keeps taking both the letter and the presented collector from the request. Deferred. | Optional in the issue ("only if cheap"); the spec defers it, and it needs a new route and an OpenAPI path | M16/M25 follow-up CR |
| **(b)** ADR-026 (`docs/decisions/ADR-026-do-collector-authority-letter.md`) is not in this checkout (nor in `decisions/`); the issue text and its binding ruling were the ruling. | The ADR file lives in the kitchen repo | Lakshmana (docs) |
| **(c)** `toolaah-ui/src/api/gen/schema.d.ts` is generated from the OpenAPI paths and does not yet carry the new optional `collector` and `authority_letter` request objects of `POST /dos` (`npm run gen:api`). The Rust codegen output (`crates/toolaah-api/src/gen/`) is unchanged by this CR (checked: `codegen generate` gives identical files). | `toolaah-ui/**` is not an owned path | UI follow-up |

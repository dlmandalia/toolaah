# U1.82 defects and open points (for the merger)

Found while building job C prompt v1. None is fixed here: each needs a file
this unit does not own. Job C v1 ships the `docs/ai-prompts.md` §6 shape.

## (a) §6 schema vs `contracts/schemas/allot_extract.schema.json`
`prompts/job_c/v1/schema.json` is the §6 schema. The frozen contract schema
differs:

| Field | §6 (`prompts/job_c/v1/schema.json`) | Contract schema |
|---|---|---|
| `delivery_date` | root, `string\|null`, required | absent |
| `allocations[].sheet` | `string`, required | absent |
| `allocations[].row` | `integer\|null`, required | absent |
| party | `party_raw`, `string\|null` | `party`, `string` (not nullable) |
| bar | `bar_no`, `string\|null` | `bar_no`, `string` (not nullable) |
| weight | `weight_kg`, `number\|null` (kg, decimals) | `weight`, `string` matching `^-?[0-9]+$` (i64 at 1e-4, no floats) |
| `allocations[].booking_ref` | `string\|null`, required | absent |
| `allocations[].booking_date` | `string\|null`, required | absent |
| per-row confidence | `allocations[].conf`, `number` | absent |
| root confidence | `confidence`, object `{layout: number}` | `confidence`, `number` 0..1 |
| `unsure_fields` | array of string | array of string, `uniqueItems:true` |
| ranges | none (golden tests check 0..1) | `confidence` has `minimum:0`, `maximum:1` |

M29 must map the §6 answer onto the contract (for example `weight_kg` 30.1175
to `weight` `"301175"`, `party_raw` to `party`), or a CR must align the two.
A null `party_raw`, `bar_no` or `weight_kg` has no contract form: it must
become a group ask, never a contract row.

## (b) Full keys vs the compact-key rule
`03-hld-channels.md` line 44 says wire schemas use compact keys (e.g. `k`,
`s`, `p`) so the output is <= 80 tokens, and M29 maps them back.
`04-lld/01-budgets-edge.md` row M30 repeats "compact keys so Qwen output <= 80
tokens, `n_predict=128`". `docs/ai-prompts.md` §6 and this v1 use full names
(`party_raw`, `weight_kg`, `booking_date`, ...). Intake ruled that U1.82 ships
the §6 names. A compact v2 needs a key table and an M29 mapping; the system
text names fields (`unsure_fields`, `party_raw`), so it would change too.

## (c) The 80-token / `n_predict=128` budget cannot hold a bar list
Measured on the `plain-layout` golden answer (compact JSON):
- envelope (`delivery_date`, empty `allocations`, `confidence`, `unsure_fields`): 94 chars;
- one allocation with full keys: 166 chars;
- the same allocation with one-letter keys: 115 chars; compact envelope: 46 chars.

At about 3 chars per token for dense JSON with digits and dates:

| Keys | Envelope | Per allocation | Rows within 80 tokens | Rows within 128 tokens |
|---|---|---|---|---|
| full (§6, v1) | ~31 | ~55 | 0 (1 row = ~86) | 1 (2 rows = ~141) |
| compact | ~15 | ~38 | 1 (2 rows = ~91) | 2 (3 rows = ~129) |

Most of a row is values (party, bar, weight, date), so compact keys do not fix
it. A normal allotment carries tens of bars per party, so `n_predict=128`
truncates the JSON on the second or third row and the answer fails the schema.
The list is not capped here (spec). The M30/M29 budget row needs a CR: either a
job C output budget that scales with the row count (for example 64 + 60 tokens
per expected row), or the 80-token figure applies to job A only.

## (d) No `toolaah-ports` dependency in `toolaah-ai-adapter`
`contracts/ports/src/service.rs` line 440 declares
`pub trait Prompts: Send + Sync {}` (M30 marker, no methods). The adapter crate
has no `toolaah-ports` dependency, and `contracts/` is still in the root
`exclude` list, so `impl toolaah_ports::Prompts for JobCPrompts` cannot be
written. `job_c_implements_port_against_mock` stands in for it: a compile-time
`Send + Sync` assertion on the test-local `JobCPrompts`, plus a check that the
port line is unchanged. Once U0.0 adds the dependency, M29 should replace the
stand-in with the real `impl`.

## (e) CSV dialect and escaping rule for U1.72 and M29
Recorded in `prompts/job_c/README.md`; both units must follow it.
- `{input}` = `{"file":"<workbook name>","sheets":[{"name":"<sheet name>","csv":"<CSV text>"}]}`, sheets in workbook order, empty sheet `"csv":""`.
- CSV (RFC 4180): comma separator; `\n` after every record; a field is quoted with `"` when it holds a comma, quote or newline; inner quotes doubled; each cell is the value calamine displays; empty cell = empty field; no header row added.
- `row` in answers = 1-based CSV line number. A cell with an embedded newline makes record and line numbers differ; U1.72 should decide whether to replace such newlines with a space (open point).
- Fill: `{ctx}` and `{input}` replaced once, in one pass. The JSON put into either has every `<` written as `\u003c` and every `>` as `\u003e`, so cell text such as `</input>` cannot close the tag. The filled prompt has exactly one `<input>` and one `</input>`. Security review should confirm this guard.

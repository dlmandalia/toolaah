# U1.81 schema gap: job B `doc_extract`

`prompts/job_b/v1/schema.json` is the §5 schema from `docs/ai-prompts.md`, as
ruled (Lakshmana, 27-11 21:20). It is not the frozen contract
`contracts/schemas/doc_extract.schema.json`. This unit does no mapping and edits
neither schema. The mapping, or a CR that changes one side, belongs to M29 (the
adapter) or a contracts CR; the merger can open a `defects/D-<nnn>.md` for it.

## Top level

| Field | prompts/job_b/v1/schema.json | contracts/schemas/doc_extract.schema.json |
|---|---|---|
| `doc_type` | `string`, enum `packing_list, tax_invoice, supplier_invoice, do_letter, other`; not nullable | `["string","null"]`, free string |
| `issuer` | `["string","null"]` | absent |
| `party_raw` | `["string","null"]` | absent |
| `gstin` | `["string","null"]` | absent |
| `invoice_no` | `["string","null"]` | `["string","null"]` (same) |
| `invoice_date` | `["string","null"]` | absent |
| `bars` | array of bar objects (inline `items`) | array of `$ref: #/$defs/bar` |
| `total_bars` | `["integer","null"]` | absent |
| `total_net_kg` | `["number","null"]` | absent |
| `taxable` | `["number","null"]` | absent |
| `gst` | `["number","null"]` | absent |
| `total_amount` | `["number","null"]` | absent |
| `confidence` | object `{doc_type, party, invoice_no, bars, totals}`, each `number` | one `number`, `minimum 0`, `maximum 1` |
| `unsure_fields` | array of `string` | array of `string`, `uniqueItems: true` |

Required: 14 keys in the prompt schema, 5 in the contract. Both use
`additionalProperties: false` at every object level.

## Bar object

| Field | prompts/job_b/v1/schema.json | contracts/schemas/doc_extract.schema.json |
|---|---|---|
| `sr` | `["integer","null"]` | absent |
| `bar_no` | `["string","null"]` (null for a box with no bar number) | `string`, not nullable |
| `box_label` | `["string","null"]` | absent |
| `brand` | `["string","null"]` | absent |
| `gross_kg` | `["number","null"]` (decimal kg) | absent |
| `net_kg` | `["number","null"]` (decimal kg) | absent; nearest is `weight` |
| `fine` | `["number","null"]` | absent |
| `conf` | `number` | absent |
| `weight` | absent | `string`, pattern `^-?[0-9]+$` (i64 at 1e-4, no floats) |

## Keywords

- The contract has `$schema`, `$id`, `title`, `description`, `$defs`/`$ref`,
  `minimum`/`maximum`, `uniqueItems`, `pattern` and per-field `description`.
  The prompt schema uses only `type`, `enum`, `required`, `properties`,
  `additionalProperties` and `items`.

## What a mapping has to decide (not done here)

1. Weight: decimal `net_kg` number to a string i64 at 1e-4. A JSON number
   cannot keep printed trailing zeros, and rounding rules need a call.
2. `bar_no: null` (box with no bar number) has no place in the contract, which
   requires a string.
3. Per-field `confidence` object to one number (minimum, or a weighted value).
4. The nine extra top-level fields (`issuer`, `party_raw`, `gstin`,
   `invoice_date`, `total_bars`, `total_net_kg`, `taxable`, `gst`,
   `total_amount`) and the extra bar
   fields are dropped by the contract, or the contract grows (additive CR).
5. `unsure_fields` entries for bar fields use `bars[<i>].<field>`
   (`spec.md` Requirement 5); the contract does not define their form.

# Job C prompts (`allot_extract`)

Job C reads a hand-made allotment workbook whose layout the code reader does
not know, and returns one allocation row per bar given to a party. Source:
`docs/ai-prompts.md` §3, §6, §7.6 and §8.

## Files (`v1/`)
- `system.txt`: the §3 shared header, one newline, then the §6 job C text. Copied word for word; tests fail if it drifts from the doc.
- `schema.json`: the §6 `allot_extract` schema, strict per §1 (every key required, `additionalProperties:false`, nullable as a type array with `"null"`).
- `user.tmpl`: `<ctx>{ctx}</ctx>` and `<input>{input}</input>`, one line each.
- `examples.jsonl`: few-shot lines, `{"input":<input>,"output":<answer>}`.
- `golden.jsonl`: the held-out check, `{"case":"<slug>","input":<input>,"expected":<answer>}`. All data is invented. A version ships only when every case passes.

Tests: `toolaah-ai-adapter/tests/job_c/`, run with
`cargo nextest run -p toolaah-ai-adapter -E 'test(/prompts_job_c/)'`.

## The `{input}` object
```json
{"file":"<workbook name>","sheets":[{"name":"<sheet name>","csv":"<sheet as CSV text>"}]}
```
Sheets keep workbook order and each carries its name. An empty sheet has `"csv":""`.

CSV dialect (RFC 4180): comma separator, `\n` after every record, a field is
quoted with `"` when it holds a comma, quote or newline, and inner quotes are
doubled. Each cell is the value the xlsx reader (calamine) displays, an empty
cell is an empty field, and no header row is added. In answers, `row` is the
1-based line number of the row in that CSV text, and `unsure_fields` names a
row field as `allocations[<i>].<field>`.

## Fill rule
- `{ctx}` and `{input}` are replaced once, in one left-to-right pass; text put in by a placeholder is never scanned again.
- Both values are compact JSON in which every `<` is written as `\u003c` and every `>` as `\u003e`. JSON still reads the same, and no cell text can close the `<input>` tag.
- The filled prompt has exactly one `<input>` and one `</input>`.

M29 (`toolaah-ai-adapter`) must follow these rules when it fills the template,
and the xlsx reader (U1.72) must produce this CSV dialect.

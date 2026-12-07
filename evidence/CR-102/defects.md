# CR-102 defects for the merger

Edits outside the owned paths, and readings recorded instead of changed, while adding the S-04
decompression-bomb caps to M28 ingest (issue #694; spec requirements 7 and 10).

| item | why outside scope | owner |
|---|---|---|
| **(a)** Root `Cargo.toml` `[workspace.dependencies]` gains `flate2 = "1.1.11"` and `zip = { version = "9.8.2", default-features = false, features = ["deflate"] }` (spec requirement 7). Both were already in `Cargo.lock` (zip through calamine, flate2 through lopdf and zip). | Root `Cargo.toml` is not under `crates/toolaah-ingest/**` | merger |
| **(b)** `Cargo.lock`: the only change is `"flate2"` and `"zip"` joining the `toolaah-ingest` dependency list. No `[[package]]` block is added and no `version =` line changes (`git diff origin/main -- Cargo.lock`). | `Cargo.lock` is at the repo root | merger |
| **(c)** `crates/toolaah-core-bin/src/workers/ingest.rs` needed no change: the pre-scans run inside `allot_extract` / `doc_extract`, in the same child process and under the same 3 s `KILL_AFTER`. | - | - |
| **(d)** Fail-closed choices the approver should know about (spec assumptions): encrypted PDFs (`/Encrypt`, including an empty user password) and PDFs with LZW, ASCII85, ASCIIHex, RunLength, Crypt or unknown filters are now `Corrupt` (1001 on `file`) instead of being read. The pdf pre-scan also treats as `Corrupt`: a Flate chain longer than 8 stages (`MAX_FLATE_CHAIN`, so the decoders it holds stay bounded), a `/Filter` key given twice in one dictionary, a dictionary after `obj` / `trailer` that does not close before the next `trailer`, and a raw `stream` keyword that no parsed dictionary owns (so a dictionary the scan reads differently from lopdf cannot hide a stream). Real producers do not write any of these. | Spec requirement 4 asks to fail closed when the scan cannot measure | approver |
| **(e)** lopdf retries a Flate stage that fails with no output as raw deflate after the 2-byte header; the pre-scan mirrors this and counts both attempts (over-count, never under). The scan does not decode `/DecodeParms` predictors: a PNG predictor only shrinks the output, so the inflated count bounds it. | - | - |
| **(f)** The xlsx entry count is the number of `PK\x01\x02` signatures anywhere in the file, which can over-count when a stored entry itself holds zip bytes (for example an embedded workbook). Such a file needs more than 1024 signatures to be rejected. | Over-counting is allowed by the spec | - |

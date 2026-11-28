# U1.84 defects and gaps

## D1. LLD conflict: bridge retry rule (open, for the LLD owner)

- `04-lld/00-claim-state.md` §3 (state x event table, row "503 QUORUM_LOST / HELD") says
  "bridge HELD, retry 10 s same key".
- `04-lld/01-budgets-edge.md` row M31 says "503/HELD (3006), backoff 1..30 s same key; give-up 10 min > lease".
- `03-hld-wa-path.md` rows 1 and 10 and the U1.84 issue title ("backoff") agree with the M31 row.

U1.84 follows the M31 row, as the spec and intake directed: waits of 1, 2, 4, 8, 16 s, then 30 s for each
later retry, with a 503 `retry_after_ms` replacing that wait (clamped to 0..30 s), and give-up 10 min after t0.
`04-lld/**` is read-only for this unit, so §3 is not edited here. The LLD owner should align §3 with row M31.

## D2. Scaffold gaps in `toolaah-wa-bridge/` (CR-002 skeleton, owner U0.9 / M00)

These files are outside U1.84's `owned_paths`, so they are recorded, not changed.

1. `npm run lint` is `tsc --noEmit` only. There is no ESLint yet (`eslint.config.js` exports `[]`), so a
   "no `any`" rule is not machine-enforced. `src/core_client/index.ts` has no `any` and no casts to it.
2. `tsconfig.json` has `include: ["src"]`, so neither `tests/` nor `test/` is type-checked by `lint` or `test`.
   Test files run through Node's built-in type stripping (Node >= 22.18) and are checked at run time only.
3. Without `allowImportingTsExtensions`, `tsc` rejects `./x.ts` imports, and Node's type stripping does not map
   `./x.js` to `x.ts`. A multi-file `src/` module therefore cannot both type-check and run under `node --test`.
   U1.84 keeps the core client in one file, `src/core_client/index.ts`, which the test imports directly.
4. The skeleton's own test lives in `tests/`, while the M31 issues own `test/<slug>/`. `node --test` with no
   arguments finds both, so this is cosmetic, but one directory name should be picked.
5. `package.json` pins no Node engine; the test runner needs type stripping (Node >= 22.18). Linux ran on
   Node 22, Windows on Node 24.

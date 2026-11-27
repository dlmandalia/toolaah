# toolaah-wa-bridge (W0 skeleton, CR-002)

Compile-clean TypeScript stub so `npm test`, `npm run lint` and `npm run build`
are green. `lint` is `tsc --noEmit` (no ESLint yet).

This package was in U0.9's `owned_paths` but did not land on `main`. CR-002
adds only a skeleton: no GOWA webhook, no queue, no business logic.

**Owners (04-lld/02-shared-files.md, 03-hld-modules.md M31):**
- Scaffold / package root: U0.9 (M00), completed here by CR-002
- Live path / queue: M31 units (U1.83+ / U2.12)
- `src/gen/`: M00 codegen (U0.10) — never hand-edit
- `src/live/index.ts`: slot stub from U0.9 §2

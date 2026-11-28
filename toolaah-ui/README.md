# toolaah-ui (W0 skeleton, CR-002)

Compile-clean Vite + React stub so `npm test` / `npm run build` are green.

This package was in U0.9's `owned_paths` but did not land on `main`. CR-002
adds only a skeleton: no screens, no business logic, no generated API client.

**Owners (04-lld/02-shared-files.md, 03-hld-modules.md M32):**
- Scaffold / package root: U0.9 (M00), completed here by CR-002
- Screens: M32 units (U1.87+ / U2.10, U2.36, U2.45)
- `src/api/gen/`: M00 codegen (U0.10) — never hand-edit
- `src/api/{client,conflict,sse}.ts`: slot stubs from U0.9 §2; feature units replace them


## Tests and generated API types (CR-004)

- `npm test` runs **vitest** with the **happy-dom** environment and
  `@testing-library/react` (Vite + React 19 unchanged).
- `src/api/gen/` is generated from `contracts/openapi/core-v1.yaml` (and the
  `paths/*.yaml` files it `$ref`s) by the **pinned** `openapi-typescript`
  version in `package.json`. Never hand-edit it.
- Regenerate: `npm run gen:api` (from `toolaah-ui/`).

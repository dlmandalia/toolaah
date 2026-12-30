# toolaah-ui (CR-002, CR-207)

Vite + React app. `src/routes.tsx` renders the `Shell` (`src/shell/`) with only
Overview live: it mounts `DashboardScreen` on same-origin `GET /v1/dashboard`
(`src/screens/dashboard/api.ts`). Every other destination shows the Shell's
"Not built yet" panel. There is no login.

## Serving from toolaah-core (CR-207)

The core image ships the production build (`dist/`) at
`/usr/local/share/toolaah-ui`, and `toolaah-core` serves it on `/` (client
routes get `index.html`, bundles live under `/assets/`); `/v1/*`, `/healthz`
and `/readyz` are unchanged. The image does not build the UI itself, so run
the build first, from `toolaah-ui/`:

```sh
npm ci && npm run build
```

then, from the repo root:

```sh
docker build -f deploy/images/toolaah-core/Dockerfile .
```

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

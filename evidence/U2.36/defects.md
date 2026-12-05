# U2.36 defects and hand-offs (outside owned paths)

Found 2026-12-05 while building the notes list/view screens (`toolaah-ui/src/screens/notes/`).

## 1. Notes operations missing from the generated client (owner: M00 CR-027)

`contracts/openapi/paths/notes.yaml` (U2.28) defines `GET /notes` (`listNotes`) and
`GET /notes/{id}` (`getNote`), but `contracts/openapi/core-v1.yaml` does not `$ref` it yet, so
`toolaah-ui/src/api/gen/` has no notes paths and no note schema.

Workaround in owned paths: `screens/notes/types.ts` declares one local `Note` type copied field for field
from the `notes.yaml` note schema. Once CR-027 lands and `npm run gen:api` is rerun, replace it with the
generated type.

## 2. `client.get` takes no query parameters (owner: U2.10)

`toolaah-ui/src/api/client.ts` `get(path, params)` only fills `{name}` path parameters; there is no way
to send the `type`, `issuer` and `fy` query of `GET /v1/notes`. Its path argument is also typed to the
generated `paths`, which lack the notes routes (item 1).

Workaround in owned paths: `screens/notes/api.ts` (the default loaders) still sends through
`client.get`, with the path widened to a string and the query appended as `/notes?type=..&issuer=..&fy=..`
(URL-encoded). Requests keep `X-Source: ui` and the client's error typing. When U2.10 adds query support
and item 1 is done, drop the widening cast.

## 3. Screens are not mounted (owner: route owner, M32)

`NotesList` and `NoteView` are exported from `toolaah-ui/src/screens/notes/index.ts` but not routed;
`src/routes.tsx` is outside U2.36. Mount line for the route owner:

```tsx
import { NotesList, NoteView } from "./screens/notes";
// list: <NotesList onOpen={(id) => navigate(`/notes/${id}`)} />
// view: <NoteView id={id} />
```

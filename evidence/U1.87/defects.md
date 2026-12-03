# U1.87 defects and merger notes

## 1. Fidelity config still expects a login step (conflict)
`tools/ui-fidelity/fidelity.config.json` clicks `#loginForm button[type=submit]` and lists a
`login` screen. v1 has no login (FR-1, FR-4, ADR-002 amendment, `03-hld.md` lines 21 and 101), so
the shell renders no `#loginForm` and opens straight on Overview. Neither the click nor the
`login` screen can be matched. `tools/ui-fidelity/**` is read-only to builders
(`04-lld/02-shared-files.md` line 24), so the fix belongs to its owner: drop the login click and
the `login` screen, and capture the frame states from the app's first screen.

## 2. Mounting the shell (`src/routes.tsx`, U0.9 / M00)
`src/routes.tsx` still renders the skeleton (`<main>toolaah-ui skeleton</main>`), so the dev
server and `vite build` do not show the shell yet. To mount it, the owner of `src/routes.tsx`
changes it to:

```tsx
import { Shell } from "./shell";

export function App() {
  return <Shell />;
}
```

and passes screens as they land, for example from `import.meta.glob` results keyed by
`DestinationId` (`overview`, `today`, `gold-ledger`, `silver-ledger`, `deliveries`,
`reference-rate-pending`, `received-due`, `stock`, `contacts`, `activity-history`, `settings`):
`<Shell screens={screens} onNewBooking={...} />`. `src/App.test.tsx` asserts the skeleton text
and must change in the same commit. `src/main.tsx` needs no change.

The `route` prop matches a destination id exactly (no leading `/`). If routes.tsx passes
`location.pathname`, it strips the leading `/` first.

## 3. Demo copy kept (product decision for Dipen)
"DEMO · No live transactions", the "Interactive design demo. Figures and parties are
illustrative; refresh resets all changes." notice and the footer are copied from the prototype
as required. On a live system this copy is misleading; changing or dropping it needs a
Dipen-approved `UI-DEVIATION:` line.

## 4. Evidence ran from copies, not from `/mnt/c` directly
On 2026-11-28 the PC ran ~15 parallel factory jobs (1-min load 47 to 80). Loading `happy-dom`
from `/mnt/c/toolaah-wt/...` took 53 s to 4 min, past vitest's fixed 60 s worker start timeout,
so even the existing `src/App.test.tsx` failed to start there. The Linux logs were therefore
run from an identical copy on the WSL ext4 disk, and the Windows logs from a copy under
`%TEMP%` with a native Windows `npm ci`. Each log's first line says where it ran.
`factory/checks.sh` itself was run in the worktree.

## 5. Doc drift
No owned doc. `04-lld/02-w2-wiring.md` and `03-hld-modules.md` row M32 need no change for this
unit.

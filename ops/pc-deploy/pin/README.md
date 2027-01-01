# PC-only image pin (CR-206b)

`images.lock` pins the three PC-only images by their local digest, one
`<service> <name>@sha256:<64 hex>` line for each of the four services `toolaah-postgres`,
`toolaah-secrets-init` (CR-214: the `toolaah-postgres` image), `toolaah-core` and
`toolaah-wa-bridge`, under a generated header. `ops/pc-deploy/build-images.sh` regenerates it,
and writes the same references into the four `image:` lines of `deploy/compose.pc-only.yaml`.
Do not edit either by hand.

## Build and pin

```sh
bash ops/pc-deploy/build-images.sh
```

It builds `HEAD` from a clean `git archive` (uncommitted changes are not built), checks the core
binary has no `/v1/test/clock` route (#789) and the bridge ships only `dist/prod.js`, and only then
writes the pin. A failed run leaves the lock and the compose file as they were.

| Exit | Meaning |
|---|---|
| 0 | built, checked and pinned |
| 2 | usage (it takes no arguments) or a missing tool (`docker`, `git`, `npm`, `tar`, `grep`) |
| 3 | the UI build or an image build failed |
| 4 | a content check failed (test clock in core, bridge `dist/` or entrypoint wrong) |
| 5 | the pin was refused (all-zero, malformed, tag-only or unresolvable digest) |

The digest is the local image `Id`. It resolves as `<name>@<Id>` only with Docker's containerd
image store (`docker info` driver-type `io.containerd.snapshotter.v1`); with the classic store the
script exits 5.

The images are local-only and never pushed, so a committed digest means something only on the
host that built it. `docker compose -f deploy/compose.pc-only.yaml up` uses `pull_policy: never`
and fails closed on any host until `build-images.sh` has run there.

## Test

```sh
bash ops/pc-deploy/pin/test.sh
```

Fake `docker` and `npm` (`fakes/`) drive the script in throwaway git sandboxes; the static cases
check the checked-in compose file and lock with `docker compose config` (CLI only, no daemon).

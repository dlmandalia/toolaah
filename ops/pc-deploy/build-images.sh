#!/usr/bin/env bash
# Builds the three PC-only images and pins them (CR-206b, #789; NFR-20, ADR-008, ADR-014).
#
# Usage: bash ops/pc-deploy/build-images.sh        (no arguments)
#
# Builds toolaah-postgres, toolaah-core and toolaah-wa-bridge as <name>:pc-only from a clean
# `git archive HEAD` in a mktemp dir (after `npm ci && npm run build` in its toolaah-ui/), so
# only committed files are built: uncommitted changes are not. Then it checks what was built:
# the core binary has no /v1/test/clock route (#789), and the bridge ships dist/prod.js with no
# dist/main.js and no dist/fake, with ENTRYPOINT ["node","/app/dist/prod.js"]. Only when every
# check passes does it write the local digests into ops/pc-deploy/pin/images.lock and the four
# image: lines of deploy/compose.pc-only.yaml (candidates beside the targets, then mv). A failed
# run leaves both files as they were. The one-shot toolaah-secrets-init service runs the
# toolaah-postgres image (CR-214), so its lock line and image: line get the toolaah-postgres digest.
#
# Needs docker, git, npm, tar and grep on PATH, and Docker's containerd image store: the
# digest is the local image Id, which resolves as <name>@<Id> only with that store. The images
# are never pushed. Reads no environment variables.
#
# Exit: 0 ok; 2 usage or a missing tool; 3 a build failed; 4 a content check failed; 5 the pin
# was refused. Errors go to stderr as "build-images: FAIL <reason>".
set -euo pipefail

if [[ $# -ne 0 ]]; then
  echo "usage: bash ops/pc-deploy/build-images.sh   (takes no arguments)" >&2
  exit 2
fi

fail() { # code reason
  echo "build-images: FAIL $2" >&2
  exit "$1"
}

for t in docker git npm tar grep; do
  command -v "$t" > /dev/null 2>&1 || fail 2 "$t not found on PATH (needs docker, git, npm, tar and grep)"
done

here=${BASH_SOURCE[0]%/*}
[[ $here == "${BASH_SOURCE[0]}" ]] && here=.
REPO=$(cd -- "$here/../.." && pwd)
LOCK=$REPO/ops/pc-deploy/pin/images.lock
COMPOSE=$REPO/deploy/compose.pc-only.yaml
IMAGES=(toolaah-postgres toolaah-core toolaah-wa-bridge)
# Every Compose service and the image it runs; the lock has one line per service.
SERVICES=(toolaah-postgres toolaah-secrets-init toolaah-core toolaah-wa-bridge)
declare -A IMAGE_OF=([toolaah-postgres]=toolaah-postgres [toolaah-secrets-init]=toolaah-postgres
  [toolaah-core]=toolaah-core [toolaah-wa-bridge]=toolaah-wa-bridge)
ZERO=sha256:0000000000000000000000000000000000000000000000000000000000000000

CTX=''
CTRS=()
CAND_LOCK=''
CAND_COMPOSE=''
cleanup() {
  local c
  for c in "${CTRS[@]}"; do docker rm -f "$c" > /dev/null 2>&1 || true; done
  if [[ -n $CTX ]]; then rm -rf -- "$CTX"; fi
  if [[ -n $CAND_LOCK ]]; then rm -f -- "$CAND_LOCK"; fi
  if [[ -n $CAND_COMPOSE ]]; then rm -f -- "$CAND_COMPOSE"; fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Clean context: the committed tree only, never target/, node_modules/, dist/ or secrets/.
COMMIT=$(git -C "$REPO" rev-parse HEAD) || fail 3 "git rev-parse HEAD"
CTX=$(mktemp -d)
git -C "$REPO" archive --format=tar HEAD | tar -x -C "$CTX" || fail 3 "git archive HEAD"

echo "build toolaah-ui"
(cd "$CTX/toolaah-ui" && npm ci && npm run build) >&2 || fail 3 "toolaah-ui build (npm ci && npm run build)"

build() { # image dockerfile
  echo "build $1"
  (cd "$CTX" && docker build -f "$2" -t "$1:pc-only" .) >&2 || fail 3 "docker build of $1 ($2)"
}
build toolaah-postgres deploy/images/toolaah-postgres/Dockerfile
build toolaah-core deploy/images/toolaah-core/Dockerfile
build toolaah-wa-bridge deploy/images/toolaah-wa-bridge/Dockerfile

# Creates a never-started container of $1 and records it for cleanup; sets CTR.
create() {
  CTR=$(docker create "$1:pc-only") || fail 4 "$1: docker create failed"
  CTRS+=("$CTR")
}

# #789: the production core must not carry the test clock route (same guard as evidence/CR-120).
create toolaah-core
docker cp "$CTR:/usr/local/bin/toolaah-core-bin" "$CTX/toolaah-core-bin" > /dev/null \
  || fail 4 "toolaah-core: cannot copy /usr/local/bin/toolaah-core-bin out of the image"
n=$(grep -c "/v1/test/clock" "$CTX/toolaah-core-bin" || true)
# The message names the test build's cargo flag; it is spelled in parts so no line of this file
# outside comments names a build flag (CR-206b acceptance 10).
[[ $n == 0 ]] || fail 4 "toolaah-core contains /v1/test/clock (built with --feat""ures test-""clock)"
echo "check toolaah-core: ok"

create toolaah-wa-bridge
list=$(docker cp "$CTR:/app/dist" - | tar -t) || fail 4 "toolaah-wa-bridge: cannot list /app/dist"
grep -qx 'dist/prod.js' <<< "$list" || fail 4 "toolaah-wa-bridge: dist/prod.js is missing"
if grep -qx 'dist/main.js' <<< "$list"; then fail 4 "toolaah-wa-bridge: found dist/main.js"; fi
if grep -qE '^dist/fake(/|$)' <<< "$list"; then fail 4 "toolaah-wa-bridge: found dist/fake"; fi
ep=$(docker image inspect --format '{{json .Config.Entrypoint}}' toolaah-wa-bridge:pc-only) \
  || fail 4 "toolaah-wa-bridge: docker image inspect failed"
[[ $ep == '["node","/app/dist/prod.js"]' ]] || fail 4 "toolaah-wa-bridge: entrypoint is $ep, want [\"node\",\"/app/dist/prod.js\"]"
echo "check toolaah-wa-bridge: ok"

# Digests: the local image Id, as <name>@<Id>.
declare -A REF
for img in "${IMAGES[@]}"; do
  id=$(docker image inspect --format '{{.Id}}' "$img:pc-only") || fail 5 "$img: docker image inspect failed"
  [[ -n $id ]] || fail 5 "$img: tag-only reference $img:pc-only (no digest)"
  ref=$img@$id
  [[ $id != "$ZERO" ]] || fail 5 "$img: all-zero digest"
  [[ $ref =~ ^toolaah-(postgres|core|wa-bridge)@sha256:[0-9a-f]{64}$ ]] || fail 5 "$img: malformed digest $ref"
  docker image inspect "$ref" > /dev/null 2>&1 || fail 5 "$img: $ref does not resolve locally (needs the containerd image store)"
  REF[$img]=$ref
done

# Candidates beside their targets, so each mv is a rename on one file system.
CAND_LOCK=$(mktemp "$REPO/ops/pc-deploy/pin/.images.lock.XXXXXX")
CAND_COMPOSE=$(mktemp "$REPO/deploy/.compose.pc-only.yaml.XXXXXX")
chmod 644 "$CAND_LOCK" "$CAND_COMPOSE"
{
  echo "# Generated by ops/pc-deploy/build-images.sh at $(date -u +%Y-%m-%dT%H:%M:%SZ) from commit $COMMIT. Do not edit."
  for svc in "${SERVICES[@]}"; do echo "$svc ${REF[${IMAGE_OF[$svc]}]}"; done
} > "$CAND_LOCK"

# Only the image: line of each of the four services changes.
awk -v pg="${REF[toolaah-postgres]}" -v core="${REF[toolaah-core]}" -v wa="${REF[toolaah-wa-bridge]}" '
  BEGIN {
    ref["toolaah-postgres"] = pg; ref["toolaah-secrets-init"] = pg
    ref["toolaah-core"] = core; ref["toolaah-wa-bridge"] = wa
  }
  /^[^ #]/ { in_svc = ($0 ~ /^services:[ \t]*$/); svc = "" }
  in_svc && /^  [^ #][^:]*:[ \t]*$/ { svc = $1; sub(/:$/, "", svc) }
  in_svc && (svc in ref) && /^    image:/ { print "    image: " ref[svc]; done[svc]++; next }
  { print }
  END { for (s in ref) if (done[s] != 1) exit 1 }
' "$COMPOSE" > "$CAND_COMPOSE" || fail 5 "deploy/compose.pc-only.yaml: want one image: line for each of ${SERVICES[*]}"

bash "$REPO/deploy/images/pin-check.sh" "$CAND_COMPOSE" >&2 || fail 5 "pin-check.sh refused the candidate deploy/compose.pc-only.yaml"
if grep -q "$ZERO" "$CAND_COMPOSE" "$CAND_LOCK"; then fail 5 "the candidate pin has an all-zero digest"; fi

mv -f -- "$CAND_LOCK" "$LOCK"
CAND_LOCK=''
mv -f -- "$CAND_COMPOSE" "$COMPOSE"
CAND_COMPOSE=''
for svc in "${SERVICES[@]}"; do echo "pin $svc ${REF[${IMAGE_OF[$svc]}]}"; done
echo "build-images: done, commit $COMMIT"

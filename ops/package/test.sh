#!/usr/bin/env bash
# U4.01 Linux tests for the Windows package: build-package.sh, the service host and the docs.
# Usage: bash ops/package/test.sh   (from any directory)
# The PowerShell cases (install, preflight, service registration, uninstall, backup/restore) are
# in test.ps1. Needs bash, python3 (3.11+) and cargo with the x86_64-pc-windows-gnu target (a
# check build only: no Windows linker is needed). Everything it makes lives under one
# mktemp -d toolaah-pkgtest-* dir; the EXIT trap removes it and fails the run if it is left. No
# admin, no service, no container or VPN tool. Prints one PASS/FAIL line per case; exits non-zero
# if any case fails.
set -uo pipefail

if [[ $# -ne 0 ]]; then
  echo "usage: bash $0" >&2
  exit 2
fi

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
build="$here/build-package.sh"
manifest="$root/packaging/manifest.txt"
readme="$root/packaging/README-INSTALL.md"
host="$root/packaging/service-host"
work=$(mktemp -d -t toolaah-pkgtest-XXXXXXXX)

failed=0
errs=()
rc=0
out=""

cleanup() {
  local status=$?
  rm -rf "$work"
  if [[ -e $work ]]; then
    echo "FAIL teardown_leaves_no_pkgtest_artifacts"
    echo "  - left behind: $work"
    exit 1
  fi
  echo "PASS teardown_leaves_no_pkgtest_artifacts"
  exit "$status"
}
trap cleanup EXIT

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}

finish() {
  if ((${#errs[@]} == 0)); then
    echo "PASS $1"
  else
    echo "FAIL $1"
    printf '  - %s\n' "${errs[@]}"
    failed=1
  fi
  errs=()
}

run_build() {
  out=$(bash "$build" "$@" 2>&1)
  rc=$?
}

t_zip() {
  local bin="$work/bin" dist="$work/dist" zip name
  mkdir -p "$bin"
  printf 'MZ\x90\x00' >"$bin/toolaah-core-bin.exe"
  printf 'MZ\x90\x00' >"$bin/toolaah-service.exe"
  run_build --bin-dir "$bin" --out-dir "$dist"
  check "build exit 0 (got $rc): $out" test "$rc" = 0
  zip=$(tail -n 1 <<<"$out")
  name=$(basename "$zip" .zip)
  check "zip name toolaah-<version>-win-x64.zip ($name)" bash -c "[[ '$name' =~ ^toolaah-[0-9]+\.[0-9]+\.[0-9]+-win-x64$ ]]"
  check "zip entries, SHA256SUMS and content scan" python3 -I -B - "$zip" "$name" "$manifest" <<'PY'
import hashlib, re, sys, zipfile
zip_path, name, manifest = sys.argv[1:4]
want = [l.split()[0] for l in open(manifest, encoding="utf-8") if l.strip() and not l.startswith("#")]
want += ["VERSION", "SHA256SUMS"]
z = zipfile.ZipFile(zip_path)
got = z.namelist()
ok = sorted(got) == sorted(f"{name}/{w}" for w in want)
if not ok:
    print("entries differ:", sorted(got), file=sys.stderr)
sums = {}
for line in z.read(f"{name}/SHA256SUMS").decode().splitlines():
    h, p = line.split("  ", 1)
    sums[p] = h
for w in want:
    if w == "SHA256SUMS":
        continue
    data = z.read(f"{name}/{w}")
    if sums.get(w) != hashlib.sha256(data).hexdigest():
        print("bad sum:", w, file=sys.stderr); ok = False
    if not w.endswith(".exe") and re.search(rb"(?i)openai_key|openai_api_key|docker|tailscale", data):
        print("forbidden word in", w, file=sys.stderr); ok = False
    if re.search(r"^(pg_\w+_password|core_bridge_token|smtp_password)$|\.(key|pem|pfx)$|G8-GO", w.split("/")[-1]):
        print("secret-looking file", w, file=sys.stderr); ok = False
sys.exit(0 if ok and len(sums) == len(want) - 1 else 1)
PY
  run_build --bin-dir "$bin" --out-dir "$dist"
  check "existing zip: exit 3 (got $rc)" test "$rc" = 3
  rm "$bin/toolaah-service.exe"
  run_build --bin-dir "$bin" --out-dir "$work/d1"
  check "missing exe: exit 3 (got $rc)" test "$rc" = 3
  printf '\x7fELF' >"$bin/toolaah-service.exe"
  run_build --bin-dir "$bin" --out-dir "$work/d1"
  check "non-Windows exe: exit 3 (got $rc)" test "$rc" = 3
  check "no zip made on refusal" bash -c "[[ -z \$(ls -A '$work/d1' 2>/dev/null) ]]"
  run_build --bin-dir "$bin"
  check "usage: exit 2 (got $rc)" test "$rc" = 2
  finish installer_zip_contents
}

t_readme() {
  local steps
  steps=$(awk '/^## /{in_steps = ($0 == "## Steps")} in_steps && /^[0-9]+\. /' "$readme" | wc -l)
  check "one ## Steps section" test "$(grep -c '^## Steps$' "$readme")" = 1
  check "5 to 8 numbered steps (got $steps)" test "$steps" -ge 5 -a "$steps" -le 8
  check "no container or VPN install or login step" bash -c "! grep -qiE 'docker|tailscale' '$readme'"
  check "--purge-data typed in full" grep -qF -- '--purge-data`, typed in full' "$readme"
  finish readme_steps_5_to_8
}

t_host() {
  out=$(cargo test --quiet --locked --manifest-path "$host/Cargo.toml" --target-dir "$work/target" 2>&1)
  check "service host unit tests: $out" test $? = 0
  out=$(cargo check --quiet --locked --manifest-path "$host/Cargo.toml" --target-dir "$work/target" \
    --target x86_64-pc-windows-gnu 2>&1)
  check "service host checks for Windows: $out" test $? = 0
  check "service host uses the windows-service crate" grep -q 'service_dispatcher::start' "$host/src/main.rs"
  check "service host is not a root workspace member" bash -c "! grep -q 'packaging' '$root/Cargo.toml'"
  finish service_host_windows_service
}

t_zip
t_readme
t_host
exit "$failed"

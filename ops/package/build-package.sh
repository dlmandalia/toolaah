#!/usr/bin/env bash
# U4.01 builds the Windows zip toolaah-<version>-win-x64.zip (M33). Twin of build-package.ps1.
#   bash ops/package/build-package.sh --bin-dir DIR --out-dir DIR
# --bin-dir holds the two Windows exes the zip ships: toolaah-core-bin.exe (cargo build --release
# -p toolaah-core-bin --target x86_64-pc-windows-msvc) and toolaah-service.exe
# (packaging/service-host). The file list is packaging/manifest.txt; the version is the
# [workspace.package] version in Cargo.toml. Fails closed, making no zip, when an exe is missing
# or is not a Windows (MZ) file, when the zip exists already, or when a shipped text file names
# a secret, the AI API key or a container or VPN runtime. Needs python3 (3.11+). Reads no env vars.
set -euo pipefail

usage() {
  echo "usage: bash $0 --bin-dir DIR --out-dir DIR" >&2
  exit 2
}
bin_dir=""
out_dir=""
while [[ $# -gt 0 ]]; do
  case $1 in
    --bin-dir | --out-dir)
      [[ $# -ge 2 && -n $2 ]] || usage
      if [[ $1 == --bin-dir ]]; then bin_dir=$2; else out_dir=$2; fi
      shift 2
      ;;
    *) usage ;;
  esac
done
[[ -n $bin_dir && -n $out_dir ]] || usage

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
exec python3 -I -B - "$root" "$bin_dir" "$out_dir" <<'PY'
import hashlib, os, re, sys, tomllib, zipfile

root, bin_dir, out_dir = sys.argv[1:4]
FORBIDDEN = re.compile(r"openai_key|openai_api_key|docker|tailscale|BEGIN [A-Z ]*PRIVATE KEY", re.I)
TEXT = (".ps1", ".md", ".toml", ".csv", ".txt")


def fail(msg):
    print(f"build-package: FAIL {msg}", file=sys.stderr)
    sys.exit(3)


with open(os.path.join(root, "Cargo.toml"), "rb") as f:
    version = tomllib.load(f)["workspace"]["package"]["version"]
name = f"toolaah-{version}-win-x64"
files = []
with open(os.path.join(root, "packaging", "manifest.txt"), encoding="utf-8") as f:
    for line in f:
        if not line.strip() or line.startswith("#"):
            continue
        dest, src = line.split()
        path = os.path.join(bin_dir, src[4:]) if src.startswith("bin:") else os.path.join(root, src)
        if not os.path.isfile(path):
            fail(f"missing {path}")
        with open(path, "rb") as g:
            data = g.read()
        if src.startswith("bin:") and data[:2] != b"MZ":
            fail(f"{path} is not a Windows exe")
        if dest.endswith(TEXT) and FORBIDDEN.search(data.decode("utf-8")):
            fail(f"{dest} names a forbidden word ({FORBIDDEN.search(data.decode('utf-8')).group(0)})")
        files.append((dest, data))
files.append(("VERSION", f"{version}\n".encode()))
sums = "".join(f"{hashlib.sha256(d).hexdigest()}  {p}\n" for p, d in files)
files.append(("SHA256SUMS", sums.encode()))
os.makedirs(out_dir, exist_ok=True)
out = os.path.join(out_dir, f"{name}.zip")
if os.path.exists(out):
    fail(f"{out} exists already")
with zipfile.ZipFile(out, "x", zipfile.ZIP_DEFLATED) as z:
    for p, d in files:
        z.writestr(f"{name}/{p}", d)
print(out)
PY

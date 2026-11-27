#!/usr/bin/env bash
# U1.100 pin check (NFR-20, ADR-008): every external image reference must be
# pinned as <name>[:<tag>]@sha256:<64 lowercase hex>.
#
# Usage: bash deploy/images/pin-check.sh <file>...
# Checks Dockerfile FROM and COPY --from= lines and any Compose image: key.
# Exempt: scratch, earlier stages named with AS, numeric stage indexes.
# Exit: 0 all pinned; 1 an unpinned reference (one <file>:<line>: <reason>
# line each on stderr); 2 bad usage or a missing/unreadable file.
# Plain bash, coreutils and awk. No Docker, no network; writes no file.
set -uo pipefail

if [[ $# -eq 0 ]]; then
  echo "usage: pin-check.sh <file>..." >&2
  exit 2
fi

for f in "$@"; do
  if [[ ! -e $f ]]; then
    echo "pin-check: $f: no such file" >&2
    exit 2
  elif [[ -d $f ]]; then
    echo "pin-check: $f: is a directory" >&2
    exit 2
  elif [[ ! -f $f || ! -r $f ]]; then
    echo "pin-check: $f: not a readable file" >&2
    exit 2
  fi
done

status=0
for f in "$@"; do
  PIN_FILE=$f awk '
    function bad(msg) { print ENVIRON["PIN_FILE"] ":" FNR ": " msg; offences++ }

    # kind is "from", "copy" or "image".
    function check(ref, kind,    at, name, digest, last, tag) {
      if (ref == "") { bad("empty image reference"); return }
      if (index(ref, "$") > 0) { bad("variable reference not allowed: " ref); return }
      if (kind != "image" && tolower(ref) in stages) return
      if (kind == "copy" && ref ~ /^[0-9]+$/) return
      if (kind != "image" && tolower(ref) == "scratch") return
      at = 0
      for (i = length(ref); i > 0; i--) if (substr(ref, i, 1) == "@") { at = i; break }
      if (at > 0) {
        name = substr(ref, 1, at - 1)
        digest = substr(ref, at + 1)
      } else {
        name = ref
        digest = ""
      }
      last = name
      sub(/.*\//, "", last)
      tag = (index(last, ":") > 0) ? substr(last, index(last, ":") + 1) : ""
      if (tag == "latest") { bad("tag latest not allowed: " ref); return }
      if (at == 0) {
        if (tag != "") bad("tag-only reference, no @sha256 digest: " ref)
        else bad("bare reference, no @sha256 digest: " ref)
        return
      }
      if (name == "" || length(digest) != 71 || digest !~ /^sha256:[0-9a-f]+$/)
        bad("malformed digest, want @sha256:<64 lowercase hex>: " ref)
    }

    {
      line = $0
      sub(/\r$/, "", line)
      if (line ~ /^[ \t]*#/) next

      if (match(line, /^[ \t]*(-[ \t]+)?image[ \t]*:/)) {
        val = substr(line, RLENGTH + 1)
        sub(/[ \t]+#.*$/, "", val)
        gsub(/^[ \t]+|[ \t]+$/, "", val)
        if (val ~ /^".*"$/ || val ~ /^\047.*\047$/) val = substr(val, 2, length(val) - 2)
        check(val, "image")
        next
      }

      n = split(line, t, /[ \t]+/)
      k = 1
      if (t[1] == "") k = 2
      op = tolower(t[k])
      if (op == "from") {
        j = k + 1
        while (j <= n && t[j] ~ /^--/) j++
        check(t[j], "from")
        if (j + 2 <= n && tolower(t[j + 1]) == "as") stages[tolower(t[j + 2])] = 1
      } else if (op == "copy") {
        for (j = k + 1; j <= n && t[j] ~ /^--/; j++)
          if (tolower(substr(t[j], 1, 7)) == "--from=") check(substr(t[j], 8), "copy")
      }
    }

    END { exit offences > 0 ? 1 : 0 }
  ' "$f" >&2 || status=1
done

exit "$status"

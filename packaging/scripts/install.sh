#!/usr/bin/env bash
# U4.01a toolaah self-install script for Linux and WSL2 (CR-077). The only implementation:
# the .ps1 files next to it run this script in WSL with the same arguments.
#
#   install.sh <command> [options]    see usage below and README.md
#
# Safety rules: never elevates and never installs anything (a missing tool or admin step is
# printed for the user to run); writes only inside the install dir, whose basename must start
# with "toolaah"; touches Docker only through `docker compose -p <project>`; never prints,
# logs or passes a secret value as an argument; removes a data volume only on
# `uninstall --purge-data`. Option values and site.toml are never evaluated: TOML is read by
# python3 -I -B with stdlib tomllib, the path passed as an argument. Reads no env vars except
# HOME (the default install dir).
#
# Exit codes: 0 ok, 1 a step failed (docker, check_site.py, secret mode, status not running),
# 2 usage or unsafe target (nothing changed), 3 install preflight failed (nothing changed),
# 4 not installed, or no backup to roll back to (nothing changed).
set -uo pipefail
umask 077

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
common="$here/../../deploy/site/common"
check_site="$common/check_site.py"
manifest="$common/secret-files.toml"
template="$here/templates/site.toml"
# Machine-generatable secrets (random values); the other manifest entries are external
# credentials the operator places by hand.
generatable=(pg_app_password pg_mon_password pg_repl_password pg_superuser_password core_bridge_token)

usage() {
  cat >&2 <<'EOF'
usage: install.sh <command> [options]
commands: install | start | stop | status | backup | rollback | uninstall
options:
  --install-dir DIR    install dir (default $HOME/toolaah); basename must start with toolaah
  --compose-file FILE  compose file to install (install only; required)
  --project NAME       compose project (default toolaah); must match ^toolaah[a-z0-9_-]*$
  --site-config FILE   site.toml to install (install only; default templates/site.toml)
  --dry-run            print each action as "DRY-RUN: ..." and change nothing
  --purge-data         uninstall only: also remove the data volume(s), secrets and backups
EOF
  exit 2
}

say() { printf 'install.sh: %s\n' "$*"; }

# die <code> <reason> [fix]: one-line reason and the fix step on stderr, then exit.
die() {
  printf 'install.sh: FAIL %s\n' "$2" >&2
  if [[ -n ${3:-} ]]; then printf 'fix: %s\n' "$3" >&2; fi
  exit "$1"
}

# act <description> <command...>: prints the action; runs it unless --dry-run.
act() {
  local d=$1
  shift
  if ((dry)); then
    printf 'DRY-RUN: %s\n' "$d"
    return 0
  fi
  say "$d"
  "$@"
}

py_site='import sys, tomllib, urllib.parse
try:
    with open(sys.argv[1], "rb") as f:
        d = tomllib.load(f)
    http = d.get("http", {}).get("port", 8080)
    db = urllib.parse.urlsplit(d.get("db", {}).get("url", "")).port or 5432
    print(d.get("role"), http, db)
except Exception:
    sys.exit(1)'

py_required='import sys, tomllib
with open(sys.argv[1], "rb") as f:
    for s in tomllib.load(f)["secret"]:
        if sys.argv[2] in s["roles"]:
            print(s["name"])'

py_port_free='import socket, sys
port = int(sys.argv[1])
for host in ("127.0.0.1", "0.0.0.0"):
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    try:
        s.bind((host, port))
    except OSError:
        sys.exit(1)
    finally:
        s.close()'

# Writes 32 bytes of CSPRNG output as URL-safe text straight into a new mode-600 file;
# O_EXCL never overwrites an existing secret. The value never leaves this process.
py_gen_secret='import os, secrets, sys
fd = os.open(sys.argv[1], os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
with os.fdopen(fd, "w") as f:
    f.write(secrets.token_urlsafe(32))'

(($# >= 1)) || usage
cmd=$1
shift
case $cmd in
  install | start | stop | status | backup | rollback | uninstall) ;;
  *) usage ;;
esac

install_dir="$HOME/toolaah"
compose_file=""
project=toolaah
site_config="$template"
dry=0
purge=0
while (($#)); do
  case $1 in
    --install-dir | --compose-file | --project | --site-config)
      if (($# < 2)) || [[ $2 == --* ]]; then usage; fi
      case $1 in
        --install-dir) install_dir=$2 ;;
        --compose-file) [[ $cmd == install ]] || usage; compose_file=$2 ;;
        --project) project=$2 ;;
        --site-config) [[ $cmd == install ]] || usage; site_config=$2 ;;
      esac
      shift 2
      ;;
    --dry-run) dry=1; shift ;;
    --purge-data) [[ $cmd == uninstall ]] || usage; purge=1; shift ;;
    *) usage ;;
  esac
done
if [[ $cmd == install && -z $compose_file ]]; then usage; fi
[[ -n $install_dir ]] || usage

dir=$(realpath -m -- "$install_dir")
if [[ $dir == / || $dir == "$(realpath -m -- "$HOME")" ]]; then
  die 2 "refused: install dir resolves to / or \$HOME ($dir)" "use a dedicated dir such as $HOME/toolaah"
fi
if [[ $(basename -- "$dir") != toolaah* ]]; then
  die 2 "refused: install dir basename must start with toolaah ($dir)" "use a dir such as $HOME/toolaah"
fi
if [[ ! $project =~ ^toolaah[a-z0-9_-]*$ ]]; then
  # Only the shown copy is cleaned: control characters (ESC, CR, LF...) never reach the terminal.
  die 2 "refused: --project must match ^toolaah[a-z0-9_-]*\$ ($(printf '%s' "$project" | LC_ALL=C tr -d '[:cntrl:]'))" \
    "use --project toolaah or another toolaah* name"
fi

# load_site <site.toml> <exit code>: sets role, http_port and db_port.
load_site() {
  local v
  v=$(python3 -I -B -c "$py_site" "$1" 2>/dev/null) ||
    die "$2" "cannot read $1 as TOML" "check it with: python3 -I -B $check_site $1"
  read -r role http_port db_port <<<"$v"
  if [[ ! $role =~ ^(primary|standby|wa)$ || ! $http_port =~ ^[0-9]+$ || ! $db_port =~ ^[0-9]+$ ]]; then
    die "$2" "bad role, http.port or db.url port in $1" "check it with: python3 -I -B $check_site $1"
  fi
}

# required_secrets <role>: manifest names whose roles include <role>, one per line.
required_secrets() { python3 -I -B -c "$py_required" "$manifest" "$1"; }

is_generatable() {
  local g
  for g in "${generatable[@]}"; do [[ $g == "$1" ]] && return 0; done
  return 1
}

need_installed() {
  if [[ ! -f $dir/site.toml || ! -f $dir/compose.yaml ]]; then
    die 4 "no toolaah install in $dir (site.toml or compose.yaml missing)" \
      "run: install.sh install --install-dir $dir --compose-file <compose.yaml> --project $project"
  fi
}

preflight() {
  local fix_root="as root (administrator) run" user out
  user=$(id -un)
  command -v python3 >/dev/null 2>&1 ||
    die 3 "python3 not found" "$fix_root: apt-get install -y python3 python3-jsonschema"
  python3 -I -B -c 'import sys; sys.exit(sys.version_info < (3, 11))' ||
    die 3 "python3 3.11 or later needed (tomllib)" "$fix_root: apt-get install -y python3 (Ubuntu 24.04 ships 3.12)"
  python3 -I -B -c 'import jsonschema' 2>/dev/null ||
    die 3 "python3 module jsonschema not found" "$fix_root: apt-get install -y python3-jsonschema"

  command -v docker >/dev/null 2>&1 ||
    die 3 "docker not found (Docker Engine in Linux/WSL2 is needed)" \
      "$fix_root: apt-get install -y docker.io docker-compose-v2, then: usermod -aG docker $user, then open a new shell"
  if ! out=$(docker info 2>&1 >/dev/null); then
    if grep -qi 'permission denied' <<<"$out"; then
      die 3 "docker info: permission denied" \
        "$fix_root: usermod -aG docker $user, then open a new shell (on Windows: wsl --shutdown, then reopen Ubuntu)"
    fi
    die 3 "docker info failed: the Docker Engine is not running" "$fix_root: systemctl start docker"
  fi
  docker compose version >/dev/null 2>&1 ||
    die 3 "docker compose plugin not found" "$fix_root: apt-get install -y docker-compose-v2"

  if docker compose ls --all -q 2>/dev/null | grep -Fxq -- "$project"; then
    die 3 "compose project $project already exists" \
      "pick another --project, or uninstall it first: install.sh uninstall --install-dir <its install dir> --project $project"
  fi

  if [[ -e $dir && ! -d $dir ]]; then
    die 3 "install dir $dir exists and is not a directory" "pick another --install-dir"
  fi
  if [[ -e $dir/site.toml ]]; then
    die 3 "$dir already holds an install (site.toml); install never overwrites one" \
      "use start/status, or uninstall first: install.sh uninstall --install-dir $dir --project $project"
  fi
  if [[ ! -e $dir && ! -w $(dirname -- "$dir") ]]; then
    die 3 "parent of $dir does not exist or is not writable" "create $(dirname -- "$dir") or pick another --install-dir"
  fi
  [[ -f $compose_file && -r $compose_file ]] ||
    die 3 "compose file not found or unreadable: $compose_file" "pass an existing file with --compose-file"
  [[ -f $site_config && -r $site_config ]] ||
    die 3 "site config not found or unreadable: $site_config" "pass an existing file with --site-config"
  out=$(python3 -I -B "$check_site" "$site_config" 2>&1) ||
    die 3 "check_site.py: $out" "fix $site_config, then re-run"

  load_site "$site_config" 3
  python3 -I -B -c "$py_port_free" "$http_port" ||
    die 3 "port $http_port (http.port in $site_config) is in use" "free port $http_port or set http.port to a free port"
  python3 -I -B -c "$py_port_free" "$db_port" ||
    die 3 "port $db_port (db.url in $site_config) is in use" "free port $db_port or change the port in db.url"
  say "preflight passed (python3, docker, compose, project $project, $dir, ports $http_port and $db_port)"
}

gen_secrets() {
  local s mode
  local -a names=()
  mapfile -t names < <(required_secrets "$role")
  ((${#names[@]})) || die 1 "cannot read the secret manifest $manifest"
  if [[ ! -d $dir/secrets ]]; then
    act "mkdir $dir/secrets (mode 700)" mkdir -- "$dir/secrets" || die 1 "cannot create $dir/secrets"
  fi
  for s in "${names[@]}"; do
    is_generatable "$s" || continue
    if [[ -e $dir/secrets/$s ]]; then
      say "keep secrets/$s (exists; never overwritten)"
    else
      act "write secrets/$s (mode 600)" python3 -I -B -c "$py_gen_secret" "$dir/secrets/$s" ||
        die 1 "cannot write secrets/$s"
    fi
  done
  if ((!dry)); then
    local fix="use an install dir on the Linux filesystem, e.g. --install-dir \$HOME/toolaah (not /mnt/<drive>)"
    mode=$(stat -c %a -- "$dir/secrets")
    [[ $mode == 700 ]] || die 1 "secrets/ has mode $mode, want 700" "$fix"
    for s in "${names[@]}"; do
      is_generatable "$s" || continue
      mode=$(stat -c %a -- "$dir/secrets/$s")
      [[ $mode == 600 ]] || die 1 "secrets/$s has mode $mode, want 600" "$fix"
    done
  fi
  local -a external=()
  for s in "${names[@]}"; do
    if ! is_generatable "$s" && [[ ! -e $dir/secrets/$s ]]; then external+=("$s"); fi
  done
  if ((${#external[@]})); then
    say "place these external secret files under $dir/secrets/ (mode 600) before start:"
    printf '  %s\n' "${external[@]}"
  fi
}

cmd_install() {
  preflight
  if [[ ! -d $dir ]]; then
    act "mkdir $dir (mode 700)" mkdir -- "$dir" || die 1 "cannot create $dir"
  fi
  act "copy $compose_file -> $dir/compose.yaml" cp -- "$compose_file" "$dir/compose.yaml" ||
    die 1 "cannot copy the compose file"
  act "copy $site_config -> $dir/site.toml" cp -- "$site_config" "$dir/site.toml" ||
    die 1 "cannot copy the site config"
  if ((dry)); then
    printf 'DRY-RUN: check_site.py %s\n' "$dir/site.toml"
  else
    local out
    say "check_site.py $dir/site.toml"
    out=$(python3 -I -B "$check_site" "$dir/site.toml" 2>&1) ||
      die 1 "check_site.py: $out" "fix $dir/site.toml, then re-run check_site.py on it"
    say "check_site.py: $out"
  fi
  gen_secrets
  printf 'next: install.sh start --install-dir %s --project %s\n' "$dir" "$project"
}

compose_up() {
  act "docker compose -p $project -f $dir/compose.yaml --profile $role up -d" \
    docker compose -p "$project" -f "$dir/compose.yaml" --profile "$role" up -d ||
    die 1 "docker compose up failed for project $project"
}

cmd_start() {
  need_installed
  load_site "$dir/site.toml" 4
  compose_up
}

cmd_stop() {
  need_installed
  # --profile '*': without it compose skips every service that has a profile.
  act "docker compose -p $project -f $dir/compose.yaml --profile * stop" \
    docker compose -p "$project" -f "$dir/compose.yaml" --profile '*' stop ||
    die 1 "docker compose stop failed for project $project"
}

cmd_status() {
  local out s states v
  say "install dir: $dir"
  say "project: $project"
  if [[ -f $dir/site.toml ]]; then
    out=$(python3 -I -B "$check_site" "$dir/site.toml" 2>&1)
    say "check_site.py: $out"
    if v=$(python3 -I -B -c "$py_site" "$dir/site.toml" 2>/dev/null); then
      read -r role _ <<<"$v"
      while IFS= read -r s; do
        [[ -f $dir/secrets/$s ]] || say "missing secret file: secrets/$s"
      done < <(required_secrets "$role" 2>/dev/null)
    fi
  else
    say "check_site.py: $dir/site.toml not found"
  fi
  docker compose -p "$project" ps -a
  states=$(docker compose -p "$project" ps -a --format '{{.State}}' 2>/dev/null)
  if [[ -n $states ]] && ! grep -qv '^running$' <<<"$states"; then
    say "status: running"
    return 0
  fi
  say "status: not running"
  return 1
}

cmd_backup() {
  need_installed
  local ts b i=1
  ts=$(date -u +%Y%m%dT%H%M%SZ)
  b="$dir/backups/$ts"
  while [[ -e $b ]]; do
    b="$dir/backups/$ts-$i"
    i=$((i + 1))
  done
  if [[ ! -d $dir/backups ]]; then
    act "mkdir $dir/backups" mkdir -- "$dir/backups" || die 1 "cannot create $dir/backups"
  fi
  act "mkdir $b" mkdir -- "$b" || die 1 "cannot create $b"
  act "copy $dir/site.toml -> $b/site.toml" cp -- "$dir/site.toml" "$b/site.toml" || die 1 "backup copy failed"
  act "copy $dir/compose.yaml -> $b/compose.yaml" cp -- "$dir/compose.yaml" "$b/compose.yaml" ||
    die 1 "backup copy failed"
  say "backup: $b"
}

cmd_rollback() {
  need_installed
  local latest b
  latest=$(find "$dir/backups" -mindepth 1 -maxdepth 1 -type d -regextype posix-extended \
    -regex '.*/[0-9]{8}T[0-9]{6}Z(-[0-9]+)?' -printf '%f\n' 2>/dev/null | sort -V | tail -n 1)
  [[ -n $latest ]] || die 4 "no backup in $dir/backups" "take one with: install.sh backup --install-dir $dir"
  b="$dir/backups/$latest"
  [[ -f $b/site.toml && -f $b/compose.yaml ]] || die 4 "backup $b is incomplete"
  load_site "$b/site.toml" 4
  act "copy $b/site.toml -> $dir/site.toml" cp -- "$b/site.toml" "$dir/site.toml" || die 1 "restore copy failed"
  act "copy $b/compose.yaml -> $dir/compose.yaml" cp -- "$b/compose.yaml" "$dir/compose.yaml" ||
    die 1 "restore copy failed"
  compose_up
}

cmd_uninstall() {
  local -a cargs=(-p "$project") down=(down)
  local e
  # Without the file (after a plain uninstall) compose finds the project by its labels.
  if [[ -f $dir/compose.yaml ]]; then cargs+=(-f "$dir/compose.yaml" --profile '*'); fi
  ((purge)) && down+=(-v)
  act "docker compose ${cargs[*]} ${down[*]}" docker compose "${cargs[@]}" "${down[@]}" ||
    die 1 "docker compose ${down[*]} failed for project $project"
  if ((purge)); then
    if [[ -d $dir ]]; then act "remove $dir" rm -rf -- "$dir" || die 1 "cannot remove $dir"; fi
    say "removed project $project, its data volume(s) and $dir"
    return 0
  fi
  if [[ -d $dir ]]; then
    # NUL-separated, so a name holding a newline is one entry and never splits into secrets.
    while IFS= read -r -d '' e; do
      act "remove $dir/$e" rm -rf -- "${dir:?}/$e" || die 1 "cannot remove $dir/$e"
    done < <(find "$dir" -mindepth 1 -maxdepth 1 ! -name secrets ! -name backups -printf '%f\0')
  fi
  say "kept: the data volume(s) of project $project, $dir/secrets and $dir/backups"
  say "to remove them too, run: install.sh uninstall --purge-data --install-dir $dir --project $project"
}

"cmd_$cmd"

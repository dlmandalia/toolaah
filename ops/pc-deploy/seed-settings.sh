#!/usr/bin/env bash
# Settings seed for a fresh PC-only production DB (CR-206). Writes the six keys
# production core needs before it starts, from an operator seed file kept
# outside git, as ver 1 rows with set_by 'pc-deploy-seed'. A key whose latest
# value already equals the seed is skipped; a differing value is refused.
# The superuser password reaches libpq through a mode-600 temp pgpass.
# See docs/pc-deploy/migrate.md.
# Exit: 0 ok, 1 other error, 2 usage/input, 6 seed refused.
set -euo pipefail

usage() {
  echo "usage: bash ops/pc-deploy/seed-settings.sh --secrets-dir DIR --seed-file FILE [--host H] [--port P]" >&2
  exit 2
}
die() {
  local rc=$1
  shift
  echo "seed-settings: $*" >&2
  exit "$rc"
}

host=127.0.0.1
port=5432
secrets_dir=
seed_file=

while (($#)); do
  case $1 in
    --secrets-dir | --seed-file | --host | --port)
      (($# >= 2)) || usage
      case $1 in
        --secrets-dir) secrets_dir=$2 ;;
        --seed-file) seed_file=$2 ;;
        --host) host=$2 ;;
        --port) port=$2 ;;
      esac
      shift 2
      ;;
    *) usage ;;
  esac
done
[[ -n $secrets_dir && -n $seed_file ]] || usage
[[ -d $secrets_dir ]] || die 2 "secrets dir $secrets_dir not found"
command -v psql > /dev/null || die 2 "psql not found on PATH"
[[ -f $seed_file && -r $seed_file ]] || die 2 "seed file $seed_file missing or unreadable"

f=$secrets_dir/pg_superuser_password
[[ -f $f && -r $f ]] || die 2 "secret file $f missing or unreadable"
password=
IFS= read -r password < "$f" || [[ -n $password ]] || die 2 "secret file $f is empty"
while [[ $password == *$'\r' ]]; do password=${password%$'\r'}; done
[[ $password =~ [^[:space:]] ]] || die 2 "secret file $f has a blank first line"

pg_tmp=$(mktemp -d)
trap 'rm -rf -- "$pg_tmp"' EXIT
trap 'rm -rf -- "$pg_tmp"; exit 130' INT
trap 'rm -rf -- "$pg_tmp"; exit 143' TERM
chmod 700 "$pg_tmp"
# pgpass escaping as in deploy/pg-init/toolaah-pg-init.
esc=${password//\\/\\\\}
esc=${esc//:/\\:}
(umask 077 && printf '*:*:*:postgres:%s\n' "$esc" > "$pg_tmp/pgpass")
password=
esc=

cq() {
  local v=${1//\\/\\\\}
  printf "'%s'" "${v//\'/\\\'}"
}

# psql reads the seed file itself and gets it as one :'seed' literal, parsed
# with ::jsonb in SQL only once pg_input_is_valid says it parses. Each check
# prints one "verdict ..." line (key names only, never values) and stops
# before anything is written. All six keys are written in one transaction.
out=$(psql -X -q -v ON_ERROR_STOP=1 -tA -v seed_file="$seed_file" \
  -d "host=$(cq "$host") port=$(cq "$port") dbname=toolaah user=postgres passfile=$(cq "$pg_tmp/pgpass")" <<'SQL'
\set seed `cat -- :'seed_file'`
SELECT to_regclass('public.schema_migrations') IS NOT NULL
   AND to_regclass('public.setting') IS NOT NULL AS migrated \gset
\if :migrated
\else
\echo verdict not_migrated
\quit
\endif
SELECT pg_input_is_valid(:'seed', 'jsonb') AS is_json \gset
\if :is_json
SELECT jsonb_typeof(:'seed'::jsonb) = 'object' AS is_object \gset
\else
\set is_object f
\endif
\if :is_object
\else
\echo verdict not_object
\quit
\endif
BEGIN;
CREATE TEMP TABLE seed_doc ON COMMIT DROP AS SELECT :'seed'::jsonb AS d;
CREATE TEMP TABLE seed_key ON COMMIT DROP AS
  SELECT * FROM (VALUES (1, 'default_issuer'), (2, 'fr60_delivery_jid'), (3, 'fr60_bullion_jid'),
                        (4, 'do.number.default_format'), (5, 'features.sheet'),
                        (6, 'features.recon_eod')) AS k(ord, key);
LOCK TABLE setting IN SHARE ROW EXCLUSIVE MODE;
SELECT coalesce(
  (SELECT 'missing ' || k.key FROM seed_key k, seed_doc s WHERE NOT s.d ? k.key ORDER BY k.ord LIMIT 1),
  (SELECT 'unknown ' || j.key FROM seed_doc s, jsonb_object_keys(s.d) AS j(key)
    WHERE j.key NOT IN (SELECT key FROM seed_key) ORDER BY j.key LIMIT 1),
  (SELECT 'type ' || k.key FROM seed_key k, seed_doc s, LATERAL (SELECT s.d -> k.key AS v) x
    WHERE NOT CASE
      WHEN k.key = 'default_issuer' THEN
        CASE WHEN jsonb_typeof(x.v) IN ('number', 'string') AND x.v #>> '{}' ~ '^[0-9]{1,19}$'
          THEN (x.v #>> '{}')::numeric BETWEEN 1 AND 9223372036854775807 ELSE false END
      ELSE jsonb_typeof(x.v) = 'string' AND x.v #>> '{}' <> ''
    END ORDER BY k.ord LIMIT 1),
  (SELECT 'conflict ' || k.key FROM seed_key k, seed_doc s,
     LATERAL (SELECT value FROM setting WHERE setting.key = k.key ORDER BY ver DESC LIMIT 1) cur
    WHERE cur.value <> s.d -> k.key ORDER BY k.ord LIMIT 1),
  'ok') AS verdict \gset
\echo verdict :verdict
SELECT :'verdict' = 'ok' AS go \gset
\if :go
SELECT k.key, CASE WHEN EXISTS (SELECT FROM setting WHERE setting.key = k.key) THEN 'unchanged' ELSE 'inserted' END
  FROM seed_key k ORDER BY k.ord;
INSERT INTO setting (key, ver, value, set_by)
  SELECT k.key, 1, s.d -> k.key, 'pc-deploy-seed' FROM seed_key k, seed_doc s
   WHERE NOT EXISTS (SELECT FROM setting WHERE setting.key = k.key);
COMMIT;
\else
ROLLBACK;
\endif
SQL
) || die 1 "seed session failed"

verdict=
inserted=0
unchanged=0
lines=()
while IFS= read -r line; do
  case $line in
    'verdict '*) verdict=${line#verdict } ;;
    *'|inserted') lines+=("seed ${line%|*}: inserted") && inserted=$((inserted + 1)) ;;
    *'|unchanged') lines+=("seed ${line%|*}: unchanged") && unchanged=$((unchanged + 1)) ;;
  esac
done <<< "$out"

case $verdict in
  ok) ;;
  not_migrated) die 6 "schema_migrations or setting is missing in database toolaah; run migrate.sh first" ;;
  not_object) die 6 "seed file $seed_file is not a valid JSON object; nothing written" ;;
  'missing '*) die 6 "seed file lacks required key ${verdict#missing }; nothing written" ;;
  'unknown '*) die 6 "seed file has key ${verdict#unknown } that is not one of the six seed keys; nothing written" ;;
  'type '*) die 6 "seed key ${verdict#type } has the wrong type or an empty value; nothing written" ;;
  'conflict '*) die 6 "setting ${verdict#conflict } already has a different value; change it through the core API; nothing written" ;;
  *) die 1 "unexpected seed session output; nothing written" ;;
esac
printf '%s\n' "${lines[@]}"
echo "seed-settings: done, $inserted inserted, $unchanged unchanged"

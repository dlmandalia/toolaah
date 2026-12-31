# Shared DB runner of the PC-only scripts (CR-214), sourced by ops/pc-deploy/upgrade.sh,
# rollback.sh and db-run.sh. Not run on its own. The caller sets REPO, project, secrets_dir
# (absolute) and me.
#
# db_run SCRIPT ARGS...: runs <repo>/ops/SCRIPT ARGS --host toolaah-postgres
# --port 5432 in a throwaway container made from the image of the running
# toolaah-postgres container of Compose project <project> (found by its Compose
# labels, so no Compose file or pin is needed), on its network, as the calling user.
# The repo and --secrets-dir are mounted read-only at their own paths; MOUNTS
# holds any further -v arguments. Secrets pass only as the folder path. The
# login is postgres with scram-sha-256 from the project subnet, the one
# PC-only pg_hba rule for it in deploy/compose.pc-only.yaml.
MOUNTS=()
db_run() {
  local script=$1 cid image net
  shift
  cid=$(docker ps -q --filter "label=com.docker.compose.project=$project" \
    --filter label=com.docker.compose.service=toolaah-postgres) && [[ -n $cid && $cid != *$'\n'* ]] || {
    echo "${me}: no single running toolaah-postgres container in project $project" >&2
    return 1
  }
  image=$(docker inspect --format '{{.Image}}' "$cid") || return 1
  net=$(docker inspect --format '{{range $k, $v := .NetworkSettings.Networks}}{{$k}} {{end}}' "$cid") || return 1
  net=${net%% *}
  docker run --rm --label "com.docker.compose.project=$project" --network "$net" \
    --user "$(id -u):$(id -g)" --entrypoint bash \
    -v "$REPO:$REPO:ro" -v "$secrets_dir:$secrets_dir:ro" "${MOUNTS[@]}" \
    "$image" "$REPO/ops/$script" "$@" --host toolaah-postgres --port 5432
}

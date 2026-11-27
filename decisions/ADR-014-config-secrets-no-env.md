# ADR-014: Config and secrets with no environment variables
Status: proposed (G3; reviewers Indrajit + Dipen)
Date: 2026-11-27 (IST) · Stage: G3 · Product: toolaah · Decider: Vishwakarma; rule from Dipen 00:29 (ADR-008)

## Context
ADR-008, NFR-13 and NFR-23: no env vars for config or secrets; config in files or DB Settings; secrets in per-site mounted files. Common images expect env vars (postgres `POSTGRES_PASSWORD`, tailscale `TS_AUTHKEY`). gates.md still mentions "per-site .env".

## Decision
- **Compose has no `environment:` or `env_file:`.** CI lint fails on either; G7 checks `docker inspect` for non-base env.
- **Site config:** `site.toml` bind-mounted read-only at `/etc/toolaah/site.toml`; each binary gets `--config /etc/toolaah/site.toml` in Compose `command:`. Schema `contracts/schemas/site.schema.json`; unknown keys fail start-up.
- **Business config:** DB `setting` rows, changed only through the core API, versioned by ledger events.
- **Secrets:** host files `secrets/<name>` (mode 600, never in git or images), mounted via Compose `secrets:` at `/run/secrets/<name>`; site.toml names the path. Logs redact them.
- **Postgres:** own image `toolaah-postgres` = postgres:16 by digest + `toolaah-pg-init` entrypoint that reads the superuser/app/replication password files and runs `initdb` or `pg_basebackup`; `postgresql.conf`/`pg_hba.conf` mounted from `deploy/site/<site>/`.
- **Tailscale** runs as a host service with its own config file, outside Compose. Amendment (Lakshmana 27-Nov IST): v1 is tailnet only; cloudflared is off (ADR-002).
- **CLI auth (Codex, Claude):** credential files mounted as secrets and copied into a tmpfs home at start.

## Consequences
- One Compose file for all sites; a site differs only by `site.toml`, `deploy/site/<site>/` and `secrets/`.
- We maintain one thin postgres wrapper image.
- Moving a host = copy site.toml + secrets, `up` (ADR-008 unchanged).
- Lakshmana should fix the ".env" note in gates.md.
- Rejected: `.env` files; `*_FILE` env indirection (still env); secrets in DB Settings; Docker images of Tailscale/cloudflared needing env keys.

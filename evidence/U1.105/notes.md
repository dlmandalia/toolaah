# U1.105 notes for the doc owner and downstream units

- **Stale doc row:** `03-hld-deploy.md` §1 (line 12) still describes
  `toolaah-backup` as `pg_receivewal` + nightly `pg_dump` on the primary. That
  predates the ADR-008 R2e/R2f amendment and contradicts §3 of the same file.
  This unit follows ADR-008 (pgBackRest on the VPS standby, encrypted, to B2)
  and did not edit the doc. `04-lld/02-shared-files.md` line 26 bans a shared
  `defects.md`, so the mismatch is recorded here for the doc owner.
- **Primary TLS server and images (U1.100 / U2.14):** `backup-standby=y` needs
  a connection to the primary as well as the standby. The config uses
  `pg1-host-type=tls`, so the primary must run a pgBackRest TLS server reachable
  over the tailnet, with a CA, server certificate and the client certificate
  and key named in the site file. pgBackRest must be installed in the standby's
  Postgres image (and on the primary for its TLS server).
- **Standby Postgres settings (U2.15):** the standby needs
  `archive_mode = always` and
  `archive_command = '.../deploy/backup/backup.sh --site <path> archive-push %p'`,
  plus `restore_command = '.../deploy/backup/backup.sh --site <path> archive-get %f "%p"'`.
  Not written here (out of scope).
- **B2 out of band:** the B2 bucket, the application key (key id + key) and
  any lifecycle rules are created out of band, and the three secret files
  (`b2_key_id`, `b2_application_key`, `pgbackrest_cipher_pass`, mode 600) are
  placed under `/run/secrets` by U2.24. Nothing in this unit touches B2.
- **run_dir:** should be a tmpfs (for example `/run/toolaah-backup`) mounted for
  the backup container; the rendered config with secrets stays there because
  the async archive worker reads it after the foreground call returns.

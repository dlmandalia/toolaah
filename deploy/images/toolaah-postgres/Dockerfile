# toolaah-postgres (M33, 03-hld-deploy §1): PostgreSQL 16 plus the toolaah-pg-init
# entrypoint (ADR-014). Also the image of toolaah-backup and of the PC-only one-shot
# toolaah-secrets-init. Build context: repo root.
# The image starts as root (no USER). pg-init (U1.101, CR-214) reads /run/secrets/*,
# gives the data dir to postgres, and runs initdb, pg_basebackup and postgres as the
# postgres user through gosu. Config comes from mounted files and Compose command:,
# never from ENV.
# CR-214: the healthcheck script check-toolaah-postgres.sh (run as postgres through
# gosu, for local peer auth) and the toolaah-secrets-init entrypoint ship here too.
FROM postgres:16.16-trixie@sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a

COPY deploy/pg-init/toolaah-pg-init /usr/local/bin/toolaah-pg-init
COPY deploy/healthchecks/check-toolaah-postgres.sh /usr/local/bin/check-toolaah-postgres.sh
COPY ops/pc-deploy/secrets-init/toolaah-secrets-init /usr/local/bin/toolaah-secrets-init
RUN chmod 0755 /usr/local/bin/toolaah-pg-init /usr/local/bin/check-toolaah-postgres.sh \
      /usr/local/bin/toolaah-secrets-init

ENTRYPOINT ["/usr/local/bin/toolaah-pg-init"]

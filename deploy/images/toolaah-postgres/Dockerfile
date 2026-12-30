# toolaah-postgres (M33, 03-hld-deploy §1): PostgreSQL 16 plus the toolaah-pg-init
# entrypoint (ADR-014). Also the image of toolaah-backup. Build context: repo root.
# pg-init (U1.101) reads /run/secrets/*, runs initdb or pg_basebackup and drops
# to the postgres user, as the base image entrypoint does. Config comes from
# mounted files and Compose command:, never from ENV.
FROM postgres:16.16-trixie@sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a

COPY deploy/pg-init/toolaah-pg-init /usr/local/bin/toolaah-pg-init
RUN chmod 0755 /usr/local/bin/toolaah-pg-init

ENTRYPOINT ["/usr/local/bin/toolaah-pg-init"]

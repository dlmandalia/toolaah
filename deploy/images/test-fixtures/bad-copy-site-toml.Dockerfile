# COPY of site config
FROM postgres:16.16-trixie@sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a
COPY deploy/site/pc/site.toml /etc/toolaah/site.toml
USER 1000

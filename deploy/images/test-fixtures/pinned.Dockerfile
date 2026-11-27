# Every external reference pinned; flags, stage names, indexes and scratch.
FROM --platform=linux/amd64 postgres:16.16-trixie@sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a AS build
RUN true
from postgres:16.16-trixie@sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a as Second
COPY --from=build /etc/hostname /tmp/a
COPY --chown=1:1 --from=0 /etc/hostname /tmp/b
COPY --from=second /etc/hostname /tmp/c
COPY --from=postgres:16.16-trixie@sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a /etc/hostname /tmp/d
FROM scratch
COPY --from=build /etc/hostname /hostname

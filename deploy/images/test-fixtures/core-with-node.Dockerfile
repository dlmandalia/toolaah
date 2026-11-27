# A "core" image whose final stage carries Node: AT-NFR-5-a must catch it.
FROM postgres:16.16-trixie@sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a AS build
RUN true
FROM postgres:16.16-trixie@sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a
RUN apt-get install -y nodejs=20.19.2+dfsg-1
USER 65532:65532

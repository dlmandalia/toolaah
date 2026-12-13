# toolaah-wa-bridge:test (CR-124, 03-hld-test.md §2): the prod build, which runs
# `npm run build` and so keeps dist/fake (the CR-123 test listener and fake
# clock). The entry point is src/main.ts (dist/main.js, CR-126), started with
# `--role test`; port 8080 and /var/lib/toolaah/waqueue are its defaults. Build
# context: repo root. /var/lib/toolaah/waqueue is owned by node so the waqueue_t
# volume is writable. No ENV; config via flags and mounts.
FROM node:26.13.1-trixie-slim@sha256:abe7e5a82b61a8ef67b315b85497c9e65173387ccf2f4a029248184b8e020be5 AS build

WORKDIR /src
COPY toolaah-wa-bridge/package.json toolaah-wa-bridge/package-lock.json ./
RUN npm ci
COPY toolaah-wa-bridge/ ./
RUN npm run build && npm prune --omit=dev

FROM node:26.13.1-trixie-slim@sha256:abe7e5a82b61a8ef67b315b85497c9e65173387ccf2f4a029248184b8e020be5

RUN install -d -o node -g node /var/lib/toolaah/waqueue

WORKDIR /app
COPY --from=build --chown=node:node /src/package.json ./
COPY --from=build --chown=node:node /src/node_modules node_modules
COPY --from=build --chown=node:node /src/dist dist

USER node
ENTRYPOINT ["node", "/app/dist/main.js"]
CMD ["--role", "test"]

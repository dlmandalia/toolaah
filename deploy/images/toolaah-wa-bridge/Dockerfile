# toolaah-wa-bridge (M33, 03-hld-deploy §1): Node LTS. Build context: repo root;
# sources from toolaah-wa-bridge/ (package.json, package-lock.json, npm run build:prod
# to dist/prod.js; the test-only dist/main.js and dist/fake are not shipped, #798).
# No ENV; config is the [wa] table of site.toml (Compose command: --config) and the
# core_bridge_token secret at /run/secrets (PC-only: the bridge-secrets volume).
# CR-214: /var/lib/toolaah/waqueue is created owned by node, so a fresh waqueue volume
# is writable by node; the healthcheck script check-toolaah-wa-bridge.sh and the curl
# it needs (/usr/bin/curl, pinned) are installed.
FROM node:26.13.1-trixie-slim@sha256:abe7e5a82b61a8ef67b315b85497c9e65173387ccf2f4a029248184b8e020be5 AS build

WORKDIR /src
COPY toolaah-wa-bridge/package.json toolaah-wa-bridge/package-lock.json ./
RUN npm ci
COPY toolaah-wa-bridge/ ./
RUN npm run build:prod && npm prune --omit=dev

FROM node:26.13.1-trixie-slim@sha256:abe7e5a82b61a8ef67b315b85497c9e65173387ccf2f4a029248184b8e020be5

RUN apt-get update \
 && apt-get install -y --no-install-recommends curl=8.14.1-2+deb13u7 \
 && rm -rf /var/lib/apt/lists/* \
 && mkdir -p /var/lib/toolaah/waqueue \
 && chown node:node /var/lib/toolaah/waqueue

WORKDIR /app
COPY --from=build --chown=node:node /src/package.json ./
COPY --from=build --chown=node:node /src/node_modules node_modules
COPY --from=build --chown=node:node /src/dist dist
COPY deploy/healthchecks/check-toolaah-wa-bridge.sh /usr/local/bin/check-toolaah-wa-bridge.sh
RUN chmod 0755 /usr/local/bin/check-toolaah-wa-bridge.sh

USER node
ENTRYPOINT ["node", "/app/dist/prod.js"]

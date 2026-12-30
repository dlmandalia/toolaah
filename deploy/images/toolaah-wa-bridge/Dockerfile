# toolaah-wa-bridge (M33, 03-hld-deploy §1): Node LTS. Build context: repo root;
# sources from toolaah-wa-bridge/ (package.json, package-lock.json, npm run build:prod
# to dist/prod.js; the test-only dist/main.js and dist/fake are not shipped, #798).
# No ENV; config is the [wa] table of site.toml (Compose command: --config) and the
# mounted core_bridge_token secret.
FROM node:26.13.1-trixie-slim@sha256:abe7e5a82b61a8ef67b315b85497c9e65173387ccf2f4a029248184b8e020be5 AS build

WORKDIR /src
COPY toolaah-wa-bridge/package.json toolaah-wa-bridge/package-lock.json ./
RUN npm ci
COPY toolaah-wa-bridge/ ./
RUN npm run build:prod && npm prune --omit=dev

FROM node:26.13.1-trixie-slim@sha256:abe7e5a82b61a8ef67b315b85497c9e65173387ccf2f4a029248184b8e020be5

WORKDIR /app
COPY --from=build --chown=node:node /src/package.json ./
COPY --from=build --chown=node:node /src/node_modules node_modules
COPY --from=build --chown=node:node /src/dist dist

USER node
ENTRYPOINT ["node", "/app/dist/prod.js"]

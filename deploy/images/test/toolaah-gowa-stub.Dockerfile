# toolaah-gowa-stub:test (CR-124, 03-hld-test.md §2): the GOWA stub on the pinned
# Node 26 base. Build context: repo root. No npm install: the package uses Node
# built-ins only. Flags come from Compose command:.
FROM node:26.13.1-trixie-slim@sha256:abe7e5a82b61a8ef67b315b85497c9e65173387ccf2f4a029248184b8e020be5

WORKDIR /app
COPY toolaah-gowa-stub/package.json ./
COPY toolaah-gowa-stub/src ./src
COPY toolaah-gowa-stub/fixtures ./fixtures

USER node
ENTRYPOINT ["node", "/app/src/cli.js"]

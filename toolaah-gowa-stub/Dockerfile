# Test-only image (03-hld-test.md §2): docker build -t toolaah-gowa-stub:test toolaah-gowa-stub
# No npm install: the package uses Node built-ins only.
FROM node:22-alpine
WORKDIR /app
COPY package.json ./
COPY src ./src
COPY fixtures ./fixtures
USER node
EXPOSE 8080
ENTRYPOINT ["node", "src/cli.js"]
CMD ["--port", "8080"]

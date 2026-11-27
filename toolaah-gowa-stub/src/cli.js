#!/usr/bin/env node
// CLI entry: node src/cli.js [--port <n>] [--bridge-url <url>]. Config by flags only (ADR-014).
import { startServer } from './server.js';

function fail(message) {
  process.stderr.write(`toolaah-gowa-stub: ${message}\n`);
  process.exit(2);
}

function parseArgs(argv) {
  const opts = { port: 8080, bridgeUrl: undefined };
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    if (flag !== '--port' && flag !== '--bridge-url') fail(`unknown argument ${flag}`);
    const value = argv[i + 1];
    if (value === undefined) fail(`${flag} needs a value`);
    i += 1;
    if (flag === '--port') {
      if (!/^\d+$/.test(value) || Number(value) > 65535) fail(`--port must be 0-65535, got ${value}`);
      opts.port = Number(value);
    } else {
      if (!URL.canParse(value)) fail(`--bridge-url is not a valid URL: ${value}`);
      opts.bridgeUrl = value;
    }
  }
  return opts;
}

const opts = parseArgs(process.argv.slice(2));
const stub = await startServer({ port: opts.port, host: '0.0.0.0', bridgeUrl: opts.bridgeUrl });
process.stdout.write(`toolaah-gowa-stub listening on 0.0.0.0:${stub.port} bridge=${opts.bridgeUrl ?? '(none)'}\n`);
for (const sig of ['SIGINT', 'SIGTERM']) process.on(sig, () => stub.close().then(() => process.exit(0)));

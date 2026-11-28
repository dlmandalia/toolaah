#!/usr/bin/env node
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..");
const require = createRequire(import.meta.url);
let vitestBin;
try {
  vitestBin = require.resolve("vitest/vitest.mjs", { paths: [root] });
} catch {
  vitestBin = join(root, "node_modules", "vitest", "vitest.mjs");
}
const out = [];
const args = process.argv.slice(2);
for (let i = 0; i < args.length; i++) {
  const a = args[i];
  if (a === "--test-name-pattern" || a === "--testNamePattern") {
    out.push("--testNamePattern", args[++i] ?? "");
  } else if (a.startsWith("--test-name-pattern=")) {
    out.push("--testNamePattern", a.split("=", 2)[1]);
  } else {
    out.push(a);
  }
}
const child = spawn(process.execPath, [vitestBin, "run", ...out], {
  cwd: root,
  stdio: "inherit",
});
child.on("exit", (code) => process.exit(code ?? 1));

// CR-224: runs the Overview parser (toolaah-ui/src/screens/overview/parse.ts, Node 22 type
// stripping) on every captured responses/<name>-status.json + <name>-pending.json pair.
// Core must not emit manual_receipts_paise: the script fails if a captured desk item has it.
// Until #1021 drops the field from the parser, "0" is added to a copy of the desk item, in the
// parser input only. Exits non-zero on any failure; prints one OK line per pair.
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..");
const { parsePage, parseOverview } = await import(
  pathToFileURL(join(root, "toolaah-ui/src/screens/overview/parse.ts")).href
);

const dir = join(here, "responses");
const names = readdirSync(dir)
  .filter((f) => f.endsWith("-status.json"))
  .map((f) => f.slice(0, -"-status.json".length))
  .sort();

let failed = 0;
const fail = (msg) => {
  console.log(`FAIL ${msg}`);
  failed += 1;
};

if (names.length === 0) fail("no captured response pairs in responses/");

for (const name of names) {
  const read = (kind) => JSON.parse(readFileSync(join(dir, `${name}-${kind}.json`), "utf8"));
  let status;
  let pending;
  try {
    status = parsePage(read("status"));
    pending = parsePage(read("pending"));
  } catch (e) {
    fail(`${name}: ${e.message}`);
    continue;
  }
  if (!status.ok) { fail(`${name} status: ${status.error.reason}`); continue; }
  if (!pending.ok) { fail(`${name} pending: ${pending.error.reason}`); continue; }
  const desks = status.page.items.filter((i) => i && i.kind === "desk");
  if (desks.some((d) => Object.hasOwn(d, "manual_receipts_paise"))) {
    fail(`${name}: core emitted manual_receipts_paise on the desk item`);
    continue;
  }
  // Transitional (#1021): the parser still requires the field; add it to the parser input only.
  const statusInput = status.page.items.map((i) =>
    i && i.kind === "desk" ? { ...i, manual_receipts_paise: "0" } : i,
  );
  const result = parseOverview(statusInput, pending.page.items);
  if (!result.ok) { fail(`${name}: parseOverview: ${result.error.reason}`); continue; }
  const o = result.overview;
  console.log(
    `OK ${name}: gold ${o.gold.remaining_nominal} ${o.gold.unit_code}, ` +
      `silver ${o.silver.remaining_nominal} ${o.silver.unit_code}, ` +
      `desk ${o.desk.sales_count}/${o.desk.purchases_count}/${o.desk.awaiting_receipt_count}, ` +
      `attention [${o.attention.map((a) => a.kind).join(", ")}]`,
  );
}

process.exit(failed === 0 ? 0 : 1);

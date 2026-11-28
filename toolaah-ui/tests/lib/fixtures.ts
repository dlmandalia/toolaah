import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { CommodityDescriptor } from "../../src/lib";

const HERE = dirname(fileURLToPath(import.meta.url));

/** Repo root, resolved from this file (toolaah-ui/tests/lib/). */
export const REPO_ROOT = join(HERE, "..", "..", "..");

/** Source folder of the helpers under test. */
export const LIB_DIR = join(HERE, "..", "..", "src", "lib");

/** Reads a repo file as UTF-8. */
export function readRepoFile(rel: string): string {
  return readFileSync(join(REPO_ROOT, rel), "utf8");
}

/** Every source file in src/lib with its text. */
export function libSources(): { file: string; text: string }[] {
  return readdirSync(LIB_DIR)
    .filter((f) => f.endsWith(".ts"))
    .map((f) => ({ file: f, text: readFileSync(join(LIB_DIR, f), "utf8") }));
}

/** Seed row from contracts/sql/0001_unit_commodity.sql plus a 1 kg rate basis. */
export const silver: CommodityDescriptor = {
  code: "silver",
  name: "Silver",
  base_unit: "kg",
  display_dp: 4,
  rate_basis: { value: "10000", unit_code: "kg" },
};

/** Seed row from contracts/sql/0001_unit_commodity.sql plus a 10 g rate basis. */
export const gold: CommodityDescriptor = {
  code: "gold",
  name: "Gold",
  base_unit: "g",
  display_dp: null,
  rate_basis: { value: "100000", unit_code: "g" },
};

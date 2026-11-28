import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { vi } from "vitest";

export const SRC_DIRS = [
  join(import.meta.dirname, "../../src/shell"),
  join(import.meta.dirname, "../../src/components"),
];

export const NAV_LABELS = [
  "Overview",
  "Today",
  "Gold Ledger",
  "Silver Ledger",
  "Delivery Dashboard",
  "Reference Rate Pending",
  "Received & Due",
  "Stock",
  "Contacts",
  "Activity history",
  "Settings",
];

// Expected #title and #subtitle per nav label, from the prototype's go(p).
const OTHER = "Operational records and linked history";
export const HEADINGS: Record<string, [string, string]> = {
  Overview: ["Overview", "Open positions and work that needs your attention"],
  Today: ["Today", "Activity by business date"],
  "Gold Ledger": ["Gold Ledger", OTHER],
  "Silver Ledger": ["Silver Ledger", "Nominal trades and separate customer / supplier weight accounts"],
  "Delivery Dashboard": ["Deliveries", "Selected quantities stay pending until receipt is confirmed"],
  "Reference Rate Pending": ["Reference Rate Pending", OTHER],
  "Received & Due": ["Received & Due", "Manual entries with dated balances; no automatic money ledger"],
  Stock: ["Stock", "Review incoming bars before making stock available"],
  Contacts: ["Contacts", OTHER],
  "Activity history": ["Activity history", OTHER],
  Settings: ["Settings", OTHER],
};

/** All .ts/.tsx/.css sources under src/shell and src/components, path -> text. */
export function sources(exts = [".ts", ".tsx", ".css"]): Map<string, string> {
  const out = new Map<string, string>();
  const walk = (dir: string) => {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) walk(p);
      else if (exts.some((e) => p.endsWith(e))) out.set(p, readFileSync(p, "utf8"));
    }
  };
  SRC_DIRS.forEach(walk);
  return out;
}

/** Spies on every network primitive; total() is the number of calls seen. */
export function networkSpy() {
  const fetchSpy = vi.fn();
  const ctorSpy = vi.fn();
  vi.stubGlobal("fetch", fetchSpy);
  vi.stubGlobal("EventSource", ctorSpy);
  vi.stubGlobal("WebSocket", ctorSpy);
  const open = vi.spyOn(XMLHttpRequest.prototype, "open");
  const send = vi.spyOn(XMLHttpRequest.prototype, "send");
  const beacon = vi.fn();
  Object.defineProperty(navigator, "sendBeacon", { value: beacon, configurable: true });
  return {
    total: () =>
      fetchSpy.mock.calls.length +
      ctorSpy.mock.calls.length +
      open.mock.calls.length +
      send.mock.calls.length +
      beacon.mock.calls.length,
    restore: () => {
      vi.unstubAllGlobals();
      vi.restoreAllMocks();
    },
  };
}

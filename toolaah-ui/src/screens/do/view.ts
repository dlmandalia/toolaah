/** The DO view the screen is handed, its one parser, and pure helpers over it. The server works everything out. */
import { formatMoney } from "../../lib/money";
import { isId, isObj, type DoError } from "./errors";
import type { Id } from "./port";
import { parseWarning, type DoWarningView } from "./warning";

export type { DoWarningView } from "./warning";

export const CHECK_IDS = [
  "price_fixed",
  "invoice_linked",
  "invoice_bars_match",
  "invoice_totals_match",
  "collector_matches",
  "one_issuer",
  "one_company",
  "one_logistics",
] as const;
export type CheckId = (typeof CHECK_IDS)[number];

export const CHECK_LABELS: Record<CheckId, string> = {
  price_fixed: "Price fixed",
  invoice_linked: "Invoice no. linked",
  invoice_bars_match: "Invoice bars match allotted",
  invoice_totals_match: "Invoice totals match allotted",
  collector_matches: "Collector matches",
  one_issuer: "One issuer",
  one_company: "One counterparty company",
  one_logistics: "One logistics firm",
};

export const PACK_PARTS = ["DO", "PACKING_LIST", "AUTHORITY_LETTER", "COLLECTOR_ID"] as const;
export type PackPart = (typeof PACK_PARTS)[number];

export const PART_LABELS: Record<PackPart, string> = {
  DO: "DO",
  PACKING_LIST: "Packing list",
  AUTHORITY_LETTER: "Authority letter",
  COLLECTOR_ID: "Collector ID",
};

export const VERSION_STATES = ["DRAFT", "ISSUED", "SUPERSEDED", "SENT"] as const;
export type VersionState = (typeof VERSION_STATES)[number];

export const STATE_LABELS: Record<VersionState, string> = {
  DRAFT: "Draft",
  ISSUED: "Issued",
  SUPERSEDED: "Superseded",
  SENT: "Sent",
};

export interface DoCheck {
  id: CheckId;
  pass: boolean;
  reason?: string;
}

export interface DoVersion {
  doc_id: Id;
  version: number;
  number: string;
  state: VersionState;
  sha256: string;
  burned: boolean;
}

export interface DoPackPart {
  part: PackPart;
  present: boolean;
  doc_id?: Id;
  version?: number;
}

export interface DoView {
  do_id: Id | null;
  do_number: string | null;
  invoice_no: string | null;
  vault_id: Id;
  trades: { trade_id: Id; rate: string }[];
  collector: { name: string; aadhaar_last4: string };
  /** One per check id, in CHECK_IDS order. */
  checks: DoCheck[];
  versions: DoVersion[];
  /** One per part, in PACK_PARTS order. */
  pack: DoPackPart[];
  /**
   * The server's compute-on-read result: `DoService::checks` for the DO's trades at read time
   * (ADR-027; CR-107), never stored. Null (or absent in the input) means no warning.
   */
  warning: DoWarningView | null;
}

export type ParseResult = { ok: true; view: DoView } | { ok: false; error: Extract<DoError, { kind: "VIEW_SHAPE" }> };

class Shape extends Error {}

function fail(message: string): never {
  throw new Shape(message);
}

function obj(v: unknown, at: string): Record<string, unknown> {
  return isObj(v) ? v : fail(`${at} is not an object`);
}

function list(v: unknown, at: string): unknown[] {
  return Array.isArray(v) ? v : fail(`${at} is not a list`);
}

function id(v: unknown, at: string): Id {
  return isId(v) ? v : fail(`${at} is not an id`);
}

function str(v: unknown, at: string): string {
  return typeof v === "string" ? v : fail(`${at} is not text`);
}

function bool(v: unknown, at: string): boolean {
  return typeof v === "boolean" ? v : fail(`${at} is not true/false`);
}

function version(v: unknown, at: string): number {
  return typeof v === "number" && Number.isSafeInteger(v) && v >= 1 ? v : fail(`${at} is not a version`);
}

function oneOf<T extends string>(values: readonly T[], v: unknown, at: string): T {
  return values.find((x) => x === v) ?? fail(`${at} is not one of ${values.join(", ")}`);
}

/** Checks a list of `{key: ...}` items has exactly one of each key, and returns them in `keys` order. */
function exactlyOne<K extends string, T extends Record<string, unknown>>(items: T[], keys: readonly K[], field: string, at: string): T[] {
  if (items.length !== keys.length) fail(`${at} must have exactly ${keys.length} entries`);
  return keys.map((k) => {
    const found = items.filter((item) => item[field] === k);
    return found.length === 1 ? found[0] : fail(`${at} must have exactly one ${k}`);
  });
}

function nullableText(v: unknown, at: string): string | null {
  return v === null ? null : str(v, at);
}

function parse(input: unknown): DoView {
  const v = obj(input, "view");
  const collector = obj(v.collector, "collector");
  const trades = list(v.trades, "trades").map((t, i) => {
    const o = obj(t, `trades[${i}]`);
    return { trade_id: id(o.trade_id, `trades[${i}].trade_id`), rate: str(o.rate, `trades[${i}].rate`) };
  });
  if (trades.length === 0) fail("trades is empty");

  const checks = list(v.checks, "checks").map((c, i) => obj(c, `checks[${i}]`));
  const packs = list(v.pack, "pack").map((p, i) => obj(p, `pack[${i}]`));
  const invoice = nullableText(v.invoice_no, "invoice_no");

  return {
    do_id: v.do_id === null ? null : id(v.do_id, "do_id"),
    do_number: nullableText(v.do_number, "do_number"),
    invoice_no: invoice === "" ? null : invoice,
    vault_id: id(v.vault_id, "vault_id"),
    trades,
    collector: {
      name: str(collector.name, "collector.name"),
      aadhaar_last4: str(collector.aadhaar, "collector.aadhaar").replace(/\D/g, "").slice(-4),
    },
    checks: exactlyOne(checks, CHECK_IDS, "id", "checks").map((c, i) => ({
      id: CHECK_IDS[i],
      pass: bool(c.pass, `checks.${CHECK_IDS[i]}.pass`),
      ...(c.reason === undefined ? {} : { reason: str(c.reason, `checks.${CHECK_IDS[i]}.reason`) }),
    })),
    versions: list(v.versions, "versions").map((x, i) => {
      const o = obj(x, `versions[${i}]`);
      const sha = str(o.sha256, `versions[${i}].sha256`);
      if (!/^[0-9a-f]{64}$/.test(sha)) fail(`versions[${i}].sha256 is not 64 lowercase hex chars`);
      return {
        doc_id: id(o.doc_id, `versions[${i}].doc_id`),
        version: version(o.version, `versions[${i}].version`),
        number: str(o.number, `versions[${i}].number`),
        state: oneOf(VERSION_STATES, o.state, `versions[${i}].state`),
        sha256: sha,
        burned: bool(o.burned, `versions[${i}].burned`),
      };
    }),
    pack: exactlyOne(packs, PACK_PARTS, "part", "pack").map((p, i) => ({
      part: PACK_PARTS[i],
      present: bool(p.present, `pack.${PACK_PARTS[i]}.present`),
      ...(p.doc_id === undefined ? {} : { doc_id: id(p.doc_id, `pack.${PACK_PARTS[i]}.doc_id`) }),
      ...(p.version === undefined ? {} : { version: version(p.version, `pack.${PACK_PARTS[i]}.version`) }),
    })),
    warning: v.warning === undefined || v.warning === null ? null : (parseWarning(v.warning) ?? fail("warning is not a DO warning")),
  };
}

/** Parses the handed-in DO view. Never throws: any shape problem gives a VIEW_SHAPE error. */
export function parseDoView(input: unknown): ParseResult {
  try {
    return { ok: true, view: parse(input) };
  } catch (e) {
    const message = e instanceof Shape ? e.message : "view could not be read";
    return { ok: false, error: { kind: "VIEW_SHAPE", message } };
  }
}

/** Each reason the DO is blocked, as shown to the user. Empty when nothing blocks it. */
export function blockCauses(view: DoView): string[] {
  return [
    ...view.checks.filter((c) => !c.pass).map((c) => CHECK_LABELS[c.id]),
    ...(view.invoice_no === null ? ["No invoice no."] : []),
    ...view.pack.filter((p) => !p.present).map((p) => `missing ${PART_LABELS[p.part]}`),
  ];
}

/** The on-screen text of a non-blocking warning (CR-107). The difference is exact (BigInt). */
export function warningText(warning: DoWarningView): string {
  if (warning.name === "rate_missing") return "Amount not checked: rate missing";
  const diff = BigInt(warning.invoice_net_paise) - BigInt(warning.allotted_paise);
  return `Invoice amount differs by ${formatMoney((diff < 0n ? -diff : diff).toString())}`;
}

/** Versions newest first. */
export function sortedVersions(view: DoView): DoVersion[] {
  return [...view.versions].sort((a, b) => b.version - a.version);
}

/** The highest version that is ISSUED or SENT, or null. */
export function currentVersion(view: DoView): number | null {
  const live = view.versions.filter((v) => v.state === "ISSUED" || v.state === "SENT").map((v) => v.version);
  return live.length === 0 ? null : Math.max(...live);
}

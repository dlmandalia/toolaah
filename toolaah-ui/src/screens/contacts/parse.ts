/**
 * Contacts read (CR-221): the `GET /v1/status` items of kind `party`, in API order; other kinds are skipped.
 * Each item carries the generated `Party` fields, the party's WhatsApp numbers and how the prototype's
 * Contacts page shows it. Field map: toolaah-ui/README.md.
 */
import { isRecord, isText, itemsOf, type Parsed, type Rec } from "../desk/parse";
import type { ContactCompany, ContactParty, ContactRow, NumberLabel } from "./client";

const isId = (v: unknown): v is number => typeof v === "number" && Number.isSafeInteger(v);
const texts = (v: unknown): v is string[] => Array.isArray(v) && v.every(isText);

function row(raw: unknown, at: string): ContactRow | string {
  if (!isRecord(raw)) return `${at} is not an object`;
  for (const f of ["label", "address", "purpose"] as const) if (!isText(raw[f])) return `${at}.${f} is not a string`;
  if (raw.badge !== undefined && !isText(raw.badge)) return `${at}.badge is not a string`;
  const out: ContactRow = { label: raw.label as string, address: raw.address as string, purpose: raw.purpose as string };
  if (raw.badge !== undefined) out.badge = raw.badge as string;
  return out;
}

function company(raw: unknown, at: string): ContactCompany | string {
  if (!isRecord(raw)) return `${at} is not an object`;
  for (const f of ["legal_name", "relationship", "note"] as const) if (!isText(raw[f])) return `${at}.${f} is not a string`;
  if (typeof raw.open !== "boolean") return `${at}.open is not a boolean`;
  if (!Array.isArray(raw.rows)) return `${at}.rows is not a list`;
  const rows: ContactRow[] = [];
  for (const [i, r] of raw.rows.entries()) {
    const v = row(r, `${at}.rows[${i}]`);
    if (typeof v === "string") return v;
    rows.push(v);
  }
  return {
    legal_name: raw.legal_name as string,
    relationship: raw.relationship as string,
    note: raw.note as string,
    open: raw.open,
    rows,
  };
}

function label(raw: unknown, at: string): NumberLabel | string {
  if (!isRecord(raw)) return `${at} is not an object`;
  for (const f of ["wa_number", "label", "purpose"] as const) if (!isText(raw[f])) return `${at}.${f} is not a string`;
  return { wa_number: raw.wa_number as string, label: raw.label as string, purpose: raw.purpose as string };
}

function party(raw: Rec, at: string): ContactParty | string {
  for (const f of ["id", "version", "legal_entity_id"] as const) if (!isId(raw[f])) return `${at}.${f} is not an integer`;
  for (const f of ["code", "display_name"] as const) if (!isText(raw[f])) return `${at}.${f} is not a string`;
  if (raw.tds_rate_bp !== undefined && !isId(raw.tds_rate_bp)) return `${at}.tds_rate_bp is not an integer`;
  const roles = raw.roles;
  if (roles !== undefined && !(Array.isArray(roles) && roles.every((r) => r === "client" || r === "supplier"))) {
    return `${at}.roles is not a list of client / supplier`;
  }
  if (!texts(raw.numbers)) return `${at}.numbers is not a list of strings`;
  if (typeof raw.is_nickname !== "boolean") return `${at}.is_nickname is not a boolean`;
  if (raw.note !== undefined && !isText(raw.note)) return `${at}.note is not a string`;
  if (!Array.isArray(raw.companies)) return `${at}.companies is not a list`;
  if (!Array.isArray(raw.number_labels)) return `${at}.number_labels is not a list`;
  const companies: ContactCompany[] = [];
  for (const [i, c] of raw.companies.entries()) {
    const v = company(c, `${at}.companies[${i}]`);
    if (typeof v === "string") return v;
    companies.push(v);
  }
  const labels: NumberLabel[] = [];
  for (const [i, l] of raw.number_labels.entries()) {
    const v = label(l, `${at}.number_labels[${i}]`);
    if (typeof v === "string") return v;
    labels.push(v);
  }
  const out: ContactParty = {
    id: raw.id as number,
    version: raw.version as number,
    code: raw.code as string,
    display_name: raw.display_name as string,
    legal_entity_id: raw.legal_entity_id as number,
    numbers: raw.numbers,
    view: {
      is_nickname: raw.is_nickname,
      companies,
      number_labels: labels,
      ...(raw.note === undefined ? {} : { note: raw.note as string }),
    },
  };
  if (raw.tds_rate_bp !== undefined) out.tds_rate_bp = raw.tds_rate_bp as number;
  if (roles !== undefined) out.roles = roles as ("client" | "supplier")[];
  return out;
}

/** Every Contacts party from the `GET /status` items. Pure; never throws. */
export function parseContacts(statusItems: unknown[]): Parsed<ContactParty[]> {
  return itemsOf(statusItems, "status", "party", party);
}

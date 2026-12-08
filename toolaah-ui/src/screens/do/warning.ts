/** The one parser for a non-blocking DO check `warning` (paths/do.yaml; CR-087, CR-107), used by the view and the write answer. */
import { checkI64, parseI64 } from "../../lib/money";
import type { Money } from "../../lib/types";

/** `allotted_paise` is present exactly for `invoice_amount_mismatch`; `rate_missing` has no allotted amount. */
export type DoWarningView =
  | { name: "invoice_amount_mismatch"; invoice_net_paise: Money; allotted_paise: Money }
  | { name: "rate_missing"; invoice_net_paise: Money };

/** A safe integer or an i64 integer string, as a paise string; null otherwise. */
function paise(v: unknown): Money | null {
  const s = typeof v === "number" && Number.isSafeInteger(v) ? String(v) : typeof v === "string" ? v : null;
  if (s === null) return null;
  try {
    parseI64(s);
    return s;
  } catch {
    return null;
  }
}

/** Parses `{name, invoice_net_paise, allotted_paise?}`. Null for any shape problem, including an unknown name. */
export function parseWarning(v: unknown): DoWarningView | null {
  if (typeof v !== "object" || v === null || Array.isArray(v)) return null;
  const o = v as Record<string, unknown>;
  const net = paise(o.invoice_net_paise);
  if (net === null) return null;
  if (o.name === "rate_missing") return o.allotted_paise === undefined ? { name: "rate_missing", invoice_net_paise: net } : null;
  if (o.name !== "invoice_amount_mismatch") return null;
  const allotted = paise(o.allotted_paise);
  if (allotted === null) return null;
  try {
    // The difference must itself be an i64 so its text can always be formatted.
    checkI64(BigInt(net) - BigInt(allotted));
    checkI64(BigInt(allotted) - BigInt(net));
  } catch {
    return null;
  }
  return { name: "invoice_amount_mismatch", invoice_net_paise: net, allotted_paise: allotted };
}

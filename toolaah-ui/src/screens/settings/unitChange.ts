/**
 * Unit-change events (FR-96). Provisional names taken from U1.6's settings store: a confirmed unit
 * change is a `setting.set` event on the `unit.default` setting, with before/after `{value, version}`.
 * Parsing is tolerant; U2.07 confirms the final names.
 */
export const UNIT_CHANGE_EVENT = {
  object_type: "setting",
  action: "setting.set",
  object_id: "unit.default",
} as const;

export type UnitChangeRow =
  | { complete: true; key: string; oldUnit: string; newUnit: string; who: string; when: string }
  | { complete: false; key: string };

function record(v: unknown): Record<string, unknown> | null {
  return typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
}

function text(v: unknown): string | null {
  return typeof v === "string" && v.trim() !== "" ? v : null;
}

/** `before`/`after` may arrive as an object, a JSON string or a bare unit string. */
function unitOf(v: unknown): string | null {
  let value = v;
  if (typeof value === "string") {
    try {
      value = JSON.parse(value);
    } catch {
      return text(value);
    }
  }
  const obj = record(value);
  return obj ? text(obj.value) : text(value);
}

export function isUnitChange(item: unknown): boolean {
  const e = record(item);
  if (!e) return false;
  return (
    e.object_type === UNIT_CHANGE_EVENT.object_type &&
    e.action === UNIT_CHANGE_EVENT.action &&
    String(e.object_id) === UNIT_CHANGE_EVENT.object_id
  );
}

function sortTime(e: Record<string, unknown> | null): number {
  const t = typeof e?.at === "string" ? Date.parse(e.at) : NaN;
  return Number.isNaN(t) ? -Infinity : t;
}

/** Unit-change rows, newest first; an event missing a field becomes an incomplete row. */
export function unitChangeRows(items: unknown[]): UnitChangeRow[] {
  return items
    .filter(isUnitChange)
    .map((item, i) => ({ e: record(item), i }))
    .sort((a, b) => sortTime(b.e) - sortTime(a.e) || b.i - a.i)
    .map(({ e, i }): UnitChangeRow => {
      const key = String(e?.seq ?? `row-${i}`);
      const oldUnit = unitOf(e?.before);
      const newUnit = unitOf(e?.after);
      const who = text(e?.actor);
      const when = text(e?.at);
      if (oldUnit && newUnit && who && when) {
        return { complete: true, key, oldUnit, newUnit, who, when };
      }
      return { complete: false, key };
    });
}

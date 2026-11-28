import type { DashboardRow } from "./parse";

export type FyTotalRow = {
  party_id: string;
  party_name: string;
  fy: string;
  commodity_code: string;
  unit_code: string;
  net_qty_e4: string;
  net_value: string;
};

export type DisplayRow = { kind: "month"; row: DashboardRow } | { kind: "fy-total"; row: FyTotalRow };

const pad2 = (n: number) => String(n % 100).padStart(2, "0");

function fyStart(period: string): number {
  const year = Number(period.slice(0, 4));
  return Number(period.slice(5, 7)) >= 4 ? year : year - 1;
}

/** April-to-March FY label: `2026-04`..`2027-03` -> `FY 26-27`. */
export function fyOf(period: string): string {
  const start = fyStart(period);
  return `FY ${pad2(start)}-${pad2(start + 1)}`;
}

type Group = { commodity_code: string; unit_code: string; qty: bigint; value: bigint };
type FyBucket = { start: number; months: DashboardRow[]; groups: Map<string, Group> };
type PartyBucket = { party_id: string; party_name: string; fys: Map<string, FyBucket> };

/**
 * Month rows plus one BigInt total per party, FY and (commodity, unit).
 * Parties by first appearance, FYs ascending, months in API order, then totals.
 */
export function buildDisplayRows(rows: DashboardRow[]): DisplayRow[] {
  const parties = new Map<string, PartyBucket>();
  for (const row of rows) {
    let party = parties.get(row.party_id);
    if (!party) {
      party = { party_id: row.party_id, party_name: row.party_name, fys: new Map() };
      parties.set(row.party_id, party);
    }
    const fy = fyOf(row.period);
    let bucket = party.fys.get(fy);
    if (!bucket) {
      bucket = { start: fyStart(row.period), months: [], groups: new Map() };
      party.fys.set(fy, bucket);
    }
    bucket.months.push(row);
    const key = JSON.stringify([row.commodity_code, row.unit_code]);
    let group = bucket.groups.get(key);
    if (!group) {
      group = { commodity_code: row.commodity_code, unit_code: row.unit_code, qty: 0n, value: 0n };
      bucket.groups.set(key, group);
    }
    group.qty += BigInt(row.net_qty_e4);
    group.value += BigInt(row.net_value);
  }

  const out: DisplayRow[] = [];
  for (const party of parties.values()) {
    const fys = [...party.fys.entries()].sort(([, a], [, b]) => a.start - b.start);
    for (const [fy, bucket] of fys) {
      for (const row of bucket.months) out.push({ kind: "month", row });
      for (const g of bucket.groups.values()) {
        out.push({
          kind: "fy-total",
          row: {
            party_id: party.party_id,
            party_name: party.party_name,
            fy,
            commodity_code: g.commodity_code,
            unit_code: g.unit_code,
            net_qty_e4: g.qty.toString(),
            net_value: g.value.toString(),
          },
        });
      }
    }
  }
  return out;
}

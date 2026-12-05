import { vi } from "vitest";
import type { ApiError, LoadNote, LoadNotes, Note, NotesResult } from "../../src/screens/notes";

/** The 14 FR-127 labels of the note view, in order. */
export const LABELS = [
  "Date",
  "Type",
  "Party",
  "Booking serial",
  "Reason",
  "Qty",
  "Booked MCX",
  "Sq-off MCX",
  "Diff/kg",
  "Amount",
  "Direction",
  "Source",
  "Note no.",
  "Status",
] as const;

/** 35 kg at diff 1013/kg: the 35,455 receivable, a DN the party pays (04-lld/05-delta-v027-notes.md §3). */
export const DN: Note = {
  id: 41,
  issuer_id: 2,
  fy: "2026-27",
  settlement_id: 9,
  version: 1,
  supersedes_note_id: null,
  reverses_note_id: null,
  note_date: "2026-11-27",
  type: "DN",
  party_id: 17,
  booking_serial: 1042,
  reason: "Qty cut 35 kg",
  qty: "350000",
  booked_mcx_paise: "15275200",
  sqoff_mcx_paise: "15273900",
  diff_paise_per_kg: "101300",
  amount_rupee: "35455",
  direction: "RECEIVABLE",
  source: "wa",
  note_number: "12",
  status: "ISSUED",
};

/** "We pay" (diff < 0): a CN of Rs 35,455. */
export const CN: Note = {
  ...DN,
  id: 42,
  settlement_id: 10,
  type: "CN",
  reason: "Qty cut 35 kg, we pay",
  booked_mcx_paise: "15273900",
  sqoff_mcx_paise: "15275200",
  diff_paise_per_kg: "-101300",
  amount_rupee: "-35455",
  direction: "PAYABLE",
  source: "ui",
  note_number: "5",
};

export function ok<T>(body: T): NotesResult<T> {
  return { kind: "ok", status: 200, body, etag: null, replay: false };
}

export function problem(status: number, title: string): ApiError {
  return {
    kind: "problem",
    status,
    problem: { type: "about:blank", title, status, code: "NOT_FOUND", code_num: 1003, trace_id: "t-1" },
  };
}

export function listLoader(notes: Note[]) {
  return vi.fn<LoadNotes>(async () => ok(notes));
}

export function noteLoader(note: Note) {
  return vi.fn<LoadNote>(async () => ok(note));
}

/** The `<dd>` that follows the `<dt>` with this label. */
export function valueOf(container: HTMLElement, label: string): string {
  const dt = Array.from(container.querySelectorAll("dt")).find((d) => d.textContent === label);
  if (!dt) throw new Error(`no label ${label}`);
  const dd = dt.nextElementSibling;
  if (!dd || dd.tagName !== "DD") throw new Error(`no value for ${label}`);
  return dd.textContent ?? "";
}

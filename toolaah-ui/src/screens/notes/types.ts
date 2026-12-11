/**
 * The note type and loader signatures of the notes screens. `src/api/gen` has no notes schema yet (the
 * `paths/notes.yaml` `$ref` lands with M00 CR-027), so `Note` copies the note schema of
 * `contracts/openapi/paths/notes.yaml` (U2.28) field for field.
 */
import type { ApiError, ApiOk } from "../../api/client";

export type { ApiError } from "../../api/client";

/** One CN/DN note as `GET /v1/notes` and `GET /v1/notes/{id}` return it. Money and qty are strings. */
export interface Note {
  id: number;
  issuer_id: number;
  fy: string;
  settlement_id: number | null;
  version: number;
  supersedes_note_id: number | null;
  reverses_note_id: number | null;
  note_date: string;
  type: "CN" | "DN";
  party_id: number;
  booking_serial: number;
  reason: string | null;
  qty: string;
  booked_mcx_paise: string;
  sqoff_mcx_paise: string;
  diff_paise_per_kg: string;
  /** Signed whole rupees. */
  amount_rupee: string;
  direction: "RECEIVABLE" | "PAYABLE";
  source: "wa" | "ui" | "system";
  /** Display number, `n` for rev 0 and `n-Rk` for rev k; null on a CANCELLED row. */
  note_number: string | null;
  status: "ISSUED" | "SUPERSEDED" | "CANCELLED";
}

/** The `GET /v1/notes` query. A filter left empty is absent. */
export interface NotesFilter {
  type?: "CN" | "DN";
  issuer?: string;
  fy?: string;
}

/** A loader's answer: the client's 2xx, or its typed error. */
export type NotesResult<T> = ApiOk<T> | ApiError;

/** Reads the notes that match `filter`. */
export type LoadNotes = (filter: NotesFilter) => Promise<NotesResult<Note[]>>;

/** Reads one note by id. */
export type LoadNote = (id: number) => Promise<NotesResult<Note>>;

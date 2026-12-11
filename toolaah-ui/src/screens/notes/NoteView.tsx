/** Note view (U2.36, FR-127): the 14 fields of one CN/DN note and its total. No tax line (FR-129). Read-only. */
import { useEffect, useState } from "react";
import { Badge, Notice } from "../../components";
import { loadNote as defaultLoadNote } from "./api";
import { badgeVariant, errorText, rupees, shown } from "./format";
import type { ApiError, LoadNote, Note } from "./types";

export interface NoteViewProps {
  /** The note's id. */
  id: number;
  /** Reads one note; defaults to `GET /v1/notes/{id}` through the UI API client. */
  loadNote?: LoadNote;
}

type State = { kind: "loading" } | { kind: "ok"; note: Note } | { kind: "error"; error: ApiError };

export function NoteView({ id, loadNote = defaultLoadNote }: NoteViewProps) {
  const [state, setState] = useState<State>({ kind: "loading" });

  useEffect(() => {
    let live = true;
    setState({ kind: "loading" });
    loadNote(id).then((result) => {
      if (!live) return;
      setState(result.kind === "ok" ? { kind: "ok", note: result.body } : { kind: "error", error: result });
    });
    return () => {
      live = false;
    };
  }, [loadNote, id]);

  if (state.kind === "loading") return <p className="muted">Loading…</p>;
  if (state.kind === "error") return <Notice>{errorText(state.error)}</Notice>;

  const note = state.note;
  const amount = rupees(note.amount_rupee);
  return (
    <article className="panel">
      <h2>
        {note.type} {shown(note.note_number)}
      </h2>
      <dl>
        <dt>Date</dt>
        <dd>{note.note_date}</dd>
        <dt>Type</dt>
        <dd>{note.type}</dd>
        <dt>Party</dt>
        <dd>{note.party_id}</dd>
        <dt>Booking serial</dt>
        <dd>{note.booking_serial}</dd>
        <dt>Reason</dt>
        <dd>{shown(note.reason)}</dd>
        <dt>Qty</dt>
        <dd>{note.qty}</dd>
        <dt>Booked MCX</dt>
        <dd>{note.booked_mcx_paise}</dd>
        <dt>Sq-off MCX</dt>
        <dd>{note.sqoff_mcx_paise}</dd>
        <dt>Diff/kg</dt>
        <dd>{note.diff_paise_per_kg}</dd>
        <dt>Amount</dt>
        <dd>{amount}</dd>
        <dt>Direction</dt>
        <dd>{note.direction}</dd>
        <dt>Source</dt>
        <dd>{note.source}</dd>
        <dt>Note no.</dt>
        <dd>{shown(note.note_number)}</dd>
        <dt>Status</dt>
        <dd>
          <Badge variant={badgeVariant(note.status)}>{note.status}</Badge>
        </dd>
        <dt>Total</dt>
        <dd>{amount}</dd>
      </dl>
    </article>
  );
}

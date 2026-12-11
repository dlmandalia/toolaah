/** Notes list (U2.36, FR-127): CN/DN notes filtered by type, issuer and FY. Read-only. */
import { useEffect, useState } from "react";
import { Badge, Notice, Panel } from "../../components";
import { loadNotes as defaultLoadNotes } from "./api";
import { badgeVariant, errorText, rupees, shown } from "./format";
import type { ApiError, LoadNotes, Note, NotesFilter } from "./types";

export interface NotesListProps {
  /** Called with a note's id when its row is chosen (click, or Enter on the focused row). */
  onOpen: (id: number) => void;
  /** Reads the notes for a filter; defaults to `GET /v1/notes` through the UI API client. */
  loadNotes?: LoadNotes;
}

type State = { kind: "loading" } | { kind: "ok"; notes: Note[] } | { kind: "error"; error: ApiError };

export function NotesList({ onOpen, loadNotes = defaultLoadNotes }: NotesListProps) {
  const [type, setType] = useState("");
  const [issuer, setIssuer] = useState("");
  const [fy, setFy] = useState("");
  const [state, setState] = useState<State>({ kind: "loading" });

  useEffect(() => {
    const filter: NotesFilter = {};
    if (type === "CN" || type === "DN") filter.type = type;
    if (issuer.trim() !== "") filter.issuer = issuer.trim();
    if (fy.trim() !== "") filter.fy = fy.trim();
    let live = true;
    setState({ kind: "loading" });
    loadNotes(filter).then((result) => {
      if (!live) return;
      setState(result.kind === "ok" ? { kind: "ok", notes: result.body } : { kind: "error", error: result });
    });
    return () => {
      live = false;
    };
  }, [loadNotes, type, issuer, fy]);

  return (
    <section>
      <div className="actions">
        <label>
          Type
          <select value={type} onChange={(e) => setType(e.target.value)}>
            <option value="">All</option>
            <option value="CN">CN</option>
            <option value="DN">DN</option>
          </select>
        </label>
        <label>
          Issuer
          <input value={issuer} onChange={(e) => setIssuer(e.target.value)} />
        </label>
        <label>
          FY
          <input value={fy} onChange={(e) => setFy(e.target.value)} />
        </label>
      </div>
      {state.kind === "loading" && <p className="muted">Loading…</p>}
      {state.kind === "error" && <Notice>{errorText(state.error)}</Notice>}
      {state.kind === "ok" && state.notes.length === 0 && <Panel>No notes.</Panel>}
      {state.kind === "ok" && state.notes.length > 0 && (
        <article className="panel">
          <table>
            <thead>
              <tr>
                <th>Note no.</th>
                <th>Date</th>
                <th>Type</th>
                <th>Party</th>
                <th>Amount</th>
                <th>Direction</th>
                <th>Status</th>
              </tr>
            </thead>
            <tbody>
              {state.notes.map((note) => (
                <tr
                  key={note.id}
                  tabIndex={0}
                  onClick={() => onOpen(note.id)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") onOpen(note.id);
                  }}
                >
                  <td>{shown(note.note_number)}</td>
                  <td>{note.note_date}</td>
                  <td>{note.type}</td>
                  <td>{note.party_id}</td>
                  <td>{rupees(note.amount_rupee)}</td>
                  <td>{note.direction}</td>
                  <td>
                    <Badge variant={badgeVariant(note.status)}>{note.status}</Badge>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </article>
      )}
    </section>
  );
}

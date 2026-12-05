/**
 * CN/DN notes screens (U2.36, FR-127, FR-129). Read-only; mount them inside the shell's `section#content`.
 *
 * - {@link NotesList}: the notes list with type, issuer and FY filters. Props: `onOpen(id)`, optional `loadNotes`.
 * - {@link NoteView}: one note's 14 fields and its total. Props: `id`, optional `loadNote`.
 *
 * Without an injected loader each screen reads through the UI API client (`src/api/client.ts`).
 */
export { NotesList, type NotesListProps } from "./NotesList";
export { NoteView, type NoteViewProps } from "./NoteView";
export { loadNote, loadNotes } from "./api";
export type { ApiError, LoadNote, LoadNotes, Note, NotesFilter, NotesResult } from "./types";

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { NotesList, NoteView } from "../../src/screens/notes";
import { CN, DN, listLoader, noteLoader, valueOf } from "./fixtures";

afterEach(cleanup);

const TAX = /gst|tds/i;

describe("AT-FR-129-a", () => {
  for (const note of [CN, DN]) {
    it(`AT-FR-129-a: a ${note.type} of Rs 35,455 has no tax line and its total is the amount`, async () => {
      const { container } = render(<NoteView id={note.id} loadNote={noteLoader(note)} />);
      await screen.findByText("Total");
      expect(container.textContent).not.toMatch(TAX);
      const total = valueOf(container, "Total");
      expect(total).toContain("35,455");
      expect(total).toBe(valueOf(container, "Amount"));
      cleanup();

      const list = render(<NotesList onOpen={() => {}} loadNotes={listLoader([note])} />);
      await screen.findByText(note.note_number!);
      expect(list.container.textContent).not.toMatch(TAX);
      expect(list.container.textContent).toContain("35,455");
    });
  }
});

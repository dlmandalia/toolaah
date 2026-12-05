import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { NotesList, NoteView } from "../../src/screens/notes";
import { DN, LABELS, listLoader, noteLoader, valueOf } from "./fixtures";

afterEach(cleanup);

describe("AT-FR-127-a", () => {
  it("AT-FR-127-a: a 35,455 receivable is a DN with all 14 fields and the API's note no.", async () => {
    const loadNote = noteLoader(DN);
    const { container } = render(<NoteView id={DN.id} loadNote={loadNote} />);
    await screen.findByText("Total");
    expect(loadNote).toHaveBeenCalledWith(DN.id);

    for (const label of LABELS) expect(valueOf(container, label).trim()).not.toBe("");
    expect(valueOf(container, "Type")).toBe("DN");
    expect(valueOf(container, "Note no.")).toBe("12");
    expect(valueOf(container, "Amount")).toBe("35,455");
    expect(valueOf(container, "Direction")).toBe("RECEIVABLE");
    expect(valueOf(container, "Status")).toBe("ISSUED");
  });

  it("AT-FR-127-a: the list shows the DN row and choosing it opens that note", async () => {
    const onOpen = vi.fn();
    render(<NotesList onOpen={onOpen} loadNotes={listLoader([DN])} />);
    const cell = await screen.findByText("12");
    const row = cell.closest("tr")!;
    expect(row.textContent).toContain("DN");
    expect(row.textContent).toContain("35,455");

    fireEvent.click(row);
    expect(onOpen).toHaveBeenCalledWith(DN.id);
    fireEvent.keyDown(row, { key: "Enter" });
    expect(onOpen).toHaveBeenCalledTimes(2);
    expect(onOpen).toHaveBeenLastCalledWith(DN.id);
  });
});

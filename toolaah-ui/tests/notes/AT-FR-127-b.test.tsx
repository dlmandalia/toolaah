import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { NoteView } from "../../src/screens/notes";
import { CN, LABELS, noteLoader, valueOf } from "./fixtures";

afterEach(cleanup);

describe("AT-FR-127-b", () => {
  it("AT-FR-127-b: we pay (diff < 0) is a CN with all 14 fields and the API's note no.", async () => {
    const { container } = render(<NoteView id={CN.id} loadNote={noteLoader(CN)} />);
    await screen.findByText("Total");

    for (const label of LABELS) expect(valueOf(container, label).trim()).not.toBe("");
    expect(valueOf(container, "Type")).toBe("CN");
    expect(valueOf(container, "Diff/kg")).toBe("-101300");
    expect(valueOf(container, "Direction")).toBe("PAYABLE");
    expect(valueOf(container, "Note no.")).toBe("5");
  });
});

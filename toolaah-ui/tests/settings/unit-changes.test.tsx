import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { UNIT_CHANGE_EVENT, UnitChangesPanel } from "../../src/screens/settings";
import { makeDb } from "./fixtures";
import { createMockPort } from "./mockPort";

describe("AT-FR-96-a", () => {
  it("renders old/new unit, who and when newest first, marks incomplete events, and has no controls", async () => {
    const mock = createMockPort(makeDb());
    render(<UnitChangesPanel port={mock.port} />);

    const table = await screen.findByRole("table", { name: "Unit change list" });
    const rows = within(table)
      .getAllByRole("row")
      .slice(1)
      .map((tr) => Array.from(tr.querySelectorAll("td")).map((td) => td.textContent ?? ""));
    expect(rows).toEqual([
      ["incomplete record"],
      ["tola", "kg", "+919800000002", "2026-11-25T08:30:00Z"],
      ["gram", "tola", "+919800000001", "2026-11-20T10:00:00Z"],
    ]);

    expect(mock.of("listEvents")[0].args[0]).toMatchObject({ object_type: UNIT_CHANGE_EVENT.object_type });
    const panel = screen.getByRole("article", { name: "Unit changes" });
    expect(panel.querySelectorAll("input, button, select, textarea, [contenteditable]")).toHaveLength(0);
  });
});

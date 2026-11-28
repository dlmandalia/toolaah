import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { TemplatesPanel } from "../../src/screens/settings";
import { ISSUERS, VAULT_AHMEDABAD, VAULT_GIFT_CITY, makeDb } from "./fixtures";
import { createMockPort } from "./mockPort";

function rows(table: HTMLElement): string[][] {
  return within(table)
    .getAllByRole("row")
    .slice(1)
    .map((tr) => Array.from(tr.querySelectorAll("td")).map((td) => td.textContent ?? ""));
}

describe("AT-FR-119-a", () => {
  it("shows vault and issuer names, adds a new DO version with one create and no other write", async () => {
    const db = makeDb({
      vaults: [{ ...VAULT_AHMEDABAD }, { ...VAULT_GIFT_CITY }],
      templates: [
        { id: 12, version: 2, kind: "DO", vault_id: 1, issuer_id: 7 },
        { id: 13, version: 1, kind: "PROFORMA", vault_id: 2, issuer_id: 8 },
      ],
    });
    const mock = createMockPort(db);
    render(<TemplatesPanel port={mock.port} />);

    const table = await screen.findByRole("table", { name: "Template list" });
    expect(rows(table)).toEqual([
      ["DO", VAULT_AHMEDABAD.name, ISSUERS[0].legal_co, "v2"],
      ["PROFORMA", VAULT_GIFT_CITY.name, ISSUERS[1].legal_co, "v1"],
    ]);

    fireEvent.change(screen.getByLabelText("Kind"), { target: { value: "DO" } });
    fireEvent.change(screen.getByLabelText("Vault"), { target: { value: "1" } });
    fireEvent.change(screen.getByLabelText("Issuer"), { target: { value: "7" } });
    fireEvent.click(screen.getByRole("button", { name: "Add template version" }));

    await waitFor(() => expect(rows(screen.getByRole("table", { name: "Template list" }))).toHaveLength(3));
    expect(rows(screen.getByRole("table", { name: "Template list" }))[2]).toEqual([
      "DO",
      VAULT_AHMEDABAD.name,
      ISSUERS[0].legal_co,
      "v3",
    ]);
    const creates = mock.of("createTemplate");
    expect(creates).toHaveLength(1);
    expect(creates[0].args[0]).toEqual({ kind: "DO", vault_id: 1, issuer_id: 7 });
    const others = mock.calls.filter((c) => !c.op.startsWith("list") && c.op !== "createTemplate");
    expect(others).toEqual([]);
    expect(screen.queryByRole("button", { name: /delete|remove|overwrite|hide/i })).toBeNull();
  });

  it("shows 'any' for a template without vault or issuer", async () => {
    const mock = createMockPort(makeDb({ templates: [{ id: 20, version: 1, kind: "ALLOTMENT" }] }));
    render(<TemplatesPanel port={mock.port} />);
    const table = await screen.findByRole("table", { name: "Template list" });
    expect(rows(table)).toEqual([["ALLOTMENT", "any", "any", "v1"]]);
  });
});

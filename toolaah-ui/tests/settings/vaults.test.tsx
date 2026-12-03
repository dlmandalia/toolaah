import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { VaultsPanel, type WriteHeaders } from "../../src/screens/settings";
import { VAULT_AHMEDABAD, VAULT_GIFT_CITY, makeDb } from "./fixtures";
import { createMockPort } from "./mockPort";

function rowFor(table: HTMLElement, name: string): string[] {
  const row = within(table).getByText(name).closest("tr");
  if (!row) throw new Error(`no row for ${name}`);
  return Array.from(row.querySelectorAll("td")).map((td) => td.textContent ?? "");
}

describe("AT-FR-122-a", () => {
  it("adds a vault with one createVault call and lists both vaults with their DO template version", async () => {
    const mock = createMockPort(makeDb());
    render(<VaultsPanel port={mock.port} />);

    const table = await screen.findByRole("table", { name: "Vault list" });
    expect(rowFor(table, VAULT_AHMEDABAD.name)).toEqual([VAULT_AHMEDABAD.name, "active", "v3", "v2"]);

    fireEvent.change(screen.getByLabelText("Vault name"), { target: { value: VAULT_GIFT_CITY.name } });
    fireEvent.click(screen.getByLabelText("Active"));
    fireEvent.click(screen.getByRole("button", { name: "Add vault" }));

    expect(await screen.findByText(VAULT_GIFT_CITY.name)).toBeTruthy();
    const creates = mock.of("createVault");
    expect(creates).toHaveLength(1);
    const [body, headers] = creates[0].args as [unknown, WriteHeaders];
    expect(body).toEqual({ name: VAULT_GIFT_CITY.name, active: false });
    expect(headers["Idempotency-Key"]).toBeTruthy();
    expect(headers["X-Source"]).toBe("ui");
    expect(mock.writes()).toHaveLength(1);

    const reloaded = screen.getByRole("table", { name: "Vault list" });
    expect(rowFor(reloaded, VAULT_AHMEDABAD.name)).toEqual([VAULT_AHMEDABAD.name, "active", "v3", "v2"]);
    expect(rowFor(reloaded, VAULT_GIFT_CITY.name)).toEqual([VAULT_GIFT_CITY.name, "inactive", "v1", "no template"]);
  });

  it("refuses a blank or whitespace name on screen with zero calls", async () => {
    const mock = createMockPort(makeDb());
    render(<VaultsPanel port={mock.port} />);
    await screen.findByRole("table", { name: "Vault list" });

    fireEvent.click(screen.getByRole("button", { name: "Add vault" }));
    expect(screen.getByRole("alert").textContent).toBe("Enter a vault name.");
    fireEvent.change(screen.getByLabelText("Vault name"), { target: { value: "   " } });
    fireEvent.click(screen.getByRole("button", { name: "Add vault" }));
    expect(screen.getByRole("alert").textContent).toBe("Enter a vault name.");
    expect(mock.writes()).toHaveLength(0);
  });
});

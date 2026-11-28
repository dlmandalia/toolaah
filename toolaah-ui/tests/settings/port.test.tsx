import { render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { AI_JOBS, SettingsScreen } from "../../src/screens/settings";
import { VAULT_AHMEDABAD, makeDb } from "./fixtures";
import { createMockPort } from "./mockPort";

describe("settings_implements_port_against_mock", () => {
  it("renders all four panels in order from the mock port without touching fetch", async () => {
    const fetchSpy = vi.fn(() => {
      throw new Error("fetch must not be called by the settings screen");
    });
    vi.stubGlobal("fetch", fetchSpy);
    vi.stubGlobal("XMLHttpRequest", function () {
      throw new Error("XMLHttpRequest must not be used by the settings screen");
    });
    const mock = createMockPort(makeDb());
    const { container } = render(<SettingsScreen port={mock.port} />);

    for (const job of AI_JOBS) {
      expect(await screen.findByRole("region", { name: `ai.chain.${job}` })).toBeTruthy();
    }
    await screen.findByRole("table", { name: "Vault list" });
    await screen.findByRole("table", { name: "Template list" });
    await screen.findByRole("table", { name: "Unit change list" });
    expect(within(screen.getByRole("article", { name: "Vaults" })).getByText(VAULT_AHMEDABAD.name)).toBeTruthy();

    const panels = Array.from(container.querySelectorAll("article.panel"));
    expect(panels.map((p) => p.querySelector("h2")?.textContent)).toEqual([
      "AI order",
      "Vaults",
      "Templates",
      "Unit changes",
    ]);
    for (const p of panels) expect(p.querySelector(".help, .notice")).not.toBeNull();
    expect(container.querySelectorAll(".formgrid").length).toBeGreaterThanOrEqual(3);
    expect(container.querySelectorAll(".actions").length).toBeGreaterThanOrEqual(3);
    expect(fetchSpy).not.toHaveBeenCalled();
    expect(new Set(mock.calls.map((c) => c.op))).toEqual(
      new Set(["getSetting", "listVaults", "listTemplates", "listIssuers", "listEvents"]),
    );
  });
});

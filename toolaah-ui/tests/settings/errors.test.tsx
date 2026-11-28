import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import {
  AiOrderPanel,
  VaultsPanel,
  type PatchHeaders,
  type PortResult,
  type SettingSaved,
} from "../../src/screens/settings";
import { CHAIN_V4, makeDb } from "./fixtures";
import { createMockPort, fail, problem } from "./mockPort";

const KEY = "ai.chain.wa_intent";

const CASES: Array<{ name: string; result: PortResult<never>; message: RegExp; retry: boolean }> = [
  { name: "VERSION_STALE", result: problem(409, "VERSION_STALE"), message: /someone else changed/i, retry: false },
  { name: "VALIDATION", result: problem(422, "VALIDATION"), message: /did not accept/i, retry: false },
  { name: "BUSY", result: problem(503, "BUSY"), message: /busy/i, retry: true },
  { name: "DEADLINE", result: problem(504, "DEADLINE"), message: /too long/i, retry: true },
  { name: "INTERNAL", result: problem(500, "INTERNAL"), message: /internal error/i, retry: true },
  { name: "IN_PROGRESS", result: fail(202, { state: "IN_PROGRESS" }), message: /still being processed/i, retry: true },
];

async function reorderAndSave() {
  const section = await screen.findByRole("region", { name: KEY });
  fireEvent.click(within(section).getByRole("button", { name: `Move ${CHAIN_V4[1].provider} up` }));
  fireEvent.click(within(section).getByRole("button", { name: "Save order" }));
  return section;
}

function order(section: HTMLElement, label: string): string[] {
  return within(within(section).getByRole("list", { name: label }))
    .getAllByRole("listitem")
    .map((li) => li.textContent ?? "");
}

describe("settings_errors_typed_zero_writes", () => {
  for (const c of CASES) {
    it(`${c.name}: typed message, no raw JSON, only the one failing write`, async () => {
      const db = makeDb();
      const mock = createMockPort(db, {
        patchSetting: async () => {
          if (c.name === "VERSION_STALE") db.settings[KEY] = { version: 5, value: CHAIN_V4.slice().reverse() };
          return c.result;
        },
      });
      render(<AiOrderPanel port={mock.port} />);
      const section = await reorderAndSave();

      const alert = await within(section).findByRole("alert");
      expect(alert.textContent).toMatch(c.message);
      expect(document.body.textContent).not.toMatch(/trace-raw-json-marker|code_num|urn:toolaah|[{}]/);
      expect(mock.writes()).toHaveLength(1);
      expect(Boolean(within(section).queryByRole("button", { name: "Retry" }))).toBe(c.retry);

      if (c.name === "VERSION_STALE") {
        await waitFor(() => expect(within(section).getByText("Version 5")).toBeTruthy());
        expect(mock.of("getSetting").filter((x) => x.args[0] === KEY)).toHaveLength(2);
        expect(order(section, `${KEY} order`)[0]).toContain(CHAIN_V4[1].provider);
        expect(order(section, `${KEY} order`)[1]).toContain(CHAIN_V4[0].provider);
        expect(order(section, `${KEY} current saved order`)[0]).toContain(CHAIN_V4[2].provider);
      } else {
        expect(within(section).getByText("Version 4")).toBeTruthy();
      }
      expect(mock.writes()).toHaveLength(1);
    });
  }

  it("VALIDATION on a form keeps the input beside the message", async () => {
    const mock = createMockPort(makeDb(), { createVault: async () => problem(422, "VALIDATION") });
    render(<VaultsPanel port={mock.port} />);
    await screen.findByRole("table", { name: "Vault list" });
    fireEvent.change(screen.getByLabelText("Vault name"), { target: { value: "New vault" } });
    fireEvent.click(screen.getByRole("button", { name: "Add vault" }));

    const form = screen.getByRole("form", { name: "Add vault" });
    expect((await within(form).findByRole("alert")).textContent).toMatch(/did not accept/i);
    expect((screen.getByLabelText("Vault name") as HTMLInputElement).value).toBe("New vault");
    expect(mock.writes()).toHaveLength(1);
  });

  it("a retry after BUSY reuses the first Idempotency-Key", async () => {
    let n = 0;
    const mock = createMockPort(makeDb(), {
      patchSetting: async (key, body) => {
        n += 1;
        if (n === 1) return problem(503, "BUSY");
        return { ok: true, status: 200, data: { key, version: 5, value: body.value } } as PortResult<SettingSaved>;
      },
    });
    render(<AiOrderPanel port={mock.port} />);
    const section = await reorderAndSave();
    fireEvent.click(await within(section).findByRole("button", { name: "Retry" }));

    expect(await within(section).findByText("Version 5")).toBeTruthy();
    const keys = mock.of("patchSetting").map((c) => (c.args[2] as PatchHeaders)["Idempotency-Key"]);
    expect(keys).toHaveLength(2);
    expect(keys[1]).toBe(keys[0]);
  });

  it("a pending save disables the button and a second click records no second write", async () => {
    let release: (r: PortResult<SettingSaved>) => void = () => {};
    const mock = createMockPort(makeDb(), {
      patchSetting: () => new Promise((resolve) => (release = resolve)),
    });
    render(<AiOrderPanel port={mock.port} />);
    const section = await reorderAndSave();

    const button = within(section).getByRole("button", { name: "Saving…" }) as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    fireEvent.click(button);
    expect(mock.writes()).toHaveLength(1);

    release({ ok: true, status: 200, data: { key: KEY, version: 5, value: CHAIN_V4 } });
    expect(await within(section).findByText("Version 5")).toBeTruthy();
    expect(mock.writes()).toHaveLength(1);
  });
});

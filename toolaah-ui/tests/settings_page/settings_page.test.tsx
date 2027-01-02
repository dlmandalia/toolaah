import { cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { parseBusinessSettings, SettingsPageScreen } from "../../src/screens/settings_page";
import { STATUS_ITEMS } from "../desk/fixtures";
import { canonical, content, mockPort, onePage, PROBLEM_500, renderDesk } from "../desk/harness";
import { API_KEY_CREATED_DIALOG, REVOKE_DIALOG, SETTINGS, SETTINGS_KEY_ACTIVE } from "../desk/prototype";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const screens = { settings: SettingsPageScreen };
const modal = (c: HTMLElement) => c.ownerDocument.querySelector("dialog#modal") as HTMLDialogElement;
const modalBody = (c: HTMLElement) => c.ownerDocument.querySelector("#modalBody") as HTMLElement;
const toast = (c: HTMLElement) => c.ownerDocument.querySelector("#toast") as HTMLElement;
const button = (c: HTMLElement, name: string) => within(content(c)).getByRole("button", { name }) as HTMLButtonElement;

describe("Settings page (CR-222; the U1.93 SettingsScreen stays unmounted)", () => {
  it("renders the prototype's Settings markup from the business_settings item", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "settings");
    await screen.findByText("Business settings · SCR-23");
    expect(canonical(content(container))).toBe(canonical(SETTINGS));
    expect(container.querySelector("input[type=password]")).toBeNull();
  });

  it("Preview settings change and Account access settings show the prototype's toasts", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "settings");
    fireEvent.click(await screen.findByRole("button", { name: "Preview settings change" }));
    expect(toast(container).textContent).toBe("Demo settings only; production changes are versioned and audited.");
    fireEvent.click(button(container, "Account access settings"));
    expect(toast(container).textContent).toBe("Production requires reauthentication for password and API credential changes.");
  });

  it("Exit demo / reset reloads the page, like the prototype", async () => {
    const reload = vi.fn();
    vi.spyOn(window, "location", "get").mockReturnValue({ ...window.location, reload } as Location);
    const { port } = mockPort();
    renderDesk(screens, port, "settings");
    fireEvent.click(await screen.findByRole("button", { name: "Exit demo / reset" }));
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("Create demo API key: fixed text dialog, Create disabled and Revoke enabled after Close; nothing stored", async () => {
    const storage = vi.spyOn(Storage.prototype, "setItem");
    const { port, calls } = mockPort();
    const { container } = renderDesk(screens, port, "settings");
    fireEvent.click(await screen.findByRole("button", { name: "Create demo API key" }));
    expect(modal(container).open).toBe(true);
    expect(canonical(modalBody(container))).toBe(canonical(API_KEY_CREATED_DIALOG));
    expect(modalBody(container).querySelector("code")?.textContent).toBe("DEMO-ONLY-KEY-NOT-VALID");
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Close" }));
    expect(modal(container).open).toBe(false);
    expect(canonical(content(container))).toBe(canonical(SETTINGS_KEY_ACTIVE));
    expect(button(container, "Create demo API key").disabled).toBe(true);
    expect(button(container, "Revoke demo API key").disabled).toBe(false);
    expect(storage).not.toHaveBeenCalled();
    expect(document.cookie).toBe("");
    expect(calls.every((c) => ["status", "pending", "events"].includes(c.key))).toBe(true);
  });

  it("Revoke demo API key opens its dialog; Confirm toasts and clears the key", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "settings");
    fireEvent.click(await screen.findByRole("button", { name: "Create demo API key" }));
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Close" }));
    fireEvent.click(button(container, "Revoke demo API key"));
    expect(canonical(modalBody(container))).toBe(canonical(REVOKE_DIALOG));
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Confirm demo revocation" }));
    expect(toast(container).textContent).toBe("Illustrative key revoked. No real key changed.");
    expect(modal(container).open).toBe(false);
    expect(canonical(content(container))).toBe(canonical(SETTINGS));
  });

  it("the key flag survives a page switch (session state above the Shell)", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "settings");
    fireEvent.click(await screen.findByRole("button", { name: "Create demo API key" }));
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Close" }));
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: "Overview" }));
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: "Settings" }));
    await screen.findByText("Illustrative client key · Active");
  });

  it("parseBusinessSettings accepts one item and rejects bad shapes without throwing", () => {
    const ok = parseBusinessSettings(STATUS_ITEMS);
    expect(ok.ok && ok.value).toEqual({ timezone: "Asia/Kolkata", gst_percent: "3", tds_percent: "0.1", effective_date: "2026-11-07" });
    const item = STATUS_ITEMS.find((i) => i.kind === "business_settings") as Record<string, unknown>;
    expect(parseBusinessSettings([]).ok).toBe(false);
    expect(parseBusinessSettings([item, item]).ok).toBe(false);
    expect(parseBusinessSettings([{ ...item, timezone: "" }]).ok).toBe(false);
    expect(parseBusinessSettings([{ ...item, gst_percent: 3 }]).ok).toBe(false);
    expect(parseBusinessSettings([{ ...item, effective_date: "07/11/2026" }]).ok).toBe(false);
  });

  it("a read error or a bad shape shows the alert", async () => {
    const { port } = mockPort(() => ({ status: 500, body: PROBLEM_500 }));
    renderDesk(screens, port, "settings");
    expect((await screen.findByRole("alert")).textContent).toContain("The settings could not be loaded (INTERNAL).");
    cleanup();
    const bad = mockPort((key, req) =>
      key === "status" ? { status: 200, body: { items: [], next_cursor: null } } : onePage(key, req),
    );
    renderDesk(screens, bad.port, "settings");
    expect((await screen.findByRole("alert")).textContent).toContain("not in the expected shape");
  });
});

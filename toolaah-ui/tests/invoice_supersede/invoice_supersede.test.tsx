import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { InvoiceSupersedeScreen } from "../../src/screens/invoice_supersede";
import { CONFIRMED, PROMPT, mockClient, refused, type MockClient } from "./helpers";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const OLD = { id: 82, version: 2 };
const NEW = { id: 83, version: 1 };
const ACTOR = { user: "Ravi", device_id: "desk-2" };

async function renderScreen(client: MockClient = mockClient()) {
  render(<InvoiceSupersedeScreen client={client} oldInvoice={OLD} newInvoice={NEW} user="Ravi" deviceId="desk-2" />);
  await act(async () => {});
  return client;
}

function supersede(): HTMLButtonElement {
  return screen.getByRole("button", { name: "Supersede" }) as HTMLButtonElement;
}

async function click(button: HTMLElement) {
  await act(async () => {
    fireEvent.click(button);
  });
}

describe("FR-156 prompt and token, no auto-bind", () => {
  it("shows the prompt and confirms only on the Supersede click, with the prompt token, pair, versions and actor", async () => {
    const client = await renderScreen();
    expect(screen.getByText("Inv 1043 replaces 1042?")).toBeTruthy();
    expect(client.createInvoiceBindPrompt).toHaveBeenCalledTimes(1);
    expect(client.createInvoiceBindPrompt.mock.calls[0][0].path).toEqual({ id: 83 });
    expect(client.createInvoiceBindPrompt.mock.calls[0][0].body).toEqual({ old_invoice_id: 82, actor: ACTOR });
    expect(client.confirmInvoiceSupersede).toHaveBeenCalledTimes(0);

    await click(supersede());
    expect(client.confirmInvoiceSupersede).toHaveBeenCalledTimes(1);
    const args = client.confirmInvoiceSupersede.mock.calls[0][0];
    expect(args.body).toEqual({
      old_invoice_id: 82,
      new_invoice_id: 83,
      bind_token: PROMPT.token,
      expected_versions: { old: 2, new: 1 },
      actor: ACTOR,
    });
    expect(args.header["X-Source"]).toBe("ui");
    expect(args.header["Idempotency-Key"]).toBeTruthy();
    expect(screen.getByRole("status").textContent).toContain("Superseded");
  });

  it("never confirms on render, on prompt load or on a timer", async () => {
    vi.useFakeTimers();
    const client = await renderScreen();
    expect(screen.getByText(PROMPT.prompt)).toBeTruthy();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10 * 60_000);
    });
    expect(client.confirmInvoiceSupersede).toHaveBeenCalledTimes(0);
  });

  it("offers no Supersede button until the prompt and its token have loaded", async () => {
    const client = mockClient({ prompt: refused(500, 9001) });
    await renderScreen(client);
    expect(screen.queryByRole("button", { name: "Supersede" })).toBeNull();
    expect(screen.getByRole("alert").textContent).toContain("Server error");
    expect(client.confirmInvoiceSupersede).toHaveBeenCalledTimes(0);
  });

  it("sends one confirm per click while a confirm is in flight", async () => {
    const client = await renderScreen();
    await act(async () => {
      fireEvent.click(supersede());
      fireEvent.click(supersede());
    });
    expect(client.confirmInvoiceSupersede).toHaveBeenCalledTimes(1);
  });
});

describe("stale or mismatched token 2023", () => {
  it("shows the out-of-date message and does not retry", async () => {
    vi.useFakeTimers();
    const client = await renderScreen(mockClient({ confirm: [refused(409, 2023)] }));
    await click(supersede());
    expect(screen.getByRole("alert").textContent).toContain("This prompt is out of date. Refresh and confirm again.");
    await act(async () => {
      await vi.runAllTimersAsync();
      await vi.advanceTimersByTimeAsync(10 * 60_000);
    });
    expect(client.confirmInvoiceSupersede).toHaveBeenCalledTimes(1);
    expect(supersede().disabled).toBe(true);
  });

  it("shows other problems through the error union", async () => {
    const client = await renderScreen(mockClient({ confirm: [refused(409, 2019), new Error("offline")] }));
    await click(supersede());
    expect(screen.getByRole("alert").textContent).toContain("One of these invoices changed");
    await click(supersede());
    expect(screen.getByRole("alert").textContent).toContain("Network error");
    expect(client.confirmInvoiceSupersede).toHaveBeenCalledTimes(2);
    expect(client.confirmInvoiceSupersede.mock.calls[1][0].body.bind_token).toBe(PROMPT.token);
  });

  it("keeps the confirmed result on screen", async () => {
    await renderScreen(mockClient({ confirm: [{ status: 200, data: CONFIRMED }] }));
    await click(supersede());
    expect(screen.queryByRole("button", { name: "Supersede" })).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("Superseded");
  });
});

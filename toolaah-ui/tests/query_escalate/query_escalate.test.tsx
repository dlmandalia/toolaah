import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { QueryEscalateScreen, type AskState } from "../../src/screens/query_escalate";
import { ESCALATED, banner, mockClient, page, refused, type MockClient } from "./helpers";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const ACTOR = { user: "Ravi", device_id: "desk-2" };

async function renderScreen(client: MockClient = mockClient(), state: AskState = "OPEN") {
  render(<QueryEscalateScreen client={client} ask={{ id: 7, state }} user="Ravi" deviceId="desk-2" />);
  await act(async () => {});
  return client;
}

function escalate(): HTMLButtonElement {
  return screen.getByRole("button", { name: "Escalate" }) as HTMLButtonElement;
}

async function click(button: HTMLElement) {
  await act(async () => {
    fireEvent.click(button);
  });
}

function bannerRows(): HTMLElement[] {
  return screen.queryAllByRole("listitem");
}

function expectNoResend() {
  expect(screen.queryByRole("button", { name: /resend/i })).toBeNull();
  expect(screen.queryByRole("link", { name: /resend/i })).toBeNull();
  expect(screen.queryByRole("menuitem", { name: /resend/i })).toBeNull();
  expect(screen.queryByText(/resend/i)).toBeNull();
  expect(document.body.innerHTML).not.toMatch(/resend/i);
}

describe("escalate button", () => {
  it("calls escalate exactly once per click, with the actor", async () => {
    const client = await renderScreen();
    expect(client.escalateAsk).toHaveBeenCalledTimes(0);
    await click(escalate());
    expect(client.escalateAsk).toHaveBeenCalledTimes(1);
    const args = client.escalateAsk.mock.calls[0][0];
    expect(args.path).toEqual({ id: 7 });
    expect(args.body).toEqual({ actor: ACTOR });
    expect(args.header["X-Source"]).toBe("ui");
    expect(args.header["Idempotency-Key"]).toBeTruthy();
    expect(screen.getByRole("status").textContent).toContain("Escalated to Dipen");
    expect(screen.queryByRole("button", { name: "Escalate" })).toBeNull();
  });

  it("never escalates without a click", async () => {
    vi.useFakeTimers();
    const client = await renderScreen();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10 * 60_000);
    });
    expect(client.escalateAsk).toHaveBeenCalledTimes(0);
  });

  it("sends one escalate while one is in flight", async () => {
    const client = await renderScreen();
    await act(async () => {
      fireEvent.click(escalate());
      fireEvent.click(escalate());
    });
    expect(client.escalateAsk).toHaveBeenCalledTimes(1);
  });

  it("offers no Escalate button for a query that is not open", async () => {
    for (const state of ["ANSWERED", "EXPIRED", "ESCALATED"] as const) {
      await renderScreen(mockClient(), state);
      expect(screen.queryByRole("button", { name: "Escalate" })).toBeNull();
      cleanup();
    }
  });

  it("shows a replayed result as the same banner, not a new one", async () => {
    const client = mockClient({ pages: [page([banner(7)]), page([banner(7)])], escalate: [{ status: 200, data: ESCALATED }] });
    await renderScreen(client);
    expect(bannerRows()).toHaveLength(1);
    await click(escalate());
    expect(client.listBanners).toHaveBeenCalledTimes(2);
    expect(bannerRows()).toHaveLength(1);
    expect(bannerRows()[0].textContent).toContain("Query 7");
  });

  it("shows 2021 QUERY_ESCALATE_STATE through the error union and does not retry", async () => {
    vi.useFakeTimers();
    const client = await renderScreen(mockClient({ escalate: [refused(409, 2021, "QUERY_ESCALATE_STATE")] }));
    await click(escalate());
    expect(screen.getByRole("alert").textContent).toContain("This query is no longer open.");
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10 * 60_000);
    });
    expect(client.escalateAsk).toHaveBeenCalledTimes(1);
    expectNoResend();
  });
});

describe("banners listed", () => {
  it("shows each banner from GET /v1/banners", async () => {
    const client = await renderScreen(mockClient({ pages: [page([banner(7), banner(9, "919812345678@s.whatsapp.net")])] }));
    expect(client.listBanners).toHaveBeenCalledTimes(1);
    expect(client.listBanners.mock.calls[0][0]).toEqual({});
    const rows = bannerRows();
    expect(rows).toHaveLength(2);
    expect(rows[0].textContent).toContain("Query 7");
    expect(rows[0].textContent).toContain("Ravi");
    expect(rows[1].textContent).toContain("Query 9");
    expect(rows[1].textContent).toContain("919812345678@s.whatsapp.net");
  });

  it("pages on with the cursor", async () => {
    const client = mockClient({ pages: [page([banner(7)], "c2"), page([banner(9)])] });
    await renderScreen(client);
    await click(screen.getByRole("button", { name: "More banners" }));
    expect(client.listBanners.mock.calls[1][0]).toEqual({ cursor: "c2" });
    expect(bannerRows()).toHaveLength(2);
    expect(screen.queryByRole("button", { name: "More banners" })).toBeNull();
  });

  it("says so when the banners cannot be read", async () => {
    await renderScreen(mockClient({ pages: [refused(503, 3004, "BUSY")] }));
    expect(screen.getByRole("alert").textContent).toContain("Server busy");
  });
});

describe("no resend control for this kind", () => {
  it.each(["HELD", "UNKNOWN", "DONE"])("WA %s: the banner shows and nothing offers a resend", async (wa) => {
    // The banner is the guaranteed channel (R3); the WA outcome does not change what is drawn.
    const row = { ...banner(7), wa_state: wa };
    const client = mockClient({ pages: [page([row]), page([row])] });
    await renderScreen(client);
    expect(bannerRows()).toHaveLength(1);
    expect(bannerRows()[0].textContent).toContain("Query 7");
    expectNoResend();
    await click(escalate());
    expect(bannerRows()).toHaveLength(1);
    expectNoResend();
  });

  it("offers no resend in the error, network and not-open states", async () => {
    await renderScreen(mockClient({ escalate: [refused(500, 9001, "INTERNAL")] }));
    await click(escalate());
    expectNoResend();
    cleanup();
    const offline = mockClient();
    offline.escalateAsk.mockRejectedValueOnce(new Error("offline"));
    await renderScreen(offline);
    await click(escalate());
    expect(screen.getByRole("alert").textContent).toContain("Network error");
    expectNoResend();
    cleanup();
    await renderScreen(mockClient({ pages: [page([banner(7)])] }), "ESCALATED");
    expectNoResend();
  });
});

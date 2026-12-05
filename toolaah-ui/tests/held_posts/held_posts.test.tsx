import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { HeldPosts } from "../../src/screens/held_posts";
import { heldRow, mockClient, ok, refused, writes, type Mock } from "./helpers";

afterEach(cleanup);

async function renderHeld(m: Mock = mockClient()) {
  const view = render(<HeldPosts client={m.client} />);
  await screen.findByRole("group", { name: "Booking post 1" });
  return { ...view, m };
}

function rowOf(id: number): HTMLElement {
  return screen.getByRole("group", { name: `Booking post ${id}` });
}

function buttons(id: number): string[] {
  return within(rowOf(id))
    .queryAllByRole("button")
    .map((b) => b.textContent ?? "");
}

function click(id: number, name: string | RegExp) {
  fireEvent.click(within(rowOf(id)).getByRole("button", { name }));
}

describe("held list (FR-148)", () => {
  it("offers Mark sent in HELD_UNPOSTED, SEND_UNKNOWN and ACKED", async () => {
    const { m } = await renderHeld();
    expect(m.client.listHeld).toHaveBeenCalledTimes(1);
    for (const [id, state] of [
      [1, "HELD_UNPOSTED"],
      [2, "SEND_UNKNOWN"],
      [3, "ACKED"],
    ] as const) {
      expect(rowOf(id).textContent).toContain(state);
      expect(buttons(id)).toContain("Mark sent");
    }
  });

  it("shows age, attempts and the last reason of each row", async () => {
    await renderHeld();
    const text = rowOf(1).textContent ?? "";
    expect(text).toContain("95 s");
    expect(text).toContain("3 auto");
    expect(text).toContain("0 manual");
    expect(text).toContain("local_log");
  });

  it("shows a loading status until the first read answers", async () => {
    let answer: (v: Awaited<ReturnType<Mock["client"]["listHeld"]>>) => void = () => {};
    const m = mockClient();
    m.client.listHeld.mockImplementationOnce(() => new Promise((r) => (answer = r)));
    render(<HeldPosts client={m.client} />);
    expect(screen.getByRole("status").textContent).toBe("Loading…");
    await act(async () => answer(ok([heldRow(1, "HELD_UNPOSTED")])));
    expect(screen.queryByRole("status")).toBeNull();
    expect(rowOf(1)).toBeTruthy();
  });

  it("a failed list read offers Retry, which reads again", async () => {
    const m = mockClient({ lists: [new Error("offline")] });
    render(<HeldPosts client={m.client} />);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Network error");
    fireEvent.click(within(alert).getByRole("button", { name: "Retry" }));
    await screen.findByRole("group", { name: "Booking post 1" });
    expect(m.client.listHeld).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("draws buttons only from actions[]", async () => {
    const m = mockClient({ lists: [ok([heldRow(1, "SEND_UNKNOWN", { actions: ["resend"] }), heldRow(3, "ACKED")])] });
    await renderHeld(m);
    expect(buttons(1)).toEqual(["Resend"]);
    expect(buttons(3)).toEqual(["Mark sent"]);
  });
});

describe("mark sent (FR-148, FR-149)", () => {
  it("asks 'Seen in the LKS group?' and Yes sends seen_in_group: true with the row version", async () => {
    const { m } = await renderHeld();
    click(2, "Mark sent");
    expect(within(rowOf(2)).getByText("Seen in the LKS group?")).toBeTruthy();
    expect(m.client.markSent).not.toHaveBeenCalled();
    click(2, "Yes");
    await waitFor(() => expect(m.client.markSent).toHaveBeenCalledTimes(1));
    const args = m.client.markSent.mock.calls[0][0];
    expect(args.path).toEqual({ id: 2 });
    expect(args.body).toEqual({ expected_version: 4, seen_in_group: true });
    expect(args.header["X-Source"]).toBe("ui");
    expect(args.header["Idempotency-Key"]).toMatch(/^[0-9a-f-]{36}$/);
  });

  it("'No' sends nothing, hides Mark sent and leaves Resend and Drop", async () => {
    const { m } = await renderHeld();
    click(1, "Mark sent");
    click(1, "No");
    expect(writes(m)).toBe(0);
    expect(buttons(1)).toEqual(["Resend", "Drop"]);
    expect(buttons(2)).toContain("Mark sent");
  });

  it("an ACKED row answered 'No' keeps no Mark sent", async () => {
    const { m } = await renderHeld();
    click(3, "Mark sent");
    click(3, "No");
    expect(buttons(3)).toEqual([]);
    expect(writes(m)).toBe(0);
  });
});

describe("resend (FR-149)", () => {
  it("warns 'may duplicate' before calling, and Cancel calls nothing", async () => {
    const { m } = await renderHeld();
    click(1, "Resend");
    expect(within(rowOf(1)).getByText(/may duplicate/)).toBeTruthy();
    expect(m.client.resend).not.toHaveBeenCalled();
    click(1, "Cancel");
    expect(m.client.resend).not.toHaveBeenCalled();
    click(1, "Resend");
    click(1, "Resend anyway");
    await waitFor(() => expect(m.client.resend).toHaveBeenCalledTimes(1));
    expect(m.client.resend.mock.calls[0][0].body).toEqual({ expected_version: 4 });
  });

  it("each attempt gets a fresh Idempotency-Key and Retry keeps it", async () => {
    const m = mockClient({ resend: [new Error("offline"), ok({ state: "SENDING" }), ok({ state: "SENDING" })] });
    await renderHeld(m);
    click(1, "Resend");
    click(1, "Resend anyway");
    await screen.findByRole("alert");
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(m.client.resend).toHaveBeenCalledTimes(2));
    const [first, retry] = m.client.resend.mock.calls.map((c) => c[0].header["Idempotency-Key"]);
    expect(retry).toBe(first);
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    click(2, "Resend");
    click(2, "Resend anyway");
    await waitFor(() => expect(m.client.resend).toHaveBeenCalledTimes(3));
    expect(m.client.resend.mock.calls[2][0].header["Idempotency-Key"]).not.toBe(first);
  });
});

describe("drop", () => {
  it("needs a reason before it calls", async () => {
    const { m } = await renderHeld();
    click(2, "Drop");
    const confirm = within(rowOf(2)).getByRole("button", { name: "Drop post" }) as HTMLButtonElement;
    expect(confirm.disabled).toBe(true);
    fireEvent.change(within(rowOf(2)).getByLabelText("Reason"), { target: { value: "   " } });
    expect(confirm.disabled).toBe(true);
    fireEvent.change(within(rowOf(2)).getByLabelText("Reason"), { target: { value: "sent by hand" } });
    fireEvent.click(confirm);
    await waitFor(() => expect(m.client.drop).toHaveBeenCalledTimes(1));
    expect(m.client.drop.mock.calls[0][0].body).toEqual({ expected_version: 4, reason: "sent by hand" });
  });
});

describe("errors and refresh", () => {
  it("409 / 2014 says the state changed and re-reads the list", async () => {
    const m = mockClient({ resend: [refused(409, 2014)] });
    await renderHeld(m);
    click(1, "Resend");
    click(1, "Resend anyway");
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("State changed, list refreshed.");
    await waitFor(() => expect(m.client.listHeld).toHaveBeenCalledTimes(2));
  });

  it("2016 and 2001 each show their own message", async () => {
    const m = mockClient({ markSent: [refused(400, 2016)], drop: [refused(409, 2001)] });
    await renderHeld(m);
    click(1, "Mark sent");
    click(1, "Yes");
    expect((await screen.findByRole("alert")).textContent).toContain("Confirm it was seen in the LKS group first.");
    await waitFor(() => expect(m.client.listHeld).toHaveBeenCalledTimes(2));
    click(2, "Drop");
    fireEvent.change(within(rowOf(2)).getByLabelText("Reason"), { target: { value: "dup" } });
    click(2, "Drop post");
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain("This post changed since the list was read; list refreshed."),
    );
    await waitFor(() => expect(m.client.listHeld).toHaveBeenCalledTimes(3));
  });

  it("re-reads the list after a successful write", async () => {
    const { m } = await renderHeld();
    click(1, "Resend");
    click(1, "Resend anyway");
    await waitFor(() => expect(m.client.listHeld).toHaveBeenCalledTimes(2));
  });
});

describe("events", () => {
  it("subscribes after resend, updates the row and closes on POSTED", async () => {
    const m = mockClient({ lists: [ok([heldRow(1, "SEND_UNKNOWN")]), ok([heldRow(1, "SEND_UNKNOWN")])] });
    await renderHeld(m);
    click(1, "Resend");
    click(1, "Resend anyway");
    await waitFor(() => expect(m.client.subscribe).toHaveBeenCalledTimes(1));
    expect(m.client.subscribe.mock.calls[0][0]).toBe(1);
    act(() => m.emit({ id: 1, state: "SENDING", version: 5, at: "2026-12-05T10:00:00Z" }));
    await waitFor(() => expect(rowOf(1).textContent).toContain("SENDING"));
    expect(m.closed).toEqual([]);
    act(() => m.emit({ id: 1, state: "POSTED", version: 6, at: "2026-12-05T10:00:05Z" }));
    await waitFor(() => expect(m.closed).toEqual([1]));
  });

  it("subscribes after mark-sent and closes on unmount", async () => {
    const m = mockClient({ markSent: [ok({ state: "ACKED" })] });
    const { unmount } = await renderHeld(m);
    click(3, "Mark sent");
    click(3, "Yes");
    await waitFor(() => expect(m.client.subscribe).toHaveBeenCalledTimes(1));
    unmount();
    expect(m.closed).toEqual([3]);
  });

  it("does not subscribe after a drop", async () => {
    const { m } = await renderHeld();
    click(1, "Drop");
    fireEvent.change(within(rowOf(1)).getByLabelText("Reason"), { target: { value: "x" } });
    click(1, "Drop post");
    await waitFor(() => expect(m.client.drop).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(m.client.listHeld).toHaveBeenCalledTimes(2));
    expect(m.client.subscribe).not.toHaveBeenCalled();
  });
});

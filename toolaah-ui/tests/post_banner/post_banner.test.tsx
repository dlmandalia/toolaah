import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PostBanner, type Alerts, type PostBannerClient } from "../../src/screens/post_banner";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const NONE: Alerts = { held: 0, send_unknown: 0, unhanded_60s: 0, oldest_age_s: 0 };

function mockClient(...answers: Alerts[]) {
  const queue = [...answers];
  let last = answers[answers.length - 1] ?? NONE;
  let listener: (() => void) | null = null;
  const closed = vi.fn();
  const client = {
    alerts: vi.fn<PostBannerClient["alerts"]>(() => {
      last = queue.shift() ?? last;
      return Promise.resolve({ status: 200, data: last });
    }),
    onEvent: vi.fn<PostBannerClient["onEvent"]>((cb) => {
      listener = cb;
      return closed;
    }),
  };
  return { client, closed, emit: () => listener?.() };
}

function banners(): string[] {
  return screen.queryAllByRole("status").map((b) => b.textContent ?? "");
}

const UNHANDED = /not handed to WhatsApp for over 60 s/;
const UNKNOWN = /in SEND_UNKNOWN: check the LKS group/;
const HELD = /held \(oldest/;

describe("post banner (G7-8, FR-144, FR-147)", () => {
  it("shows no banner when every count is 0", async () => {
    const m = mockClient(NONE);
    render(<PostBanner client={m.client} />);
    await waitFor(() => expect(m.client.alerts).toHaveBeenCalledTimes(1));
    expect(banners()).toEqual([]);
  });

  it.each([
    ["unhanded_60s", UNHANDED, "2 booking posts not handed to WhatsApp for over 60 s"],
    ["send_unknown", UNKNOWN, "2 booking posts in SEND_UNKNOWN: check the LKS group"],
    ["held", HELD, "2 booking posts held (oldest 130 s)"],
  ] as const)("shows only the %s banner with its count", async (key, pattern, text) => {
    const m = mockClient({ ...NONE, [key]: 2, oldest_age_s: 130 });
    render(<PostBanner client={m.client} />);
    await waitFor(() => expect(banners()).toHaveLength(1));
    expect(banners()[0]).toMatch(pattern);
    expect(banners()[0]).toBe(text);
  });

  it("uses the singular for a count of 1", async () => {
    const m = mockClient({ held: 1, send_unknown: 1, unhanded_60s: 1, oldest_age_s: 61 });
    render(<PostBanner client={m.client} />);
    await waitFor(() => expect(banners()).toHaveLength(3));
    expect(banners()).toEqual([
      "1 booking post not handed to WhatsApp for over 60 s",
      "1 booking post in SEND_UNKNOWN: check the LKS group",
      "1 booking post held (oldest 61 s)",
    ]);
  });

  it("orders unhanded, SEND_UNKNOWN, then HELD", async () => {
    const m = mockClient({ held: 1, send_unknown: 4, unhanded_60s: 3, oldest_age_s: 75 });
    render(<PostBanner client={m.client} />);
    await waitFor(() => expect(banners()).toHaveLength(3));
    const [first, second, third] = banners();
    expect(first).toMatch(UNHANDED);
    expect(first).toContain("3");
    expect(second).toMatch(UNKNOWN);
    expect(second).toContain("4");
    expect(third).toMatch(HELD);
    expect(third).toContain("75 s");
  });

  it("re-reads the alerts every 15 s", async () => {
    vi.useFakeTimers();
    const m = mockClient(NONE, { ...NONE, unhanded_60s: 1 });
    render(<PostBanner client={m.client} />);
    await act(async () => {});
    expect(m.client.alerts).toHaveBeenCalledTimes(1);
    expect(banners()).toEqual([]);
    await act(async () => {
      vi.advanceTimersByTime(14_999);
    });
    expect(m.client.alerts).toHaveBeenCalledTimes(1);
    await act(async () => {
      vi.advanceTimersByTime(1);
    });
    expect(m.client.alerts).toHaveBeenCalledTimes(2);
    expect(banners()[0]).toMatch(UNHANDED);
  });

  it("re-reads on a booking-post event and stops on unmount", async () => {
    vi.useFakeTimers();
    const m = mockClient(NONE, { ...NONE, send_unknown: 1 });
    const { unmount } = render(<PostBanner client={m.client} />);
    await act(async () => {});
    await act(async () => {
      m.emit();
    });
    expect(m.client.alerts).toHaveBeenCalledTimes(2);
    expect(banners()[0]).toMatch(UNKNOWN);
    unmount();
    expect(m.closed).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(60_000);
    expect(m.client.alerts).toHaveBeenCalledTimes(2);
  });
});

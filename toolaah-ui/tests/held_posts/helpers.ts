import { vi } from "vitest";
import type { Answer, HeldPostsClient, HeldRow, PostEvent, Problem } from "../../src/screens/held_posts";

export function heldRow(id: number, state: HeldRow["state"], over: Partial<HeldRow> = {}): HeldRow {
  const actions: HeldRow["actions"] = state === "ACKED" ? ["mark_sent"] : ["resend", "mark_sent", "drop"];
  return {
    id,
    state,
    age_s: 95,
    auto_attempts: 3,
    manual_resends: 0,
    version: 4,
    last_reason: "local_log",
    actions,
    ...over,
  };
}

export const ROWS: HeldRow[] = [heldRow(1, "HELD_UNPOSTED"), heldRow(2, "SEND_UNKNOWN"), heldRow(3, "ACKED")];

const CODES: Record<number, string> = { 2014: "BOOKING_POST_STATE", 2016: "CLERK_SEEN_REQUIRED", 2001: "VERSION_STALE" };

export function refused<T>(status: number, code_num: number): Answer<T> {
  const code = CODES[code_num] ?? "INTERNAL";
  const error: Problem = { status, code, code_num, trace_id: `t-${code_num}`, detail: code };
  return { status, error };
}

export function ok<T>(data: T): Answer<T> {
  return { status: 200, data };
}

type Reply<T> = Answer<T> | Error;

function reply<T>(r: Reply<T>): Promise<Answer<T>> {
  return r instanceof Error ? Promise.reject(r) : Promise.resolve(r);
}

/** A mock port: queued answers per call, and `emit` to push an event to a subscriber. */
export function mockClient(
  opts: {
    lists?: Reply<HeldRow[]>[];
    resend?: Reply<{ state: string }>[];
    markSent?: Reply<{ state: string; trade_id?: number }>[];
    drop?: Reply<{ state: string }>[];
  } = {},
) {
  const queue = {
    lists: [...(opts.lists ?? [])],
    resend: [...(opts.resend ?? [])],
    markSent: [...(opts.markSent ?? [])],
    drop: [...(opts.drop ?? [])],
  };
  const listeners = new Map<number, (ev: PostEvent) => void>();
  const closed: number[] = [];
  const client = {
    listHeld: vi.fn<HeldPostsClient["listHeld"]>(() => reply(queue.lists.shift() ?? ok(ROWS))),
    resend: vi.fn<HeldPostsClient["resend"]>(() => reply(queue.resend.shift() ?? ok({ state: "SENDING" }))),
    markSent: vi.fn<HeldPostsClient["markSent"]>(() =>
      reply(queue.markSent.shift() ?? ok({ state: "POSTED", trade_id: 77 })),
    ),
    drop: vi.fn<HeldPostsClient["drop"]>(() => reply(queue.drop.shift() ?? ok({ state: "DROPPED" }))),
    subscribe: vi.fn<HeldPostsClient["subscribe"]>((id, onEvent) => {
      listeners.set(id, onEvent);
      return () => {
        listeners.delete(id);
        closed.push(id);
      };
    }),
  };
  function emit(ev: PostEvent) {
    listeners.get(ev.id)?.(ev);
  }
  return { client, emit, closed, listeners };
}

export type Mock = ReturnType<typeof mockClient>;

export function writes(m: Mock): number {
  return m.client.resend.mock.calls.length + m.client.markSent.mock.calls.length + m.client.drop.mock.calls.length;
}

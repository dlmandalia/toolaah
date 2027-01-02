import { act, render } from "@testing-library/react";
import { openBooking } from "../../src/screens/booking";
import { ReadsProvider, SessionProvider, type DeskPort, type ReadKey } from "../../src/screens/desk";
import type { GetPage, GetPageReq } from "../../src/screens/overview";
import { Shell, type ScreenMap } from "../../src/shell";
import { EVENT_ITEMS, PENDING_ITEMS, STATUS_ITEMS } from "./fixtures";

/** The gate clock: 2026-11-07 10:00 IST. */
export const PROTOTYPE_NOW = new Date("2026-11-07T10:00:00+05:30");

export const ITEMS: Record<ReadKey, unknown[]> = { status: STATUS_ITEMS, pending: PENDING_ITEMS, events: EVENT_ITEMS };

export type PortCall = { key: ReadKey; req: GetPageReq };
export type Answer = (key: ReadKey, req: GetPageReq) => { status: number; body: unknown } | Promise<{ status: number; body: unknown }>;

export const PROBLEM_500 = {
  type: "urn:toolaah:err:INTERNAL",
  title: "INTERNAL",
  status: 500,
  code: "INTERNAL",
  code_num: 3000,
  trace_id: "trace-synthetic",
};

/** Answers every read with its items in one page. */
export const onePage: Answer = (key) => ({ status: 200, body: { items: ITEMS[key], next_cursor: null } });

/** A mocked port: every call is recorded; the port has GETs only. */
export function mockPort(answer: Answer = onePage): { port: DeskPort; calls: PortCall[] } {
  const calls: PortCall[] = [];
  const get =
    (key: ReadKey): GetPage =>
    async (req) => {
      calls.push({ key, req });
      return answer(key, req);
    };
  return { port: { status: get("status"), pending: get("pending"), events: get("events") }, calls };
}

/** The Shell with `screens` on the shared reads of `port` and the session flags, at the gate clock, opened on `route`. */
export function renderDesk(screens: ScreenMap, port: DeskPort, route?: string, now: () => Date = () => PROTOTYPE_NOW) {
  return render(
    <ReadsProvider port={port}>
      <SessionProvider>
        <Shell screens={screens} route={route} onNewBooking={openBooking} now={now} />
      </SessionProvider>
    </ReadsProvider>,
  );
}

export async function flush() {
  await act(async () => {
    for (let i = 0; i < 5; i++) await Promise.resolve();
  });
}

const content = (c: HTMLElement) => c.querySelector("#content") as HTMLElement;
export { content };

/**
 * A canonical form of markup: tags, text and attributes (sorted), without what does not change the page:
 * inline handlers, `type="button"`, `data-*`, `value` on `option`, and an empty `value` on `input`. `class`
 * is trimmed and `style` loses its spaces and final `;` (the prototype's `class="badge "`, React's
 * `style="width: auto;"`).
 */
export function canonical(root: Element | string): string {
  let el: Element;
  if (typeof root === "string") {
    const t = document.createElement("template");
    t.innerHTML = root;
    const wrap = document.createElement("div");
    wrap.append(t.content.cloneNode(true));
    el = wrap;
  } else {
    el = root;
  }
  const norm = (name: string, value: string) =>
    name === "class" ? value.trim() : name === "style" ? value.replace(/\s+/g, "").replace(/;$/, "") : value;
  const walk = (n: Node): string => {
    if (n.nodeType === 3) return n.textContent ?? "";
    if (n.nodeType !== 1) return "";
    const e = n as Element;
    const tag = e.tagName.toLowerCase();
    const attrs = [...e.attributes]
      .filter((a) => !a.name.startsWith("on") && !a.name.startsWith("data-"))
      .filter((a) => !(tag === "button" && a.name === "type" && a.value === "button"))
      .filter((a) => !(tag === "option" && a.name === "value"))
      .filter((a) => !(tag === "input" && a.name === "value" && a.value === ""))
      .map((a) => `${a.name}="${norm(a.name, a.value)}"`)
      .sort();
    return `<${[tag, ...attrs].join(" ")}>${[...e.childNodes].map(walk).join("")}</${tag}>`;
  };
  return [...el.childNodes].map(walk).join("");
}

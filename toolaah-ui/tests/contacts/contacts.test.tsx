import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import addNumberRequest from "../../../contracts/fixtures/endpoints/addPartyNumber/request.json";
import addNumberResponse from "../../../contracts/fixtures/endpoints/addPartyNumber/response.json";
import patchRequest from "../../../contracts/fixtures/endpoints/patchParty/request.json";
import patchResponse from "../../../contracts/fixtures/endpoints/patchParty/response.json";
import type { Party, Problem } from "../../src/screens/contacts";
import {
  ContactsScreen,
  type AddPartyNumberArgs,
  type ContactParty,
  type ContactsClient,
  type PatchPartyArgs,
} from "../../src/screens/contacts";

type Reply = { ok: Party } | { err: unknown } | { pending: true };

interface Call<A> {
  args: A;
  resolve: (p: Party) => void;
  reject: (e: unknown) => void;
}

// Records every call; each call takes the next scripted reply.
function mockClient() {
  const patchCalls: Call<PatchPartyArgs>[] = [];
  const addCalls: Call<AddPartyNumberArgs>[] = [];
  const patchReplies: Reply[] = [];
  const addReplies: Reply[] = [];
  function answer<A>(calls: Call<A>[], replies: Reply[], args: A): Promise<Party> {
    return new Promise<Party>((resolve, reject) => {
      calls.push({ args, resolve, reject });
      const r = replies.shift();
      if (!r || "pending" in r) return;
      if ("ok" in r) resolve(r.ok);
      else reject(r.err);
    });
  }
  const client: ContactsClient = {
    patchParty: (args) => answer(patchCalls, patchReplies, args),
    addPartyNumber: (args) => answer(addCalls, addReplies, args),
  };
  return { client, patchCalls, addCalls, patchReplies, addReplies };
}

function problem(status: number, code: Problem["code"], extra: Partial<Problem> = {}): Problem {
  return {
    type: `urn:toolaah:err:${code}`,
    title: code,
    status,
    code,
    code_num: 0,
    trace_id: "t",
    ...extra,
  };
}

const base: ContactParty = {
  id: 7,
  version: 3,
  code: "JJPL",
  display_name: "JJ Precious Ltd",
  legal_entity_id: 12,
  tds_rate_bp: 10,
  roles: ["client"],
  numbers: ["+919800000000"],
};

function panel(name: string): HTMLElement {
  const heading = screen.getByRole("heading", { level: 2, name: new RegExp(escape(name)) });
  const art = heading.closest("article");
  if (!art) throw new Error("no panel");
  return art;
}

function escape(s: string) {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

async function flush() {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}

async function addNumber(p: HTMLElement, n: string) {
  openEditor(p);
  fireEvent.change(within(p).getByLabelText("WhatsApp number"), { target: { value: n } });
  fireEvent.click(within(p).getByRole("button", { name: "Add number" }));
  await flush();
}

function openEditor(p: HTMLElement) {
  fireEvent.click(within(p).getAllByRole("button", { name: "Edit" })[0]);
}

async function save(p: HTMLElement) {
  fireEvent.click(within(p).getByRole("button", { name: "Save" }));
  await flush();
}

function numbersShown(p: HTMLElement): string[] {
  return Array.from(p.querySelectorAll("[data-wa-number]")).map((e) => e.getAttribute("data-wa-number") ?? "");
}

const unhandled: unknown[] = [];
const onUnhandled = (e: unknown) => unhandled.push(e);

beforeEach(() => {
  unhandled.length = 0;
  process.on("unhandledRejection", onUnhandled);
});

afterEach(() => {
  process.off("unhandledRejection", onUnhandled);
  cleanup();
});

describe("contacts screen", () => {
  it("AT-FR-74-a contacts: adds a second and third number using each returned version", async () => {
    const m = mockClient();
    m.addReplies.push({ ok: { ...addNumberResponse, display_name: base.display_name, version: 4 } as Party });
    m.addReplies.push({ ok: { ...addNumberResponse, display_name: base.display_name, version: 5 } as Party });
    render(<ContactsScreen parties={[base]} client={m.client} />);
    const p = panel(base.display_name);

    await addNumber(p, "+919800000001");
    await addNumber(p, "+919800000002");

    expect(m.addCalls).toHaveLength(2);
    expect(m.addCalls.map((c) => c.args.path.id)).toEqual([7, 7]);
    expect(m.addCalls[0].args.header["If-Match"]).toBe("3");
    expect(m.addCalls[1].args.header["If-Match"]).toBe("4");
    expect(numbersShown(p)).toEqual(["+919800000000", "+919800000001", "+919800000002"]);
    for (const n of numbersShown(p)) expect(within(p).getByText(n, { exact: false })).toBeTruthy();
  });

  it("AT-FR-95-a contacts: edit and add send X-Source ui, If-Match and distinct Idempotency-Keys", async () => {
    const m = mockClient();
    m.patchReplies.push({ ok: { ...patchResponse, display_name: "Jay Jay", version: 4 } as Party });
    m.addReplies.push({ ok: { ...patchResponse, display_name: "Jay Jay", version: 5 } as Party });
    render(<ContactsScreen parties={[base]} client={m.client} />);

    openEditor(panel(base.display_name));
    fireEvent.change(within(panel(base.display_name)).getByLabelText("Nickname"), {
      target: { value: "Jay Jay" },
    });
    await save(panel(base.display_name));
    await addNumber(panel("Jay Jay"), "+919800000009");

    expect(m.patchCalls).toHaveLength(1);
    expect(m.addCalls).toHaveLength(1);
    const ph = m.patchCalls[0].args.header;
    const ah = m.addCalls[0].args.header;
    for (const h of [ph, ah]) {
      expect(h["X-Source"]).toBe("ui");
      expect(h["Idempotency-Key"].length).toBeGreaterThan(0);
      expect(h["If-Match"].length).toBeGreaterThan(0);
    }
    expect(ph["If-Match"]).toBe("3");
    expect(ah["If-Match"]).toBe("4");
    expect(ph["Idempotency-Key"]).not.toBe(ah["Idempotency-Key"]);
    expect(m.patchCalls[0].args.body).toEqual({ display_name: "Jay Jay" });
  });

  it("contacts_implements_port_against_mock: bodies equal the golden requests and golden responses render", async () => {
    const m = mockClient();
    m.patchReplies.push({ ok: patchResponse as Party });
    const start: ContactParty = { ...base, display_name: "JJ Precious Ltd" };
    const view = render(<ContactsScreen parties={[start]} client={m.client} />);

    openEditor(panel("JJ Precious Ltd"));
    fireEvent.change(within(panel("JJ Precious Ltd")).getByLabelText("Nickname"), {
      target: { value: patchRequest.display_name },
    });
    await save(panel("JJ Precious Ltd"));
    expect(m.patchCalls).toHaveLength(1);
    expect(m.patchCalls[0].args.body).toEqual(patchRequest);
    expect(m.patchCalls[0].args.path).toEqual({ id: 7 });
    expect(panel(patchResponse.display_name)).toBeTruthy();
    view.unmount();

    const m2 = mockClient();
    m2.addReplies.push({ ok: addNumberResponse as Party });
    render(<ContactsScreen parties={[{ ...base, display_name: "JJ" }]} client={m2.client} />);
    await addNumber(panel("JJ"), addNumberRequest.wa_number);
    expect(m2.addCalls).toHaveLength(1);
    expect(m2.addCalls[0].args.body).toEqual(addNumberRequest);
    const p = panel(addNumberResponse.display_name);
    expect(numbersShown(p)).toContain(addNumberRequest.wa_number);
  });

  it("contacts_errors_typed_zero_writes: refused input sends nothing and shows a message", async () => {
    const m = mockClient();
    render(<ContactsScreen parties={[base]} client={m.client} />);
    const p = panel(base.display_name);

    await addNumber(p, "   ");
    expect(within(p).getByRole("alert").textContent).toMatch(/enter a whatsapp number/i);
    await addNumber(p, "+919800000000");
    expect(within(p).getByRole("alert").textContent).toMatch(/already listed/i);
    openEditor(p);
    await save(p);
    expect(within(p).getByRole("alert").textContent).toMatch(/nothing to save/i);

    expect(m.addCalls).toHaveLength(0);
    expect(m.patchCalls).toHaveLength(0);
    expect(numbersShown(p)).toEqual(["+919800000000"]);
  });

  it("contacts_errors_typed_zero_writes: each problem code maps to its message and nothing changes", async () => {
    const cases: [unknown, RegExp][] = [
      [problem(409, "VERSION_STALE"), /changed elsewhere/i],
      [problem(422, "VALIDATION", { fields: [{ path: "wa_number", rule: "format" }] }), /check the marked/i],
      [problem(428, "PRECONDITION_REQUIRED"), /try again/i],
      [problem(500, "INTERNAL"), /try again/i],
      [problem(503, "BUSY"), /try again/i],
      [problem(504, "DEADLINE"), /try again/i],
      [new TypeError("Failed to fetch"), /try again/i],
    ];
    for (const [err, msg] of cases) {
      const m = mockClient();
      m.addReplies.push({ err });
      const view = render(<ContactsScreen parties={[base]} client={m.client} />);
      const p = panel(base.display_name);
      await addNumber(p, "+919800000001");
      expect(within(p).getByRole("alert").textContent).toMatch(msg);
      expect(numbersShown(p)).toEqual(["+919800000000"]);
      expect(within(p).getByRole("heading", { level: 2 }).textContent).toContain(base.display_name);
      const input = within(p).getByLabelText("WhatsApp number");
      if ((err as Problem).code === "VALIDATION") expect(input.getAttribute("aria-invalid")).toBe("true");
      else expect(input.getAttribute("aria-invalid")).not.toBe("true");
      await flush();
      expect(m.addCalls).toHaveLength(1);
      view.unmount();
    }

    // A failed edit keeps the old name and version; the next write still sends the old version.
    const m = mockClient();
    m.patchReplies.push({ err: problem(422, "VALIDATION", { fields: [{ path: "code", rule: "required" }] }) });
    m.addReplies.push({ ok: { ...patchResponse, display_name: base.display_name, version: 4 } as Party });
    render(<ContactsScreen parties={[base]} client={m.client} />);
    const p = panel(base.display_name);
    openEditor(p);
    fireEvent.change(within(p).getByLabelText("Code"), { target: { value: "" } });
    await save(p);
    expect(within(p).getByLabelText("Code").getAttribute("aria-invalid")).toBe("true");
    expect(within(p).getByRole("alert").textContent).toMatch(/check the marked/i);
    expect(m.patchCalls).toHaveLength(1);
    await addNumber(p, "+919800000001");
    expect(m.addCalls[0].args.header["If-Match"]).toBe("3");
    expect(unhandled).toEqual([]);
  });

  it("contacts_errors_typed_zero_writes: retry after 503 reuses the Idempotency-Key, new input gets a new one", async () => {
    const m = mockClient();
    m.addReplies.push({ err: problem(503, "BUSY") });
    m.addReplies.push({ ok: { ...addNumberResponse, display_name: base.display_name, version: 4 } as Party });
    m.addReplies.push({ ok: { ...addNumberResponse, display_name: base.display_name, version: 5 } as Party });
    render(<ContactsScreen parties={[base]} client={m.client} />);
    const p = panel(base.display_name);

    await addNumber(p, "+919800000001");
    fireEvent.click(within(p).getByRole("button", { name: "Add number" }));
    await flush();
    await addNumber(p, "+919800000002");

    expect(m.addCalls).toHaveLength(3);
    const keys = m.addCalls.map((c) => c.args.header["Idempotency-Key"]);
    expect(keys[1]).toBe(keys[0]);
    expect(keys[2]).not.toBe(keys[1]);
    expect(numbersShown(p)).toEqual(["+919800000000", "+919800000001", "+919800000002"]);
    expect(unhandled).toEqual([]);
  });

  it("contacts: save and add are disabled while a write is in flight and a second click sends nothing", async () => {
    const m = mockClient();
    m.addReplies.push({ pending: true });
    render(<ContactsScreen parties={[base]} client={m.client} />);
    const p = panel(base.display_name);
    openEditor(p);
    fireEvent.change(within(p).getByLabelText("Nickname"), { target: { value: "Other" } });

    await addNumber(p, "+919800000001");
    const add = within(p).getByRole("button", { name: "Add number" }) as HTMLButtonElement;
    const saveBtn = within(p).getByRole("button", { name: "Save" }) as HTMLButtonElement;
    expect(add.disabled).toBe(true);
    expect(saveBtn.disabled).toBe(true);
    fireEvent.click(add);
    fireEvent.click(saveBtn);
    await flush();
    expect(m.addCalls).toHaveLength(1);
    expect(m.patchCalls).toHaveLength(0);

    await act(async () => {
      m.addCalls[0].resolve({ ...addNumberResponse, display_name: base.display_name, version: 4 } as Party);
    });
    expect(add.disabled).toBe(false);
    expect(saveBtn.disabled).toBe(false);
  });

  it("contacts: names render as literal text, never as markup", () => {
    const m = mockClient();
    const evil = "<img src=x onerror=alert(1)>";
    const { container } = render(
      <ContactsScreen parties={[{ ...base, display_name: evil, numbers: [evil] }]} client={m.client} />,
    );
    expect(screen.getByRole("heading", { level: 2 }).textContent).toContain(evil);
    expect(container.querySelector("img")).toBeNull();
  });

  it("contacts: follows the prototype layout", () => {
    const m = mockClient();
    const other: ContactParty = {
      ...base,
      id: 8,
      display_name: "Western Refiners",
      roles: ["supplier"],
      numbers: ["+919811111111", "+919822222222"],
    };
    const { container } = render(<ContactsScreen parties={[base, other]} client={m.client} />);
    expect(container.querySelectorAll("article.panel")).toHaveLength(2);
    const w = panel("Western Refiners");
    expect(within(w).getByRole("heading", { level: 2 }).querySelector("small")?.textContent).toBe("nickname");
    expect(w.querySelector("summary")?.textContent).toMatch(/12.*SUPPLIER/);
    expect(w.querySelectorAll("div.row [data-wa-number]")).toHaveLength(2);
    expect(within(w).getAllByRole("button", { name: "Edit" })).toHaveLength(2);
    expect(screen.getByRole("button", { name: "Add company or contact" })).toBeTruthy();
  });
});

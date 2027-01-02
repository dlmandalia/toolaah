import { act, cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LiveContacts, parseContacts, type ContactsClient } from "../../src/screens/contacts";
import type { GetDashboardReq } from "../../src/screens/dashboard";
import { DASHBOARD_ITEMS, STATUS_ITEMS } from "../desk/fixtures";
import { canonical, content, flush, mockPort, onePage, PROBLEM_500, renderDesk } from "../desk/harness";
import { CONTACTS } from "../desk/prototype";

afterEach(cleanup);

const client: ContactsClient = {
  patchParty: vi.fn(() => Promise.reject(new Error("not used"))),
  addPartyNumber: vi.fn(() => Promise.reject(new Error("not used"))),
};

function setup(answer = onePage) {
  const getDashboard = vi.fn(async (_: GetDashboardReq) => ({
    status: 200,
    body: { items: DASHBOARD_ITEMS, next_cursor: null },
  }));
  const { port, calls } = mockPort(answer);
  const view = renderDesk({ contacts: () => <LiveContacts client={client} getDashboard={getDashboard} /> }, port, "contacts");
  return { ...view, calls, getDashboard };
}

/** The FR-33 entry: the link around the first party heading's text. */
const entryLink = (c: HTMLElement) => c.querySelector("#content article.panel h2 a") as HTMLAnchorElement;

/** `#content` without the entry link's wrapper element, which is the only markup it adds. */
function withoutEntry(c: HTMLElement): HTMLElement {
  const copy = content(c).cloneNode(true) as HTMLElement;
  for (const a of copy.querySelectorAll("h2 > a")) a.replaceWith(...a.childNodes);
  return copy;
}

describe("Contacts page (CR-221)", () => {
  it("renders the prototype's Contacts markup from the status read, plus only the heading link", async () => {
    const { container, calls } = setup();
    await screen.findByText("Add company or contact");
    expect(canonical(withoutEntry(container))).toBe(canonical(CONTACTS));
    expect(container.querySelectorAll("#content article.panel")).toHaveLength(2);
    expect(container.querySelectorAll("#content input")).toHaveLength(0);
    const link = entryLink(container);
    expect(link.textContent).toBe("Shree Metals nickname");
    expect(link.getAttribute("href")).toBe("#");
    expect(link.style.color).toBe("inherit");
    expect(link.style.textDecoration).toBe("none");
    expect(calls.every((c) => c.req.limit === 200)).toBe(true);
  });

  it("Add company or contact shows the prototype's toast in #toast (contacts-add-toast)", async () => {
    const { container } = setup();
    fireEvent.click(await screen.findByRole("button", { name: "Add company or contact" }));
    const toast = container.ownerDocument.querySelector("#toast") as HTMLElement;
    expect(toast.getAttribute("role")).toBe("status");
    expect(toast.classList.contains("hidden")).toBe(false);
    expect(toast.textContent).toBe(
      "Demo: create contact with nickname, legal company, relationship and recipient purposes.",
    );
  });

  it("Edit shows the edit form with the WhatsApp number input and Add number", async () => {
    const { container } = setup();
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    const panel = entryLink(container).closest("article") as HTMLElement;
    expect(within(panel).getByLabelText("WhatsApp number")).toBeTruthy();
    expect(within(panel).getByRole("button", { name: "Add number" })).toBeTruthy();
  });

  it("an error shows the alert with Retry; a bad party shape gives the result-shape alert", async () => {
    setup(() => ({ status: 500, body: PROBLEM_500 }));
    expect(screen.getByText("Loading contacts").getAttribute("role")).toBe("status");
    expect((await screen.findByRole("alert")).textContent).toContain("The contacts could not be loaded (INTERNAL).");
    cleanup();
    setup((key, req) =>
      key === "status"
        ? { status: 200, body: { items: [{ kind: "party", id: "seven" }], next_cursor: null } }
        : onePage(key, req),
    );
    expect((await screen.findByRole("alert")).textContent).toContain("The contacts answer was not in the expected shape.");
  });

  it("parseContacts keeps the generated Party fields and the numbers, and skips other kinds", () => {
    const r = parseContacts(STATUS_ITEMS);
    if (!r.ok) throw new Error(r.error.reason);
    expect(r.value.map((p) => [p.id, p.version, p.display_name, p.numbers])).toEqual([
      [1, 1, "Shree Metals", ["+91 90000 00001"]],
      [2, 1, "Western Refiners Ltd", []],
    ]);
  });
});

describe("AT-FR-33 subview under Contacts (CR-221)", () => {
  it("opens from the heading by click, reads GET /dashboard, and Back to Contacts returns", async () => {
    const { container, getDashboard } = setup();
    await screen.findByText("Add company or contact");
    fireEvent.click(entryLink(container));
    expect(await screen.findByText("Net position by party and period")).toBeTruthy();
    await screen.findByRole("table");
    expect(getDashboard).toHaveBeenCalledWith({ limit: 200 });
    expect(container.querySelector("#nav button[aria-current=page]")?.textContent).toBe("Contacts");
    expect(container.querySelector("#title")?.textContent).toBe("Contacts");
    const back = screen.getByRole("button", { name: "Back to Contacts" });
    expect(document.activeElement).toBe(back);

    fireEvent.click(back);
    expect(await screen.findByText("Add company or contact")).toBeTruthy();
    expect(container.querySelectorAll("#content article.panel")).toHaveLength(2);
    expect(screen.queryByText("Net position by party and period")).toBeNull();
    expect(document.activeElement).toBe(entryLink(container));
  });

  it("opens and leaves with the keyboard: the entry and Back are in the tab order and Enter activates them", async () => {
    const { container, getDashboard } = setup();
    await screen.findByText("Add company or contact");
    const link = entryLink(container);
    // Tab reaches it: a link with an href and no negative tabindex.
    expect(link.tabIndex).toBe(0);
    act(() => link.focus());
    expect(document.activeElement).toBe(link);
    // Enter on a focused link fires its click (HTML activation behaviour); happy-dom does not synthesise
    // that click from the key, so the test sends the key and then the activation click the browser sends.
    fireEvent.keyDown(link, { key: "Enter", code: "Enter" });
    act(() => link.click());
    expect(await screen.findByText("Net position by party and period")).toBeTruthy();
    expect(getDashboard).toHaveBeenCalledWith({ limit: 200 });
    const back = screen.getByRole("button", { name: "Back to Contacts" });
    expect(document.activeElement).toBe(back);
    expect(back.tabIndex).toBe(0);

    fireEvent.keyDown(back, { key: "Enter", code: "Enter" });
    act(() => back.click());
    expect(await screen.findByText("Add company or contact")).toBeTruthy();
    expect(document.activeElement).toBe(entryLink(container));
    await flush();
  });
});

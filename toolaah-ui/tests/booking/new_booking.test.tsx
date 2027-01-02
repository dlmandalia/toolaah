import { cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { parseBookingParties } from "../../src/screens/booking";
import { STATUS_ITEMS } from "../desk/fixtures";
import { canonical, flush, mockPort, onePage, renderDesk } from "../desk/harness";
import { BOOKING_DIALOG } from "../desk/prototype";

afterEach(cleanup);

const modal = () => document.querySelector("dialog#modal") as HTMLDialogElement;

describe("New booking (SCR-07, CR-221)", () => {
  it("+ New booking opens dialog#modal with #modalTitle \"New booking · SCR-07\" and the prototype's form", async () => {
    const { port, calls } = mockPort();
    renderDesk({}, port);
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "+ New booking" }));
    expect(modal().open).toBe(true);
    expect(document.querySelector("dialog#modal #modalTitle")?.textContent).toBe("New booking · SCR-07");
    await screen.findByText("Save illustrative booking");
    expect(canonical(document.querySelector("#modalBody") as HTMLElement)).toBe(canonical(BOOKING_DIALOG));
    expect(calls.every((c) => c.req.limit === 200)).toBe(true);
  });

  it("the Legal company options follow the Nickname; Save closes and toasts; Close closes", async () => {
    const { port } = mockPort();
    renderDesk({}, port);
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "+ New booking" }));
    const nickname = (await screen.findByLabelText("Nickname")) as HTMLSelectElement;
    const legal = () => [...(screen.getByLabelText("Legal company") as HTMLSelectElement).options].map((o) => o.text);
    expect(legal()).toEqual(["Shree Metals Pvt Ltd"]);
    fireEvent.change(nickname, { target: { value: "Western Refiners" } });
    expect(legal()).toEqual(["Western Refiners Ltd"]);
    fireEvent.submit(modal().querySelector("form") as HTMLFormElement);
    expect(modal().open).toBe(false);
    expect(document.querySelector("#toast")?.textContent).toBe(
      "Illustrative booking saved. Production will validate and create planned units.",
    );
    fireEvent.click(screen.getByRole("button", { name: "+ New booking" }));
    fireEvent.click(within(modal()).getByRole("button", { name: "Close" }));
    expect(modal().open).toBe(false);
  });

  it("a bad booking_party shape gives the result-shape alert inside the dialog", async () => {
    const { port } = mockPort((key, req) =>
      key === "status"
        ? { status: 200, body: { items: [{ kind: "booking_party", nickname: "X", legal_names: [] }], next_cursor: null } }
        : onePage(key, req),
    );
    renderDesk({}, port);
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "+ New booking" }));
    const alert = await within(modal()).findByRole("alert");
    expect(alert.textContent).toContain("The booking form answer was not in the expected shape.");
    expect(parseBookingParties(STATUS_ITEMS)).toEqual({
      ok: true,
      value: [
        { nickname: "Shree Metals", legal_names: ["Shree Metals Pvt Ltd"] },
        { nickname: "Western Refiners", legal_names: ["Western Refiners Ltd"] },
      ],
    });
  });
});

import { cleanup, fireEvent, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { fixingPreview, parseRatePending, RatePendingScreen } from "../../src/screens/rate_pending";
import { PENDING_ITEMS } from "../desk/fixtures";
import { canonical, content, mockPort, onePage, PROBLEM_500, renderDesk } from "../desk/harness";
import { RATE_PENDING } from "../desk/prototype";

afterEach(cleanup);

const screens = { "reference-rate-pending": RatePendingScreen };

describe("Reference Rate Pending (CR-221)", () => {
  it("renders the prototype's markup from the pending read (the rate input also steps by 0.01)", async () => {
    const { port, calls } = mockPort();
    const { container } = renderDesk(screens, port, "reference-rate-pending");
    await screen.findByText("Preview and fix");
    const rate = container.querySelector<HTMLInputElement>("#content input[type=number]") as HTMLInputElement;
    // The prototype's 94000 with min 0.01 and the default step 1 fails step validation, so its own
    // submit never toasts; step 0.01 lets the handler run and changes no pixel.
    expect(rate.getAttribute("step")).toBe("0.01");
    rate.removeAttribute("step");
    expect(canonical(content(container))).toBe(canonical(RATE_PENDING));
    expect(container.querySelectorAll("#content article.panel")).toHaveLength(1);
    expect(calls.every((c) => c.req.limit === 200)).toBe(true);
  });

  it("Preview and fix shows the prototype's preview toast, from the form and the read", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "reference-rate-pending");
    fireEvent.click(await screen.findByRole("button", { name: "Preview and fix" }));
    fireEvent.submit(container.querySelector("#content form") as HTMLFormElement);
    const toast = container.ownerDocument.querySelector("#toast") as HTMLElement;
    expect(toast.getAttribute("role")).toBe("status");
    expect(toast.textContent).toBe("Demo fixing preview: 30kg fixed + 30kg pending = original 60kg. No duplicate position.");
  });

  it("fixingPreview follows the quantity to fix without float noise", () => {
    const parsed = parseRatePending(PENDING_ITEMS);
    if (!parsed.ok) throw new Error("fixture");
    expect(fixingPreview(parsed.value[0], "30.001")).toBe(
      "Demo fixing preview: 30.001kg fixed + 29.999kg pending = original 60kg. No duplicate position.",
    );
  });

  it("an error shows the alert with Retry; a bad shape gives the result-shape alert", async () => {
    const { port } = mockPort(() => ({ status: 503, body: { ...PROBLEM_500, status: 503, code: "BUSY" } }));
    renderDesk(screens, port, "reference-rate-pending");
    expect(screen.getByText("Loading rate-pending bookings").getAttribute("role")).toBe("status");
    expect((await screen.findByRole("alert")).textContent).toContain("(BUSY)");
    expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
    cleanup();

    const bad = mockPort((key, req) =>
      key === "pending"
        ? { status: 200, body: { items: [{ kind: "rate_pending_booking", booking_ref: 7 }], next_cursor: null } }
        : onePage(key, req),
    );
    renderDesk(screens, bad.port, "reference-rate-pending");
    expect((await screen.findByRole("alert")).textContent).toContain("not in the expected shape");
  });
});

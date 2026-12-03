import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Shell, shellErrorMessage, type ShellError } from "../../src/shell";
import { networkSpy } from "./helpers";

let net: ReturnType<typeof networkSpy>;
beforeEach(() => {
  net = networkSpy();
  // React reports caught render errors on console.error; keep output quiet.
  vi.spyOn(console, "error").mockImplementation(() => {});
});
afterEach(() => {
  cleanup();
  net.restore();
});

function Throws(): never {
  throw new Error("mock screen failure");
}

describe("shell_errors_typed_zero_writes", () => {
  it("shell_errors_typed_zero_writes: typed error union and messages", () => {
    const nf: ShellError = { kind: "not_found", route: "nope" };
    const sf: ShellError = { kind: "screen_failed", destination: "stock" };
    expect(shellErrorMessage(nf)).toContain("nope");
    expect(shellErrorMessage(sf)).toContain("Stock");
  });

  it("shell_errors_typed_zero_writes: unknown route shows not_found in #content; nav still works", () => {
    const { container, getByRole } = render(<Shell route="no-such-page" />);
    const notice = container.querySelector("#content > .notice");
    expect(notice?.textContent).toBe(shellErrorMessage({ kind: "not_found", route: "no-such-page" }));
    expect(container.querySelector("#nav")).not.toBeNull();
    expect(container.querySelector("footer")).not.toBeNull();
    fireEvent.click(getByRole("button", { name: "Stock" }));
    expect(container.querySelector("#content .notice")).toBeNull();
    expect(container.querySelector("#title")?.textContent).toBe("Stock");
    expect(container.querySelector("#nav button.active")?.textContent).toBe("Stock");
    expect(net.total()).toBe(0);
  });

  it("shell_errors_typed_zero_writes: throwing screen shows screen_failed in #content; nav still works", () => {
    const { container, getByRole } = render(
      <Shell screens={{ stock: Throws, today: () => <p>today ok</p> }} route="stock" />,
    );
    const notice = container.querySelector("#content > .notice");
    expect(notice?.textContent).toBe(shellErrorMessage({ kind: "screen_failed", destination: "stock" }));
    expect(container.querySelector("#nav")).not.toBeNull();
    expect(container.querySelector("#title")?.textContent).toBe("Stock");
    fireEvent.click(getByRole("button", { name: "Today" }));
    expect(container.querySelector("#content")?.textContent).toBe("today ok");
    expect(container.querySelector("#nav button.active")?.textContent).toBe("Today");
    fireEvent.click(getByRole("button", { name: "Stock" }));
    expect(container.querySelector("#content > .notice")).not.toBeNull();
    expect(net.total()).toBe(0);
  });
});

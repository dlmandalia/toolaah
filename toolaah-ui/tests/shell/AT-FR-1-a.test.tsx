import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { Shell } from "../../src/shell";
import { NAV_LABELS, networkSpy, sources } from "./helpers";

let net: ReturnType<typeof networkSpy>;
beforeEach(() => {
  net = networkSpy();
});
afterEach(() => {
  cleanup();
  net.restore();
});

describe("AT-FR-1-a", () => {
  it("AT-FR-1-a: clicking through all eleven destinations makes zero network calls", () => {
    const { container, getByRole } = render(<Shell />);
    for (const label of NAV_LABELS) {
      fireEvent.click(getByRole("button", { name: label }));
    }
    fireEvent.click(getByRole("button", { name: "+ New booking" }));
    expect(net.total()).toBe(0);
    expect(container.ownerDocument.querySelector("input[type=password]")).toBeNull();
    expect(container.ownerDocument.querySelector("#loginForm")).toBeNull();
  });

  it("AT-FR-1-a: no login, password or browser storage in src/shell or src/components", () => {
    for (const [path, text] of sources()) {
      expect(text, path).not.toMatch(/login|password|localStorage|sessionStorage|document\.cookie/i);
    }
  });
});

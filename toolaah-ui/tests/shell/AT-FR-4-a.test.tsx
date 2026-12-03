import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { Shell } from "../../src/shell";
import { NAV_LABELS, sources } from "./helpers";

afterEach(cleanup);

describe("AT-FR-4-a", () => {
  it("AT-FR-4-a: with no user or role, every nav item and + New booking is present and enabled", () => {
    const { container } = render(<Shell />);
    const buttons = [...container.querySelectorAll<HTMLButtonElement>("#nav button")];
    expect(buttons.map((b) => b.textContent)).toEqual(NAV_LABELS);
    for (const b of buttons) {
      expect(b.disabled).toBe(false);
      expect(b.hidden).toBe(false);
    }
    const booking = container.querySelector<HTMLButtonElement>("header button.primary");
    expect(booking?.textContent).toBe("+ New booking");
    expect(booking?.disabled).toBe(false);
  });

  it("AT-FR-4-a: no role, permission or isAdmin checks in src/shell or src/components", () => {
    for (const [path, text] of sources([".ts", ".tsx"])) {
      // ARIA role attributes (role="status") are allowed.
      const code = text.replace(/role="[^"]*"/g, "");
      expect(code, path).not.toMatch(/\brole|permission|isAdmin/i);
    }
  });
});

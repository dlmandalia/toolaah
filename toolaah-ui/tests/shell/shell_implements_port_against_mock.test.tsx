import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { DESTINATIONS, Shell, type ScreenMap } from "../../src/shell";
import { HEADINGS, NAV_LABELS } from "./helpers";

afterEach(cleanup);

const mocks: ScreenMap = Object.fromEntries(
  DESTINATIONS.map((d) => [d.id, () => <p data-mock={d.id}>mock {d.id}</p>]),
);

function activeButtons(container: HTMLElement) {
  return [...container.querySelectorAll("#nav button.active")];
}

describe("shell_implements_port_against_mock", () => {
  it("shell_implements_port_against_mock: opens on Overview", () => {
    const { container } = render(<Shell screens={mocks} />);
    const active = activeButtons(container);
    expect(active).toHaveLength(1);
    expect(active[0].textContent).toBe("Overview");
    expect(active[0].getAttribute("aria-current")).toBe("page");
    expect(container.querySelector("#title")?.textContent).toBe("Overview");
    expect(container.querySelector("#content [data-mock=overview]")).not.toBeNull();
  });

  it("shell_implements_port_against_mock: each nav click shows its mock and updates the header", () => {
    const { container, getByRole } = render(<Shell screens={mocks} />);
    expect(DESTINATIONS.map((d) => d.label)).toEqual(NAV_LABELS);
    for (const d of DESTINATIONS) {
      fireEvent.click(getByRole("button", { name: d.label }));
      const active = activeButtons(container);
      expect(active).toHaveLength(1);
      expect(active[0].textContent).toBe(d.label);
      expect(active[0].getAttribute("aria-current")).toBe("page");
      expect(container.querySelectorAll("#nav [aria-current]")).toHaveLength(1);
      expect(container.querySelector("#content")?.textContent).toBe(`mock ${d.id}`);
      const [title, subtitle] = HEADINGS[d.label];
      expect(container.querySelector("#title")?.textContent).toBe(title);
      expect(container.querySelector("#subtitle")?.textContent).toBe(subtitle);
    }
  });

  it("shell_implements_port_against_mock: an empty screen map shows the placeholder everywhere", () => {
    const { container, getByRole } = render(<Shell screens={{}} />);
    for (const d of DESTINATIONS) {
      fireEvent.click(getByRole("button", { name: d.label }));
      const panels = container.querySelectorAll("#content > .panel");
      expect(panels).toHaveLength(1);
      expect(panels[0].textContent).toContain(d.label);
      expect(panels[0].textContent).toContain("Not built yet");
      expect(container.querySelector("#content .notice")).toBeNull();
    }
  });

  it("shell_implements_port_against_mock: a requested route opens that destination", () => {
    const { container } = render(<Shell screens={mocks} route="deliveries" />);
    expect(activeButtons(container)[0].textContent).toBe("Delivery Dashboard");
    expect(container.querySelector("#title")?.textContent).toBe("Deliveries");
  });

  it("shell_implements_port_against_mock: + New booking calls the handler, and is inert without one", () => {
    let calls = 0;
    const { getByRole, unmount } = render(<Shell onNewBooking={() => calls++} />);
    fireEvent.click(getByRole("button", { name: "+ New booking" }));
    expect(calls).toBe(1);
    unmount();
    const r = render(<Shell />);
    const b = r.getByRole("button", { name: "+ New booking" }) as HTMLButtonElement;
    expect(b.disabled).toBe(false);
    fireEvent.click(b);
    expect(r.container.querySelector("#title")?.textContent).toBe("Overview");
  });

  it("shell_implements_port_against_mock: nav items are native buttons reachable by keyboard", () => {
    const { container } = render(<Shell />);
    for (const b of container.querySelectorAll<HTMLButtonElement>("#nav button")) {
      expect(b.tagName).toBe("BUTTON");
      expect(b.tabIndex).toBe(0);
      b.focus();
      expect(document.activeElement).toBe(b);
    }
  });
});

import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ToastProvider, useToast } from "../../src/components";

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function Trigger() {
  const toast = useToast();
  return <button onClick={() => toast("Saved")}>go</button>;
}

describe("toast_host", () => {
  it("toast_host: #toast is hidden, shows the text, then hides after 4500 ms", () => {
    const { container, getByText } = render(
      <ToastProvider>
        <Trigger />
      </ToastProvider>,
    );
    const el = container.querySelector("#toast");
    expect(el?.getAttribute("role")).toBe("status");
    expect(el?.classList.contains("hidden")).toBe(true);
    fireEvent.click(getByText("go"));
    expect(el?.textContent).toBe("Saved");
    expect(el?.classList.contains("hidden")).toBe(false);
    act(() => {
      vi.advanceTimersByTime(4499);
    });
    expect(el?.classList.contains("hidden")).toBe(false);
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(el?.classList.contains("hidden")).toBe(true);
  });
});

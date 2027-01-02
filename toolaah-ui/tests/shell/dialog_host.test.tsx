import { cleanup, fireEvent, render } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { DialogProvider, useDialog } from "../../src/components";

afterEach(cleanup);

function Trigger() {
  const dialog = useDialog();
  return (
    <>
      <button onClick={() => dialog.open(<h2 id="modalTitle">Hello</h2>)}>open</button>
      <button onClick={() => dialog.close()}>shut</button>
    </>
  );
}

describe("dialog_host", () => {
  it("dialog_host: opens content inside dialog#modal > #modalBody and closes it", () => {
    const { container, getByText } = render(
      <DialogProvider>
        <Trigger />
      </DialogProvider>,
    );
    const dialog = container.querySelector<HTMLDialogElement>("dialog#modal");
    expect(dialog?.getAttribute("aria-labelledby")).toBe("modalTitle");
    expect(dialog?.open).toBe(false);
    expect(container.querySelector("#modalBody")?.textContent).toBe("");
    fireEvent.click(getByText("open"));
    expect(dialog?.open).toBe(true);
    expect(container.querySelector("dialog#modal > #modalBody > h2#modalTitle")?.textContent).toBe("Hello");
    fireEvent.click(getByText("shut"));
    expect(dialog?.open).toBe(false);
  });

  it("dialog_host: as the prototype, a closed dialog keeps its last content; each open mounts afresh (CR-222)", () => {
    function Counter() {
      const [n, setN] = useState(0);
      return <button onClick={() => setN(n + 1)}>{`count ${n}`}</button>;
    }
    function Opener() {
      const dialog = useDialog();
      return (
        <>
          <button onClick={() => dialog.open(<Counter />)}>open</button>
          <button onClick={() => dialog.close()}>shut</button>
        </>
      );
    }
    const { container, getByText } = render(
      <DialogProvider>
        <Opener />
      </DialogProvider>,
    );
    const dialog = container.querySelector<HTMLDialogElement>("dialog#modal");
    fireEvent.click(getByText("open"));
    fireEvent.click(getByText("count 0"));
    fireEvent.click(getByText("shut"));
    expect(dialog?.open).toBe(false);
    expect(container.querySelector("#modalBody")?.textContent).toBe("count 1");
    fireEvent.click(getByText("open"));
    expect(dialog?.open).toBe(true);
    expect(container.querySelector("#modalBody")?.textContent).toBe("count 0");
  });
});

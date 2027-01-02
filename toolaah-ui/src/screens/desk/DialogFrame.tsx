import type { ReactNode } from "react";

/** The prototype's dialog(title, body): `h2#modalTitle`, the body, then the `.actions` Close row. */
export function DialogFrame({ title, close, children }: { title: string; close: () => void; children?: ReactNode }) {
  return (
    <>
      <h2 id="modalTitle">{title}</h2>
      {children}
      <div className="actions">
        <button type="button" onClick={close}>
          Close
        </button>
      </div>
    </>
  );
}

/** What a dialog body gets from the screen that opens it. */
export type DialogUi = { close: () => void; toast: (text: string) => void; now: () => Date };

import { createContext, Fragment, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

export type DialogControls = {
  /** Shows `content` inside `dialog#modal > #modalBody` as a modal. */
  open: (content: ReactNode) => void;
  close: () => void;
};

const DialogContext = createContext<DialogControls>({ open: () => {}, close: () => {} });

/**
 * Renders children, then the prototype's `dialog#modal` host. As the prototype's dialog(), closing leaves the
 * last content in the closed dialog until the next open, and each open mounts its content afresh.
 */
export function DialogProvider({ children }: { children?: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  const [content, setContent] = useState<{ node: ReactNode; n: number } | null>(null);

  useEffect(() => {
    const dialog = ref.current;
    if (dialog && content !== null && !dialog.open) dialog.showModal();
  }, [content]);

  const controls = useMemo<DialogControls>(
    () => ({
      open: (node) => setContent((c) => ({ node, n: (c?.n ?? 0) + 1 })),
      close: () => ref.current?.close(),
    }),
    [],
  );

  return (
    <DialogContext.Provider value={controls}>
      {children}
      <dialog id="modal" aria-labelledby="modalTitle" ref={ref}>
        <div id="modalBody">{content && <Fragment key={content.n}>{content.node}</Fragment>}</div>
      </dialog>
    </DialogContext.Provider>
  );
}

export function useDialog(): DialogControls {
  return useContext(DialogContext);
}

import { createContext, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

export type DialogControls = {
  /** Shows `content` inside `dialog#modal > #modalBody` as a modal. */
  open: (content: ReactNode) => void;
  close: () => void;
};

const DialogContext = createContext<DialogControls>({ open: () => {}, close: () => {} });

/** Renders children, then the prototype's `dialog#modal` host. */
export function DialogProvider({ children }: { children?: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  const [content, setContent] = useState<ReactNode>(null);

  useEffect(() => {
    const dialog = ref.current;
    if (dialog && content !== null && !dialog.open) dialog.showModal();
  }, [content]);

  const controls = useMemo<DialogControls>(
    () => ({
      open: setContent,
      close: () => ref.current?.close(),
    }),
    [],
  );

  return (
    <DialogContext.Provider value={controls}>
      {children}
      <dialog id="modal" aria-labelledby="modalTitle" ref={ref} onClose={() => setContent(null)}>
        <div id="modalBody">{content}</div>
      </dialog>
    </DialogContext.Provider>
  );
}

export function useDialog(): DialogControls {
  return useContext(DialogContext);
}

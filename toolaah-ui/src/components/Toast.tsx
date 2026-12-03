import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";

/** How long a toast stays visible, as in the prototype's toast(s). */
export const TOAST_MS = 4500;

type ShowToast = (text: string) => void;

const ToastContext = createContext<ShowToast>(() => {});

/** Renders children, then the prototype's `#toast` status host. */
export function ToastProvider({ children }: { children?: ReactNode }) {
  const [text, setText] = useState("");
  const [visible, setVisible] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);

  const show = useCallback<ShowToast>((s) => {
    clearTimeout(timer.current);
    setText(s);
    setVisible(true);
    timer.current = setTimeout(() => setVisible(false), TOAST_MS);
  }, []);

  useEffect(() => () => clearTimeout(timer.current), []);

  return (
    <ToastContext.Provider value={show}>
      {children}
      <div id="toast" role="status" className={visible ? undefined : "hidden"}>
        {text}
      </div>
    </ToastContext.Provider>
  );
}

/** Returns toast(s): shows `s` in `#toast` for 4500 ms. */
export function useToast(): ShowToast {
  return useContext(ToastContext);
}

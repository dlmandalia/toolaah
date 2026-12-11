import type { ReactNode } from "react";

export function Badge({ variant, children }: { variant?: "amber"; children?: ReactNode }) {
  return <span className={variant ? `badge ${variant}` : "badge"}>{children}</span>;
}

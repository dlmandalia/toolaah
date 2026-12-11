import type { ButtonHTMLAttributes } from "react";

export type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & { variant?: "primary" };

/** Prototype button; `primary` maps to `.primary`. */
export function Button({ variant, ...rest }: ButtonProps) {
  return <button className={variant} {...rest} />;
}

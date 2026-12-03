import { LibError } from "./errors";
import type { PricingType } from "./types";

/** Display name for every `pricing_type`; a missing key is a type error. */
export const PRICING_NAMES: Readonly<Record<PricingType, string>> = Object.freeze({
  FIXED_MCX: "Fixed (MCX)",
  UNFIXED_MCX_LATER: "Unfixed (MCX later)",
  OUTRIGHT: "Outright",
  SPOT_USD: "Spot (USD)",
});

/** Returns the display name of a `pricing_type`; any other value raises `UNKNOWN_PRICING_TYPE`. */
export function pricingName(value: string): string {
  if (!Object.hasOwn(PRICING_NAMES, value)) {
    throw new LibError("UNKNOWN_PRICING_TYPE", `unknown pricing_type: ${value}`);
  }
  return PRICING_NAMES[value as PricingType];
}

import { useId } from "react";
import type { TradeCreate } from "../../api/gen";
import { SPOT_FIELDS, scaleOf, type SpotError, type SpotField, type SpotInputs } from "./spot";

const LABELS: Record<SpotField, string> = {
  spot_usd_oz_e4: "USD spot / oz",
  spot_prem_usd_oz_e4: "USD premium / oz",
  fx_usd_inr_e4: "USD/INR rate",
  duty_inr_per_unit_paise: "Duty INR / unit",
};

export function spotErrorText({ field, kind }: SpotError): string {
  switch (kind) {
    case "empty":
      return "Required";
    case "not_decimal":
      return "Enter a plain number, like 53.17";
    case "too_many_decimals":
      return `Use at most ${scaleOf(field)} decimal places`;
    case "negative":
      return "Must not be negative";
    case "zero":
      return "Must be greater than zero";
    case "out_of_range":
      return "Number is too large";
  }
}

export type SpotSectionProps = {
  pricingType: TradeCreate["pricing_type"];
  /** Spot fields are the same for buy and sell (FR-58). */
  side: TradeCreate["side"];
  values: SpotInputs;
  errors?: SpotError[];
  onChange: (field: SpotField, value: string) => void;
};

/** SPOT_USD inputs; renders nothing for any other pricing type. */
export function SpotSection({ pricingType, values, errors = [], onChange }: SpotSectionProps) {
  const id = useId();
  if (pricingType !== "SPOT_USD") return null;
  return (
    <div className="formgrid">
      {SPOT_FIELDS.map((field) => {
        const error = errors.find((e) => e.field === field);
        const errorId = `${id}-${field}-error`;
        return (
          <label key={field}>
            {LABELS[field]}
            <input
              type="text"
              inputMode="decimal"
              name={field}
              value={values[field]}
              aria-invalid={error ? true : undefined}
              aria-describedby={error ? errorId : undefined}
              onChange={(e) => onChange(field, e.target.value)}
            />
            {error && (
              <span className="help" id={errorId}>
                {spotErrorText(error)}
              </span>
            )}
          </label>
        );
      })}
    </div>
  );
}

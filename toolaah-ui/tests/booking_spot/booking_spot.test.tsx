import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Trade, TradeCreate } from "../../src/api/gen";
import fixture from "../../../contracts/fixtures/prd/fr-58-spot.json";
import {
  SpotSection,
  TaxLines,
  saveSpot,
  spotDisplay,
  toSpotFragment,
  type CreateTradeSend,
  type SpotError,
  type SpotInputs,
} from "../../src/screens/booking_spot";

afterEach(cleanup);

const PRD_INPUTS: SpotInputs = {
  spot_usd_oz_e4: "53.17",
  spot_prem_usd_oz_e4: "0.55",
  fx_usd_inr_e4: "94.53",
  duty_inr_per_unit_paise: "24612",
};

const request = fixture.request as TradeCreate;

const SPOT_KEYS = [
  "spot_usd_oz_e4",
  "spot_prem_usd_oz_e4",
  "fx_usd_inr_e4",
  "duty_inr_per_unit_paise",
] as const;

function baseOf(req: TradeCreate): TradeCreate {
  const base: TradeCreate = { ...req };
  for (const key of SPOT_KEYS) delete base[key];
  return base;
}

const SIDES = ["buy", "sell"] as const;

describe("AT-FR-58-a", () => {
  it("converts the PRD inputs to the fixture spot strings", () => {
    const result = toSpotFragment(PRD_INPUTS);
    expect(result).toEqual({
      ok: true,
      value: {
        spot_usd_oz_e4: fixture.request.spot_usd_oz_e4,
        spot_prem_usd_oz_e4: fixture.request.spot_prem_usd_oz_e4,
        fx_usd_inr_e4: fixture.request.fx_usd_inr_e4,
        duty_inr_per_unit_paise: fixture.request.duty_inr_per_unit_paise,
      },
    });
  });

  it("trims surrounding whitespace", () => {
    const result = toSpotFragment({ ...PRD_INPUTS, spot_usd_oz_e4: "  53.17 " });
    expect(result.ok && result.value.spot_usd_oz_e4).toBe("531700");
  });

  for (const side of SIDES) {
    it(`renders the four inputs for SPOT_USD on ${side}`, () => {
      render(
        <SpotSection pricingType="SPOT_USD" side={side} values={PRD_INPUTS} onChange={() => {}} />,
      );
      expect(screen.getAllByRole("textbox")).toHaveLength(4);
      expect((screen.getByLabelText(/USD spot/i) as HTMLInputElement).value).toBe("53.17");
      expect((screen.getByLabelText(/premium/i) as HTMLInputElement).value).toBe("0.55");
      expect((screen.getByLabelText(/USD\/INR/i) as HTMLInputElement).value).toBe("94.53");
      expect((screen.getByLabelText(/duty/i) as HTMLInputElement).value).toBe("24612");
    });

    for (const pricingType of ["FIXED_MCX", "UNFIXED_MCX_LATER", "OUTRIGHT"] as const) {
      it(`renders no inputs for ${pricingType} on ${side}`, () => {
        const { container } = render(
          <SpotSection
            pricingType={pricingType}
            side={side}
            values={PRD_INPUTS}
            onChange={() => {}}
          />,
        );
        expect(container.querySelectorAll("input")).toHaveLength(0);
      });
    }
  }
});

describe("AT-FR-59-a", () => {
  it("sell shows GST 3% and TDS 0.10%, no TCS", () => {
    const { container } = render(
      <TaxLines side="sell" amounts={{ gst: "300000", tds: "10000", tcs: "0" }} tdsRateBp={10} />,
    );
    const rows = Array.from(container.querySelectorAll(".row")).map((r) => r.textContent);
    expect(rows).toEqual(["GST 3%₹3,000.00", "TDS 0.10%₹100.00"]);
    expect(container.textContent).not.toMatch(/TCS/);
  });

  it("buy shows TDS 0.05% only, no GST or TCS", () => {
    const { container } = render(
      <TaxLines side="buy" amounts={{ gst: "0", tds: "5000", tcs: "0" }} tdsRateBp={5} />,
    );
    const rows = Array.from(container.querySelectorAll(".row")).map((r) => r.textContent);
    expect(rows).toEqual(["TDS 0.05%₹50.00"]);
    expect(container.textContent).not.toMatch(/GST|TCS/);
  });

  it("formats paise with Indian grouping", () => {
    render(
      <TaxLines side="sell" amounts={{ gst: "10000000", tds: "0", tcs: "0" }} tdsRateBp={10} />,
    );
    expect(screen.getByText("₹1,00,000.00")).toBeTruthy();
  });

  it("shows an empty state without amounts, never ₹0.00", () => {
    for (const side of SIDES) {
      const { container, unmount } = render(<TaxLines side={side} tdsRateBp={10} />);
      expect(screen.getByText("Tax shown after pricing")).toBeTruthy();
      expect(container.textContent).not.toContain("₹0.00");
      expect(container.querySelectorAll(".row")).toHaveLength(0);
      unmount();
    }
  });
});

describe("booking_spot_implements_port_against_mock", () => {
  it("sends the base request plus the four spot keys exactly once", () => {
    const send = vi.fn<CreateTradeSend<string>>(() => "sent");
    const result = saveSpot(baseOf(request), PRD_INPUTS, send);
    expect(result).toEqual({ ok: true, sent: "sent" });
    expect(send).toHaveBeenCalledTimes(1);
    expect(send.mock.calls[0][0]).toEqual(fixture.request);
  });

  it("adds no spot keys when pricing type is not SPOT_USD", () => {
    const send = vi.fn<CreateTradeSend<void>>();
    const base: TradeCreate = { ...baseOf(request), pricing_type: "FIXED_MCX" };
    saveSpot(base, PRD_INPUTS, send);
    expect(send).toHaveBeenCalledTimes(1);
    expect(send.mock.calls[0][0]).toEqual(base);
  });

  it("accepts negative and zero premium and zero duty", () => {
    const neg = toSpotFragment({ ...PRD_INPUTS, spot_prem_usd_oz_e4: "-0.55" });
    expect(neg.ok && neg.value.spot_prem_usd_oz_e4).toBe("-5500");
    const zero = toSpotFragment({
      ...PRD_INPUTS,
      spot_prem_usd_oz_e4: "0",
      duty_inr_per_unit_paise: "0",
    });
    expect(zero.ok && zero.value.spot_prem_usd_oz_e4).toBe("0");
    expect(zero.ok && zero.value.duty_inr_per_unit_paise).toBe("0");
  });

  it("displays a saved trade and round-trips", () => {
    const trade = { ...request, id: 1, ref: "T-1", version: 1, reallot_state: "DONE" } as Trade;
    const shown = spotDisplay(trade);
    expect(shown).toEqual(PRD_INPUTS);
    const back = toSpotFragment(shown);
    expect(back).toEqual({
      ok: true,
      value: {
        spot_usd_oz_e4: "531700",
        spot_prem_usd_oz_e4: "5500",
        fx_usd_inr_e4: "945300",
        duty_inr_per_unit_paise: "2461200",
      },
    });
    const missing = spotDisplay({ ...trade, fx_usd_inr_e4: undefined });
    expect(missing.fx_usd_inr_e4).toBe("");
    expect(spotDisplay({ ...trade, spot_prem_usd_oz_e4: "-5500" }).spot_prem_usd_oz_e4).toBe(
      "-0.55",
    );
  });
});

describe("booking_spot_errors_typed_zero_writes", () => {
  const cases: Array<[string, Partial<SpotInputs>, SpotError, RegExp]> = [
    ["empty spot", { spot_usd_oz_e4: "" }, { field: "spot_usd_oz_e4", kind: "empty" }, /required/i],
    ["abc FX", { fx_usd_inr_e4: "abc" }, { field: "fx_usd_inr_e4", kind: "not_decimal" }, /plain number/i],
    ["1,000 duty", { duty_inr_per_unit_paise: "1,000" }, { field: "duty_inr_per_unit_paise", kind: "not_decimal" }, /plain number/i],
    ["5 dp spot", { spot_usd_oz_e4: "53.12345" }, { field: "spot_usd_oz_e4", kind: "too_many_decimals" }, /4 decimal/i],
    ["3 dp duty", { duty_inr_per_unit_paise: "1.234" }, { field: "duty_inr_per_unit_paise", kind: "too_many_decimals" }, /2 decimal/i],
    ["-1 spot", { spot_usd_oz_e4: "-1" }, { field: "spot_usd_oz_e4", kind: "negative" }, /negative/i],
    ["0 FX", { fx_usd_inr_e4: "0" }, { field: "fx_usd_inr_e4", kind: "zero" }, /greater than zero/i],
    ["-1 duty", { duty_inr_per_unit_paise: "-1" }, { field: "duty_inr_per_unit_paise", kind: "negative" }, /negative/i],
    ["20-digit spot", { spot_usd_oz_e4: "12345678901234567890" }, { field: "spot_usd_oz_e4", kind: "out_of_range" }, /too large/i],
  ];

  for (const [name, patch, expected, message] of cases) {
    it(`${name}: typed error, zero sends, message by the field`, () => {
      const send = vi.fn<CreateTradeSend<void>>();
      const inputs = { ...PRD_INPUTS, ...patch };
      const result = saveSpot(baseOf(request), inputs, send);
      expect(result.ok).toBe(false);
      if (result.ok) return;
      expect(result.errors).toContainEqual(expected);
      expect(send).toHaveBeenCalledTimes(0);

      render(
        <SpotSection
          pricingType="SPOT_USD"
          side="sell"
          values={inputs}
          errors={result.errors}
          onChange={() => {}}
        />,
      );
      const input = screen
        .getAllByRole("textbox")
        .find((el) => el.getAttribute("name") === expected.field);
      expect(input).toBeTruthy();
      expect(input?.getAttribute("aria-invalid")).toBe("true");
      const describedBy = input?.getAttribute("aria-describedby") ?? "";
      const note = document.getElementById(describedBy);
      expect(note?.textContent).toMatch(message);
      expect(input?.closest("label")?.contains(note)).toBe(true);
    });
  }

  it("never throws and produces no fragment on failure", () => {
    const result = toSpotFragment({
      spot_usd_oz_e4: "",
      spot_prem_usd_oz_e4: "1e3",
      fx_usd_inr_e4: "+94",
      duty_inr_per_unit_paise: "99999999999999999.99",
    });
    expect(result).toEqual({
      ok: false,
      errors: [
        { field: "spot_usd_oz_e4", kind: "empty" },
        { field: "spot_prem_usd_oz_e4", kind: "not_decimal" },
        { field: "fx_usd_inr_e4", kind: "not_decimal" },
        { field: "duty_inr_per_unit_paise", kind: "out_of_range" },
      ],
    });
  });
});

import { describe, expect, it } from "vitest";
import { formatMoney, formatRoundOff, roundRupee } from "../../src/lib";
import { readRepoFile } from "./fixtures";

type Case = { input_paise: string; expected: { rounded_paise: string; round_off_paise: string } };

describe("AT-FR-45-a", () => {
  it("matches every case in contracts/fixtures/prd/fr-45-rounding.json", () => {
    const fixture = JSON.parse(readRepoFile("contracts/fixtures/prd/fr-45-rounding.json")) as { cases: Case[] };
    expect(fixture.cases.length).toBeGreaterThan(0);
    for (const c of fixture.cases) {
      expect(roundRupee(c.input_paise)).toEqual({
        rounded: c.expected.rounded_paise,
        round_off: c.expected.round_off_paise,
      });
    }
  });

  it("rounds negative halves away from zero like Money::round_rupee", () => {
    expect(roundRupee("-1050")).toEqual({ rounded: "-1100", round_off: "-50" });
    expect(roundRupee("-1049")).toEqual({ rounded: "-1000", round_off: "49" });
    expect(roundRupee("0")).toEqual({ rounded: "0", round_off: "0" });
  });

  it("shows the round-off with a sign and two decimals", () => {
    expect(formatRoundOff("-49")).toBe("−₹0.49");
    expect(formatRoundOff("50")).toBe("+₹0.50");
    expect(formatRoundOff("0")).toBe("+₹0.00");
  });

  it("shows paise only when non-zero", () => {
    expect(formatMoney("1049")).toBe("₹10.49");
    expect(formatMoney("1100")).toBe("₹11");
    expect(formatMoney("-5")).toBe("−₹0.05");
  });
});

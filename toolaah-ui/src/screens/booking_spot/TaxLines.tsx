import type { Money, TradeCreate } from "../../api/gen";
import { formatBp, formatPaise } from "./format";

/** M08 tax amounts in paise (contracts/ports dto.rs `TaxLines`). Display only. */
export type TaxAmounts = { gst: Money; tds: Money; tcs: Money };

export type TaxLinesProps = {
  side: TradeCreate["side"];
  amounts?: TaxAmounts;
  /** TDS rate in integer basis points (10 = 0.10%). */
  tdsRateBp: number;
};

/** FR-59: sell shows GST 3% + TDS, buy shows TDS only; TCS is never shown. */
export function TaxLines({ side, amounts, tdsRateBp }: TaxLinesProps) {
  if (!amounts) return <p className="empty help">Tax shown after pricing</p>;
  return (
    <div>
      {side === "sell" && (
        <div className="row">
          <div>GST 3%</div>
          <div className="amount">{formatPaise(amounts.gst)}</div>
        </div>
      )}
      <div className="row">
        <div>TDS {formatBp(tdsRateBp)}</div>
        <div className="amount">{formatPaise(amounts.tds)}</div>
      </div>
    </div>
  );
}

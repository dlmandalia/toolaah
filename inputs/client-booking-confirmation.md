# Client booking confirmation template

Source: Hanuman CEO 28-11 11:40 IST and ADR-024; layout aligned with `04-lld/07-delta-v038-confirm.md` §2. Owner unit: U2.43. LKE-20 issue #221 format.

Fixed text: the header `*Religo Ventures LLP*`, the field labels, and the sign-off. Trade-filled fields are marked below.

Removed from the body: Rate Applied, transaction number (keep internally for dedupe), round-off line.

Send only when premium and the reference rate are both booked. Demo-only: real sends stay off until Dipen approves in his own words. Client trades only; our purchases have no payable line.

## Silver example (sheet peti, else ceil(kg/30))

```
Order Confirmed:

*Religo Ventures LLP*

Client Name:  SUSHWANI JEWELLERS
Product Name:  SILVER
Reference Rate (MCX):  *₹1,53,752 / 1 KG* (excl. GST)
Premium:  *-₹300 / 1 KG*
Product Quantity:  *955 Kg/ 32 Peti*
Buy/Sell Type:  Buy

Time:27-11-26_01:08:05 PM

*RTGS PAYABLE AFTER TDS(0.1%) = APPROXIMATELY ₹15,07,96,513*

Thank You & Regards,
Religo Ventures LLP
```

Quantity form: bold, e.g. `60 Kg/ 2 Peti`. Units: silver `/ 1 KG`, gold `/ 10 GM` (grams, no peti). `(excl. GST)` default ON, after the Reference Rate (MCX) value, outside the asterisks. Premium is signed, e.g. `−₹100 / 1 KG`. Time: `Time:DD-MM-YY_hh:mm:ss AM/PM`. Payable: `*RTGS PAYABLE AFTER TDS(0.1%) = APPROXIMATELY ₹X*` with X = bill×1.03 − 0.1% of pre-GST value, whole rupee, Indian commas.

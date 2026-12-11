# Client booking confirmation (AMS "Order Confirmed")

Committed template for the client confirmation body (LKE-20 issue #221 format; ADR-024,
Hanuman 28-11 11:40 IST). The exact layout and field rules are in
`04-lld/07-delta-v038-confirm.md` §2; this file follows §2.1 (serial 111). Built by
`toolaah_notify::client_confirm::body`.

**Demo-only:** real sends stay off until Dipen approves in his own words. This unit only
queues rows; it sends nothing.

## Template (§2.1)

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

Lines are joined with `\n`; there is no trailing newline.

## Fixed text

- `Order Confirmed:` (first line), then a blank line.
- `*Religo Ventures LLP*` (header), then a blank line.
- Field labels, each followed by two spaces: `Client Name:  `, `Product Name:  `,
  `Reference Rate (MCX):  `, `Premium:  `, `Product Quantity:  `, `Buy/Sell Type:  `.
- `Time:` label, no space after the colon, after one blank line.
- Sign-off after one blank line: `Thank You & Regards,` / `Religo Ventures LLP`.
- Not in the body: Rate Applied, transaction number (kept internally for dedupe), round-off line.

## Trade-filled fields

- Client Name: booking nickname, or the legal name once recorded; plain text.
- Product Name: from the Settings product list (FR-134); plain text.
- Reference Rate (MCX): MCX rate per unit, `*₹<Indian commas> / 1 KG*` (silver) or `/ 10 GM*` (gold), then ` (excl. GST)` when the setting is ON (default ON; FR-138).
- Premium: signed premium per unit, `*-₹300 / 1 KG*`; the `-` stays inside the bold span; never `(excl. GST)`.
- Product Quantity: silver `*<kg> Kg/ <peti> Peti*`, peti entered else ceil(kg/30) (FR-125); gold `*<grams> GM*`, no peti.
- Buy/Sell Type: the client side of the trade, `Buy` or `Sell`.
- Time: IST wall clock, `DD-MM-YY_hh:mm:ss AM/PM`.
- Payable line (Client Buy only, after one blank line): Settings wording, default `*RTGS PAYABLE AFTER TDS(<rate>) = APPROXIMATELY ₹<amount>*` (FR-131); `<rate>` = TDS percent, `<amount>` = U2.42 payable on bill (MCX + premium) x booked units, whole INR with Indian commas. Client Sell has no payable line.

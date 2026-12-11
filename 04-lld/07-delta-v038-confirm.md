# LLD W2/W3 delta v0.38: client confirmation body + trigger v0.2, 27-11-26
Nila. Sources (re-read this turn): `02-prd-confirm.md` v0.39, `inputs/ams-order-confirmed-golden.md` (Lakshmana final 21:08 top note; **Template** and **s111 sample** body sections authoritative; AMS sample / Open items / changelog are history only). Rulings: Lakshmana 21:00 + 21:06 (relayed Dipen). Do not edit 02-prd*, 03-hld*, ADRs, gates, or the golden file. This file **supersedes** `06-delta-v032-data.md` §2 for confirmation body and the FR-141 trigger (gate/payable math in 06-delta stand). Owner: **U2.43**. No new unit. INDEX 201. Serial stays `trade_id` internally; it is **not** a body line.

## 1 Trigger (FR-141, FR-73)
Enqueue only when a **client** trade is complete **and both** premium and MCX reference rate are booked. If either is missing: 0 rows, no send, **no** omit-line + FR-2 warn. INCOMPLETE or supplier/purchase: 0 rows (B1; 06-delta). After both are booked: send once. All N numbers in one handoff txn (V12, 06-delta).

**Demo-only / committed template (ADR-024, Hanuman 28-11 11:40 IST).** Real sends stay off until Dipen approves in his own words. The committed body template is `inputs/client-booking-confirmation.md` (LKE-20 issue #221 format). Field rules below still apply.

**Guard vs txn/lock/budget:** field check on the already-read trade at U2.43 enqueue. **No new lock, no F8 change, no NFR-2/handoff budget change.**

Tests (U2.43 / U3.25): no confirm if MCX missing; no confirm if premium missing; after the missing field is booked, send once; bodies match §2.

## 2 Expected lines (from the fixed golden body)
Exact layout, spacing, and punctuation come from the golden **Template** and **s111 sample**. **No 'Rate Applied' line. No 'Transaction No' line** (serial is `trade_id` only). Two spaces after each field-label colon (`Client Name:  `). `Time:` has no space before the date. One blank line between Time and the payable line. Peti = entered count, else ceil(kg/30) (FR-125).

**'(excl. GST)' goes after the Reference Rate (MCX) value** (outside the asterisks), not after Premium. Settings flag default ON (FR-138 as corrected by Lakshmana 21:06 / golden 21:08). OFF: that suffix is absent.

### 2.1 Serial 111 (silver; excl. GST ON; Client Buy) — verified equal to the golden s111 sample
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

Field rules (FR-130, 131, 134, 138, 140):
- Header and sign-off: `*Religo Ventures LLP*` / `Religo Ventures LLP`.
- Client Name: booking nickname, or names-gst legal name once recorded.
- Product Name: from Settings product list (FR-134); s111 = `SILVER`.
- `Reference Rate (MCX):  *₹<mcx, Indian commas> / <unit>*` then, if the flag is ON, ` (excl. GST)`; then `Premium:  *<signed ₹prem, Indian commas> / <unit>*`. Units: silver `/ 1 KG`, gold default `/ 10 GM`. Signed premium keeps the sign inside the bold span (`*-₹300 / 1 KG*`).
- Product Quantity, silver: `*<kg> Kg/ <peti> Peti*` (s111: `*955 Kg/ 32 Peti*`). Gold: `*<qty> GM*`, **no peti line**.
- Buy/Sell Type = **client** side (s111 = Buy).
- Time: `Time:DD-MM-YY_hh:mm:ss AM/PM` (s111 = `Time:27-11-26_01:08:05 PM`).
- Payable: Settings wording, default `*RTGS PAYABLE AFTER TDS(<rate>) = APPROXIMATELY ₹<amount>*` (FR-131). Amount = U2.42 payable, **bill from net rate = MCX + premium**, whole INR, Indian commas, no decimals, no TCS. s111: net ₹1,53,452 × 955 kg = bill ₹14,65,46,660; × 1.03 − TDS 1,46,547 = **₹15,07,96,513** = 15079651300 paise (06-delta G13). **Client Sell:** confirm, no payable line (06-delta B1). No supplier confirm in v1.

### 2.2 Gold 100 GM (PRD FR-130/140; no gold sample body in the golden file)
Gold example (per Lakshmana 21:08, labelled example, not PRD/golden): MCX ₹1,28,700 / 10 GM, Premium -₹200 / 10 GM, net ₹1,28,500. Client Name and Time are examples. Payable (G13 whole-INR rule): bill = (100/10) × 1,28,500 = ₹12,85,000 = 128500000 paise; `gross = (b * 103 + 5_000) / 10_000 * 100` = 132355000; `tds = (b * 1000 + 50_000_000) / 100_000_000 * 100` = 128500; payable = 132226500 paise = **₹13,22,265**.

```
Order Confirmed:

*Religo Ventures LLP*

Client Name:  [example]
Product Name:  GOLD
Reference Rate (MCX):  *₹1,28,700 / 10 GM* (excl. GST)
Premium:  *-₹200 / 10 GM*
Product Quantity:  *100 GM*
Buy/Sell Type:  Buy

Time:[example]

*RTGS PAYABLE AFTER TDS(0.1%) = APPROXIMATELY ₹13,22,265*

Thank You & Regards,
Religo Ventures LLP
```

## 3 Tests (U2.43, U3.25)
- s111 body equals §2.1, byte-for-byte on the listed lines (spacing included; no Transaction No; `(excl. GST)` on the Reference Rate line).
- `excl. GST` OFF: Reference Rate line has no `(excl. GST)` suffix; Premium unchanged.
- Gold 100 GM: body equals §2.2 (no peti, units `/ 10 GM`, MCX 1,28,700, premium -200, payable ₹13,22,265).
- Payable wording change in Settings is used on the next confirm; amount unchanged (FR-131).
- Trigger tests in §1.

## 4 Remaining mismatches
Resolved this pass and dropped from the list: Transaction No (dropped; serial is `trade_id` only); gold expected body added; stale golden prose is history-only per the 21:08 top note; AMS source sample is history-only; peti-if-blank follows FR-125 (entered, else ceil(kg/30)) as the 21:08 note states; two spaces after colon per golden body.

Still open:
1. **PRD v0.39 FR-138** (file dated 21:02, not re-read as amended) still says add `(excl. GST)` after the Premium value, with test `'Premium: *-₹300 / 1 KG* (excl. GST)'`. The golden 21:08 top note and the authoritative Template / s111 bodies put `(excl. GST)` after the **Reference Rate (MCX)** value. LLD follows the golden body + Lakshmana 21:06 correction. Flag for Bharata to align FR-138.
2. Gold values in §2.2 are a labelled example (Lakshmana 21:08 PASS). Replace when a booked gold sample is given.

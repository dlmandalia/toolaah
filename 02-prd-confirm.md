# PRD annex: toolaah confirmations (G2, track L) v0.41, 27-11-26
Bharata/Dipen(Hanuman). In: 01-brd.md v0.16, S v0.6, Dipen 00:04-21:06, ADR-011. SYS=the system; IF x, SYS SHALL=IF x THEN.
Annex to 02-prd.md (same BG-1..7, EARS, trace.csv). Channels: 02-prd-channels.md. Core rules cited as FR-n live there.

## 1 Scope
Client 'Order Confirmed' body: layout, no 'Rate Applied' or 'Transaction No' line, two spaces after each label colon except Time, Reference Rate (MCX) then Premium, payable wording, excl. GST after Reference Rate. Send gates and settlement stay in 02-prd-channels.md.

## 2 FRs
|id|BG|EARS|Test|
|---|---|---|---|
|FR-130|BG-2|SYS SHALL render the confirmation as inputs/ams-order-confirmed-golden.md except with no 'Rate Applied' line and no 'Transaction No' line (Reference Rate and Premium: FR-140), and with two spaces after each label colon except Time; Buy/Sell client side; peti FR-125; gold qty in GM, no peti line; payable = bill x 1.03 - TDS on pre-GST value at FR-59 rate, where bill uses net rate = MCX + premium, whole ₹, Indian commas; no TCS.|S111: no 'Rate Applied'; no 'Transaction No'; two spaces after label colons except Time; net 1,53,452 (MCX+prem) -> bill 14,65,46,660; *955 Kg/ 32 Peti*, Buy, Time:27-11-26_01:08:05 PM; 14,65,46,660 x 1.03 - TDS 1,46,547 = ₹15,07,96,513. Gold 100 g: *100 GM*, no Peti.|
|FR-131|BG-6|SYS SHALL take the payable-line wording from Settings text, default "*RTGS PAYABLE AFTER TDS(<rate>) = APPROXIMATELY ₹<amount>*".|Text edited in Settings: next confirmation uses it; amount same.|
|FR-134|BG-6|SYS SHALL take the product name on confirmations and trades from a Settings product list, editable by any user.|SILVER in list: used; new product added in Settings: selectable.|
|FR-138|BG-6|IF the Settings flag 'excl. GST' is ON (default ON), SYS SHALL add '(excl. GST)' after the Reference Rate (MCX) value.|ON (default): 'Reference Rate (MCX):  *₹1,53,752 / 1 KG* (excl. GST)'; OFF: absent.|
|FR-140|BG-2|SYS SHALL print 'Reference Rate (MCX):  *₹<mcx> / <unit>*' then 'Premium:  *<signed ₹prem> / <unit>*' for the booked MCX rate and premium, per booked/quoted unit (silver / 1 KG, gold default / 10 GM), Indian commas.|S111: 'Reference Rate (MCX):  *₹1,53,752 / 1 KG*', 'Premium:  *-₹300 / 1 KG*'.|
|FR-141|BG-2|IF premium or the MCX reference rate is not yet booked, SYS SHALL not send the confirmation (trade incomplete, FR-73).|S111 with MCX blank: no confirmation sent; after MCX booked: sent once.|

## 3 Coverage (this file)
BG-2 FR-130,140,141. BG-6 FR-131,134,138.

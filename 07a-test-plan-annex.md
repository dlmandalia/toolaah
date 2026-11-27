# 07a Test plan annex: toolaah FR-73, FR-75, FR-117..118, FR-124..138, 140..141 (PRD v0.41) 27-11-26
Sushena. Pointer from 07-test-plan.md. Sign-off: Dipen.
In: PRD+channels+confirm v0.41, golden 21:08, Lakshmana 21:06, BRD SC-15..17, G2-delta, Dipen 18:23 B6 / 18:48 / 21:00, Lakshmana (gates=suppliers too; v0.32 FR-75/117/118). Tests-first; layers as 07. AT id=`AT-<req_id>-a`. Count sends on the fake WA bridge. Fake clock for FR-135.

Rulings: B6 (Dipen 18:23): no GST/TDS on CN/DN. Negatives half away from 0 (Lakshmana): -1000.50->-1001 CONFIRMED. Buyback prem: ask-and-confirm every settle; no confirm->0 writes; never cached. CN/DN: own series per issuer per FY, CN≠DN, never reused (G2-delta). FR-99 -R is issued-DO only (HLD B5 open)—do not assume. Lakshmana: FR-132/133 gates apply to suppliers as well as clients. v0.32: FR-75 and FR-117 gated by FR-132+FR-133; FR-118 DO pack by FR-133 only (party OFF + global OPEN still sends). v0.34: when a gate opens, only new sends go; held stay held (FR-135/136). Trading-day end from Settings, default 00:00 IST. Fake clock (default): Mon 23:59:59 IST still held; Tue 00:00:00 IST expired + FR-2 log, never auto-sent. v0.37: entered silver peti else ceil(kg/30); gold no peti. v0.39 (Dipen 21:00): no 'Rate Applied'; Reference Rate (MCX) then signed Premium (silver / 1 KG, gold / 10 GM); send only when MCX+premium both booked (FR-141). Lakshmana 21:06 / golden 21:08: '(excl. GST)' after the Reference Rate value (not Premium), default ON; no 'Transaction No' line; two spaces after each field-label colon (Time: has 0 spaces). B6 18:23 + FR-129 same rule.

## 1 ATs

|ID|T|Pass|
|---|---|---|
|AT-FR-73-a|E|trade complete, party ON, global OPEN, 2 distinct nos: 2 FR-130 sends (fake WA bridge)|
|AT-FR-73-b|E|supplier buy, 2 nos, both gates open: 2 sends to supplier nos|
|AT-FR-73-c|E|INCOMPLETE record: 0 sends (both sides)|
|AT-FR-73-d|E|multi-number: 3 distinct saved nos->3 sends; all get the same FR-130 text|
|AT-FR-73-e|E|zero-number: 0 sends (FR-75 may ask in group; no confirm sent)|
|AT-FR-73-f|E|dedupe: same number stored twice->1 send|
|AT-FR-75-b|E|no-number ask still in group; after reply saved, global CLOSED: 0 sends, held (FR-135); same-day open: held stay held, only new sends (client and supplier)|
|AT-FR-75-c|E|party OFF, global OPEN: 0 sends after number saved, held; later ON: held stay held, only new sends (client and supplier)|
|AT-FR-75-d|E|both open: reply saved, then send (new only; held stay held; client and supplier; fake WA bridge)|
|AT-FR-117-b|E|member yes, global CLOSED, party ON: 0 one-party-file sends (client and supplier)|
|AT-FR-117-c|E|yes, party OFF, global OPEN: 0 sends (client and supplier)|
|AT-FR-117-d|E|yes, both open: file to every saved no. (client and supplier)|
|AT-FR-118-b|E|DO pack, global CLOSED: 0 sends (client and supplier)|
|AT-FR-118-c|E|DO pack, party OFF, global OPEN: still sends (FR-132 does not gate the pack; client and supplier)|
|AT-FR-118-d|E|DO pack, both open: 4-part pack sent (client and supplier)|
|AT-FR-124-a|E|sale promised 30-11, today 27-11 (fake clock): 0 bars, no packing list, no pack-list ask|
|AT-FR-124-b|E|on delivery day 30-11: allot allowed|
|AT-FR-124-c|E|allot or pack-list ask before due day: 0 writes, 0 bars, 0 pack|
|AT-FR-125-a|U|blank silver peti: ceil(kg/30): 30.0->1; 30.001->2; 955->32|
|AT-FR-125-b|U|entered wins: 955 kg entered 31->31; blank->32 (PRD Test)|
|AT-FR-125-c|U|gold: no peti (not computed, no peti line)|
|AT-FR-125-d|P|proptest (silver): blank->ceil(kg/30); entered used as-is; always whole|
|AT-FR-125-e|U|qty 0 or <0 rejected, 0 writes|
|AT-FR-126-a|U|GC-16: 35 x (153752-152739)=35,455 receivable after buyback prem confirmed; MCX leg qty=35, P&L=35,455|
|AT-FR-126-b|E|buyback prem unconfirmed or no confirm: asked in group, 0 writes, 0 settle, 0 note|
|AT-FR-126-c|E|2nd settle (same party/book): new ask; prior confirm not cached or reused; no confirm->0 writes|
|AT-FR-126-d|E|partial cut (book 60, cut 35): settle qty=35, P&L on 35 only; remainder 25 stays open|
|AT-FR-126-e|E|cut>open, qty<=0, or missing sq-off MCX: 0 writes|
|AT-FR-126-f|P|proptest: each net=its MCX+prem; amount=qty x (sell_net-buyback_net); FR-45 .50 up once (10.50->11, -1000.50->-1001)|
|AT-FR-127-a|U|35,455 receivable: DN, all 14 fields (date, type, party, booking serial, reason, qty, booked MCX, sq-off MCX, diff/kg, amount, direction, source, note no., status), next note no.|
|AT-FR-127-b|U|we pay (diff<0): CN, 14 fields, next no. in CN series|
|AT-FR-127-c|U|B6 (Dipen 18:23): CN of Rs 35,455 shows no GST line and no TDS line, total=35,455; same rule for DN|
|AT-FR-127-d|U,P|own series per issuer per FY; CN and DN separate (no shared nos, no mix with DO/PF); seed, FY rollover (31 Mar / 1 Apr), 2 issuers independent; cancel burns, never reused; format from Settings|
|AT-FR-127-e|U|FR-45 on CN/DN amounts: 10.49->10, 10.50->11, 10.51->11; full mid-step precision; round-off shown|
|AT-FR-127-f|U|CONFIRMED (Lakshmana): -1000.50->-1001 (half away from 0) so a CN mirrors its invoice|
|AT-FR-128-a|E|after settle: post in LKS Delivery with @mention of qty-cut sender X (not the prem confirmer)|
|AT-FR-128-b|E|no confirm / no settle: 0 post, 0 writes|
|AT-FR-129-a|U|FR-129 (B6): CN and DN of Rs 35,455 each: GST 0, TDS 0, no GST/TDS line; total=35,455|
|AT-FR-130-a|U|GC-18 (toolaah/inputs/ams-order-confirmed-golden.md, body 21:08): no 'Rate Applied', no 'Transaction No' (absent); two spaces after each field-label colon (byte-exact; Time line exempt, exactly Time:27-11-26_01:08:05 PM); Religo header+sign-off; S111 SUSHWANI, SILVER, *955 Kg/ 32 Peti* (FR-125: entered 32 wins, not derived), Buy, Time:27-11-26_01:08:05 PM; net 1,53,452 (MCX+prem)->bill 14,65,46,660; payable ₹15,07,96,513|
|AT-FR-130-b|U|formula (FR-59, default 0.10%, FR-45 .50 up; bill uses net=MCX+prem): 153452x955=146,546,660; billx1.03=150,943,059.80->150,943,060; TDS=146,546.66->146,547; payable=150,943,060-146,547=150,796,513 (matches PRD)|
|AT-FR-130-c|U|party TDS override 0.05%: TDS and payable follow FR-59; layout fields still present|
|AT-FR-130-d|U|Buy/Sell is client side: client-side Sell shows Sell (Buy as AT-FR-130-a)|
|AT-FR-130-e|U|gold 100 GM, exact-line compare vs 04-lld/07-delta-v038-confirm.md §2.2: *100 GM*, no peti, no Rate Applied, no Transaction No; payable ₹13,22,265|
|AT-FR-131-a|U|default payable-line wording from Settings: "*RTGS PAYABLE AFTER TDS(<rate>) = APPROXIMATELY ₹<amount>*"; amount ₹15,07,96,513|
|AT-FR-131-b|E|Settings text changed: next confirmation uses the new wording; amount unchanged; no code change|
|AT-FR-132-a|E|new client, switch default OFF: complete trade, 0 sends (fake WA bridge)|
|AT-FR-132-b|E|supplier switch default OFF: complete buy, 0 sends|
|AT-FR-132-c|E|client verified + ON, global OPEN: sent to all its nos|
|AT-FR-132-d|E|supplier verified + ON, global OPEN: sent to all its nos|
|AT-FR-132-e|E|party OFF: LKS group posts still sent (switch does not gate group posts)|
|AT-FR-133-a|E|global CLOSED (default), client ON: 0 confirmation sends, held (FR-135)|
|AT-FR-133-b|E|global CLOSED, supplier ON: 0 confirmation sends, held|
|AT-FR-133-c|E|global CLOSED: one-party file / DO pack 0 sends, held; LKS group posts not gated, still sent|
|AT-FR-133-d|E|both must be open: party ON + gate CLOSED->0 held; party OFF + gate OPEN->0 held; both open->new sends only, held stay held (client and supplier)|
|AT-FR-133-e|E|Dipen opens gate in his own words: event with actor+time (FR-2); only new sends go, held stay held (FR-135/136) (client and supplier)|
|AT-FR-134-a|U|SILVER in Settings product list: used on trade and confirmation|
|AT-FR-134-b|E|add a product in Settings (any user): selectable; next confirm/trade may use it|
|AT-FR-134-c|E|remove a product from Settings: no longer selectable; parse/validation of that name fails, 0 writes|
|AT-FR-135-a|E|held Mon; Settings default 00:00 IST; fake clock just before (Mon 23:59:59 IST): still held, not expired, 0 auto-sends, no expiry log (client and supplier)|
|AT-FR-135-b|E|Settings default 00:00 IST; just after (Tue 00:00:00 IST): expired, FR-2 log, 0 sends, never auto-sent (client and supplier)|
|AT-FR-135-c|E|Settings default 00:00 IST; later Tue: 0 sends, expiry log entry present (client and supplier)|
|AT-FR-135-d|E|setting 23:55 IST: Mon 23:54:59 still held; Mon 23:55:00 expired + logged, 0 sends (client and supplier)|
|AT-FR-136-a|E|same-day gate open: held stay held, 0 auto sends (client and supplier)|
|AT-FR-136-b|E|manual one-by-one resend, both gates open, not expired: 1 send per resend (client and supplier; fake WA bridge)|
|AT-FR-136-c|E|bulk or multi-select resend: rejected, 0 sends|
|AT-FR-136-d|E|manual resend with a gate closed (global CLOSED or party OFF): 0 sends (client and supplier)|
|AT-FR-136-e|E|resend after expiry: rejected, 0 sends (client and supplier)|
|AT-FR-137-a|U|CN settling an invoice from issuer X: next no. in X's CN series|
|AT-FR-137-b|U|no invoice (future sale): CN/DN in Settings default issuer series|
|AT-FR-137-c|U|2 issuers: independent CN and DN series each; no cross-use of nos|
|AT-FR-137-d|U|new FY (31 Mar -> 1 Apr): each issuer's CN/DN series resets per FR-127; nos never reused|
|AT-FR-138-a|U|Settings 'excl. GST' default ON: after Reference Rate value: 'Reference Rate (MCX):  *₹1,53,752 / 1 KG* (excl. GST)' (not after Premium)|
|AT-FR-138-b|U|flag OFF: '(excl. GST)' absent after the Reference Rate value; Premium unchanged|
|AT-FR-140-a|U|S111: 'Reference Rate (MCX):  *₹1,53,752 / 1 KG* (excl. GST)' then 'Premium:  *-₹300 / 1 KG*' (two spaces after colons; silver / 1 KG)|
|AT-FR-140-b|U|positive premium: 'Premium:  *+₹300 / 1 KG*' (both + and - signs; minus in AT-FR-140-a)|
|AT-FR-140-c|U|gold exact-line compare vs 04-lld/07-delta-v038-confirm.md §2.2: 'Reference Rate (MCX):  *₹1,28,700 / 10 GM* (excl. GST)' then 'Premium:  *-₹200 / 10 GM*'. *₹1,28,500 / 10 GM* is net (MCX+prem), not a body line|
|AT-FR-141-a|E|S111, MCX blank: 0 confirmation sends (trade incomplete, FR-73; fake WA bridge)|
|AT-FR-141-b|E|premium blank: 0 sends (FR-73 incomplete)|
|AT-FR-141-c|E|both MCX and premium booked: 1 send (S111 after MCX booked: sent once)|

## 2 Goldens (spec only; holdout-writer owns files)
No CN/DN or qty-cut file in inputs/. AMS golden body (21:08, Template + s111 authoritative): Buy, no Rate Applied, no Transaction No, two spaces after field-label colons (Time: 0 spaces), Reference Rate *₹1,53,752 / 1 KG* (excl. GST), Premium *-₹300 / 1 KG*, *955 Kg/ 32 Peti* (FR-125: 32=ceil(955/30)), payable ₹15,07,96,513. Payable check: 153452x955=146,546,660; x1.03=150,943,059.80 .50 up 150,943,060; TDS 0.10% of pre-GST=146,546.66 .50 up 146,547; 150,943,060-146,547=150,796,513 — amount matches. Gold body: `04-lld/07-delta-v038-confirm.md` §2.2 (Lakshmana 21:08 labelled example, not in the AMS golden): MCX *₹1,28,700 / 10 GM*, prem *-₹200 / 10 GM*, *100 GM*, payable ₹13,22,265 (bill=12,85,000; ×1.03=13,23,550; TDS 1,285) — arithmetic matches. Remaining: Open items in the golden file still say '(excl. GST)' after Premium (history only per 21:08 note; PRD v0.41 FR-138 and the body put it after Reference Rate). Gold §2.2 is a labelled example (Lakshmana 21:08), not a booked sample in the AMS golden.

|GC|Input|Expected|Source|
|---|---|---|---|
|16|qty-cut 35 kg, sell net 153752, buyback net 152739; prem confirmed|settle 35,455 receivable; DN; no GST/TDS lines; total 35,455; 14 fields|PRD/BRD SC-16|
|17|30.0 / 30.001 / 955 kg blank; 955 entered 31; gold|peti 1 / 2 / 32; 31; gold no peti|PRD FR-125|
|18|s111 SUSHWANI, SILVER, *955 Kg/ 32 Peti*, Buy; MCX+prem booked, gates open|no Rate Applied, no Transaction No; two spaces after field colons; Ref Rate *₹1,53,752 / 1 KG* (excl. GST); Premium *-₹300 / 1 KG*; Time:27-11-26_01:08:05 PM; payable ₹15,07,96,513|inputs/ams-order-confirmed-golden.md (body 21:08)|

Layout (spec only): tests/golden/ GC-16..18 (with 07: GC-01*..15).

## 3 Notes
PENDING: 0. PROVISIONAL: 0.
Mapped here: FR-73, FR-75, FR-117..118, FR-124..138, 140..141. With 07: FR 113/113, NFR 21/21.

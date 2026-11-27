# PRD annex: toolaah channels (G2, track L) v0.25, 27-11-26
Bharata/Dipen(Hanuman). In: 01-brd.md v0.11, S v0.6, Dipen 00:04-07:05, ADR-011. SYS=the system; IF x, SYS SHALL=IF x THEN.
Annex to 02-prd.md (same BG-1..7, EARS, trace.csv). Core rules cited as FR-n live there.

## 1 Scope
WhatsApp groups (LKS Bullion, LKS Delivery), group approvals, party contacts, confirmations, reminders, digest, allotment Path B, one-party files, DO pack, templates, go-live. All members are masters (FR-4).

## 2 FRs
|id|BG|EARS|Test|
|---|---|---|---|
|FR-5|BG-1|WHEN alias, merge, GST (incl. new party), unit change, ambiguous number, DO or file send needs approval, SYS SHALL ask in the WA group, apply nothing before an answer, accept ANY member, and audit the WA sender.|Any member approves a DO; new GST asked; 0 writes before reply; sender audited.|
|FR-11|BG-2|IF no reply 45 s after claim, SYS SHALL send a holding reply with ref Q-nnn.|Reply at 45+-2 s.|
|FR-13|BG-2|SYS SHALL call AI only via the provider-agnostic ai-adapter, in the order set in Settings (default, locked: cloud OpenAI gpt-6-luna -> Claude Haiku -> local Qwen -> ask the WA group).|Settings order swapped: calls follow new order; core has no vendor code.|
|FR-60|BG-2|SYS SHALL route WA by group: LKS Bullion = booking, LKS Delivery = delivery.|Booking in LKS Bullion: written.|
|FR-61|BG-2|SYS SHALL react 👀 only on a deal message (parsed as trade, fix or cancel).|👀 on trade/fix/cancel; none on chat.|
|FR-62|BG-2|WHEN a member asks a status question, SYS SHALL reply from the DB.|"Is it posted?": row ref reply.|
|FR-63|BG-2|WHEN a member sends a photo, PDF or Excel (invoice, packing list, bars), SYS SHALL read it via the ai-adapter and write only after FR-15/NFR-16 checks.|Pack-list PDF read; bad weight blocked.|
|FR-64|BG-1|WHEN a member replies to or edits an old message, SYS SHALL apply a versioned edit of that record (FR-67), asking in the group if unclear.|Edit: vN+1 event, old kept.|
|FR-65|BG-1|SYS SHALL post a daily 21:00 IST digest in LKS Bullion (S: bookings, fixes, allocations, DOs, holds, awaiting premium, open questions, UI edits).|Digest at 21:00 in LKS Bullion.|
|FR-66|BG-7|At go-live, SYS SHALL switch off bot Sheet writes, leaving the core sole writer; bots stay for shadow and rollback.|Bot Sheet write refused.|
|FR-70|BG-1|WHEN a WA msg says "Total N", SYS SHALL add only the missing balance to the open trade.|Total 10, 6 booked: +4.|
|FR-71|BG-1|WHEN a WA msg says "N more", SYS SHALL record a new trade of N.|"10 more": new trade 10.|
|FR-72|BG-2|WHILE a trade awaits premium (FR-68), SYS SHALL remind the group after N min (Setting, default 30).|No prem after 30 min: 1 reminder.|
|FR-73|BG-2|WHEN a trade completes, SYS SHALL confirm it to all saved numbers of the party, on both sides (clients and suppliers).|Buy and sell: confirm to every saved no.|
|FR-74|BG-6|SYS SHALL store 1..n WA numbers per party under its nickname.|Party with 2 numbers: both saved.|
|FR-75|BG-2|IF the party has no saved number, SYS SHALL ask in the group "Give me a contact number for this booking to save", save the reply, then send.|No number: group ask; reply saved; confirmation sent.|
|FR-76|BG-2|WHILE the core is down, SYS SHALL queue WA input on wa-vm and hold-reply within 60 s.|Written once on return.|
|FR-88|BG-4|WHEN an invoiced bar is edited or swapped (FR-22), SYS SHALL tell the accountant in the WA group.|Invoiced swap: group note.|
|FR-92|BG-5|WHEN a member approves a DO (FR-5), SYS SHALL deliver the pack to the DO's vault by that vault's delivery method (FR-122), with no vault login.|2 vaults: each gets its pack by its own method; no login.|
|FR-106|BG-7|SYS SHALL keep the Google Sheet a read-only DB mirror.|User edit denied.|
|FR-107|BG-7|WHEN a rollback drill runs, SYS SHALL restore sheet-as-master with no data loss.|0 lost events.|
|FR-108|BG-1|WHEN SYS cannot tell if a number is MCX or net, SYS SHALL ask the user in the group to confirm and write nothing until answered.|'150169': 0 writes, 1 group ask; reply 'net': written.|
|FR-109|BG-2|IF a msg is in the wrong group, SYS SHALL write nothing and answer in the group it came in, with an @mention.|Wrong group: 0 writes; answer + @mention.|
|FR-110|BG-2|WHEN a write applies from WA, SYS SHALL react 👍.|👍 after the event.|
|FR-111|BG-2|WHEN a member asks for the allotment file, SYS SHALL send it in the group (FR-93).|File request: file sent.|
|FR-112|BG-4|WHEN a user sends a hand-made allotment Excel (WA or UI, Path B), SYS SHALL parse it and validate each bar: in stock, not allotted, within tolerance, right party and trade, peti count.|Valid file: every bar checked.|
|FR-113|BG-4|IF a Path B bar fails validation, SYS SHALL save nothing for that bar and reply listing each error.|"bar 004671: already given to Usha"; bar not saved.|
|FR-114|BG-4|WHEN all Path B bars pass, SYS SHALL save them as a pinned allotment (FR-84), audited with the sender.|All pass: pinned; later run keeps them.|
|FR-115|BG-5|WHEN an allotment completes, SYS SHALL build a one-party allotment Excel per party, with only its bars, in today's party-tab layout.|2 parties: 2 xlsx, own bars only; columns = party tab.|
|FR-116|BG-5|WHEN a one-party file is ready, SYS SHALL ask the group to send it (FR-5) and send nothing before a yes.|No yes: 0 sends.|
|FR-117|BG-5|WHEN any member says yes, SYS SHALL send the one-party file to all the party's saved WA numbers (no number: FR-75).|Yes: file at every saved no.|
|FR-118|BG-5|WHEN a DO is sent, SYS SHALL send it as a pack: DO, packing list, authority letter and collector ID.|Pack has 4 parts; missing part blocks.|
|FR-119|BG-5|SYS SHALL store DO, packing-list and allotment templates per vault and issuer in DB Settings; any user may change one, versioned.|2 vaults, 2 templates; edit: new version, old kept.|
|FR-120|BG-2|IF a cloud AI step fails or hits a limit, or the one shared 8 s budget for ALL cloud steps runs out, SYS SHALL fall through to the next step: next cloud step, then local Qwen (12 s), then ask the WA group.|Step 1 error at 3 s: step 2 gets 5 s left; budget out at 8 s: local; Qwen 12 s miss: group asked; each fall-through logged.|
|FR-121|BG-5|SYS SHALL store each issuer's logo (Religo: inputs/Religo-Logo.svg), letterhead, stamp and signature images in Settings as part of its versioned template.|Religo DO shows Religo-Logo.svg, letterhead, stamp, signature; image change: new template version.|
|FR-122|BG-5|SYS SHALL keep a Settings list of n vaults, each with its own versioned DO template and delivery method; a DO uses its vault entry (names pending Dipen).|Add 2nd vault: its DO uses its template and method.|
|FR-123|BG-5|WHEN an allotment for a delivery date is created or changed, SYS SHALL give its file the next version (v1, v2..) for that date, never reusing one.|2 changes same date: v1, v2, v3; none reused.|

## 3 NFRs
|id|BG|EARS|Test|
|---|---|---|---|
|NFR-1|BG-2|WHILE host up, SYS SHALL reply to WA asynchronously: cloud path p95 <= 8 s; IF cloud is exhausted, local fallback adds <= 12 s (worst ~21 s); file 15 s; max < 60 s; tails TBD-G4.|Daily latency_ms: cloud p95 <= 8 s; forced local <= 21 s.|
|NFR-17|BG-1|WHEN a msg_id or idempotency key repeats, SYS SHALL drop it and return the first result.|msg_id replay: dropped; 1 event.|
|NFR-25|BG-1|IF party+qty+prem+day matches under a different msg_id, SYS SHALL hold it as a possible duplicate, ask in the group and write nothing until answered.|Same keys, new msg_id: held, asked, 0 writes.|

## 4 Coverage (this file)
BG-1 FR-5,64,65,70,71,108 NFR-17,25. BG-2 FR-11,13,60..63,72,73,75,76,109..111,120 NFR-1. BG-4 FR-88,112..114. BG-5 FR-92,115..119,121..123. BG-6 FR-74. BG-7 FR-66,106,107.

# ADR-011: PRD annex instead of FR merges
Status: APPROVED (Lakshmana, 27-11-2026 01:19 IST)
Context: 02-prd.md at 12,286/12,288 B; each new rule forced FR merges (FR-7, FR-25 carry many rules), making FRs hard to test one by one.
Decision: add `02-prd-channels.md` (owner Bharata, cap 12,288 B, same EARS, trace and coverage rules). WhatsApp/channel, contacts, confirmations, reminders, allotment paths and DO pack FRs live there. Fat FRs are split back to one testable rule each; new IDs FR-67+, old->new map in trace.csv, no ID reuse.
Consequence: G2 covers 02-prd.md + 02-prd-channels.md together. check_doc_caps runs on both.

# ADR-007: One precious-metals path; units are Settings
Status: accepted
Date: 2026-11-26 (IST) · Stage: G1 (pre-BRD input; ratify at G3) · Decider: Dipen (22:49 same logic for gold and silver, only the unit differs; 22:51 base unit per commodity is configurable), recorded by Lakshmana
## Context
The old workbook had separate silver and gold tabs and formulas. A v0.5 draft treated gold delivery as a later or extra path (0.1 kg bars). Dipen 22:49: this is **precious-metals booking**, not silver-first. Gold and silver use the **same logic** for purchase, sales booking, price fix, allocation, delivery, DO and excess. The only difference is the unit (gold grams, silver kg). Dipen 22:51: the base unit is a **user setting**, not a hardcoded constant.

## Decision
- One code path, one set of tables, one allocation engine, one document path. A row's metal is `commodity_id`.
- Tables `unit` (`unit_code`, `to_gram`) and `commodity` (`code`, name, `base_unit`, display decimals, package name/qty, `weight_tolerance`, active).
- **Defaults:** silver = kg (4 dp, package 30 kg, tolerance 0.001 kg); gold = g. Dipen or the named deputy may change these in **Settings**.
- **No hardcoded units** in code, checks, templates or WA replies. Parser, money, tolerance, excess and documents all read the commodity row.
- Every quantity is stored with `commodity_id`. Every event that carries a qty also stores a **unit snapshot** (`unit_code`, `qty`).
- Changing a base unit is a **versioned setting event**. It never rewrites history. The UI and reports convert old qtys through `unit`.
- WhatsApp may still say "1 kg gold"; the core converts into the current base unit via `unit`.
- Booking remains one row per serial per commodity; allocation remains one row per package/bar (ADR-004).

## Consequences
- v1 includes gold delivery with almost no extra module — effort is one path, not a gold phase.
- A wrong Settings change (e.g. gold to kg) would only affect display of new work; history stays in the snapshotted unit. Settings are therefore restricted to Dipen/deputy and fully audited.
- Import must record each sheet tab's unit in the event snapshot (silver kg, gold as on the sheet, converted for display).
- Rejected: separate gold tables or phases; hardcoded kg / 0.1 kg / 30 kg in code (30 kg is a silver Setting, not a constant in the engine).

## Evidence / links
- `/workspace/bullion/no-excel-structure.md` §1.1, §1.5, UI Settings
- ADR-004 (one booking row, one alloc row per bar)

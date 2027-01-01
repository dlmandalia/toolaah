# CR-220: map every **FAIL** row of a ui-fidelity report.md to #1020 or #1021 (Lakshmana ruling on #1017).
# Exit 1 if a failure maps to neither, or if any page-overview row is not PASS.
import re, sys
report, out = sys.argv[1], sys.argv[2]
I1020 = {('page-today',None),('page-gold-ledger',None),('page-silver-ledger',None),('page-reference-rate-pending',None),('page-contacts',None)}
I1020 |= {('dialogs',s) for s in 'new-booking new-booking-focus-field gold-select-inline gold-select-dialog-source silver-select-inline weight-history settle-weight settle-weight-focus payment-shortfall'.split()}
I1020 |= {('error-and-after-action','contacts-add-toast')}
I1021 = {('page-deliveries',None),('page-received-and-due',None),('page-stock',None),('page-activity-history',None),('page-settings',None)}
I1021 |= {('dialogs',s) for s in 'documents confirm-receipt supplier-receipt api-key-created'.split()}
I1021 |= {('error-and-after-action',s) for s in 'shortfall-decision-recorded documents-issue-enabled documents-issued stock-disabled-after-issue receipt-dialog-enabled receipt-missing-ref-toast cancel-dialog cancel-no-reason-toast stock-reserved stock-review-toast settings-key-created-closed settings-revoke-dialog'.split()}
rows = [l for l in open(report, encoding='utf8') if re.match(r'^\| [\w.-]+__[\w.-]+__[\w.-]+ \|', l) and re.search(r'\| (PASS|\*\*FAIL\*\*) \|\s*$', l)]
fails, unmapped, per = [], [], {'#1020':0,'#1021':0}
for l in rows:
    cells = [c.strip() for c in l.strip().strip('|').split('|')]
    if cells[-1] != '**FAIL**': continue
    screen, bp, state = cells[0].split('__')
    key = (screen, None) if screen.startswith('page-') else (screen, state)
    issue = '#1020' if key in I1020 else '#1021' if key in I1021 else None
    if issue is None: unmapped.append(cells[0]); continue
    per[issue] += 1
    why = f'action error: {cells[1]}' if '(error: ' in cells[1] else f'{cells[1]}, {cells[2]} token mismatches, {cells[3]} axe fails'
    fails.append(f'| {cells[0]} | {issue} | `{screen}` / `{state}` | {why} |')
passes = sum(1 for l in rows if l.rstrip().endswith('| PASS |'))
ov = [l for l in rows if l.startswith('| page-overview__')]
ov_pass = sum(1 for l in ov if l.rstrip().endswith('| PASS |'))
md = ['# CR-220 failures: every FAIL in report.md, mapped to #1020 or #1021', '',
 f'Source: `report.md` in this folder ({len(rows)} rows: {passes} PASS, {len(fails)+len(unmapped)} FAIL). '
 f'`page-overview`: {ov_pass}/{len(ov)} PASS. Unmapped failures: {len(unmapped)}. '
 f'#1020: {per["#1020"]} cases. #1021: {per["#1021"]} cases.', '',
 'Mapping uses the lists in the Lakshmana ruling on #1017 (ADR-052 addendum, 2027-01-01): `page-*` screens map with all their states; '
 '`dialogs` and `error-and-after-action` map by state name. Generated from `report.md` by `map-failures.py` (this folder): `python3 evidence/CR-220/map-failures.py evidence/CR-220/report.md evidence/CR-220/failures.md`.', '',
 '| case | issue | screen / state in the ruling | why it fails (report note) |', '|---|---|---|---|', *fails]
if unmapped: md += ['', '## Unmapped (blocks CR-220)', *[f'- {u}' for u in unmapped]]
open(out, 'w', encoding='utf8').write('\n'.join(md) + '\n')
print(f'rows={len(rows)} pass={passes} fail={len(fails)+len(unmapped)} unmapped={len(unmapped)} overview_pass={ov_pass}/{len(ov)} 1020={per["#1020"]} 1021={per["#1021"]}')
sys.exit(1 if unmapped or ov_pass != len(ov) else 0)

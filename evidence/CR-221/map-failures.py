# CR-221: map every **FAIL** row of a ui-fidelity report.md to the job that owns its state (Lakshmana ruling on #1017,
# ADR-052 addendum 2027-01-01). After CR-221 only #1021 (CR-222) states may still fail.
# Exit 1 if any failure is blocking: a page-overview (CR-220) or #1020 (this job) case, or one that maps to neither.
# It also counts the configured cases that have no row in the report (every case must be attempted) and lists them.
# Usage: python3 evidence/CR-221/map-failures.py <report.md> <failures.md> [fidelity.config.json]
import json, os, re, sys
report, out = sys.argv[1], sys.argv[2]
config = sys.argv[3] if len(sys.argv) > 3 else os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..', 'tools', 'ui-fidelity', 'fidelity.config.json')
I1017 = {('page-overview', None)}
I1020 = {('page-today',None),('page-gold-ledger',None),('page-silver-ledger',None),('page-reference-rate-pending',None),('page-contacts',None)}
I1020 |= {('dialogs',s) for s in 'new-booking new-booking-focus-field gold-select-inline gold-select-dialog-source silver-select-inline weight-history settle-weight settle-weight-focus payment-shortfall'.split()}
I1020 |= {('error-and-after-action','contacts-add-toast')}
I1021 = {('page-deliveries',None),('page-received-and-due',None),('page-stock',None),('page-activity-history',None),('page-settings',None)}
I1021 |= {('dialogs',s) for s in 'documents confirm-receipt supplier-receipt api-key-created'.split()}
I1021 |= {('error-and-after-action',s) for s in 'shortfall-decision-recorded documents-issue-enabled documents-issued stock-disabled-after-issue receipt-dialog-enabled receipt-missing-ref-toast cancel-dialog cancel-no-reason-toast stock-reserved stock-review-toast settings-key-created-closed settings-revoke-dialog'.split()}

def key(screen, state):
    return (screen, None) if screen.startswith('page-') else (screen, state)

cfg = json.load(open(config, encoding='utf8'))
expected = {f"{s['name']}__{bp['name']}__{st['name']}" for bp in cfg['breakpoints'] for s in cfg['screens'] for st in s.get('states', [{'name': 'default'}])}
rows = [l for l in open(report, encoding='utf8') if re.match(r'^\| [\w.-]+__[\w.-]+__[\w.-]+ \|', l) and re.search(r'\| (PASS|\*\*FAIL\*\*) \|\s*$', l)]
ids = [l.split('|')[1].strip() for l in rows]
missing, extra = sorted(expected - set(ids)), sorted(set(ids) - expected)
fails, blocking, per = [], [], {'#1017': 0, '#1020': 0, '#1021': 0}
own = {'#1017': 0, '#1020': 0}
own_pass = {'#1017': 0, '#1020': 0}
for l in rows:
    cells = [c.strip() for c in l.strip().strip('|').split('|')]
    screen, bp, state = cells[0].split('__')
    k = key(screen, state)
    issue = '#1017' if k in I1017 else '#1020' if k in I1020 else '#1021' if k in I1021 else None
    if issue in own:
        own[issue] += 1
        own_pass[issue] += cells[-1] == 'PASS'
    if cells[-1] != '**FAIL**': continue
    why = f'action error: {cells[1]}' if '(error: ' in cells[1] else f'{cells[1]}, {cells[2]} token mismatches, {cells[3]} axe fails'
    if issue != '#1021':
        blocking.append(f'| {cells[0]} | {issue or "unmapped"} | {why} |')
        continue
    per[issue] += 1
    fails.append(f'| {cells[0]} | {issue} | `{screen}` / `{state}` | {why} |')
passes = sum(1 for l in rows if l.rstrip().endswith('| PASS |'))
md = ['# CR-221 failures: every FAIL in report.md, mapped to the job that owns it', '',
 f'Source: `report.md` in this folder ({len(rows)} rows of {len(expected)} configured cases: {passes} PASS, {len(fails) + len(blocking)} FAIL). '
 f'`page-overview` (#1017): {own_pass["#1017"]}/{own["#1017"]} PASS. #1020 (this job): {own_pass["#1020"]}/{own["#1020"]} PASS. '
 f'#1021 failures: {per["#1021"]}. Blocking (a #1017 or #1020 case, or unmapped): {len(blocking)}. Missing case rows: {len(missing)}.', '',
 'Mapping uses the state lists in the Lakshmana ruling on #1017 (ADR-052 addendum, 2027-01-01): `page-*` screens map with all their states; '
 '`dialogs` and `error-and-after-action` map by state name. Generated from `report.md` by `map-failures.py` (this folder): '
 '`python3 evidence/CR-221/map-failures.py evidence/CR-221/report.md evidence/CR-221/failures.md`.', '',
 '| case | issue | screen / state in the ruling | why it fails (report note) |', '|---|---|---|---|', *fails]
if blocking: md += ['', '## Blocking (a #1017 or #1020 case, or unmapped)', '', '| case | issue | why |', '|---|---|---|', *blocking]
if missing or extra: md += ['', '## Case rows missing from or not in the config', *[f'- missing: {m}' for m in missing], *[f'- extra: {e}' for e in extra]]
open(out, 'w', encoding='utf8').write('\n'.join(md) + '\n')
print(f'rows={len(rows)} expected={len(expected)} pass={passes} fail={len(fails) + len(blocking)} blocking={len(blocking)} '
      f'overview_pass={own_pass["#1017"]}/{own["#1017"]} 1020_pass={own_pass["#1020"]}/{own["#1020"]} 1021_fail={per["#1021"]} missing={len(missing)}')
sys.exit(1 if blocking else 0)

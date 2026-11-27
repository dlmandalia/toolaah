#!/usr/bin/env python3
"""Prove issue ownership is safe for parallel worktrees (all waves at once).
Reads every ```meta block in issues/*.md and issues/meta/*.meta.md.
Glob: `*` = within one path segment, `**` = zero or more segments, `?`, `[..]`.
Checks: (1) no path is owned by 2 issues, in a wave or ACROSS waves, except a
declared `takes_over: <glob> from <earlier-wave id>`; (2) every glob expands into the
planned tree (known top dirs + crates from U0.9); (3) every U0.9 seed has exactly one
owner; (4) deps exist, are same/earlier wave, no cycles; (5) files < 8 KB.
Exit 0 = PASS. Usage: python3 check_owned_paths.py [build-start dir]"""
import re, sys
from functools import lru_cache
from pathlib import Path

BS = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent
TOP = {'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'clippy.toml', '.config', '.gitignore', '.github',
       'crates', 'contracts', 'toolaah-ai-adapter', 'toolaah-wa-bridge', 'toolaah-ui', 'toolaah-gowa-stub',
       'prompts', 'deploy', 'ops', 'tests', 'tools', 'evidence', 'defects', 'waves', 'release', 'compose.test.yml'}

def parse(text):
    out = []
    for blk in re.findall(r'```meta\n(.*?)```', text, re.S):
        d, key = {}, None
        for ln in blk.splitlines():
            m = re.match(r'^([a-z_]+):\s*(.*)$', ln)
            if m:
                key, v = m.group(1), m.group(2).strip()
                d[key] = [] if v in ('', '[]') else v
            elif ln.startswith('  - ') and key:
                if not isinstance(d.get(key), list): d[key] = []
                d[key].append(ln[4:].strip())
        out.append(d)
    return out

def toks(seg):  # char tokens of one segment
    t, i = [], 0
    while i < len(seg):
        c = seg[i]
        if c == '*': t.append('*')
        elif c == '?': t.append(None)
        elif c == '[':
            j = seg.index(']', i); body, s = seg[i+1:j], set()
            k = 0
            while k < len(body):
                if k + 2 < len(body) and body[k+1] == '-':
                    s |= {chr(x) for x in range(ord(body[k]), ord(body[k+2]) + 1)}; k += 3
                else: s.add(body[k]); k += 1
            t.append(frozenset(s)); i = j
        else: t.append(frozenset(c))
        i += 1
    return tuple(t)

def meet(a, b):  # can one string match both token lists?
    @lru_cache(None)
    def f(i, j):
        if i == len(a) and j == len(b): return True
        if i < len(a) and a[i] == '*' and (f(i+1, j) or (j < len(b) and f(i, j+1))): return True
        if j < len(b) and b[j] == '*' and (f(i, j+1) or (i < len(a) and f(i+1, j))): return True
        if i < len(a) and j < len(b) and a[i] != '*' and b[j] != '*':
            if a[i] is None or b[j] is None or a[i] & b[j]: return f(i+1, j+1)
        return False
    return f(0, 0)

def overlap(g1, g2):
    A, B = g1.split('/'), g2.split('/')
    @lru_cache(None)
    def f(i, j):
        if i == len(A) and j == len(B): return True
        if i < len(A) and A[i] == '**' and (f(i+1, j) or (j < len(B) and f(i, j+1))): return True
        if j < len(B) and B[j] == '**' and (f(i, j+1) or (i < len(A) and f(i+1, j))): return True
        if i < len(A) and j < len(B) and '**' not in (A[i], B[j]) and meet(toks(A[i]), toks(B[j])):
            return f(i+1, j+1)
        return False
    return f(0, 0)

def main():
    iss = BS / 'issues'; errs = []
    items = []
    for p in sorted(iss.glob('*.md')) + sorted((iss / 'meta').glob('*.meta.md')):
        for d in parse(p.read_text()): d['_file'] = p.name; items.append(d)
    by = {}
    for d in items:
        if d['id'] in by: errs.append(f"dup id {d['id']} ({d['_file']}, {by[d['id']]['_file']})")
        by[d['id']] = d
    wave = {k: int(v['wave']) for k, v in by.items()}
    u09 = by.get('U0.9', {})
    crates = {m.group(1) for g in u09.get('owned_paths', []) + u09.get('seeds', [])
              if (m := re.match(r'crates/([^/*]+)/', g))}
    # Crates added after W0 (e.g. toolaah-notes in U2.37 / CR-027) are owned
    # by the issue that lists crates/<name>/Cargo.toml.
    for d in by.values():
        for g in d.get('owned_paths', []):
            m = re.match(r'crates/([^/*]+)/Cargo\.toml$', g)
            if m:
                crates.add(m.group(1))
    # (2) planned tree
    for d in by.values():
        for g in d.get('owned_paths', []):
            s = g.split('/')
            if s[0] not in TOP: errs.append(f"{d['id']}: {g} outside planned tree")
            if s[0] == 'crates' and s[1] != '*' and s[1] not in crates:
                errs.append(f"{d['id']}: {g} crate {s[1]} not in U0.9 workspace")
    # (1) overlaps
    owns = [(d['id'], g) for d in by.values() for g in d.get('owned_paths', [])]
    take = {}
    for d in by.values():
        for t in d.get('takes_over', []):
            m = re.match(r'^(\S+) from (U\d+\.\d+)$', t)
            if m: take.setdefault(d['id'], []).append((m.group(1), m.group(2)))
    handovers = 0
    for x in range(len(owns)):
        for y in range(x + 1, len(owns)):
            (i1, g1), (i2, g2) = owns[x], owns[y]
            if i1 == i2 or not overlap(g1, g2): continue
            ok = False
            for late, early, gl in ((i1, i2, g1), (i2, i1, g2)):
                if (wave[late] > wave[early] or early in by[late].get('depends_on', [])) and any(o == early and overlap(tg, gl) for tg, o in take.get(late, [])):
                    ok = True
            if ok: handovers += 1
            else: errs.append(f'OVERLAP {i1}:{g1} <-> {i2}:{g2}')
    for late, lst in take.items():
        for tg, o in lst:
            if o not in by: errs.append(f'{late}: takes_over from unknown {o}')
            elif not any(i == late and overlap(g, tg) for i, g in owns): errs.append(f'{late}: takes_over {tg} not in own owned_paths')
    # (3) seeds
    for s in u09.get('seeds', []):
        n = [i for i, g in owns if overlap(g, s)]
        if len(n) != 1: errs.append(f'seed {s} owners={n}')
    # (4) deps + cycles
    for d in by.values():
        for dep in d.get('depends_on', []):
            if dep not in by: errs.append(f"{d['id']}: unknown dep {dep}")
            elif wave[dep] > wave[d['id']]: errs.append(f"{d['id']}: dep {dep} in later wave")
    state = {}
    def dfs(n, path):
        state[n] = 1
        for m in by[n].get('depends_on', []):
            if m not in by: continue
            if state.get(m) == 1: errs.append('CYCLE ' + ' -> '.join(path + [m])); continue
            if not state.get(m): dfs(m, path + [m])
        state[n] = 2
    sys.setrecursionlimit(10000)
    for n in by:
        if not state.get(n): dfs(n, [n])
    # (5) sizes
    big = [f'{p.relative_to(BS)} {p.stat().st_size} B' for p in BS.rglob('*') if p.is_file() and '__pycache__' not in p.parts and p.stat().st_size >= 8192]
    errs += ['SIZE ' + b for b in big]
    per = {}
    for k, w in wave.items(): per[w] = per.get(w, 0) + 1
    print(f'issues={len(by)} per_wave={dict(sorted(per.items()))} globs={len(owns)} crates={len(crates)} '
          f'seeds={len(u09.get("seeds", []))} declared_handovers={handovers}')
    for e in errs: print('FAIL', e)
    print('PASS' if not errs else f'FAIL ({len(errs)})')
    return 1 if errs else 0

if __name__ == '__main__':
    sys.exit(main())

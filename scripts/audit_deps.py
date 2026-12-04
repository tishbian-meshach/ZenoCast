#!/usr/bin/env python3
"""Checks Cargo.lock against the RustSec advisory database (no cargo tools needed).

    git clone --depth 1 https://github.com/rustsec/advisory-db /tmp/advisory-db
    python3 scripts/audit_deps.py Cargo.lock /tmp/advisory-db

Prints one line per advisory affecting a locked version (vulnerability / unsound /
unmaintained) and exits non-zero if any vulnerability or unsound advisory applies.
"""
import tomllib, os, re, sys
lock = tomllib.load(open(sys.argv[1], 'rb'))
db = sys.argv[2]
def parse_ver(v):
    v = v.split('+')[0]
    main, _, pre = v.partition('-')
    parts = [int(x) for x in re.findall(r'\d+', main)[:3]] + [0, 0, 0]
    return tuple(parts[:3]) + ((1,) if not pre else (0,))
def match(req, ver):
    # req like ">= 1.2.3, < 1.3" ; all comparators must hold
    for c in req.split(','):
        c = c.strip()
        m = re.match(r'(>=|<=|>|<|=|\^)?\s*([\d\.]+.*)', c)
        if not m: continue
        op, rv = m.group(1) or '^', parse_ver(m.group(2))
        if op == '>=' and not ver >= rv: return False
        if op == '>' and not ver > rv: return False
        if op == '<' and not ver < rv: return False
        if op == '<=' and not ver <= rv: return False
        if op == '=' and not ver == rv: return False
        if op == '^':
            if ver < rv: return False
            if rv[0] > 0 and ver[0] != rv[0]: return False
            if rv[0] == 0 and (ver[0], ver[1]) != (rv[0], rv[1]): return False
    return True
pkgs = [(p['name'], p['version']) for p in lock['package'] if 'source' in p]
hits = []
for name, ver in pkgs:
    d = os.path.join(db, 'crates', name)
    if not os.path.isdir(d): continue
    v = parse_ver(ver)
    for f in os.listdir(d):
        txt = open(os.path.join(d, f)).read()
        m = re.search(r'```toml\n(.*?)```', txt, re.S)
        if not m: continue
        meta = tomllib.loads(m.group(1))
        adv = meta.get('advisory', {})
        if adv.get('withdrawn'): continue
        vers = meta.get('versions', {})
        patched = vers.get('patched', [])
        unaff = vers.get('unaffected', [])
        if any(match(r, v) for r in patched + unaff): continue
        title = re.search(r'^# (.*)$', txt, re.M)
        hits.append((adv.get('informational') or 'vulnerability', adv.get('id'), name, ver, title.group(1) if title else '', patched))
for h in sorted(hits): print(*h, sep=' | ')
print(len(pkgs), 'packages checked')
sys.exit(1 if any(h[0] in ('vulnerability', 'unsound') for h in hits) else 0)

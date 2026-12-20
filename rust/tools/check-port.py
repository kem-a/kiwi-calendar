#!/usr/bin/env python3
# Reports, per C file, whether its Rust module is ported, whether the copyright lines were
# carried over, which translatable strings are missing, and leftover todo!/unimplemented!.
# Usage: python3 -I rust/tools/check-port.py [path-substring ...]
import os, re, sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
CSRC = os.path.join(ROOT, 'src')
RSRC = os.path.join(ROOT, 'rust', 'kiwi-calendar', 'src')
filters = sys.argv[1:]

LIT = r'"(?:[^"\\]|\\.)*"'
def lits(s):
    return ''.join(bytes(m[1:-1], 'utf-8').decode('unicode_escape').encode('latin-1').decode('utf-8')
                   if '\\' in m else m[1:-1] for m in re.findall(LIT, s))

def c_strings(text):
    out = set()
    for m in re.finditer(r'\b(?:_|N_|gettext)\s*\(\s*((?:%s\s*)+)\)' % LIT, text):
        out.add(lits(m.group(1)))
    for m in re.finditer(r'\b(?:C_|NC_)\s*\(\s*(%s)\s*,\s*((?:%s\s*)+)\)' % (LIT, LIT), text):
        out.add(lits(m.group(1)) + '\x04' + lits(m.group(2)))
    for m in re.finditer(r'\b(?:ngettext\s*\(|g_dngettext\s*\(\s*(?:NULL|GETTEXT_PACKAGE)\s*,)\s*((?:%s\s*)+),\s*((?:%s\s*)+),' % (LIT, LIT), text):
        out.add(lits(m.group(1)))
        out.add(lits(m.group(2)))
    return out

RLIT = r'(?:r#*"[\s\S]*?"#*|"(?:[^"\\]|\\.)*")'
def rlit(s):
    if s.startswith('r'):
        return s.lstrip('r#')[1:].rstrip('#')[:-1]
    s = s[1:-1]
    s = re.sub(r'\\\n\s*', '', s)
    return bytes(s, 'utf-8').decode('unicode_escape').encode('latin-1').decode('utf-8') if '\\' in s else s

def r_strings(text):
    out = set()
    for m in re.finditer(r'\b(?:gettext|gettext_noop)\s*\(\s*(%s)\s*\)' % RLIT, text):
        out.add(rlit(m.group(1)))
    for m in re.finditer(r'\bpgettext\s*\(\s*(%s)\s*,\s*(%s)\s*\)' % (RLIT, RLIT), text):
        out.add(rlit(m.group(1)) + '\x04' + rlit(m.group(2)))
    for m in re.finditer(r'\bngettext\s*\(\s*(%s)\s*,\s*(%s)\s*,' % (RLIT, RLIT), text):
        out.add(rlit(m.group(1))); out.add(rlit(m.group(2)))
    return out

rows = []
for root, _, files in os.walk(CSRC):
    for f in sorted(files):
        if not f.endswith('.c'): continue
        rel = os.path.relpath(os.path.join(root, f), CSRC)
        d = os.path.dirname(rel)
        if d == 'contrib': continue
        name = f[:-2]
        name = name[5:] if name.startswith('gcal-') else name
        rs = os.path.join(RSRC, d.replace('-', '_'), name.replace('-', '_') + '.rs') if d else os.path.join(RSRC, 'main.rs')
        if filters and not any(x in rel for x in filters): continue
        ctext = open(os.path.join(root, f), errors='ignore').read()
        htext = ''
        if os.path.exists(os.path.join(root, f[:-2] + '.h')):
            htext = open(os.path.join(root, f[:-2] + '.h'), errors='ignore').read()
        rtext = open(rs, errors='ignore').read() if os.path.exists(rs) else ''
        if not rtext or rtext.startswith('// Not yet ported'):
            rows.append((rel, 'UNPORTED', '', '', '')); continue
        if rtext.startswith('// STUB'):
            rows.append((rel, 'STUB', '', '', '')); continue
        cr = [l.strip(' */\t') for l in ctext.splitlines()[:30] if 'Copyright' in l]
        missing_cr = [c for c in cr if c not in rtext]
        cs = c_strings(ctext)
        rstr = r_strings(rtext)
        missing = sorted(cs - rstr)
        todos = len(re.findall(r'\b(?:todo|unimplemented)!\s*\(', rtext))
        rows.append((rel, 'ported', 'header-missing' if missing_cr else 'header-ok',
                     '%d/%d strings' % (len(cs) - len(missing), len(cs)), '%d todo' % todos))
        for s in missing:
            rows.append(('', '  missing string', repr(s), '', ''))
        for c in missing_cr:
            rows.append(('', '  missing copyright', c, '', ''))

for r in rows:
    print('%-55s %-16s %-14s %-14s %s' % r)
done = sum(1 for r in rows if r[1] == 'ported')
total = sum(1 for r in rows if r[1] in ('ported', 'UNPORTED', 'STUB'))
print('\n%d of %d C files ported' % (done, total))

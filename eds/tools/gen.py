#!/usr/bin/env python3
# Generates rust/eds/src/ffi.rs and rust/eds/src/auto.rs from the system GIR files,
# limited to the symbols listed in symbols.txt (plus the types they need).
# Usage (inside the toolbox): python3 -I gen.py /usr/share/gir-1.0 <eds crate dir>
import sys, os, re
import xml.etree.ElementTree as ET

GIRDIR, CRATE = sys.argv[1], sys.argv[2]
TOOLS = os.path.dirname(os.path.abspath(__file__))
NS = {'c': 'http://www.gtk.org/introspection/core/1.0',
      'C': 'http://www.gtk.org/introspection/c/1.0',
      'glib': 'http://www.gtk.org/introspection/glib/1.0'}
CORE = '{%s}' % NS['c']
CA = lambda n: '{%s}%s' % (NS['C'], n)
GA = lambda n: '{%s}%s' % (NS['glib'], n)
GIRS = ['ICalGLib-3.0', 'EDataServer-1.2', 'ECal-2.0', 'EDataServerUI4-1.0', 'Geoclue-2.0']
OWN_NS = {'ICalGLib', 'EDataServer', 'ECal', 'EDataServerUI4', 'Geoclue'}

symbols = set(l.strip() for l in open(os.path.join(TOOLS, 'symbols.txt')) if l.strip())

types = {}      # "NS.Name" -> dict
ctypes = {}     # c type name -> "NS.Name"
funcs = {}      # c identifier -> dict
consts = []

def tag(e): return e.tag.replace(CORE, '')

for gir in GIRS:
    root = ET.parse(os.path.join(GIRDIR, gir + '.gir')).getroot()
    ns = root.find(CORE + 'namespace')
    nsname = ns.get('name')
    for el in ns:
        t = tag(el)
        if t in ('class', 'interface', 'record', 'enumeration', 'bitfield', 'callback', 'alias', 'union'):
            name = nsname + '.' + el.get('name')
            ct = el.get(CA('type')) or el.get(GA('type-name'))
            info = dict(kind=t, ns=nsname, name=el.get('name'), q=name, ctype=ct, el=el,
                        get_type=el.get(GA('get-type')), parent=el.get('parent'),
                        disguised=el.get('disguised') == '1', opaque=el.get('opaque') == '1')
            if info['parent'] and '.' not in info['parent']:
                info['parent'] = nsname + '.' + info['parent']
            types[name] = info
            if ct: ctypes[ct] = name
            for m in el:
                mt = tag(m)
                if mt in ('method', 'constructor', 'function'):
                    cid = m.get(CA('identifier'))
                    funcs[cid] = dict(kind=mt, owner=name, el=m, ns=nsname)
        elif t == 'function':
            cid = el.get(CA('identifier'))
            funcs[cid] = dict(kind='function', owner=None, el=el, ns=nsname)
        elif t == 'constant':
            consts.append((el.get(CA('type')), el.get('value'), el.find(CORE + 'type').get('name')))

# ---------------------------------------------------------------- c type mapping
PRIM = {
    'gboolean': 'glib::ffi::gboolean', 'gint': 'c_int', 'int': 'c_int', 'guint': 'c_uint',
    'unsigned int': 'c_uint', 'unsigned': 'c_uint', 'glong': 'c_long', 'long': 'c_long',
    'gulong': 'c_ulong', 'gint64': 'i64', 'guint64': 'u64', 'gint32': 'i32', 'guint32': 'u32',
    'gint16': 'i16', 'guint16': 'u16', 'gint8': 'i8', 'guint8': 'u8', 'gchar': 'c_char',
    'char': 'c_char', 'guchar': 'c_uchar', 'gsize': 'usize', 'gssize': 'isize',
    'size_t': 'usize', 'gdouble': 'f64', 'double': 'f64', 'gfloat': 'f32', 'float': 'f32',
    'time_t': 'c_long', 'goffset': 'i64', 'gunichar': 'u32', 'GType': 'glib::ffi::GType',
    'GQuark': 'glib::ffi::GQuark', 'void': 'c_void', 'gpointer': 'glib::ffi::gpointer',
    'gconstpointer': 'glib::ffi::gconstpointer', 'short': 'i16', 'gshort': 'i16', 'gushort': 'u16',
}
FOREIGN = {
    'GList': 'glib::ffi::GList', 'GSList': 'glib::ffi::GSList', 'GHashTable': 'glib::ffi::GHashTable',
    'GPtrArray': 'glib::ffi::GPtrArray', 'GArray': 'glib::ffi::GArray', 'GBytes': 'glib::ffi::GBytes',
    'GError': 'glib::ffi::GError', 'GDateTime': 'glib::ffi::GDateTime', 'GTimeZone': 'glib::ffi::GTimeZone',
    'GVariant': 'glib::ffi::GVariant', 'GMainContext': 'glib::ffi::GMainContext',
    'GDestroyNotify': 'glib::ffi::GDestroyNotify', 'GCompareFunc': 'glib::ffi::GCompareFunc',
    'GFunc': 'glib::ffi::GFunc', 'GObject': 'gobject::ffi::GObject', 'GClosure': 'gobject::ffi::GClosure',
    'GCancellable': 'gio::ffi::GCancellable', 'GAsyncResult': 'gio::ffi::GAsyncResult',
    'GAsyncReadyCallback': 'gio::ffi::GAsyncReadyCallback', 'GFile': 'gio::ffi::GFile',
    'GDBusConnection': 'gio::ffi::GDBusConnection', 'GSettings': 'gio::ffi::GSettings',
    'GTlsCertificate': 'gio::ffi::GTlsCertificate', 'GTlsCertificateFlags': 'gio::ffi::GTlsCertificateFlags',
    'GDBusProxy': 'gio::ffi::GDBusProxy', 'GtkWindow': 'gtk::ffi::GtkWindow', 'GtkWidget': 'gtk::ffi::GtkWidget',
    'GDBusProxyFlags': 'gio::ffi::GDBusProxyFlags', 'GMainLoop': 'glib::ffi::GMainLoop', 'GUri': 'glib::ffi::GUri',
}
SAFE_FOREIGN = {  # c type -> rust safe type for in-params / returns (pointer types)
    'GDateTime': 'glib::DateTime', 'GTimeZone': 'glib::TimeZone', 'GCancellable': 'gio::Cancellable',
    'GObject': 'glib::Object', 'GFile': 'gio::File', 'GSettings': 'gio::Settings',
    'GtkWindow': 'gtk::Window', 'GtkWidget': 'gtk::Widget', 'GTlsCertificate': 'gio::TlsCertificate',
    'GBytes': 'glib::Bytes', 'GDBusConnection': 'gio::DBusConnection',
}
SAFE_PARENT = {'Gio.DBusProxy': 'gio::DBusProxy', 'Gio.DBusObjectProxy': 'gio::DBusObjectProxy',
               'Gio.DBusObjectManagerClient': 'gio::DBusObjectManagerClient'}
warnings = []

def parse_ctype(ct):
    ct = ct.replace('const ', ' const ').strip()
    const = 'const' in ct.split()
    stars = ct.count('*')
    base = ct.replace('*', ' ').replace('const', ' ').split()
    base = ' '.join(base)
    return base, stars, const

used_types = set()

def ffi_type(ct, ctx=''):
    base, stars, const = parse_ctype(ct)
    if base in PRIM:
        r = PRIM[base]
        if base in ('gpointer', 'gconstpointer'):
            stars_left = stars
        else:
            stars_left = stars
        # gpointer already a pointer
    elif base in FOREIGN:
        r = FOREIGN[base]
    elif base in ctypes:
        info = types[ctypes[base]]
        if info['ns'] in OWN_NS:
            used_types.add(info['q'])
            r = base
        else:
            r = 'c_void' if stars else 'c_int'
    else:
        if stars:
            r = 'c_void'
        else:
            warnings.append('unknown value type %s (%s), using c_int' % (base, ctx))
            r = 'c_int'
    out = r
    for i in range(stars):
        # the innermost pointer gets const if declared const (only first level matters)
        out = ('*const ' if (const and i == 0) else '*mut ') + out
    return out

def param_ctype(p):
    t = p.find(CORE + 'type')
    a = p.find(CORE + 'array')
    v = p.find(CORE + 'varargs')
    if v is not None: return None
    if t is not None and t.get(CA('type')): return t.get(CA('type'))
    if a is not None and a.get(CA('type')): return a.get(CA('type'))
    if t is not None and t.get('name') in ('utf8', 'filename'): return 'gchar*'
    if t is not None and t.get('name') == 'gpointer': return 'gpointer'
    if t is not None and t.get('name') in types:
        info = types[t.get('name')]
        return info['ctype'] + ('*' if info['kind'] in ('class', 'interface', 'record') else '')
    if t is not None:
        # same-namespace short name
        return None
    return None

# ---------------------------------------------------------------- choose functions
needed_funcs = {}
missing = []
for s in sorted(symbols):
    if s in funcs: needed_funcs[s] = funcs[s]
for s in sorted(symbols):
    if s not in funcs and re.match(r'^(e_|i_cal_|gclue_)[a-z0-9_]+$', s) and not s.endswith('_dep'):
        missing.append(s)

# types named in C sources
for l in open(os.path.join(TOOLS, 'types.txt')):
    l = l.strip()
    if l in ctypes and types[ctypes[l]]['ns'] in OWN_NS:
        used_types.add(ctypes[l])

def resolve_qname(name, ns):
    if name is None: return None
    if '.' in name: return name
    return ns + '.' + name

# signatures pull in types
sigs = {}
for cid, f in sorted(needed_funcs.items()):
    el = f['el']
    params = []
    ok = True
    ps = el.find(CORE + 'parameters')
    plist = list(ps) if ps is not None else []
    for p in plist:
        ct = param_ctype(p)
        if p.find(CORE + 'varargs') is not None:
            ok = False; break
        if ct is None:
            t = p.find(CORE + 'type')
            q = resolve_qname(t.get('name') if t is not None else None, f['ns'])
            if q in types:
                info = types[q]
                ct = info['ctype'] + ('*' if info['kind'] in ('class', 'interface', 'record') else '')
            else:
                ok = False; warnings.append('cannot type param %s of %s' % (p.get('name'), cid)); break
        params.append((p, ct))
    if not ok:
        missing.append(cid + ' (varargs/untyped)')
        continue
    if el.get('throws') == '1':
        params.append((None, 'GError**'))
    rv = el.find(CORE + 'return-value')
    rct = param_ctype(rv) if rv is not None else 'void'
    if rct is None:
        t = rv.find(CORE + 'type')
        nm = t.get('name') if t is not None else 'none'
        if nm == 'none': rct = 'void'
        else:
            q = resolve_qname(nm, f['ns'])
            info = types.get(q)
            rct = (info['ctype'] + ('*' if info['kind'] in ('class', 'interface', 'record') else '')) if info else 'void'
    sigs[cid] = (params, rct)
    for _, ct in params: ffi_type(ct, cid)
    ffi_type(rct, cid)

# parents of used classes
changed = True
while changed:
    changed = False
    for q in list(used_types):
        p = types[q].get('parent')
        if p and p in types and types[p]['ns'] in OWN_NS and p not in used_types:
            used_types.add(p); changed = True

# get_type and copy/free for used types
extra_funcs = {}
for q in sorted(used_types):
    info = types[q]
    if info['get_type']:
        extra_funcs[info['get_type']] = ([], 'GType')
    if info['kind'] == 'record':
        for m in info['el']:
            if tag(m) == 'method' and m.get('name') in ('copy', 'free'):
                cid = m.get(CA('identifier'))
                if cid not in sigs:
                    rv = m.find(CORE + 'return-value')
                    p = m.find(CORE + 'parameters').find(CORE + 'instance-parameter')
                    rct = param_ctype(rv) or 'void'
                    if rct == 'void' and rv.find(CORE + 'type') is not None and rv.find(CORE + 'type').get('name') != 'none':
                        rct = info['ctype'] + '*'
                    sigs[cid] = ([(p, param_ctype(p) or info['ctype'] + '*')], rct)
                    needed_funcs[cid] = funcs[cid]

# ---------------------------------------------------------------- emit ffi.rs
RUST_KW = {'type', 'ref', 'match', 'move', 'box', 'impl', 'mod', 'loop', 'use', 'where', 'as', 'in',
           'fn', 'struct', 'self', 'super', 'crate', 'enum', 'trait', 'priv', 'override', 'final',
           'async', 'await', 'dyn', 'abstract', 'yield', 'macro', 'static', 'const', 'unsafe', 'gen'}
def ident(n):
    n = n.replace('-', '_')
    return n + '_' if n in RUST_KW else n

out = ['// Generated by tools/gen.py from the system GIR files. Do not edit.',
       '#![allow(non_camel_case_types, non_upper_case_globals, non_snake_case, dead_code, unused_imports, clippy::all)]',
       'use std::os::raw::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};', '']

enum_names = []
def emit_enum(info):
    rust_base = 'c_uint' if info['kind'] == 'bitfield' else 'c_int'
    out.append('pub type %s = %s;' % (info['ctype'], rust_base))
    enum_names.append(info['ctype'])
    for m in info['el']:
        if tag(m) == 'member':
            v = int(m.get('value'))
            if rust_base == 'c_uint' and v < 0: v &= 0xffffffff
            out.append('pub const %s: %s = %d;' % (m.get(CA('identifier')), info['ctype'], v))
            enum_names.append(m.get(CA('identifier')))

record_fields = {}
for q in sorted(used_types):
    info = types[q]
    k = info['kind']
    if k in ('enumeration', 'bitfield'):
        emit_enum(info)
    elif k == 'callback':
        el = info['el']
        ps = el.find(CORE + 'parameters')
        args = []
        for p in (list(ps) if ps is not None else []):
            ct = param_ctype(p) or 'gpointer'
            args.append(ffi_type(ct, q))
        if el.get('throws') == '1': args.append('*mut *mut glib::ffi::GError')
        rv = el.find(CORE + 'return-value')
        rct = param_ctype(rv) or 'void'
        ret = '' if rct == 'void' else ' -> ' + ffi_type(rct, q)
        out.append('pub type %s = Option<unsafe extern "C" fn(%s)%s>;' % (info['ctype'], ', '.join(args), ret))
    elif k == 'alias':
        t = info['el'].find(CORE + 'type')
        out.append('pub type %s = %s;' % (info['ctype'], ffi_type(t.get(CA('type')) or 'gpointer', q)))
    else:
        fields = [f for f in info['el'] if tag(f) == 'field']
        body = None
        if k == 'record' and fields and not info['opaque'] and not info['disguised'] and not info['get_type']:
            fl = []
            for fd in fields:
                ct = param_ctype(fd)
                if ct is None: fl = None; break
                fl.append('    pub %s: %s,' % (ident(fd.get('name')), ffi_type(ct, q)))
            if fl is not None: body = fl
        if body:
            out.append('#[repr(C)]\n#[derive(Copy, Clone)]\npub struct %s {\n%s\n}' % (info['ctype'], '\n'.join(body)))
            record_fields[q] = True
        else:
            out.append('#[repr(C)]\npub struct %s {\n    _data: [u8; 0],\n    _marker: core::marker::PhantomData<(*mut u8, core::marker::PhantomPinned)>,\n}' % info['ctype'])

out.append('')
libs = {'ICalGLib': 'ical-glib', 'EDataServer': 'edataserver-1.2', 'ECal': 'ecal-2.0',
        'EDataServerUI4': 'edataserverui4-1.0', 'Geoclue': 'geoclue-2'}
out.append('unsafe extern "C" {')
for cid in sorted(sigs):
    params, rct = sigs[cid]
    args = []
    for i, (p, ct) in enumerate(params):
        nm = ident(p.get('name')) if p is not None else 'error'
        args.append('%s: %s' % (nm, ffi_type(ct, cid)))
    ret = '' if rct == 'void' else ' -> ' + ffi_type(rct, cid)
    out.append('    pub fn %s(%s)%s;' % (cid, ', '.join(args), ret))
for cid, (_, rct) in sorted(extra_funcs.items()):
    if cid not in sigs:
        out.append('    pub fn %s() -> glib::ffi::GType;' % cid)
out.append('}')
open(os.path.join(CRATE, 'src', 'ffi.rs'), 'w').write('\n'.join(out) + '\n')

# ---------------------------------------------------------------- emit auto.rs (safe layer)
def rust_name(q): return types[q]['ctype']

objects = [q for q in sorted(used_types) if types[q]['kind'] in ('class', 'interface') and types[q]['get_type']]
boxed = []
for q in sorted(used_types):
    info = types[q]
    if info['kind'] == 'record' and info['get_type']:
        names = {tag(m) + ':' + (m.get('name') or '') for m in info['el']}
        if 'method:copy' in names and 'method:free' in names:
            boxed.append(q)

a = ['// Generated by tools/gen.py from the system GIR files. Do not edit.',
     '#![allow(clippy::all, non_snake_case, unused_imports, deprecated)]',
     'use crate::ffi;', 'use glib::prelude::*;', 'use glib::translate::*;',
     'use std::os::raw::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};', '']

def ancestors(q):
    res = []
    p = types[q].get('parent')
    while p:
        if p in types and types[p]['ns'] in OWN_NS:
            res.append(rust_name(p)); p = types[p].get('parent')
        elif p in SAFE_PARENT:
            res.append(SAFE_PARENT[p]); break
        else:
            break
    return res

for q in objects:
    info = types[q]
    kind = 'Interface' if info['kind'] == 'interface' else 'Object'
    ext = ancestors(q)
    a.append('glib::wrapper! {')
    a.append('    pub struct %s(%s<ffi::%s>)%s;' % (rust_name(q), kind, info['ctype'],
             (' @extends ' + ', '.join(ext)) if ext else ''))
    a.append('    match fn { type_ => || ffi::%s(), }' % info['get_type'])
    a.append('}')
boxed_ffi_const = {}
for q in boxed:
    info = types[q]
    copy = free = None
    for m in info['el']:
        if tag(m) == 'method' and m.get('name') == 'copy': copy = m.get(CA('identifier'))
        if tag(m) == 'method' and m.get('name') == 'free': free = m.get(CA('identifier'))
    cp = sigs[copy][0][0][1]
    copy_arg = 'ptr as _'
    a.append('glib::wrapper! {')
    a.append('    pub struct %s(Boxed<ffi::%s>);' % (rust_name(q), info['ctype']))
    a.append('    match fn {')
    a.append('        copy => |ptr| ffi::%s(%s),' % (copy, copy_arg))
    a.append('        free => |ptr| ffi::%s(ptr as _),' % free)
    a.append('        type_ => || ffi::%s(),' % info['get_type'])
    a.append('    }')
    a.append('}')
a.append('')

safe_objs = set(objects)
safe_boxed = set(boxed)
manual = []

def type_q(p, ns):
    t = p.find(CORE + 'type')
    if t is None: return None, None
    nm = t.get('name')
    return resolve_qname(nm, ns) if nm and nm[0].isupper() and '.' not in nm and nm not in ('GLib', ) else nm, t

def safe_param(p, ct, ns):
    """returns (rust type, expression) or None"""
    nm = ident(p.get('name'))
    if p.get('direction') in ('out', 'inout'): return None
    nullable = p.get('nullable') == '1' or p.get('allow-none') == '1'
    transfer = p.get('transfer-ownership', 'none')
    t = p.find(CORE + 'type')
    if t is None: return None
    tn = t.get('name')
    base, stars, const = parse_ctype(ct)
    if tn in ('utf8', 'filename'):
        if transfer != 'none': return None
        return ('Option<&str>' if nullable else '&str', '%s.to_glib_none().0' % nm)
    if tn == 'gboolean': return ('bool', '%s.into_glib()' % nm)
    if base in PRIM and stars == 0 and base not in ('gpointer', 'gconstpointer', 'void'):
        return (PRIM[base], nm)
    if base in ctypes and stars == 0:
        q = ctypes[base]
        if types[q]['kind'] in ('enumeration', 'bitfield'):
            return ('ffi::' + base, nm)
        return None
    if stars == 1 and base in ctypes:
        q = ctypes[base]
        fp = 'ffi::' + base
        if q in safe_objs or q in safe_boxed:
            inner = '%s.as_ref()' % nm if q in safe_objs else nm
            if transfer == 'none':
                if nullable: return ('Option<&%s>' % base, 'ToGlibPtr::<*const %s>::to_glib_none(&%s).0 as _' % (fp, nm))
                if q in safe_objs:
                    return ('&impl IsA<%s>' % base, 'ToGlibPtr::<*const %s>::to_glib_none(%s.as_ref()).0 as _' % (fp, nm))
                return ('&%s' % base, 'ToGlibPtr::<*const %s>::to_glib_none(%s).0 as _' % (fp, nm))
            if transfer == 'full':
                if nullable: return ('Option<%s>' % base, '%s.map_or(std::ptr::null_mut(), |v| IntoGlibPtr::<*mut %s>::into_glib_ptr(v)) as _' % (nm, fp))
                return (base, 'IntoGlibPtr::<*mut %s>::into_glib_ptr(%s) as _' % (fp, nm))
        return None
    if stars == 1 and base in SAFE_FOREIGN and transfer == 'none':
        r = SAFE_FOREIGN[base]
        fp = FOREIGN[base]
        if base == 'GCancellable' or nullable:
            return ('Option<&%s>' % r, 'ToGlibPtr::<*const %s>::to_glib_none(&%s).0 as _' % (fp, nm))
        if base in ('GObject', 'GtkWindow', 'GtkWidget'):
            return ('&impl IsA<%s>' % r, 'ToGlibPtr::<*const %s>::to_glib_none(%s.as_ref()).0 as _' % (fp, nm))
        return ('&%s' % r, 'ToGlibPtr::<*const %s>::to_glib_none(%s).0 as _' % (fp, nm))
    return None

def safe_return(rv, rct, ns):
    """returns (rust type, wrapper format with {}) or None"""
    if rct == 'void': return ('()', '{}')
    transfer = rv.get('transfer-ownership', 'none')
    t = rv.find(CORE + 'type')
    tn = t.get('name') if t is not None else None
    base, stars, const = parse_ctype(rct)
    ffn = {'full': 'from_glib_full', 'none': 'from_glib_none', 'container': 'from_glib_container'}[transfer]
    if tn in ('utf8', 'filename'):
        if transfer == 'container': return None
        return ('Option<glib::GString>', ffn + '({})')
    if tn == 'gboolean': return ('bool', 'from_glib({})')
    if base in PRIM and stars == 0 and base not in ('gpointer', 'gconstpointer', 'void'):
        return (PRIM[base], '{}')
    if base in ctypes and stars == 0 and types[ctypes[base]]['kind'] in ('enumeration', 'bitfield'):
        return ('ffi::' + base, '{}')
    if stars == 1 and base in ctypes:
        q = ctypes[base]
        if (q in safe_objs or q in safe_boxed) and transfer != 'container':
            return ('Option<%s>' % base, ffn + '({} as *mut ffi::' + base + ')')
        return None
    if stars == 1 and base in SAFE_FOREIGN and transfer != 'container':
        return ('Option<%s>' % SAFE_FOREIGN[base], ffn + '({})')
    if stars == 1 and base in ('GSList', 'GList') and t is not None:
        inner = t.find(CORE + 'type')
        if inner is None: return None
        iname = resolve_qname(inner.get('name'), ns) if inner.get('name') not in ('utf8', 'filename') else inner.get('name')
        if iname in ('utf8', 'filename'): elt = 'glib::GString'
        elif iname in types and (iname in safe_objs or iname in safe_boxed): elt = rust_name(iname)
        else: return None
        return ('Vec<%s>' % elt, 'FromGlibPtrContainer::%s({})' % ffn)
    return None

impls = {}   # owner -> list of (is_method, code)
free_fns = []
for cid in sorted(needed_funcs):
    if cid not in sigs: continue
    f = needed_funcs[cid]
    el = f['el']
    params, rct = sigs[cid]
    owner = f['owner']
    kind = f['kind']
    name = ident(el.get('name'))
    if name in ('clone', 'eq', 'hash', 'to_string', 'fmt', 'drop', 'into', 'from', 'as_ref', 'borrow'):
        name += '_'
    throws = el.get('throws') == '1'
    rparams = []
    call = []
    self_expr = None
    ok = True
    for p, ct in params:
        if p is None:  # GError
            call.append('&mut error'); continue
        if tag(p) == 'instance-parameter':
            if owner in safe_objs:
                self_expr = 'ToGlibPtr::<*const ffi::%s>::to_glib_none(self.as_ref()).0 as _' % rust_name(owner)
            elif owner in safe_boxed:
                self_expr = 'ToGlibPtr::<*const ffi::%s>::to_glib_none(self).0 as _' % rust_name(owner)
            else:
                ok = False; break
            call.append(self_expr); continue
        sp = safe_param(p, ct, f['ns'])
        if sp is None: ok = False; break
        rparams.append('%s: %s' % (ident(p.get('name')), sp[0]))
        call.append(sp[1])
    rv = el.find(CORE + 'return-value')
    sr = safe_return(rv, rct, f['ns']) if ok else None
    if sr is None or not ok:
        manual.append(cid); continue
    rtype, wrap = sr
    callexpr = 'ffi::%s(%s)' % (cid, ', '.join(call))
    body = wrap.format(callexpr)
    if throws:
        if rtype == 'bool':
            rtype = '()'
            body = 'let _ = %s;' % callexpr
        elif rtype == '()':
            body = '%s;' % callexpr
        else:
            body = 'let ret = %s;' % body
        tail = 'Ok(())' if rtype == '()' else 'Ok(ret)'
        code_body = 'unsafe {\n            let mut error = std::ptr::null_mut();\n            %s\n            if error.is_null() { %s } else { Err(from_glib_full(error)) }\n        }' % (body, tail)
        rtype_s = 'Result<%s, glib::Error>' % rtype
    else:
        code_body = 'unsafe { %s }' % body
        rtype_s = rtype
    ret_s = '' if rtype_s == '()' else ' -> ' + rtype_s
    if self_expr:
        sig = 'fn %s(&self%s)%s' % (name, ''.join(', ' + x for x in rparams), ret_s)
        impls.setdefault(owner, []).append((True, '    #[doc(alias = "%s")]\n    %s {\n        %s\n    }' % (cid, sig, code_body)))
    elif owner and (owner in safe_objs or owner in safe_boxed):
        sig = 'pub fn %s(%s)%s' % (name, ', '.join(rparams), ret_s)
        impls.setdefault(owner, []).append((False, '    #[doc(alias = "%s")]\n    %s {\n        %s\n    }' % (cid, sig, code_body)))
    else:
        sig = 'pub fn %s(%s)%s' % (cid, ', '.join(rparams), ret_s)
        free_fns.append('%s {\n    %s\n}' % (sig, code_body))

for q in sorted(impls):
    rn = rust_name(q)
    statics = [c for m, c in impls[q] if not m]
    methods = [c for m, c in impls[q] if m]
    if statics:
        a.append('impl %s {' % rn); a.extend(statics); a.append('}')
    if methods:
        if q in safe_objs:
            a.append('pub trait %sExt: IsA<%s> + \'static {' % (rn, rn))
            a.extend(m.replace('    fn ', '    fn ', 1) for m in methods)
            a.append('}')
            a.append('impl<O: IsA<%s>> %sExt for O {}' % (rn, rn))
        else:
            a.append('impl %s {' % rn)
            a.extend(m.replace('    fn ', '    pub fn ', 1) for m in methods)
            a.append('}')
a.append('')
a.extend(free_fns)
a.append('')
for ct, val, tn in consts:
    if ct and ct.lower().startswith(('e_', 'i_cal', 'gclue')) and tn == 'utf8':
        a.append('pub const %s: &str = %s;' % (ct, '"' + val.replace('\\', '\\\\').replace('"', '\\"') + '"'))
    elif ct and ct.lower().startswith(('e_', 'i_cal', 'gclue')) and tn in ('gint', 'guint', 'gint32', 'gint64'):
        a.append('pub const %s: i64 = %s;' % (ct, val))
a.append('pub use crate::ffi::{%s};' % ', '.join(enum_names))
open(os.path.join(CRATE, 'src', 'auto.rs'), 'w').write('\n'.join(a) + '\n')

open(os.path.join(TOOLS, 'report.txt'), 'w').write(
    'missing from GIR:\n  ' + '\n  '.join(missing) + '\n\nneed manual safe wrapper:\n  ' +
    '\n  '.join(manual) + '\n\nwarnings:\n  ' + '\n  '.join(sorted(set(warnings))) + '\n')
print('types', len(used_types), 'funcs', len(sigs), 'objects', len(objects), 'boxed', len(boxed),
      'manual', len(manual), 'missing', len(missing))

#!/usr/bin/env bash
# Generates eds/src/ffi.rs and eds/src/auto.rs from the system GIR files,
# limited to the functions and constants listed in symbols.txt (plus the types they need).
# Usage (inside the toolbox): bash gen.sh /usr/share/gir-1.0 <eds crate dir>
# Needs xsltproc (gen.xsl flattens the GIR files into records) and gawk.
set -euo pipefail
export LC_ALL=C

[[ $# -eq 2 ]] || { echo "usage: $0 <gir dir> <eds crate dir>" >&2; exit 2; }
TOOLS=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
girs=()
for g in ICalGLib-3.0 EDataServer-1.2 ECal-2.0 EDataServerUI4-1.0 Geoclue-2.0; do
    girs+=("$1/$g.gir")
done
flat=$(mktemp)
trap 'rm -f "$flat"' EXIT
xsltproc "$TOOLS/gen.xsl" "${girs[@]}" > "$flat"

GEN_TOOLS=$TOOLS GEN_CRATE=$2 gawk -f /dev/stdin "$flat" <<'AWK'
BEGIN {
    FS = "\t"
    split("ICalGLib EDataServer ECal EDataServerUI4 Geoclue", tmp, " ")
    for (i in tmp) OWN[tmp[i]] = 1
    table(PRIM, "gboolean=glib::ffi::gboolean;gint=c_int;int=c_int;guint=c_uint;unsigned int=c_uint;unsigned=c_uint")
    table(PRIM, "glong=c_long;long=c_long;gulong=c_ulong;gint64=i64;guint64=u64;gint32=i32;guint32=u32")
    table(PRIM, "gint16=i16;guint16=u16;gint8=i8;guint8=u8;gchar=c_char;char=c_char;guchar=c_uchar;gsize=usize")
    table(PRIM, "gssize=isize;size_t=usize;gdouble=f64;double=f64;gfloat=f32;float=f32;time_t=c_long;goffset=i64")
    table(PRIM, "gunichar=u32;GType=glib::ffi::GType;GQuark=glib::ffi::GQuark;void=c_void;gpointer=glib::ffi::gpointer")
    table(PRIM, "gconstpointer=glib::ffi::gconstpointer;short=i16;gshort=i16;gushort=u16")
    table(FOREIGN, "GList=glib::ffi::GList;GSList=glib::ffi::GSList;GHashTable=glib::ffi::GHashTable")
    table(FOREIGN, "GPtrArray=glib::ffi::GPtrArray;GArray=glib::ffi::GArray;GBytes=glib::ffi::GBytes")
    table(FOREIGN, "GError=glib::ffi::GError;GDateTime=glib::ffi::GDateTime;GTimeZone=glib::ffi::GTimeZone")
    table(FOREIGN, "GVariant=glib::ffi::GVariant;GMainContext=glib::ffi::GMainContext")
    table(FOREIGN, "GDestroyNotify=glib::ffi::GDestroyNotify;GCompareFunc=glib::ffi::GCompareFunc")
    table(FOREIGN, "GFunc=glib::ffi::GFunc;GObject=gobject::ffi::GObject;GClosure=gobject::ffi::GClosure")
    table(FOREIGN, "GCancellable=gio::ffi::GCancellable;GAsyncResult=gio::ffi::GAsyncResult")
    table(FOREIGN, "GAsyncReadyCallback=gio::ffi::GAsyncReadyCallback;GFile=gio::ffi::GFile")
    table(FOREIGN, "GDBusConnection=gio::ffi::GDBusConnection;GSettings=gio::ffi::GSettings")
    table(FOREIGN, "GTlsCertificate=gio::ffi::GTlsCertificate;GTlsCertificateFlags=gio::ffi::GTlsCertificateFlags")
    table(FOREIGN, "GDBusProxy=gio::ffi::GDBusProxy;GtkWindow=gtk::ffi::GtkWindow;GtkWidget=gtk::ffi::GtkWidget")
    table(FOREIGN, "GDBusProxyFlags=gio::ffi::GDBusProxyFlags;GMainLoop=glib::ffi::GMainLoop;GUri=glib::ffi::GUri")
    # c type -> rust safe type for in-params / returns (pointer types)
    table(SAFE_FOREIGN, "GDateTime=glib::DateTime;GTimeZone=glib::TimeZone;GCancellable=gio::Cancellable")
    table(SAFE_FOREIGN, "GObject=glib::Object;GFile=gio::File;GSettings=gio::Settings")
    table(SAFE_FOREIGN, "GtkWindow=gtk::Window;GtkWidget=gtk::Widget;GTlsCertificate=gio::TlsCertificate")
    table(SAFE_FOREIGN, "GBytes=glib::Bytes;GDBusConnection=gio::DBusConnection")
    table(SAFE_PARENT, "Gio.DBusProxy=gio::DBusProxy;Gio.DBusObjectProxy=gio::DBusObjectProxy")
    table(SAFE_PARENT, "Gio.DBusObjectManagerClient=gio::DBusObjectManagerClient")
    split("type ref match move box impl mod loop use where as in fn struct self super crate enum trait priv " \
          "override final async await dyn abstract yield macro static const unsafe gen", tmp, " ")
    for (i in tmp) KW[tmp[i]] = 1
    split("clone eq hash to_string fmt drop into from as_ref borrow", tmp, " ")
    for (i in tmp) RENAME[tmp[i]] = 1
}

# ---------------------------------------------------------------- read the flattened GIR records
$1 == "N" { ns = $2; next }
$1 == "T" {
    tid = ++ntypes; q = ns "." $3
    t_kind[tid] = $2; t_ns[tid] = ns; t_q[tid] = q; t_ctype[tid] = $4; t_gettype[tid] = $5
    t_parent[tid] = ($6 != "" && index($6, ".") == 0) ? ns "." $6 : $6
    t_disguised[tid] = $7; t_opaque[tid] = $8
    types[q] = tid
    if ($4 != "") ctypes[$4] = q
    cur = 0
    if ($2 == "callback") { cur = ++ncalls; c_throws[cur] = $9; c_ns[cur] = ns; t_cb[tid] = cur }
    next
}
$1 == "A" { t_alias[tid] = $2; next }
$1 == "F" || $1 == "G" {
    cur = ++ncalls
    c_kind[cur] = $2; c_cid[cur] = $3; c_name[cur] = $4; c_throws[cur] = $5; c_ns[cur] = ns
    c_owner[cur] = $1 == "F" ? t_q[tid] : ""
    funcs[$3] = cur
    if ($1 == "F") t_meth[tid, ++t_nmeth[tid]] = cur
    next
}
$1 == "P" { c_param[cur, ++c_np[cur]] = node(); next }
$1 == "R" { c_ret[cur] = node(); next }
$1 == "D" { t_field[tid, ++t_nfield[tid]] = node(); next }
$1 == "M" { n = ++t_nmem[tid]; m_cid[tid, n] = $2; m_val[tid, n] = $3; next }
$1 == "K" { n = ++nconsts; k_ctype[n] = $2; k_val[n] = $3; k_tname[n] = $4; next }

function node(   n) {
    n = ++nnodes
    nd_tag[n] = $2; nd_name[n] = $3; nd_dir[n] = $4; nd_null[n] = $5 == "1" || $6 == "1"
    nd_transfer[n] = $7 == "" ? "none" : $7; nd_varargs[n] = $8 + 0; nd_hastype[n] = $9 + 0
    nd_tname[n] = $10; nd_tctype[n] = $11; nd_inner[n] = $12; nd_actype[n] = $13
    return n
}

# ---------------------------------------------------------------- helpers
function table(arr, spec,   kv, n, i) {
    n = split(spec, kv, ";")
    for (i = 1; i <= n; i++) arr[substr(kv[i], 1, index(kv[i], "=") - 1)] = substr(kv[i], index(kv[i], "=") + 1)
}
function strip(s) { sub(/^[[:space:]]+/, "", s); sub(/[[:space:]]+$/, "", s); return s }
function join(a, n, sep,   s, i) { s = ""; for (i = 1; i <= n; i++) s = s (i > 1 ? sep : "") a[i]; return s }
function replace_first(s, from, to,   i) {
    i = index(s, from)
    return i ? substr(s, 1, i - 1) to substr(s, i + length(from)) : s
}
function replace_all(s, from, to,   out, i) {
    out = ""
    while ((i = index(s, from)) > 0) { out = out substr(s, 1, i - 1) to; s = substr(s, i + length(from)) }
    return out s
}
function read_set(file, arr,   l, r) {
    while ((r = (getline l < file)) > 0) { l = strip(l); if (l != "") arr[l] = 1 }
    if (r < 0) { print "gen.sh: cannot read " file > "/dev/stderr"; exit 1 }
    close(file)
}
function own(q) { return (q in types) && (t_ns[types[q]] in OWN) }
function resolve(name, ns) { return name == "" ? "" : index(name, ".") ? name : ns "." name }
function ident(n) { gsub(/-/, "_", n); return (n in KW) ? n "_" : n }
function ptr_ctype(q,   tid, k) {
    tid = types[q]; k = t_kind[tid]
    return t_ctype[tid] (k == "class" || k == "interface" || k == "record" ? "*" : "")
}

# sets PB (base type), PS (pointer depth), PC (const); "const" is removed even inside names (gconstpointer)
function parse_ctype(ct,   toks, n, i, s) {
    gsub(/const /, " const ", ct); ct = strip(ct)
    PC = 0; n = split(ct, toks, /[[:space:]]+/)
    for (i = 1; i <= n; i++) if (toks[i] == "const") PC = 1
    s = ct; PS = gsub(/\*/, " ", s); gsub(/const/, " ", s); gsub(/[[:space:]]+/, " ", s)
    PB = strip(s)
}

# c type -> ffi type; marks own types as used and records unknown value types
function ffi_type(ct, ctx,   r, out, i, q) {
    parse_ctype(ct)
    if (PB in PRIM) r = PRIM[PB]
    else if (PB in FOREIGN) r = FOREIGN[PB]
    else if (PB in ctypes) {
        q = ctypes[PB]
        if (own(q)) { used[q] = 1; r = PB } else r = PS ? "c_void" : "c_int"
    } else if (PS) r = "c_void"
    else { warnings["unknown value type " PB " (" ctx "), using c_int"] = 1; r = "c_int" }
    out = r
    # the innermost pointer gets const if declared const
    for (i = 0; i < PS; i++) out = (PC && i == 0 ? "*const " : "*mut ") out
    return out
}

# c type of a parameter, return value or field node, "" if unknown
function param_ctype(n) {
    if (nd_varargs[n]) return ""
    if (nd_hastype[n] && nd_tctype[n] != "") return nd_tctype[n]
    if (nd_actype[n] != "") return nd_actype[n]
    if (nd_hastype[n]) {
        if (nd_tname[n] == "utf8" || nd_tname[n] == "filename") return "gchar*"
        if (nd_tname[n] == "gpointer") return "gpointer"
        if (nd_tname[n] in types) return ptr_ctype(nd_tname[n])
    }
    return ""
}

function ret_ctype(c,   rv, rct, nm, q) {
    if (!(c in c_ret)) return "void"
    rv = c_ret[c]; rct = param_ctype(rv)
    if (rct != "") return rct
    nm = nd_hastype[rv] ? nd_tname[rv] : "none"
    if (nm == "none") return "void"
    q = resolve(nm, c_ns[c])
    return (q in types) ? ptr_ctype(q) : "void"
}

function emit_enum(tid,   base, j, v) {
    base = t_kind[tid] == "bitfield" ? "c_uint" : "c_int"
    ffi_add("pub type " t_ctype[tid] " = " base ";")
    enum_names[++nenum] = t_ctype[tid]
    for (j = 1; j <= t_nmem[tid]; j++) {
        v = m_val[tid, j] + 0
        if (base == "c_uint" && v < 0) v += 4294967296
        ffi_add("pub const " m_cid[tid, j] ": " t_ctype[tid] " = " sprintf("%d", v) ";")
        enum_names[++nenum] = m_cid[tid, j]
    }
}

function ffi_add(s) { ffi_out[++nffi] = s }
function auto_add(s) { auto_out[++nauto] = s }
function write_lines(file, arr, n,   i) { for (i = 1; i <= n; i++) print arr[i] > file; close(file) }

function ancestors(q,   p, res, n) {
    n = 0; p = t_parent[types[q]]
    while (p != "") {
        if (own(p)) { res[++n] = t_ctype[types[p]]; p = t_parent[types[p]] }
        else { if (p in SAFE_PARENT) res[++n] = SAFE_PARENT[p]; break }
    }
    return join(res, n, ", ")
}

# safe parameter: sets SP_T (rust type) and SP_E (call expression), returns 0 if a manual wrapper is needed
function sp(t, e) { SP_T = t; SP_E = e; return 1 }
function safe_param(p, ct,   nm, tn, tr, base, stars, k, q, fp, r) {
    nm = ident(nd_name[p])
    if (nd_dir[p] == "out" || nd_dir[p] == "inout") return 0
    if (!nd_hastype[p]) return 0
    tn = nd_tname[p]; tr = nd_transfer[p]
    parse_ctype(ct); base = PB; stars = PS
    if (tn == "utf8" || tn == "filename") {
        if (tr != "none") return 0
        return sp(nd_null[p] ? "Option<&str>" : "&str", nm ".to_glib_none().0")
    }
    if (tn == "gboolean") return sp("bool", nm ".into_glib()")
    if ((base in PRIM) && stars == 0 && base != "gpointer" && base != "gconstpointer" && base != "void")
        return sp(PRIM[base], nm)
    if ((base in ctypes) && stars == 0) {
        k = t_kind[types[ctypes[base]]]
        return (k == "enumeration" || k == "bitfield") ? sp("ffi::" base, nm) : 0
    }
    if (stars == 1 && (base in ctypes)) {
        q = ctypes[base]; fp = "ffi::" base
        if ((q in safe_obj) || (q in safe_boxed)) {
            if (tr == "none") {
                if (nd_null[p]) return sp("Option<&" base ">", "ToGlibPtr::<*const " fp ">::to_glib_none(&" nm ").0 as _")
                if (q in safe_obj)
                    return sp("&impl IsA<" base ">", "ToGlibPtr::<*const " fp ">::to_glib_none(" nm ".as_ref()).0 as _")
                return sp("&" base, "ToGlibPtr::<*const " fp ">::to_glib_none(" nm ").0 as _")
            }
            if (tr == "full") {
                if (nd_null[p])
                    return sp("Option<" base ">", nm ".map_or(std::ptr::null_mut(), |v| IntoGlibPtr::<*mut " fp ">::into_glib_ptr(v)) as _")
                return sp(base, "IntoGlibPtr::<*mut " fp ">::into_glib_ptr(" nm ") as _")
            }
        }
        return 0
    }
    if (stars == 1 && (base in SAFE_FOREIGN) && tr == "none") {
        r = SAFE_FOREIGN[base]; fp = FOREIGN[base]
        if (base == "GCancellable" || nd_null[p])
            return sp("Option<&" r ">", "ToGlibPtr::<*const " fp ">::to_glib_none(&" nm ").0 as _")
        if (base == "GObject" || base == "GtkWindow" || base == "GtkWidget")
            return sp("&impl IsA<" r ">", "ToGlibPtr::<*const " fp ">::to_glib_none(" nm ".as_ref()).0 as _")
        return sp("&" r, "ToGlibPtr::<*const " fp ">::to_glib_none(" nm ").0 as _")
    }
    return 0
}

# safe return: sets SR_T (rust type) and SR_W (wrapper with {}), returns 0 if a manual wrapper is needed
function sr(t, w) { SR_T = t; SR_W = w; return 1 }
function safe_return(rv, rct, ns,   tr, tn, base, stars, ffn, q, iname, elt) {
    if (rct == "void") return sr("()", "{}")
    tr = nd_transfer[rv]; tn = nd_hastype[rv] ? nd_tname[rv] : ""
    parse_ctype(rct); base = PB; stars = PS
    if (tr == "full") ffn = "from_glib_full"
    else if (tr == "none") ffn = "from_glib_none"
    else if (tr == "container") ffn = "from_glib_container"
    else { print "gen.sh: unknown transfer-ownership " tr > "/dev/stderr"; exit 1 }
    if (tn == "utf8" || tn == "filename") return tr == "container" ? 0 : sr("Option<glib::GString>", ffn "({})")
    if (tn == "gboolean") return sr("bool", "from_glib({})")
    if ((base in PRIM) && stars == 0 && base != "gpointer" && base != "gconstpointer" && base != "void")
        return sr(PRIM[base], "{}")
    if ((base in ctypes) && stars == 0 && (t_kind[types[ctypes[base]]] == "enumeration" || t_kind[types[ctypes[base]]] == "bitfield"))
        return sr("ffi::" base, "{}")
    if (stars == 1 && (base in ctypes)) {
        q = ctypes[base]
        if (((q in safe_obj) || (q in safe_boxed)) && tr != "container")
            return sr("Option<" base ">", ffn "({} as *mut ffi::" base ")")
        return 0
    }
    if (stars == 1 && (base in SAFE_FOREIGN) && tr != "container")
        return sr("Option<" SAFE_FOREIGN[base] ">", ffn "({})")
    if (stars == 1 && (base == "GSList" || base == "GList") && nd_hastype[rv]) {
        iname = nd_inner[rv]
        if (iname == "") return 0
        if (iname != "utf8" && iname != "filename") iname = resolve(iname, ns)
        if (iname == "utf8" || iname == "filename") elt = "glib::GString"
        else if ((iname in types) && ((iname in safe_obj) || (iname in safe_boxed))) elt = t_ctype[types[iname]]
        else return 0
        return sr("Vec<" elt ">", "FromGlibPtrContainer::" ffn "({})")
    }
    return 0
}

function add_impl(q, is_method, code,   n) {
    n = ++im_n[q]; im_method[q, n] = is_method; im_code[q, n] = code; impl_owner[q] = 1
}

END {
    tools = ENVIRON["GEN_TOOLS"]; crate = ENVIRON["GEN_CRATE"]

    # ------------------------------------------------------------ choose functions
    read_set(tools "/symbols.txt", symbols)
    nsym = asorti(symbols, syms)
    for (i = 1; i <= nsym; i++) if (syms[i] in funcs) needed[syms[i]] = funcs[syms[i]]
    for (i = 1; i <= nsym; i++)
        if (!(syms[i] in funcs) && syms[i] ~ /^(e_|i_cal_|gclue_)[a-z0-9_]+$/ && syms[i] !~ /_dep$/)
            missing[++nmissing] = syms[i]

    # types named in C sources
    read_set(tools "/types.txt", ctnames)
    for (l in ctnames) if ((l in ctypes) && own(ctypes[l])) used[ctypes[l]] = 1

    # signatures pull in types
    nneed = asorti(needed, nk)
    for (i = 1; i <= nneed; i++) {
        cid = nk[i]; c = needed[cid]; ok = 1; np = 0
        for (j = 1; j <= c_np[c]; j++) {
            p = c_param[c, j]; ct = param_ctype(p)
            if (nd_varargs[p]) { ok = 0; break }
            if (ct == "") {
                q = nd_hastype[p] ? resolve(nd_tname[p], c_ns[c]) : ""
                if (q in types) ct = ptr_ctype(q)
                else { ok = 0; warnings["cannot type param " nd_name[p] " of " cid] = 1; break }
            }
            sig_p[cid, ++np] = p; sig_ct[cid, np] = ct
        }
        if (!ok) { missing[++nmissing] = cid " (varargs/untyped)"; continue }
        if (c_throws[c] == "1") { sig_p[cid, ++np] = 0; sig_ct[cid, np] = "GError**" }
        sig_np[cid] = np; sig_ret[cid] = ret_ctype(c); sigs[cid] = 1
        for (j = 1; j <= np; j++) ffi_type(sig_ct[cid, j], cid)
        ffi_type(sig_ret[cid], cid)
    }

    # parents of used classes
    do {
        changed = 0
        for (q in used) {
            p = t_parent[types[q]]
            if (p != "" && own(p) && !(p in used)) { used[p] = 1; changed = 1 }
        }
    } while (changed)

    # get_type and copy/free for used types
    nused = asorti(used, uk)
    for (i = 1; i <= nused; i++) {
        q = uk[i]; tid = types[q]
        if (t_gettype[tid] != "") extra[t_gettype[tid]] = 1
        if (t_kind[tid] != "record") continue
        for (j = 1; j <= t_nmeth[tid]; j++) {
            m = t_meth[tid, j]
            if (c_kind[m] != "method" || (c_name[m] != "copy" && c_name[m] != "free")) continue
            cid = c_cid[m]
            if (cid in sigs) continue
            rv = c_ret[m]; rct = param_ctype(rv)
            if (rct == "") rct = "void"
            if (rct == "void" && nd_hastype[rv] && nd_tname[rv] != "none") rct = t_ctype[tid] "*"
            p = 0
            for (k = 1; k <= c_np[m] && !p; k++) if (nd_tag[c_param[m, k]] == "instance-parameter") p = c_param[m, k]
            ct = param_ctype(p)
            sig_p[cid, 1] = p; sig_ct[cid, 1] = ct != "" ? ct : t_ctype[tid] "*"
            sig_np[cid] = 1; sig_ret[cid] = rct; sigs[cid] = 1
            needed[cid] = funcs[cid]
        }
    }

    # ------------------------------------------------------------ emit ffi.rs
    ffi_add("// Generated by tools/gen.sh from the system GIR files. Do not edit.")
    ffi_add("#![allow(non_camel_case_types, non_upper_case_globals, non_snake_case, dead_code, unused_imports, clippy::all)]")
    ffi_add("use std::os::raw::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};")
    ffi_add("")
    # ffi_type below can still add used types: they get no definition here, but count for auto.rs
    nused = asorti(used, uk)
    for (i = 1; i <= nused; i++) {
        q = uk[i]; tid = types[q]; kind = t_kind[tid]; ctype = t_ctype[tid]
        if (kind == "enumeration" || kind == "bitfield") emit_enum(tid)
        else if (kind == "callback") {
            c = t_cb[tid]; na = 0
            for (j = 1; j <= c_np[c]; j++) {
                ct = param_ctype(c_param[c, j])
                args[++na] = ffi_type(ct != "" ? ct : "gpointer", q)
            }
            if (c_throws[c] == "1") args[++na] = "*mut *mut glib::ffi::GError"
            rct = param_ctype(c_ret[c])
            ret = rct == "" || rct == "void" ? "" : " -> " ffi_type(rct, q)
            ffi_add("pub type " ctype " = Option<unsafe extern \"C\" fn(" join(args, na, ", ") ")" ret ">;")
        } else if (kind == "alias") {
            ct = t_alias[tid]
            ffi_add("pub type " ctype " = " ffi_type(ct != "" ? ct : "gpointer", q) ";")
        } else {
            body = 0
            if (kind == "record" && t_nfield[tid] > 0 && t_opaque[tid] != "1" && t_disguised[tid] != "1" && t_gettype[tid] == "") {
                body = 1; nb = 0
                for (j = 1; j <= t_nfield[tid]; j++) {
                    fd = t_field[tid, j]; ct = param_ctype(fd)
                    if (ct == "") { body = 0; break }
                    fields[++nb] = "    pub " ident(nd_name[fd]) ": " ffi_type(ct, q) ","
                }
            }
            if (body)
                ffi_add("#[repr(C)]\n#[derive(Copy, Clone)]\npub struct " ctype " {\n" join(fields, nb, "\n") "\n}")
            else
                ffi_add("#[repr(C)]\npub struct " ctype " {\n    _data: [u8; 0],\n" \
                        "    _marker: core::marker::PhantomData<(*mut u8, core::marker::PhantomPinned)>,\n}")
        }
    }

    ffi_add("")
    ffi_add("unsafe extern \"C\" {")
    nsig = asorti(sigs, sk)
    for (i = 1; i <= nsig; i++) {
        cid = sk[i]; na = 0
        for (j = 1; j <= sig_np[cid]; j++) {
            p = sig_p[cid, j]
            args[++na] = (p ? ident(nd_name[p]) : "error") ": " ffi_type(sig_ct[cid, j], cid)
        }
        ret = sig_ret[cid] == "void" ? "" : " -> " ffi_type(sig_ret[cid], cid)
        ffi_add("    pub fn " cid "(" join(args, na, ", ") ")" ret ";")
    }
    nextra = asorti(extra, ek)
    for (i = 1; i <= nextra; i++) if (!(ek[i] in sigs)) ffi_add("    pub fn " ek[i] "() -> glib::ffi::GType;")
    ffi_add("}")
    write_lines(crate "/src/ffi.rs", ffi_out, nffi)

    # ------------------------------------------------------------ emit auto.rs (safe layer)
    nused = asorti(used, uk)
    nobj = nboxed = 0
    for (i = 1; i <= nused; i++) {
        q = uk[i]; tid = types[q]
        if ((t_kind[tid] == "class" || t_kind[tid] == "interface") && t_gettype[tid] != "") { objects[++nobj] = q; safe_obj[q] = 1 }
        if (t_kind[tid] == "record" && t_gettype[tid] != "") {
            copy = free = ""
            for (j = 1; j <= t_nmeth[tid]; j++) {
                m = t_meth[tid, j]
                if (c_kind[m] == "method" && c_name[m] == "copy") copy = c_cid[m]
                if (c_kind[m] == "method" && c_name[m] == "free") free = c_cid[m]
            }
            if (copy != "" && free != "") { boxed[++nboxed] = q; boxed_copy[q] = copy; boxed_free[q] = free; safe_boxed[q] = 1 }
        }
    }

    auto_add("// Generated by tools/gen.sh from the system GIR files. Do not edit.")
    auto_add("#![allow(clippy::all, non_snake_case, unused_imports, deprecated)]")
    auto_add("use crate::ffi;")
    auto_add("use glib::prelude::*;")
    auto_add("use glib::translate::*;")
    auto_add("use std::os::raw::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};")
    auto_add("")
    for (i = 1; i <= nobj; i++) {
        q = objects[i]; tid = types[q]; ext = ancestors(q)
        auto_add("glib::wrapper! {")
        auto_add("    pub struct " t_ctype[tid] "(" (t_kind[tid] == "interface" ? "Interface" : "Object") "<ffi::" t_ctype[tid] ">)" \
                 (ext != "" ? " @extends " ext : "") ";")
        auto_add("    match fn { type_ => || ffi::" t_gettype[tid] "(), }")
        auto_add("}")
    }
    for (i = 1; i <= nboxed; i++) {
        q = boxed[i]; tid = types[q]
        auto_add("glib::wrapper! {")
        auto_add("    pub struct " t_ctype[tid] "(Boxed<ffi::" t_ctype[tid] ">);")
        auto_add("    match fn {")
        auto_add("        copy => |ptr| ffi::" boxed_copy[q] "(ptr as _),")
        auto_add("        free => |ptr| ffi::" boxed_free[q] "(ptr as _),")
        auto_add("        type_ => || ffi::" t_gettype[tid] "(),")
        auto_add("    }")
        auto_add("}")
    }
    auto_add("")

    nneed = asorti(needed, nk)
    for (i = 1; i <= nneed; i++) {
        cid = nk[i]
        if (!(cid in sigs)) continue
        c = needed[cid]; owner = c_owner[c]
        # glib's boxed wrapper already copies and frees
        if ((owner in safe_boxed) && (c_name[c] == "copy" || c_name[c] == "free")) continue
        name = ident(c_name[c])
        if (name in RENAME) name = name "_"
        throws = c_throws[c] == "1"
        nrp = ncall = 0; self_expr = ""; ok = 1
        for (j = 1; j <= sig_np[cid]; j++) {
            p = sig_p[cid, j]
            if (!p) { call[++ncall] = "&mut error"; continue }
            if (nd_tag[p] == "instance-parameter") {
                if (owner in safe_obj)
                    self_expr = "ToGlibPtr::<*const ffi::" t_ctype[types[owner]] ">::to_glib_none(self.as_ref()).0 as _"
                else if (owner in safe_boxed)
                    self_expr = "ToGlibPtr::<*const ffi::" t_ctype[types[owner]] ">::to_glib_none(self).0 as _"
                else { ok = 0; break }
                call[++ncall] = self_expr; continue
            }
            if (!safe_param(p, sig_ct[cid, j])) { ok = 0; break }
            rparams[++nrp] = ident(nd_name[p]) ": " SP_T
            call[++ncall] = SP_E
        }
        if (!ok || !safe_return((c in c_ret) ? c_ret[c] : 0, sig_ret[cid], c_ns[c])) { manual[++nmanual] = cid; continue }
        rtype = SR_T
        callexpr = "ffi::" cid "(" join(call, ncall, ", ") ")"
        body = replace_first(SR_W, "{}", callexpr)
        if (throws) {
            if (rtype == "bool") { rtype = "()"; body = "let _ = " callexpr ";" }
            else if (rtype == "()") body = callexpr ";"
            else body = "let ret = " body ";"
            tail = rtype == "()" ? "Ok(())" : "Ok(ret)"
            code = "unsafe {\n            let mut error = std::ptr::null_mut();\n            " body \
                   "\n            if error.is_null() { " tail " } else { Err(from_glib_full(error)) }\n        }"
            rtype_s = "Result<" rtype ", glib::Error>"
        } else {
            code = "unsafe { " body " }"
            rtype_s = rtype
        }
        ret_s = rtype_s == "()" ? "" : " -> " rtype_s
        if (self_expr != "") {
            sig = "fn " name "(&self"
            for (j = 1; j <= nrp; j++) sig = sig ", " rparams[j]
            sig = sig ")" ret_s
            add_impl(owner, 1, "    #[doc(alias = \"" cid "\")]\n    " sig " {\n        " code "\n    }")
        } else if ((owner in safe_obj) || (owner in safe_boxed)) {
            sig = "pub fn " name "(" join(rparams, nrp, ", ") ")" ret_s
            add_impl(owner, 0, "    #[doc(alias = \"" cid "\")]\n    " sig " {\n        " code "\n    }")
        } else {
            sig = "pub fn " cid "(" join(rparams, nrp, ", ") ")" ret_s
            free_fns[++nfree] = sig " {\n    " code "\n}"
        }
    }

    nimpl = asorti(impl_owner, ik)
    for (i = 1; i <= nimpl; i++) {
        q = ik[i]; rn = t_ctype[types[q]]; has_static = has_method = 0
        for (j = 1; j <= im_n[q]; j++) if (im_method[q, j]) has_method = 1; else has_static = 1
        if (has_static) {
            auto_add("impl " rn " {")
            for (j = 1; j <= im_n[q]; j++) if (!im_method[q, j]) auto_add(im_code[q, j])
            auto_add("}")
        }
        if (has_method) {
            if (q in safe_obj) {
                auto_add("pub trait " rn "Ext: IsA<" rn "> + 'static {")
                for (j = 1; j <= im_n[q]; j++) if (im_method[q, j]) auto_add(im_code[q, j])
                auto_add("}")
                auto_add("impl<O: IsA<" rn ">> " rn "Ext for O {}")
            } else {
                auto_add("impl " rn " {")
                for (j = 1; j <= im_n[q]; j++) if (im_method[q, j]) auto_add(replace_first(im_code[q, j], "    fn ", "    pub fn "))
                auto_add("}")
            }
        }
    }
    auto_add("")
    for (i = 1; i <= nfree; i++) auto_add(free_fns[i])
    auto_add("")
    for (i = 1; i <= nconsts; i++) {
        ct = k_ctype[i]
        if (!(ct in symbols) || tolower(ct) !~ /^(e_|i_cal|gclue)/) continue
        if (k_tname[i] == "utf8")
            auto_add("pub const " ct ": &str = \"" replace_all(replace_all(k_val[i], "\\", "\\\\"), "\"", "\\\"") "\";")
        else if (k_tname[i] == "gint" || k_tname[i] == "guint" || k_tname[i] == "gint32" || k_tname[i] == "gint64")
            auto_add("pub const " ct ": i64 = " k_val[i] ";")
    }
    auto_add("pub use crate::ffi::{" join(enum_names, nenum, ", ") "};")
    write_lines(crate "/src/auto.rs", auto_out, nauto)

    nwarn = asorti(warnings, wk)
    report = tools "/report.txt"
    printf "missing from GIR:\n  %s\n\nneed manual safe wrapper:\n  %s\n\nwarnings:\n  %s\n",
        join(missing, nmissing, "\n  "), join(manual, nmanual, "\n  "), join(wk, nwarn, "\n  ") > report
    close(report)
    print "types", length(used), "funcs", length(sigs), "objects", nobj, "boxed", nboxed, "manual", nmanual, "missing", nmissing
}
AWK

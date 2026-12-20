// Translation helpers. Use these instead of the C `_()`, `N_()`, `C_()` and `ngettext()`.

pub use gettextrs::{gettext, ngettext, pgettext};

/// `N_()`: marks a string for extraction without translating it.
pub const fn gettext_noop(s: &str) -> &str {
    s
}

pub fn init() {
    use crate::config::GETTEXT_PACKAGE;
    let _ = gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "");
    let _ = gettextrs::bindtextdomain(GETTEXT_PACKAGE, locale_dir());
    let _ = gettextrs::bind_textdomain_codeset(GETTEXT_PACKAGE, "UTF-8");
    let _ = gettextrs::textdomain(GETTEXT_PACKAGE);
}

/// Translations next to the binary (`<prefix>/bin/../share/locale`, or `target/share/locale`
/// written by `make` for the build tree), else the configured directory.
fn locale_dir() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|bin| bin.join("../share/locale")))
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| crate::config::PACKAGE_LOCALE_DIR.into())
}

/// Formats a C printf-style translated template (`%s`, `%d`, `%u`, `%i`, `%ld`, `%.1f`,
/// `%2$s`, `%%`), so msgids stay identical to the C version and existing translations work.
pub fn c_format(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    let mut next_arg = 0;
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut spec = String::new();
        while let Some(&n) = chars.peek() {
            spec.push(n);
            chars.next();
            if n.is_ascii_alphabetic() && !matches!(n, 'l' | 'h' | 'z' | 'j' | 't' | 'L' | 'q') || n == '%' {
                break;
            }
        }
        if spec == "%" {
            out.push('%');
            continue;
        }
        let conv = spec.chars().last().unwrap_or('s');
        let mut body = &spec[..spec.len().saturating_sub(1)];
        let mut index = None;
        if let Some(pos) = body.find('$') {
            index = body[..pos].parse::<usize>().ok().map(|i| i - 1);
            body = &body[pos + 1..];
        }
        let precision = body.split_once('.').and_then(|(_, p)| {
            p.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<usize>().ok()
        });
        let i = index.unwrap_or_else(|| {
            next_arg += 1;
            next_arg - 1
        });
        let Some(arg) = args.get(i) else { continue };
        match (conv, precision) {
            ('f', Some(p)) => out.push_str(&format!("{:.*}", p, arg)),
            _ => out.push_str(&arg.to_string()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::c_format;

    #[test]
    fn formats() {
        assert_eq!(c_format("%s at %d", &[&"a", &5]), "a at 5");
        assert_eq!(c_format("%2$s %1$s", &[&"x", &"y"]), "y x");
        assert_eq!(c_format("%.1f%%", &[&21.26]), "21.3%");
        assert_eq!(c_format("%ld more", &[&3]), "3 more");
    }
}

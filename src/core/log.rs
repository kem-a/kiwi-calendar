// gcal-log.c
//
// Copyright (C) 2017 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

use std::borrow::Cow;
use std::ffi::{CStr, c_char};
use std::io::Write;
use std::sync::Once;
use std::sync::atomic::{AtomicI32, Ordering};

use glib::ffi::{
    G_LOG_LEVEL_CRITICAL, G_LOG_LEVEL_DEBUG, G_LOG_LEVEL_ERROR, G_LOG_LEVEL_INFO, G_LOG_LEVEL_MASK,
    G_LOG_LEVEL_MESSAGE, G_LOG_LEVEL_USER_SHIFT, G_LOG_LEVEL_WARNING, GLogLevelFlags, gpointer,
};

/// `GCAL_LOG_LEVEL_TRACE` from gcal-debug.h. The glib-rs log API cannot carry this custom
/// level, so the handler is installed through `glib::ffi`.
const GCAL_LOG_LEVEL_TRACE: GLogLevelFlags = 1 << G_LOG_LEVEL_USER_SHIFT;

static LOG_VERBOSITY: AtomicI32 = AtomicI32::new(0);

const IGNORED_DOMAINS: &[&str] = &["GdkPixbuf", "GWeather"];

fn get_thread_id() -> i32 {
    // SAFETY: gettid() has no preconditions.
    unsafe { libc::gettid() }
}

fn log_level_str(log_level: GLogLevelFlags) -> &'static str {
    match log_level & G_LOG_LEVEL_MASK {
        G_LOG_LEVEL_ERROR => "   \x1b[1;31mERROR\x1b[0m",
        G_LOG_LEVEL_CRITICAL => "\x1b[1;35mCRITICAL\x1b[0m",
        G_LOG_LEVEL_WARNING => " \x1b[1;33mWARNING\x1b[0m",
        G_LOG_LEVEL_MESSAGE => " \x1b[1;34mMESSAGE\x1b[0m",
        G_LOG_LEVEL_INFO => "    \x1b[1;32mINFO\x1b[0m",
        G_LOG_LEVEL_DEBUG => "   \x1b[1;32mDEBUG\x1b[0m",
        GCAL_LOG_LEVEL_TRACE => "   \x1b[1;36mTRACE\x1b[0m",
        _ => " UNKNOWN",
    }
}

/// # Safety
/// Called by GLib with NUL-terminated (or NULL) `domain` and `message`.
unsafe extern "C" fn gcal_log_handler(
    domain: *const c_char,
    log_level: GLogLevelFlags,
    message: *const c_char,
    _user_data: gpointer,
) {
    // SAFETY: GLib passes NULL or valid C strings.
    let to_str = |s: *const c_char| -> Cow<'_, str> {
        if s.is_null() {
            Cow::Borrowed("(null)")
        } else {
            unsafe { CStr::from_ptr(s) }.to_string_lossy()
        }
    };

    // Skip ignored log domains
    if !domain.is_null() && IGNORED_DOMAINS.contains(&to_str(domain).as_ref()) {
        return;
    }

    let log_verbosity = LOG_VERBOSITY.load(Ordering::Relaxed);
    let hidden = match log_level {
        G_LOG_LEVEL_MESSAGE => log_verbosity < 1,
        G_LOG_LEVEL_INFO => log_verbosity < 2,
        G_LOG_LEVEL_DEBUG => log_verbosity < 3,
        GCAL_LOG_LEVEL_TRACE => log_verbosity < 4,
        _ => false,
    };
    if hidden {
        return;
    }

    let level = log_level_str(log_level);
    let now = glib::real_time();
    let ftime = glib::DateTime::from_unix_local(now / 1_000_000)
        .and_then(|dt| dt.format("%H:%M:%S"))
        .unwrap_or_default();
    let buffer = format!(
        "{}.{:04}\t{:>30}[{:>5}]: {}: {}\n",
        ftime,
        (now % 1_000_000) / 100,
        to_str(domain),
        get_thread_id(),
        level,
        to_str(message),
    );

    // Safely write to the channel
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(buffer.as_bytes());
    let _ = stdout.flush();
}

pub fn gcal_log_init() {
    static INITIALIZED: Once = Once::new();

    INITIALIZED.call_once(|| {
        let messages_debug = glib::getenv("G_MESSAGES_DEBUG");

        // SAFETY: gcal_log_handler matches GLogFunc and needs no user data.
        unsafe {
            glib::ffi::g_log_set_default_handler(Some(gcal_log_handler), std::ptr::null_mut());
        }

        // Assume tracing if G_MESSAGES_DEBUG=all
        if messages_debug.as_deref() == Some("all".as_ref()) {
            LOG_VERBOSITY.store(4, Ordering::Relaxed);
        }
    });
}

pub fn gcal_log_increase_verbosity() {
    LOG_VERBOSITY.fetch_add(1, Ordering::Relaxed);
}

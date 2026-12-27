// Build configuration. Each value can be overridden at build time with the named environment
// variable (for example a development profile with its own application ID).

macro_rules! env_or {
    ($name:literal, $default:expr) => {
        match option_env!($name) {
            Some(v) => v,
            None => $default,
        }
    };
}

pub const APPLICATION_ID: &str = env_or!("KIWI_APPLICATION_ID", "io.github.kem_a.kiwicalendar");
pub const GETTEXT_PACKAGE: &str = "kiwi-calendar";
pub const PACKAGE_VERSION: &str = env_or!("KIWI_VERSION", env!("CARGO_PKG_VERSION"));
pub const VERSION: &str = PACKAGE_VERSION;
pub const RELEASE_TAG: &str = env_or!("KIWI_RELEASE_TAG", env!("CARGO_PKG_VERSION"));
pub const PROFILE: &str = env_or!("KIWI_PROFILE", "");
pub const PACKAGE_URL: &str = "https://github.com/kem-a/kiwi-calendar";
/// Used when no `share/locale` directory sits next to the binary (see `i18n::init`).
pub const PACKAGE_LOCALE_DIR: &str = env_or!("KIWI_LOCALEDIR", "/usr/share/locale");

/// Compiled GSettings schema of this build, used when the app is not installed.
pub const DEV_SCHEMA_DIR: &str = concat!(env!("OUT_DIR"), "/schemas");

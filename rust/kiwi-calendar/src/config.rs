// Build configuration. Meson sets these through environment variables when it runs
// cargo; plain cargo builds get the development defaults below.

macro_rules! env_or {
    ($name:literal, $default:expr) => {
        match option_env!($name) {
            Some(v) => v,
            None => $default,
        }
    };
}

pub const APPLICATION_ID: &str = env_or!("KIWI_APPLICATION_ID", "io.github.kem_a.kiwicalendar");
pub const PACKAGE_NAME: &str = "kiwi-calendar";
pub const GETTEXT_PACKAGE: &str = "kiwi-calendar";
pub const PACKAGE_VERSION: &str = env_or!("KIWI_VERSION", "52.alpha");
pub const VERSION: &str = PACKAGE_VERSION;
pub const MAJOR_VERSION: &str = env_or!("KIWI_MAJOR_VERSION", "52");
pub const RELEASE_TAG: &str = env_or!("KIWI_RELEASE_TAG", "52~alpha");
pub const PROFILE: &str = env_or!("KIWI_PROFILE", "");
pub const NAME_SUFFIX: &str = env_or!("KIWI_NAME_SUFFIX", "");
pub const PACKAGE_URL: &str = "https://github.com/kem-a/kiwicalendar";
pub const PACKAGE_BUGREPORT: &str = "https://github.com/kem-a/kiwicalendar/issues";
pub const PACKAGE_LOCALE_DIR: &str = env_or!("KIWI_LOCALEDIR", "/usr/local/share/locale");
pub const PACKAGE_DATA_DIR: &str = env_or!("KIWI_PKGDATADIR", "/usr/local/share/kiwi-calendar");
pub const RESOURCE_BASE_PATH: &str = "/io/github/kem_a/kiwicalendar";

/// Compiled GSettings schema of this build, used when the app is not installed.
pub const DEV_SCHEMA_DIR: &str = concat!(env!("OUT_DIR"), "/schemas");

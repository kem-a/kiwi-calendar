// Kiwi Calendar library: everything except the `main` entry point, so tests can use it.

pub mod config;
pub mod core;
pub mod enums;
pub mod gui;
pub mod i18n;
pub mod resources;
pub mod search;
pub mod utils;
pub mod weather;

#[doc(hidden)]
pub mod testing {
    //! Shared setup for integration tests: memory settings backend, the build's schema,
    //! resources and GTK. Run tests with `--test-threads=1`.
    use std::sync::Once;

    pub fn init() {
        static INIT: Once = Once::new();
        INIT.call_once(|| {
            // SAFETY: runs once, before GTK or any other thread touches the environment.
            unsafe {
                std::env::set_var("GSETTINGS_BACKEND", "memory");
                std::env::set_var("GSETTINGS_SCHEMA_DIR", crate::config::DEV_SCHEMA_DIR);
            }
            crate::resources::register();
        });
    }

    /// `init()` plus libadwaita, for widget tests. Use it inside `#[gtk::test]` tests, which run
    /// on one GTK-initialized thread shared by all tests (needs a display).
    pub fn init_gtk() {
        init();
        adw::init().expect("libadwaita init");
    }
}

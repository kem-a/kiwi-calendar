// Tests for gcal-application.c.
//
// Registering the application runs GcalContext::startup(), which connects to
// evolution-data-server on the session bus. So these tests run in a child process connected
// to a private session bus without services (see `private_session_bus`): startup then finds
// no calendar and never touches the user's data. The tests in `private_bus` are ignored in the
// normal run and skip themselves when they are not in that child.
//
// Not tested until the month view and week grid are ported (the window builds them): activation
// (window creation, `--date`, `--uuid`, "open-event") and opening files;
// `command_line_date_activates_window` is written for it.

use std::ffi::OsString;
use std::process::Command;

const PRIVATE_BUS_ENV: &str = "KIWI_TEST_PRIVATE_BUS";

/// The tests `private_session_bus` runs in the child process; add new `private_bus` tests here.
const PRIVATE_BUS_TESTS: &[&str] = &[
    "private_bus::startup_actions_and_accelerators",
    "private_bus::command_line_options",
    "private_bus::about_dialog",
    "private_bus::command_line_date_activates_window",
];

/// Runs the `private_bus` tests in a child process on a private D-Bus session bus.
#[test]
fn private_session_bus() {
    kiwi_calendar::testing::init();

    // g_test_dbus_up() unsets these; the child needs them for the display.
    let forwarded: Vec<(&str, Option<OsString>)> = ["DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR"]
        .into_iter()
        .map(|name| (name, std::env::var_os(name)))
        .collect();

    let session_bus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS");

    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.up();
    let address = bus.bus_address().expect("a private bus address");

    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args(["--ignored", "--exact", "--test-threads=1"])
        .args(PRIVATE_BUS_TESTS)
        .env(PRIVATE_BUS_ENV, "1")
        .env("DBUS_SESSION_BUS_ADDRESS", address.as_str())
        .env("GTK_A11Y", "none")
        .env("LC_ALL", "C.UTF-8");
    for (name, value) in &forwarded {
        if let Some(value) = value {
            child.env(name, value);
        }
    }
    let output = child.output().expect("the test binary runs");

    // This process never connected to the private bus, so nothing waits for its connection.
    bus.stop();
    for (name, value) in forwarded.into_iter().chain([("DBUS_SESSION_BUS_ADDRESS", session_bus)]) {
        if let Some(value) = value {
            // SAFETY: the tests run with --test-threads=1 and nothing else touches the environment.
            unsafe { std::env::set_var(name, value) };
        }
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    print!("{stdout}");
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "the private bus tests failed");
    let passed = format!("test result: ok. {} passed", PRIVATE_BUS_TESTS.len());
    assert!(stdout.contains(&passed), "expected \"{passed}\"");
}

mod private_bus {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use adw::prelude::*;
    use gtk::gdk;

    use kiwi_calendar::config::APPLICATION_ID;
    use kiwi_calendar::core::context::GcalContext;
    use kiwi_calendar::core::manager::GcalManager;
    use kiwi_calendar::gui::application::GcalApplication;
    use kiwi_calendar::search::search_engine::GcalSearchEngine;

    use super::PRIVATE_BUS_ENV;

    /// False (and the test skips) outside the child process of `private_session_bus`.
    fn init() -> bool {
        if std::env::var_os(PRIVATE_BUS_ENV).is_none() {
            eprintln!("skipped: runs through private_session_bus only");
            return false;
        }
        kiwi_calendar::testing::init_gtk();
        glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL);
        true
    }

    /// A default `GcalApplication` with an application id of its own: registered applications
    /// of earlier tests stay alive and keep their object path exported.
    fn test_application() -> GcalApplication {
        static COUNT: AtomicU32 = AtomicU32::new(0);

        let app = GcalApplication::new();
        assert_eq!(app.application_id().as_deref(), Some(APPLICATION_ID));
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        app.set_application_id(Some(&format!("{APPLICATION_ID}.Test{n}")));
        app.set_default();
        app
    }

    fn registered_application() -> GcalApplication {
        let app = test_application();
        app.register(gio::Cancellable::NONE).expect("registration");
        assert!(app.is_registered());
        assert!(!app.is_remote());
        app
    }

    fn find_descendant<T: IsA<gtk::Widget>>(widget: &gtk::Widget) -> Option<T> {
        if let Some(found) = widget.downcast_ref::<T>() {
            return Some(found.clone());
        }
        let mut child = widget.first_child();
        while let Some(c) = child {
            if let Some(found) = find_descendant::<T>(&c) {
                return Some(found);
            }
            child = c.next_sibling();
        }
        None
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn startup_actions_and_accelerators() {
        if !init() {
            return;
        }

        let app = test_application();
        assert_eq!(app.resource_base_path().as_deref(), Some("/io/github/kem_a/kiwicalendar"));
        assert!(app.flags().contains(gio::ApplicationFlags::HANDLES_COMMAND_LINE | gio::ApplicationFlags::HANDLES_OPEN));

        // The context exists before startup
        let context = app.property::<GcalContext>("context");
        assert_eq!(context, app.context());
        assert_eq!(app.property::<GcalManager>("manager"), context.manager());
        assert!(context.property::<Option<GcalSearchEngine>>("search-engine").is_none());

        app.register(gio::Cancellable::NONE).expect("registration");
        assert!(app.is_registered());
        assert!(!app.is_remote());

        for name in ["open-event", "sync", "search", "about", "quit"] {
            assert!(app.has_action(name), "app.{name} missing");
        }
        assert_eq!(app.action_parameter_type("open-event").as_deref(), Some(glib::VariantTy::STRING));
        assert_eq!(app.action_parameter_type("sync"), None);
        assert_eq!(gtk::Window::default_icon_name().as_deref(), Some(APPLICATION_ID));

        // From the resource base path: shortcuts-dialog.ui adds app.shortcuts and its
        // accelerator, style.css (label.month-name) is loaded for the display
        assert!(app.has_action("shortcuts"));
        assert!(!app.accels_for_action("app.shortcuts").is_empty());

        let window = gtk::Window::new();
        let plain = gtk::Label::new(Some("plain"));
        let month_name = gtk::Label::new(Some("month"));
        month_name.add_css_class("month-name");
        let labels = gtk::Box::new(gtk::Orientation::Vertical, 0);
        labels.append(&plain);
        labels.append(&month_name);
        window.set_child(Some(&labels));
        assert_ne!(plain.color(), month_name.color());
        window.destroy();

        // GcalContext::startup() ran, without any calendar on this bus
        assert!(context.property::<Option<GcalSearchEngine>>("search-engine").is_some());
        assert!(context.manager().calendars().is_empty());
        let _ = context.manager().timeline();

        // Actions that need no window
        app.activate_action("search", None);
        app.activate_action("sync", None);
        app.activate_action("open-event", Some(&"example@uid".to_variant()));
        app.activate_action("quit", None);
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn command_line_options() {
        if !init() {
            return;
        }

        // --version is handled locally, before registration
        let app = test_application();
        assert_eq!(app.run_with_args(&["kiwi-calendar", "--version"]), glib::ExitCode::SUCCESS);
        assert!(!app.is_registered());

        // -v takes no argument and can be repeated (verbose_cb)
        let app = test_application();
        assert_eq!(app.run_with_args(&["kiwi-calendar", "-v", "--verbose", "-V"]), glib::ExitCode::SUCCESS);
        assert!(!app.is_registered());

        // Options that take a value require it
        let app = test_application();
        assert_eq!(app.run_with_args(&["kiwi-calendar", "--date"]), glib::ExitCode::FAILURE);
        assert!(!app.is_registered());

        // --date and --uuid reach the primary instance as strings. This handler wins over the
        // class handler, which would activate (and create a window).
        let app = test_application();
        let options = Rc::new(RefCell::new(None));
        let o = options.clone();
        app.connect_command_line(move |_, command_line| {
            o.replace(Some(command_line.options_dict()));
            glib::ExitCode::SUCCESS
        });
        let args = ["kiwi-calendar", "--date", "03/14/2025 10:30", "-u", "example@uid"];
        assert_eq!(app.run_with_args(&args), glib::ExitCode::SUCCESS);
        let options = options.take().expect("command line handled");
        assert_eq!(options.lookup_value("date", None).and_then(|v| v.get::<String>()).as_deref(), Some("03/14/2025 10:30"));
        assert_eq!(options.lookup_value("uuid", None).and_then(|v| v.get::<String>()).as_deref(), Some("example@uid"));
        // The child runs in the C locale, whose date format e_time_parse_date_and_time() reads
        assert_eq!(eds::e_time_parse_date_and_time("03/14/2025 10:30"), Some((2025, 3, 14, 10, 30, 0)));

        // --quit registers (startup adds the actions), quits without activating and shuts down
        let app = test_application();
        let started = Rc::new(Cell::new(false));
        let activations = Rc::new(Cell::new(0));
        let shut_down = Rc::new(Cell::new(false));
        let s = started.clone();
        app.connect_startup(move |app| s.set(app.has_action("about")));
        let a = activations.clone();
        app.connect_activate(move |_| a.set(a.get() + 1));
        let d = shut_down.clone();
        app.connect_shutdown(move |_| d.set(true));
        assert_eq!(app.run_with_args(&["kiwi-calendar", "--quit"]), glib::ExitCode::SUCCESS);
        assert!(started.get());
        assert_eq!(activations.get(), 0);
        assert!(shut_down.get());

        // Started as a D-Bus service, the application stays for 3 minutes without activation
        let app = test_application();
        let inactivity_timeout = Rc::new(Cell::new(0));
        let t = inactivity_timeout.clone();
        app.connect_startup(move |app| {
            t.set(app.inactivity_timeout());
            app.quit();
        });
        assert_eq!(app.run_with_args(&["kiwi-calendar", "--gapplication-service"]), glib::ExitCode::SUCCESS);
        assert_eq!(inactivity_timeout.get(), 3 * 60 * 1000);
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn command_line_date_activates_window() {
        if !init() {
            return;
        }

        let app = test_application();
        app.connect_window_added(|app, _| app.quit());
        let args = ["kiwi-calendar", "--date", "03/14/2025 10:30"];
        assert_eq!(app.run_with_args(&args), glib::ExitCode::SUCCESS);

        let window = app.windows().into_iter().next().expect("the main window");
        // The window keeps the start of the day
        let active_date = window.property::<glib::DateTime>("active-date");
        assert_eq!(active_date.format("%F %R").unwrap(), "2025-03-14 00:00");
        window.destroy();
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn about_dialog() {
        if !init() {
            return;
        }

        let app = registered_application();
        app.activate_action("about", None);

        // Without a window the dialog is presented in a window of its own
        let about = gtk::Window::list_toplevels()
            .iter()
            .find_map(find_descendant::<adw::AboutDialog>)
            .expect("the about dialog");

        // From the appdata resource
        assert_eq!(about.application_name(), "Kiwi Calendar");

        let year = glib::DateTime::now_local().unwrap().year();
        assert_eq!(about.copyright(), format!("Copyright © 2012–{year} The Calendar authors"));
        assert_eq!(about.developers().len(), 4);
        assert_eq!(about.designers().len(), 5);
        assert_eq!(about.designers()[2], "Philipp Sauberzweig");
        assert_eq!(about.translator_credits(), "translator-credits");
        assert_eq!(about.debug_info_filename(), "Calendar.txt");

        let debug_info = about.debug_info();
        let display = gdk::Display::default().unwrap().type_().name();
        assert!(debug_info.starts_with(&format!("Kiwi Calendar (`{}`)\n\n* Flatpak: ", kiwi_calendar::config::VERSION)));
        for line in ["\n* GLib: ", "\n* GTK: ", "\n* Libadwaita: ", "\n* Soup: ", "\n* EDS: "] {
            assert!(debug_info.contains(line), "{line:?} missing");
        }
        assert!(debug_info.ends_with(&format!("\n* GdkDisplay: {display}")));

        about.force_close();
    }
}

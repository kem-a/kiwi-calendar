// Tests against an isolated evolution-data-server. No C test exists for these flows.
//
// `isolated_eds` creates a temporary directory with its own HOME and XDG directories and
// starts a private D-Bus session bus whose only activatable services are copies of the four
// evolution-data-server services. The bus daemon, and so every EDS process it starts, inherits
// that environment. The tests in `eds` then run in a child process on that bus; each one
// checks the isolation first and aborts the process if it does not hold. The user's session
// bus and calendars are never touched. The tests in `eds` are ignored in the normal run and
// skip themselves outside that child.

mod common;

use std::ffi::OsString;
use std::fs::File;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const EDS_BUS_ENV: &str = "KIWI_TEST_EDS_BUS";
const EDS_ROOT_ENV: &str = "KIWI_TEST_EDS_ROOT";
/// Where `eds::t9_screenshots` writes its PNGs; a directory in the temporary one when unset.
const SCREENSHOTS_ENV: &str = "KIWI_TEST_SCREENSHOTS_DIR";

/// The only services the private bus can start.
const EDS_SERVICES: [&str; 4] = [
    "org.gnome.evolution.dataserver.Sources5",
    "org.gnome.evolution.dataserver.Calendar8",
    "org.gnome.evolution.dataserver.AddressBook10",
    "org.gnome.evolution.dataserver.UserPrompter0",
];

/// The tests `isolated_eds` runs in the child process; add new `eds` tests here. libtest runs
/// them sorted by name, so the names carry their order.
const EDS_TESTS: &[&str] = &[
    "eds::t0_isolation",
    "eds::t1_manager_startup",
    "eds::t2_create_update_remove",
    "eds::t3_recurring_event_in_the_editor",
    "eds::t4_delete_and_undo",
    "eds::t5_calendars_and_moving",
    "eds::t5_invitations",
    "eds::t5_online_calendar",
    "eds::t6_import",
    "eds::t6_search",
    "eds::t7_summary_section_validation",
    "eds::t8_calendar_new_connects_to_the_default_calendar",
    "eds::t8_monitor_completes_on_a_visible_calendar",
    "eds::t9_screenshots",
    "eds::tz_isolation_report",
];

/// Variables the runner changes for the bus daemon and restores afterwards.
const SAVED_VARIABLES: [&str; 11] = [
    "HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "DBUS_SESSION_BUS_ADDRESS",
    "DBUS_STARTER_ADDRESS",
    "DBUS_STARTER_BUS_TYPE",
    "GIO_USE_VFS",
];

/// Processes whose environment holds `XDG_CONFIG_HOME=<root>/config`, with their command lines.
fn processes_in(root: &Path) -> Vec<(i32, String)> {
    let marker = format!("XDG_CONFIG_HOME={}", root.join("config").display());
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<i32>().ok()) else {
            continue;
        };
        let Ok(environ) = std::fs::read(entry.path().join("environ")) else {
            continue;
        };
        if environ.split(|&b| b == 0).any(|var| var == marker.as_bytes()) {
            let cmdline = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
            found.push((pid, String::from_utf8_lossy(&cmdline).replace('\0', " ").trim().to_owned()));
        }
    }
    found
}

/// Runs the `eds` tests in a child process on a private D-Bus session bus that can only start
/// evolution-data-server, with HOME and the XDG directories in a temporary directory.
#[test]
fn isolated_eds() {
    kiwi_calendar::testing::init();

    let root = glib::mkdtemp(glib::tmp_dir().join("kiwi-calendar-eds-XXXXXX")).expect("a temporary directory");
    for dir in ["home", "config", "data", "cache", "services"] {
        std::fs::create_dir(root.join(dir)).unwrap();
    }
    for service in EDS_SERVICES {
        let name = format!("{service}.service");
        std::fs::copy(Path::new("/usr/share/dbus-1/services").join(&name), root.join("services").join(&name))
            .expect("evolution-data-server is installed");
    }

    let saved: Vec<(&str, Option<OsString>)> =
        SAVED_VARIABLES.into_iter().map(|name| (name, std::env::var_os(name))).collect();

    // The bus daemon and the services it starts inherit this environment. Without a session
    // bus address or runtime dir they cannot fall back to the user's bus; testing::init() set
    // GSETTINGS_BACKEND=memory.
    // SAFETY: the tests run with --test-threads=1 and nothing else touches the environment.
    unsafe {
        std::env::set_var("HOME", root.join("home"));
        std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
        std::env::set_var("XDG_DATA_HOME", root.join("data"));
        std::env::set_var("XDG_CACHE_HOME", root.join("cache"));
        std::env::set_var("GIO_USE_VFS", "local");
        for name in ["XDG_RUNTIME_DIR", "DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "DBUS_STARTER_ADDRESS", "DBUS_STARTER_BUS_TYPE"] {
            std::env::remove_var(name);
        }
    }
    assert_eq!(std::env::var("GSETTINGS_BACKEND").as_deref(), Ok("memory"));

    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.add_service_dir(root.join("services").to_str().unwrap());
    bus.up();
    let address = bus.bus_address().expect("a private bus address");

    let stdout_path = root.join("stdout.txt");
    let stderr_path = root.join("stderr.txt");
    // KIWI_TEST_EDS_ONLY=eds::t3_...,eds::t9_... runs a subset (always with the isolation checks).
    let selected: Vec<String> = match std::env::var("KIWI_TEST_EDS_ONLY") {
        Ok(list) => list.split(',').map(|name| name.trim().to_owned()).collect(),
        Err(_) => EDS_TESTS.iter().map(|name| (*name).to_owned()).collect(),
    };
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args(["--ignored", "--exact", "--test-threads=1", "--nocapture"])
        .args(&selected)
        .env(EDS_BUS_ENV, address.as_str())
        .env(EDS_ROOT_ENV, &root)
        .env("DBUS_SESSION_BUS_ADDRESS", address.as_str())
        .env("GTK_A11Y", "none")
        .env("LC_ALL", "C.UTF-8")
        // A fixed local zone, and no system bus: GcalTimeZoneMonitor then keeps the local zone
        // and nothing outside the test is reached.
        .env("TZ", "Europe/Riga")
        .env("DBUS_SYSTEM_BUS_ADDRESS", format!("unix:path={}", root.join("no-system-bus").display()))
        .env("RUST_BACKTRACE", "1")
        .stdin(Stdio::null())
        .stdout(File::create(&stdout_path).unwrap())
        .stderr(File::create(&stderr_path).unwrap());
    // The child needs the display, which the bus daemon does not get.
    for (name, value) in &saved {
        if let (true, Some(value)) = (["DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR"].contains(name), value) {
            child.env(name, value);
        }
    }
    let mut child = child.spawn().expect("the test binary runs");

    let deadline = Instant::now() + Duration::from_secs(900);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };

    // This process never connected to the private bus, so nothing waits for its connection.
    bus.stop();

    // The EDS services exit when their bus goes away; stop any that did not.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut leftovers = processes_in(&root);
    while !leftovers.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
        leftovers = processes_in(&root);
    }
    for (pid, cmdline) in &leftovers {
        eprintln!("stopping leftover process {pid}: {cmdline}");
        // SAFETY: plain kill(2) on a process started for this test.
        unsafe { libc::kill(*pid, libc::SIGTERM) };
    }

    // SAFETY: as above.
    unsafe {
        for (name, value) in &saved {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }

    let stdout = std::fs::read_to_string(&stdout_path).unwrap_or_default();
    let stderr = std::fs::read_to_string(&stderr_path).unwrap_or_default();
    print!("{stdout}");
    eprint!("{stderr}");

    if leftovers.is_empty() {
        let _ = std::fs::remove_dir_all(&root);
    }

    let status = status.expect("the EDS tests finished within 15 minutes");
    assert!(status.success(), "the EDS tests failed: {status}");
    let passed = format!("test result: ok. {} passed", selected.len());
    assert!(stdout.contains(&passed), "expected \"{passed}\"");
}

mod eds {
    use std::cell::{Cell, OnceCell, RefCell};
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use adw::prelude::*;
    use eds::prelude::*;
    use glib::subclass::prelude::*;
    use gtk::graphene;

    use kiwi_calendar::config::APPLICATION_ID;
    use kiwi_calendar::core::calendar::{GcalCalendar, GcalCalendarExt};
    use kiwi_calendar::core::calendar_monitor::GcalCalendarMonitor;
    use kiwi_calendar::core::event::GcalEvent;
    use kiwi_calendar::core::range::{GcalRange, GcalRangeType};
    use kiwi_calendar::core::recurrence::{
        GcalRecurrence, GcalRecurrenceFrequency, GcalRecurrenceLimit, GcalRecurrenceLimitType, GcalRecurrenceModType,
    };
    use kiwi_calendar::core::timeline_subscriber::{
        GcalTimelineSubscriber, GcalTimelineSubscriberExt, GcalTimelineSubscriberImpl,
    };
    use kiwi_calendar::enums::GcalWindowView;
    use kiwi_calendar::gui::application::GcalApplication;
    use kiwi_calendar::gui::calendar_management::calendar_management_dialog::GcalCalendarManagementDialog;
    use kiwi_calendar::gui::calendar_management::calendar_management_page::GcalCalendarManagementPageExt;
    use kiwi_calendar::gui::calendar_management::calendars_page::GcalCalendarsPage;
    use kiwi_calendar::gui::calendar_management::edit_calendar_page::GcalEditCalendarPage;
    use kiwi_calendar::gui::calendar_management::new_local_calendar_page::GcalNewLocalCalendarPage;
    use kiwi_calendar::gui::common::calendar_combo_row::GcalCalendarComboRow;
    use kiwi_calendar::gui::event_editor::event_editor_dialog::GcalEventEditorDialog;
    use kiwi_calendar::gui::event_editor::summary_section::GcalSummarySection;
    use kiwi_calendar::gui::event_popover::GcalEventPopover;
    use kiwi_calendar::gui::event_widget::GcalEventWidget;
    use kiwi_calendar::gui::importer::import_dialog::GcalImportDialog;
    use kiwi_calendar::gui::inbox::GcalInbox;
    use kiwi_calendar::gui::invitation_row::GcalInvitationRow;
    use kiwi_calendar::gui::response_buttons::GcalResponseButtons;
    use kiwi_calendar::gui::search_button::GcalSearchButton;
    use kiwi_calendar::gui::views::agenda_view::GcalAgendaView;
    use kiwi_calendar::gui::views::month_view::GcalMonthView;
    use kiwi_calendar::gui::views::view::GcalViewExt;
    use kiwi_calendar::gui::views::week_grid::GcalWeekGrid;
    use kiwi_calendar::gui::views::week_view::GcalWeekView;
    use kiwi_calendar::gui::window::GcalWindow;
    use kiwi_calendar::search::search_hit::{GcalSearchHit, GcalSearchHitExt};
    use kiwi_calendar::utils::utils::gcal_util_build_component_from_details;

    use super::common::caldav_server::CaldavServer;
    use super::common::simple_server::GcalSimpleServer;
    use super::{EDS_BUS_ENV, EDS_ROOT_ENV, EDS_SERVICES, SCREENSHOTS_ENV};

    /// The isolation every test relies on; aborts the whole process when it does not hold.
    fn check_isolation() {
        let fail = |what: String| -> ! {
            eprintln!("ISOLATION CHECK FAILED: {what}");
            std::process::abort();
        };

        let Some(bus) = std::env::var_os(EDS_BUS_ENV) else { fail(format!("{EDS_BUS_ENV} unset")) };
        let Some(root) = std::env::var_os(EDS_ROOT_ENV).map(PathBuf::from) else {
            fail(format!("{EDS_ROOT_ENV} unset"))
        };
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS") != Some(bus.clone()) {
            fail("DBUS_SESSION_BUS_ADDRESS is not the private bus".into());
        }
        if !root.is_absolute() || !root.starts_with(glib::tmp_dir()) {
            fail(format!("{} is not a temporary directory", root.display()));
        }
        for (name, dir) in [
            ("home", glib::home_dir()),
            ("config", glib::user_config_dir()),
            ("data", glib::user_data_dir()),
            ("cache", glib::user_cache_dir()),
        ] {
            if dir != root.join(name) {
                fail(format!("{name} dir {} is outside {}", dir.display(), root.display()));
            }
        }
        if std::env::var("GSETTINGS_BACKEND").as_deref() != Ok("memory") {
            fail("GSETTINGS_BACKEND is not memory".into());
        }
    }

    /// False (and the test skips) outside the child process of `isolated_eds`. For tests
    /// that do not run on the GTK thread.
    fn init_plain() -> bool {
        if std::env::var_os(EDS_BUS_ENV).is_none() {
            eprintln!("skipped: runs through isolated_eds only");
            return false;
        }
        check_isolation();
        kiwi_calendar::testing::init();
        true
    }

    /// `init_plain()` plus GTK, for `#[gtk::test]` tests.
    fn init() -> bool {
        if !init_plain() {
            return false;
        }
        kiwi_calendar::testing::init_gtk();
        glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL);
        true
    }

    fn root() -> PathBuf {
        PathBuf::from(std::env::var_os(EDS_ROOT_ENV).unwrap())
    }

    /// Iterates the default main context until `done`; panics after `seconds`.
    fn wait_for(what: &str, seconds: u64, done: impl Fn() -> bool) {
        wait_or(what, seconds, done, String::new);
    }

    /// `wait_for()` that adds `state()` to the timeout message.
    fn wait_or(what: &str, seconds: u64, done: impl Fn() -> bool, state: impl Fn() -> String) {
        let main_context = glib::MainContext::default();
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            while main_context.iteration(false) {}
            if done() {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}: {}", state());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn bus_call(method: &str, parameters: Option<&glib::Variant>, reply: &str) -> glib::Variant {
        let connection = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
        connection
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                method,
                parameters,
                Some(glib::VariantTy::new(reply).unwrap()),
                gio::DBusCallFlags::NONE,
                -1,
                gio::Cancellable::NONE,
            )
            .unwrap()
    }

    fn process_environment(pid: u32) -> Vec<String> {
        let environ = std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
        environ.split(|&b| b == 0).filter(|var| !var.is_empty()).map(|var| String::from_utf8_lossy(var).into_owned()).collect()
    }

    fn process_command(pid: u32) -> String {
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        String::from_utf8_lossy(&cmdline).replace('\0', " ").trim().to_owned()
    }

    /// The pid of the bus connection `name`.
    fn connection_pid(name: &str) -> u32 {
        bus_call("GetConnectionUnixProcessID", Some(&(name,).to_variant()), "(u)").get::<(u32,)>().unwrap().0
    }

    /// Checks that the process `pid` runs in the temporary directory on the private bus.
    fn assert_isolated_process(pid: u32) {
        let root = root();
        let environment = process_environment(pid);
        let value = |name: &str| {
            environment.iter().find_map(|var| var.strip_prefix(&format!("{name}="))).map(str::to_owned)
        };
        for (name, dir) in [("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
            assert_eq!(value(name).map(PathBuf::from), Some(root.join(dir)), "{name} of {}", process_command(pid));
        }
        assert_eq!(value("XDG_RUNTIME_DIR"), None, "XDG_RUNTIME_DIR of {}", process_command(pid));
    }

    /// The private bus can only start the EDS services, and its daemon runs in the temporary
    /// directory. Runs first, before anything starts a service.
    #[test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t0_isolation() {
        if !init_plain() {
            return;
        }

        let activatable = bus_call("ListActivatableNames", None, "(as)").get::<(Vec<String>,)>().unwrap().0;
        let activatable: HashSet<&str> = activatable.iter().map(String::as_str).collect();
        let expected: HashSet<&str> = EDS_SERVICES.into_iter().chain(["org.freedesktop.DBus"]).collect();
        assert_eq!(activatable, expected);

        let daemon = connection_pid("org.freedesktop.DBus");
        println!("bus daemon {daemon}: {}", process_command(daemon));
        assert!(process_command(daemon).contains("dbus-daemon"));
        assert_isolated_process(daemon);
    }

    /*
     * Helpers
     */

    /// Iterates the default main context for `millis`.
    fn iterate_for(millis: u64) {
        let main_context = glib::MainContext::default();
        let deadline = Instant::now() + Duration::from_millis(millis);
        while Instant::now() < deadline {
            while main_context.iteration(false) {}
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn find_all<T: IsA<gtk::Widget>>(widget: &impl IsA<gtk::Widget>) -> Vec<T> {
        let mut found = Vec::new();
        let mut child = widget.as_ref().first_child();
        while let Some(c) = child {
            if let Some(t) = c.downcast_ref::<T>() {
                found.push(t.clone());
            }
            found.extend(find_all::<T>(&c));
            child = c.next_sibling();
        }
        found
    }

    fn find<T: IsA<gtk::Widget>>(widget: &impl IsA<gtk::Widget>) -> T {
        find_all::<T>(widget).into_iter().next().expect("descendant of the requested type")
    }

    fn has_label(widget: &impl IsA<gtk::Widget>, text: &str) -> bool {
        find_all::<gtk::Label>(widget).iter().any(|label| label.label() == text)
    }

    fn button_labelled(widget: &impl IsA<gtk::Widget>, label: &str) -> Option<gtk::Button> {
        find_all::<gtk::Button>(widget).into_iter().find(|button| button.label().as_deref() == Some(label))
    }

    fn local(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> glib::DateTime {
        glib::DateTime::from_local(year, month, day, hour, minute, 0.0).unwrap()
    }

    fn local_range(start: &glib::DateTime, end: &glib::DateTime) -> GcalRange {
        GcalRange::new(start, end, GcalRangeType::Default).unwrap()
    }

    fn repo_file(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
    }

    /// A new event of `calendar`, built as the quick add popover does.
    fn new_event(calendar: &GcalCalendar, summary: &str, start: &glib::DateTime, end: &glib::DateTime) -> GcalEvent {
        let component = gcal_util_build_component_from_details(summary, start, Some(end));
        GcalEvent::new(Some(calendar), &component).unwrap()
    }

    /// The iCalendar text of every component in `calendar`, for messages.
    fn dump_calendar(calendar: &GcalCalendar) -> String {
        let client = calendar.client().unwrap();
        let components = client.get_object_list_sync("#t", gio::Cancellable::NONE).unwrap();
        components.iter().map(|component| component.as_ical_string().unwrap().to_string()).collect::<Vec<_>>().join("")
    }

    /// The uid and recurrence id of `event`'s component.
    fn component_id(event: &GcalEvent) -> (String, String) {
        let id = event.component().get_id().unwrap();
        (id.get_uid().unwrap().to_string(), id.get_rid().map(|rid| rid.to_string()).unwrap_or_default())
    }

    /// Hides and shows `calendar`, which makes its monitor load its events again.
    fn reload(app: &GcalApplication, calendar: &GcalCalendar) {
        let timeline = app.context().manager().timeline();
        calendar.set_visible(false);
        iterate_for(500);
        calendar.set_visible(true);
        iterate_for(500);
        wait_for("the reloaded calendar", 30, || timeline.complete());
        iterate_for(500);
    }

    fn daily(count: u32) -> GcalRecurrence {
        GcalRecurrence {
            frequency: GcalRecurrenceFrequency::Daily,
            limit_type: GcalRecurrenceLimitType::Count,
            limit: GcalRecurrenceLimit { until: None, count },
        }
    }

    fn calendar_ids(model: &gio::ListModel) -> Vec<String> {
        model.iter::<GcalCalendar>().map(|calendar| calendar.unwrap().id().to_string()).collect()
    }

    fn calendar_by_id(app: &GcalApplication, id: &str) -> Option<GcalCalendar> {
        app.context().manager().calendars().into_iter().find(|calendar| calendar.id() == id)
    }

    /// Counts items-changed additions and removals of `model`.
    fn count_changes(model: &gio::ListModel) -> (Rc<Cell<u32>>, Rc<Cell<u32>>) {
        let added = Rc::new(Cell::new(0));
        let removed = Rc::new(Cell::new(0));
        let (a, r) = (added.clone(), removed.clone());
        model.connect_items_changed(move |_, _, n_removed, n_added| {
            a.set(a.get() + n_added);
            r.set(r.get() + n_removed);
        });
        (added, removed)
    }

    /*
     * The application, shared by the GTK tests
     */

    thread_local! {
        static APPLICATION: OnceCell<GcalApplication> = const { OnceCell::new() };
    }

    /// The registered default application; its manager has loaded the enabled calendars.
    fn application() -> GcalApplication {
        APPLICATION.with(|cell| {
            cell.get_or_init(|| {
                gtk::Settings::default().unwrap().set_gtk_enable_animations(false);

                let app = GcalApplication::new();
                app.set_application_id(Some(&format!("{APPLICATION_ID}.EdsTest")));
                app.set_default();
                app.register(gio::Cancellable::NONE).expect("registration");

                let manager = app.context().manager();
                let registry = eds::ESourceRegistry::new_sync(gio::Cancellable::NONE).unwrap().unwrap();
                let enabled = registry.list_enabled(Some(eds::E_SOURCE_EXTENSION_CALENDAR)).len() as u32;
                wait_for("the enabled calendars", 60, || manager.calendars_model().n_items() >= enabled);
                app
            })
            .clone()
        })
    }

    /// A window of `app` at `date`, presented in month view.
    fn present_window(app: &GcalApplication, date: &glib::DateTime) -> GcalWindow {
        present_window_sized(app, date, 1280, 860)
    }

    /// As `present_window`, with the initial size (compositors may ignore later resizes).
    fn present_window_sized(app: &GcalApplication, date: &glib::DateTime, width: i32, height: i32) -> GcalWindow {
        let settings = app.context().settings();
        settings.set_string("active-view", "month").unwrap();
        settings.set_boolean("window-maximized", false).unwrap();
        settings.set("window-size", (width, height)).unwrap();

        let window = GcalWindow::new_with_date(app, date);
        window.present();
        wait_for("the window", 10, || window.is_mapped() && window.width() > 0);
        window
    }

    /*
     * A timeline subscriber with a fixed range
     */

    mod subscriber {
        use super::*;

        mod imp {
            use super::*;

            #[derive(Default)]
            pub struct TestSubscriber {
                pub range: RefCell<Option<GcalRange>>,
                pub model: RefCell<Option<gio::ListModel>>,
            }

            #[glib::object_subclass]
            impl ObjectSubclass for TestSubscriber {
                const NAME: &'static str = "KiwiEdsTestSubscriber";
                type Type = super::TestSubscriber;
                type ParentType = glib::Object;
                type Interfaces = (GcalTimelineSubscriber,);
            }

            impl ObjectImpl for TestSubscriber {}

            impl GcalTimelineSubscriberImpl for TestSubscriber {
                fn range(&self) -> GcalRange {
                    self.range.borrow().clone().expect("a range")
                }

                fn set_model(&self, model: &gio::ListModel) {
                    self.model.replace(Some(model.clone()));
                }
            }
        }

        glib::wrapper! {
            pub struct TestSubscriber(ObjectSubclass<imp::TestSubscriber>) @implements GcalTimelineSubscriber;
        }

        impl TestSubscriber {
            /// Subscribes to the timeline of `app` for `range`, once its events are loaded.
            pub fn new(app: &GcalApplication, range: &GcalRange) -> TestSubscriber {
                let subscriber: TestSubscriber = glib::Object::new();
                subscriber.imp().range.replace(Some(range.clone()));

                let timeline = app.context().manager().timeline();
                timeline.add_subscriber(&subscriber);
                wait_for("the timeline", 30, || timeline.complete());
                subscriber
            }

            pub fn model(&self) -> gio::ListModel {
                self.imp().model.borrow().clone().expect("subscribed")
            }

            pub fn events(&self) -> Vec<GcalEvent> {
                // The model's item type is GObject
                self.model().iter::<glib::Object>().map(|item| item.unwrap().downcast().unwrap()).collect()
            }

            pub fn named(&self, summary: &str) -> Vec<GcalEvent> {
                self.events().into_iter().filter(|event| event.summary() == summary).collect()
            }

            /// The days of the month of the events named `summary`, sorted.
            pub fn days(&self, summary: &str) -> Vec<i32> {
                let mut days: Vec<i32> =
                    self.named(summary).iter().map(|event| event.date_start().to_local().unwrap().day_of_month()).collect();
                days.sort();
                days
            }

            /// The event named `summary` on `day`.
            pub fn on_day(&self, summary: &str, day: i32) -> GcalEvent {
                self.named(summary)
                    .into_iter()
                    .find(|event| event.date_start().to_local().unwrap().day_of_month() == day)
                    .unwrap_or_else(|| panic!("{summary} on day {day}"))
            }

            /// "summary: [days]" of every event, for messages.
            pub fn describe(&self) -> String {
                let mut summaries: Vec<String> = self.events().iter().map(|event| event.summary().to_string()).collect();
                summaries.sort();
                summaries.dedup();
                summaries.iter().map(|summary| format!("{summary}: {:?}", self.days(summary))).collect::<Vec<_>>().join("; ")
            }

            /// Every event with its local times and uid, for messages.
            pub fn describe_all(&self) -> String {
                self.events()
                    .iter()
                    .map(|event| {
                        format!(
                            "{} {}-{} {}",
                            event.summary(),
                            event.date_start().to_local().unwrap().format("%F %R").unwrap(),
                            event.date_end().to_local().unwrap().format("%F %R").unwrap(),
                            event.uid()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }

            pub fn unsubscribe(&self, app: &GcalApplication) {
                app.context().manager().timeline().remove_subscriber(self);
            }
        }
    }

    use subscriber::TestSubscriber;

    /*
     * Driving the window
     */

    /// Opens the event editor on `event` as a click does: the month view's event widget shows
    /// the preview popover, whose edit button opens the editor.
    fn open_editor(window: &GcalWindow, event: &GcalEvent) -> GcalEventEditorDialog {
        let month_view = find::<GcalMonthView>(window);
        let uid = event.uid();
        window.set_property("active-view", GcalWindowView::Month);
        window.set_property("active-date", event.date_start().to_local().unwrap());
        wait_for("the event widget", 30, || !month_view.children_by_uuid(GcalRecurrenceModType::ThisOnly, &uid).is_empty());

        window.open_event_by_uuid(&uid);
        let event_widget = month_view.children_by_uuid(GcalRecurrenceModType::ThisOnly, &uid).remove(0);
        let preview = find::<GcalEventPopover>(&event_widget);
        preview.emit_by_name::<()>("edit", &[]);

        let editor = window.visible_dialog().and_downcast::<GcalEventEditorDialog>().expect("the event editor");
        assert_eq!(editor.event().map(|event| event.uid()), Some(uid));
        editor
    }

    /// Clicks the button `label` of the alert asking which instances a change applies to.
    fn answer_recurrence_question(window: &GcalWindow, label: &str) {
        wait_for("the recurrence question", 10, || window.visible_dialog().is_some_and(|dialog| dialog.is::<adw::AlertDialog>()));
        let alert = window.visible_dialog().unwrap();
        button_labelled(&alert, label).unwrap_or_else(|| panic!("no {label} button")).emit_clicked();
        wait_for("the editor to close", 10, || window.visible_dialog().is_none());
    }

    /// Renames `event` in the editor and saves; `answer` is the recurrence question's button.
    fn rename_in_editor(window: &GcalWindow, event: &GcalEvent, summary: &str, answer: Option<&str>) {
        let editor = open_editor(window, event);
        let summary_entry = find::<adw::EntryRow>(&find::<GcalSummarySection>(&editor));
        summary_entry.set_text(summary);
        WidgetExt::activate_action(&editor, "event-editor.save", None).unwrap();
        match answer {
            Some(answer) => answer_recurrence_question(window, answer),
            None => wait_for("the editor to close", 10, || window.visible_dialog().is_none()),
        }
    }

    /// Deletes `event` with the editor's delete row; `answer` is the recurrence question's button.
    fn delete_in_editor(window: &GcalWindow, event: &GcalEvent, answer: Option<&str>) {
        let editor = open_editor(window, event);
        let delete_row = find_all::<adw::ButtonRow>(&editor)
            .into_iter()
            .find(|row| row.title() == "_Delete Event")
            .expect("the delete row");
        delete_row.emit_by_name::<()>("activated", &[]);
        match answer {
            Some(answer) => answer_recurrence_question(window, answer),
            None => wait_for("the editor to close", 10, || window.visible_dialog().is_none()),
        }
    }

    /// Renders `window` (or a popover) to `<screenshots dir>/<name>`.
    /// Only when `KIWI_TEST_SCREENSHOTS_DIR` is set: capturing a window with a dialog open
    /// sometimes yields an empty snapshot, so plain test runs check the views without it.
    fn save_png(window: &impl IsA<gtk::Widget>, name: &str) -> Option<PathBuf> {
        let dir = PathBuf::from(std::env::var_os(SCREENSHOTS_ENV)?);
        iterate_for(500);
        // The paintable can come back empty right after a dialog is presented: retry a while.
        let deadline = Instant::now() + Duration::from_secs(10);
        let (node, width, height) = loop {
            let (width, height) = (window.width(), window.height());
            if window.is_drawable() && width > 0 && height > 0 {
                let paintable = gtk::WidgetPaintable::new(Some(window));
                let snapshot = gtk::Snapshot::new();
                paintable.snapshot(&snapshot, width as f64, height as f64);
                if let Some(node) = snapshot.to_node() {
                    break (node, width, height);
                }
            }
            assert!(
                Instant::now() < deadline,
                "the window draws something (mapped {}, visible {}, {width}x{height})",
                window.is_mapped(),
                window.is_visible()
            );
            iterate_for(100);
        };
        let renderer = window.native().and_then(|native| native.renderer()).expect("a renderer");
        let texture = renderer.render_texture(&node, Some(&graphene::Rect::new(0.0, 0.0, width as f32, height as f32)));

        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        texture.save_to_png(&path).unwrap();
        println!("saved {} ({width}x{height})", path.display());
        Some(path)
    }

    /*
     * Flow 1: startup and calendar loading
     */

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t1_manager_startup() {
        if !init() {
            return;
        }

        let app = application();
        let manager = app.context().manager();

        // The fresh registry's built-in calendars, each loaded once
        let model = manager.calendars_model();
        let ids = calendar_ids(&model);
        println!("calendars: {ids:?}");
        let unique: HashSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len(), "a calendar is listed twice: {ids:?}");
        assert_eq!(manager.calendars().len(), ids.len());
        for id in ["system-calendar", "birthdays"] {
            assert!(ids.iter().any(|i| i == id), "{id} missing from {ids:?}");
        }

        // Sorted by name, every one with a client
        let names: Vec<String> =
            model.iter::<GcalCalendar>().map(|calendar| calendar.unwrap().name().unwrap_or_default().to_string()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        for calendar in manager.calendars() {
            assert!(calendar.client().is_some());
            assert!(!calendar.name().unwrap_or_default().is_empty());
        }

        // The default calendar is the registry's
        let default_calendar = manager.default_calendar().expect("a default calendar");
        assert_eq!(default_calendar.id(), "system-calendar");
        assert_eq!(manager.property::<Option<GcalCalendar>>("default-calendar"), Some(default_calendar.clone()));
        assert!(!default_calendar.is_read_only());

        // Synchronizing settles, also after app.sync
        wait_for("the first synchronization", 30, || !manager.synchronizing());
        app.activate_action("sync", None);
        wait_for("the requested synchronization", 30, || !manager.synchronizing());

        // Setting the default calendar to the one it is changes nothing
        manager.set_default_calendar(Some(&default_calendar));
        assert_eq!(manager.default_calendar(), Some(default_calendar));
    }

    /*
     * Flow 2: creating, updating and removing an event through the manager
     */

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t2_create_update_remove() {
        if !init() {
            return;
        }

        let app = application();
        let manager = app.context().manager();
        let calendar = manager.default_calendar().unwrap();

        let subscriber = TestSubscriber::new(&app, &local_range(&local(2030, 3, 1, 0, 0), &local(2030, 4, 1, 0, 0)));
        assert!(subscriber.events().is_empty(), "{}", subscriber.describe());
        let (added, removed) = count_changes(&subscriber.model());

        // Created: the monitor's objects-added reaches the timeline
        let event = new_event(&calendar, "Kiwi single", &local(2030, 3, 4, 10, 0), &local(2030, 3, 4, 11, 0));
        manager.create_event(&event);
        wait_for("the created event", 30, || subscriber.named("Kiwi single").len() == 1);
        let created = subscriber.named("Kiwi single").remove(0);
        assert_eq!(created.calendar(), Some(calendar.clone()));
        assert_eq!(created.date_start(), local(2030, 3, 4, 10, 0));
        assert_eq!(created.date_end(), local(2030, 3, 4, 11, 0));
        assert!(created.uid().starts_with("system-calendar:"), "{}", created.uid());
        assert!(!created.has_recurrence());
        assert_eq!(added.get(), 1);
        assert_eq!(manager.default_calendar(), Some(calendar.clone()));

        // Updated: objects-modified replaces the event
        let edited = created.new_from_event().unwrap();
        edited.set_summary(Some("Kiwi renamed"));
        edited.set_location(Some("Riga"));
        edited.set_date_end(&local(2030, 3, 4, 12, 0));
        manager.update_event(&edited, GcalRecurrenceModType::ThisOnly);
        wait_for("the updated event", 30, || subscriber.named("Kiwi renamed").len() == 1);
        println!("updated:\n{}", subscriber.describe_all());
        assert!(subscriber.named("Kiwi single").is_empty());
        let updated = subscriber.named("Kiwi renamed").remove(0);
        assert_eq!(updated.uid(), created.uid());
        assert_eq!(updated.location(), "Riga");
        assert_eq!(updated.date_end(), local(2030, 3, 4, 12, 0));
        assert_eq!(subscriber.events().len(), 1);

        // Removed: objects-removed
        manager.remove_event(&updated, GcalRecurrenceModType::All);
        wait_for("the removal", 30, || subscriber.events().is_empty());
        assert!(removed.get() >= 1);

        subscriber.unsubscribe(&app);
    }

    /*
     * Flow 2: a recurring event edited and deleted through the window's editor
     */

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t3_recurring_event_in_the_editor() {
        if !init() {
            return;
        }

        let app = application();
        let manager = app.context().manager();
        let calendar = manager.default_calendar().unwrap();
        let subscriber = TestSubscriber::new(&app, &local_range(&local(2030, 3, 1, 0, 0), &local(2030, 4, 1, 0, 0)));

        let event = new_event(&calendar, "Kiwi daily", &local(2030, 3, 11, 9, 0), &local(2030, 3, 11, 9, 30));
        event.set_recurrence(Some(&daily(5)));
        manager.create_event(&event);
        wait_for("five instances", 30, || subscriber.named("Kiwi daily").len() == 5);
        assert_eq!(subscriber.days("Kiwi daily"), [11, 12, 13, 14, 15]);
        for instance in subscriber.named("Kiwi daily") {
            assert!(instance.has_recurrence());
            assert_eq!(instance.date_start().to_local().unwrap().hour(), 9);
        }

        let window = present_window(&app, &local(2030, 3, 11, 0, 0));

        // Only this event. EDS stores a detached instance and reports it with objects-added
        // under the id of the generated instance, which it replaces.
        let instance = subscriber.on_day("Kiwi daily", 12);
        rename_in_editor(&window, &instance, "Kiwi only this", Some("_Only This Event"));
        let (uid, rid) = component_id(&instance);
        let client = calendar.client().unwrap();
        wait_for("the detached instance", 30, || {
            client
                .get_object_sync(&uid, Some(&rid), gio::Cancellable::NONE)
                .is_ok_and(|component| component.get_summary().as_deref() == Some("Kiwi only this"))
        });
        wait_or("the detached instance", 30, || subscriber.days("Kiwi only this") == [12], || subscriber.describe_all());
        assert_eq!(subscriber.days("Kiwi daily"), [11, 13, 14, 15], "{}", subscriber.describe());
        reload(&app, &calendar);
        wait_or("the reloaded instance", 30, || subscriber.days("Kiwi only this") == [12], || subscriber.describe_all());
        assert_eq!(subscriber.days("Kiwi daily"), [11, 13, 14, 15]);

        // Subsequent events
        rename_in_editor(&window, &subscriber.on_day("Kiwi daily", 14), "Kiwi future", Some("_Subsequent Events"));
        iterate_for(2000);
        println!("after ThisAndFuture: {}", subscriber.describe());
        reload(&app, &calendar);
        println!("after ThisAndFuture and a reload: {}", subscriber.describe());
        assert_eq!(subscriber.days("Kiwi future"), [14, 15], "{}", subscriber.describe());
        assert_eq!(subscriber.days("Kiwi daily"), [11, 13], "{}", subscriber.describe());
        assert_eq!(subscriber.days("Kiwi only this"), [12], "{}", subscriber.describe());

        // All events: the editor saves the series' template
        rename_in_editor(&window, &subscriber.on_day("Kiwi daily", 11), "Kiwi all", Some("_All Events"));
        iterate_for(2000);
        println!("after All: {}", subscriber.describe());
        reload(&app, &calendar);
        println!("after All and a reload: {}", subscriber.describe());
        assert!(subscriber.days("Kiwi all").starts_with(&[11]), "{}", subscriber.describe());
        assert!(subscriber.named("Kiwi daily").is_empty(), "{}", subscriber.describe());

        // Deleting one instance: the toast hides it, closing the window removes it
        let first = subscriber.events()[0].clone();
        let day = first.date_start().to_local().unwrap().day_of_month();
        let summary = first.summary().to_string();
        let n_events = subscriber.events().len();
        delete_in_editor(&window, &first, Some("_Only This Event"));
        wait_for("the toast", 10, || has_label(&window, "Event deleted"));
        assert_eq!(subscriber.events().len(), n_events);
        window.destroy();
        wait_for("the deleted instance", 30, || subscriber.events().len() == n_events - 1);
        assert!(!subscriber.days(&summary).contains(&day), "{}", subscriber.describe());
        println!("after deleting one: {}", subscriber.describe());

        // Removing the series, once per uid
        let mut uids = HashSet::new();
        for event in subscriber.events() {
            if uids.insert(component_id(&event).0) {
                manager.remove_event(&event, GcalRecurrenceModType::All);
            }
        }
        wait_for("the removal", 30, || subscriber.events().is_empty());
        subscriber.unsubscribe(&app);
    }

    /*
     * Flow 2: the window's delete and undo toast
     */

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t4_delete_and_undo() {
        if !init() {
            return;
        }

        let app = application();
        let manager = app.context().manager();
        let calendar = manager.default_calendar().unwrap();
        let subscriber = TestSubscriber::new(&app, &local_range(&local(2030, 4, 1, 0, 0), &local(2030, 5, 1, 0, 0)));

        for (summary, day) in [("Kiwi keep", 8), ("Kiwi first", 9), ("Kiwi second", 10)] {
            manager.create_event(&new_event(&calendar, summary, &local(2030, 4, day, 10, 0), &local(2030, 4, day, 11, 0)));
        }
        wait_for("three events", 30, || subscriber.events().len() == 3);

        let window = present_window(&app, &local(2030, 4, 8, 0, 0));
        let month_view = find::<GcalMonthView>(&window);

        // Undo keeps the event and shows its widget again
        let keep = subscriber.named("Kiwi keep").remove(0);
        delete_in_editor(&window, &keep, None);
        wait_for("the toast", 10, || has_label(&window, "Event deleted"));
        let widgets = month_view.children_by_uuid(GcalRecurrenceModType::ThisOnly, &keep.uid());
        assert!(!widgets.is_empty() && widgets.iter().all(|widget| !widget.is_visible()));
        button_labelled(&window, "_Undo").expect("the undo button").emit_clicked();
        assert!(widgets.iter().all(|widget| widget.is_visible()));
        iterate_for(1000);
        assert_eq!(subscriber.named("Kiwi keep").len(), 1);

        // A second deletion removes the first one
        delete_in_editor(&window, &subscriber.named("Kiwi first").remove(0), None);
        wait_for("the toast", 10, || has_label(&window, "Event deleted"));
        delete_in_editor(&window, &subscriber.named("Kiwi second").remove(0), None);
        wait_for("the second toast", 10, || has_label(&window, "Another event deleted"));
        wait_for("the first removal", 30, || subscriber.named("Kiwi first").is_empty());
        assert_eq!(subscriber.named("Kiwi second").len(), 1);

        // Closing the window removes the pending one
        window.destroy();
        wait_for("the second removal", 30, || subscriber.named("Kiwi second").is_empty());
        assert_eq!(subscriber.named("Kiwi keep").len(), 1);

        manager.remove_event(&subscriber.named("Kiwi keep").remove(0), GcalRecurrenceModType::All);
        wait_for("the removal", 30, || subscriber.events().is_empty());
        subscriber.unsubscribe(&app);
    }

    /*
     * Flow 3: new local calendars, moving an event between calendars, removing a calendar
     */

    /// Adds a local calendar named `name` through the calendars dialog's new-local-calendar
    /// page, which saves the source; the registry's source-added then loads it.
    fn add_local_calendar(window: &GcalWindow, name: &str) -> GcalCalendar {
        let manager = window.property::<GcalApplication>("application").context().manager();
        let named = || manager.calendars().into_iter().find(|calendar| calendar.name().as_deref() == Some(name));
        let calendars_added = Rc::new(Cell::new(0));
        let c = calendars_added.clone();
        let handler = manager.connect_calendar_added(move |_, _| c.set(c.get() + 1));

        WidgetExt::activate_action(window, "win.show-calendars", None).unwrap();
        let dialog = window.visible_dialog().and_downcast::<GcalCalendarManagementDialog>().expect("the calendars dialog");
        let navigation_view = find::<adw::NavigationView>(&dialog);
        let calendars_page = navigation_view.find_page("calendars").and_downcast::<GcalCalendarsPage>().unwrap();
        calendars_page.switch_page("new-local-calendar", None);
        let new_page = navigation_view.visible_page().and_downcast::<GcalNewLocalCalendarPage>().expect("the new calendar page");
        let add_button = button_labelled(&new_page, "Add Calendar").expect("the add button");
        assert!(!add_button.is_sensitive());
        find::<adw::EntryRow>(&new_page).set_text(name);
        assert!(add_button.is_sensitive());
        add_button.emit_clicked();
        assert!(navigation_view.visible_page().is_some_and(|page| page.is::<GcalCalendarsPage>()));

        wait_for("the new calendar", 30, || named().is_some());
        iterate_for(1000);
        manager.disconnect(handler);
        dialog.force_close();
        wait_for("the dialog to close", 10, || window.visible_dialog().is_none());

        let calendar = named().unwrap();
        assert_eq!(calendars_added.get(), 1);
        assert_eq!(calendar_ids(&manager.calendars_model()).iter().filter(|id| **id == calendar.id()).count(), 1);
        assert_eq!(calendar.parent_source().and_then(|source| source.get_uid()).as_deref(), Some("local-stub"));
        assert!(calendar.visible());
        assert!(!calendar.is_read_only());
        calendar
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t5_calendars_and_moving() {
        if !init() {
            return;
        }

        let app = application();
        let manager = app.context().manager();
        let personal = manager.default_calendar().unwrap();
        let subscriber = TestSubscriber::new(&app, &local_range(&local(2030, 5, 1, 0, 0), &local(2030, 6, 1, 0, 0)));
        let window = present_window(&app, &local(2030, 5, 6, 0, 0));

        // Two calendars from the new-local-calendar page; t9_screenshots uses the first
        let work = add_local_calendar(&window, "Kiwi Work");
        let third = add_local_calendar(&window, "Kiwi Third");
        println!("calendars: {:?}", calendar_ids(&manager.calendars_model()));

        // Moving an event with the editor's calendar row
        manager.create_event(&new_event(&personal, "Kiwi moving", &local(2030, 5, 7, 14, 0), &local(2030, 5, 7, 15, 0)));
        wait_for("the event", 30, || subscriber.named("Kiwi moving").len() == 1);
        let editor = open_editor(&window, &subscriber.named("Kiwi moving").remove(0));
        find::<GcalCalendarComboRow>(&editor).set_calendar(Some(&third));
        WidgetExt::activate_action(&editor, "event-editor.save", None).unwrap();
        wait_for("the editor to close", 10, || window.visible_dialog().is_none());
        let in_calendar = |calendar: &GcalCalendar| {
            let moving = subscriber.named("Kiwi moving");
            moving.len() == 1 && moving[0].calendar().as_ref() == Some(calendar)
        };
        wait_or("the moved event", 30, || in_calendar(&third), || subscriber.describe_all());
        iterate_for(1000);
        let moved = subscriber.named("Kiwi moving").remove(0);
        assert_eq!(subscriber.named("Kiwi moving").len(), 1, "{}", subscriber.describe_all());
        assert_eq!(moved.date_start(), local(2030, 5, 7, 14, 0), "{}\n{}", subscriber.describe_all(), dump_calendar(&third));
        assert_eq!(moved.date_end(), local(2030, 5, 7, 15, 0));

        // ... and back with the manager
        manager.move_event_to_source(&moved, &personal.source());
        wait_or("the event back", 30, || in_calendar(&personal), || subscriber.describe_all());

        // Removing a calendar: the edit page's remove row hides it behind a toast, closing the
        // dialog removes it
        manager.create_event(&new_event(&third, "Kiwi third", &local(2030, 5, 8, 14, 0), &local(2030, 5, 8, 15, 0)));
        wait_for("the event", 30, || subscriber.named("Kiwi third").len() == 1);
        WidgetExt::activate_action(&window, "win.show-calendars", None).unwrap();
        let dialog = window.visible_dialog().and_downcast::<GcalCalendarManagementDialog>().expect("the calendars dialog");
        let navigation_view = find::<adw::NavigationView>(&dialog);
        let calendars_page = navigation_view.find_page("calendars").and_downcast::<GcalCalendarsPage>().unwrap();
        calendars_page.switch_page("edit-calendar", Some(&third));
        let edit_page = navigation_view.visible_page().and_downcast::<GcalEditCalendarPage>().expect("the edit page");
        let remove_row = find_all::<adw::ButtonRow>(&edit_page)
            .into_iter()
            .find(|row| row.title() == "_Remove Calendar")
            .expect("the remove row");
        assert!(remove_row.is_visible());
        remove_row.emit_by_name::<()>("activated", &[]);
        wait_for("the toast", 10, || has_label(&dialog, "Calendar “Kiwi Third” removed"));
        assert!(!third.visible());
        wait_for("the hidden events", 30, || subscriber.named("Kiwi third").is_empty());
        assert!(calendar_by_id(&app, &third.id()).is_some());
        dialog.force_close();
        wait_for("the removed calendar", 30, || calendar_by_id(&app, &third.id()).is_none());
        assert!(!calendar_ids(&manager.calendars_model()).contains(&third.id().to_string()));
        assert!(manager.source(&third.id()).is_none());
        iterate_for(1000);
        assert!(subscriber.named("Kiwi third").is_empty());
        assert!(calendar_by_id(&app, &work.id()).is_some());
        println!("calendars after removal: {:?}", calendar_ids(&manager.calendars_model()));

        for event in subscriber.events() {
            manager.remove_event(&event, GcalRecurrenceModType::All);
        }
        wait_for("the removal", 30, || subscriber.events().is_empty());
        window.destroy();
        subscriber.unsubscribe(&app);
    }

    /// The sync interval row of `calendar` in the calendars dialog of `window`, on its edit page.
    fn open_sync_interval(window: &GcalWindow, calendar: &GcalCalendar) -> (GcalCalendarManagementDialog, adw::SpinRow) {
        WidgetExt::activate_action(window, "win.show-calendars", None).unwrap();
        let dialog = window.visible_dialog().and_downcast::<GcalCalendarManagementDialog>().expect("the calendars dialog");
        let navigation_view = find::<adw::NavigationView>(&dialog);
        let calendars_page = navigation_view.find_page("calendars").and_downcast::<GcalCalendarsPage>().unwrap();
        calendars_page.switch_page("edit-calendar", Some(calendar));
        let edit_page = navigation_view.visible_page().and_downcast::<GcalEditCalendarPage>().expect("the edit page");
        let row = find::<adw::SpinRow>(&edit_page);
        (dialog, row)
    }

    /*
     * An online calendar syncs every 15 minutes, until its interval is changed
     */

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t5_online_calendar() {
        if !init() {
            return;
        }

        let mut server = GcalSimpleServer::new();
        server.start();
        let mut uri = server.uri();
        eds::e_util_change_uri_component(&mut uri, eds::SOUP_URI_PATH, Some("/public/lf-calendar"));

        let app = application();
        let manager = app.context().manager();
        let window = present_window(&app, &local(2030, 5, 6, 0, 0));

        assert!(!find::<adw::Banner>(&window).is_revealed());

        // A local calendar has nothing to sync
        let (dialog, row) = open_sync_interval(&window, &manager.default_calendar().unwrap());
        assert!(!row.is_visible());

        let navigation_view = find::<adw::NavigationView>(&dialog);
        let calendars_page = navigation_view.find_page("calendars").and_downcast::<GcalCalendarsPage>().unwrap();
        calendars_page.switch_page("new-online-calendar", None);
        let new_page = navigation_view.visible_page().expect("the online calendar page");
        let entry = find::<gtk::Entry>(&new_page);
        entry.set_text(&uri.to_string_partial(glib::UriHideFlags::PASSWORD));
        entry.emit_activate();
        let add_button = button_labelled(&new_page, "Add Calendar").expect("the add button");
        wait_for("the calendar address", 30, || add_button.is_sensitive());
        add_button.emit_clicked();
        let online = || manager.calendars().into_iter().find(|calendar| calendar.name().as_deref() == Some("lf-calendar"));
        wait_for("the online calendar", 30, || online().is_some());
        dialog.force_close();
        wait_for("the dialog to close", 10, || window.visible_dialog().is_none());

        let calendar = online().unwrap();
        let source_file = root().join("config/evolution/sources").join(format!("{}.source", calendar.id()));
        let saved_interval = || {
            let contents = std::fs::read_to_string(&source_file).unwrap_or_default();
            contents.lines().find_map(|line| line.strip_prefix("IntervalMinutes=").map(str::to_owned))
        };
        assert_eq!(saved_interval().as_deref(), Some("15"));

        let (dialog, row) = open_sync_interval(&window, &calendar);
        assert!(row.is_visible());
        assert_eq!(row.value(), 15.0);
        row.set_value(30.0);
        dialog.force_close();
        wait_for("the saved interval", 10, || saved_interval().as_deref() == Some("30"));
        wait_for("the dialog to close", 10, || window.visible_dialog().is_none());

        // 0 is never, and looking at the page keeps it
        let source = calendar.source();
        source.get_extension::<eds::ESourceRefresh>(eds::E_SOURCE_EXTENSION_REFRESH).set_interval_minutes(0);
        manager.save_source(&source);
        wait_for("the interval to be 0", 10, || saved_interval().as_deref() == Some("0"));
        let (dialog, row) = open_sync_interval(&window, &calendar);
        assert_eq!(row.value(), 0.0);
        dialog.force_close();
        wait_for("the dialog to close", 10, || window.visible_dialog().is_none());
        iterate_for(500);
        assert_eq!(saved_interval().as_deref(), Some("0"));

        calendar.source().remove_sync(gio::Cancellable::NONE).unwrap();
        wait_for("the removal", 30, || online().is_none());
        window.destroy();
    }

    /*
     * Invitations in a CalDAV calendar are listed until answered, and the answer reaches the server
     */

    /// An invitation from Ana to "me" and Bo, `days` from now at 10:00 UTC.
    fn invitation(uid: &str, summary: &str, days: i32, lines: &str) -> String {
        let day = glib::DateTime::now_utc().unwrap().add_days(days).unwrap().format("%Y%m%d").unwrap();
        format!(
            "BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20260101T000000Z\r\nDTSTART:{day}T100000Z\r\nDTEND:{day}T110000Z\r\n\
             SEQUENCE:3\r\nSUMMARY:{summary}\r\nORGANIZER;CN=Ana:mailto:ana@example.org\r\n\
             ATTENDEE;CN=Ana;PARTSTAT=ACCEPTED:mailto:ana@example.org\r\n\
             ATTENDEE;CN=Bo;PARTSTAT=NEEDS-ACTION:mailto:bo@example.org\r\n\
             ATTENDEE;CN=Me;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:me@example.org\r\n{lines}END:VEVENT\r\n"
        )
    }

    /// The PARTSTAT of `address` in each event of `text`.
    fn statuses(text: &str, address: &str) -> Vec<String> {
        let text = text.replace("\r\n ", "");
        let attendees = text.lines().filter(|line| line.starts_with("ATTENDEE") && line.ends_with(address));
        attendees
            .map(|line| line.split([';', ':']).find_map(|part| part.strip_prefix("PARTSTAT=")).unwrap_or_default().to_owned())
            .collect()
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t5_invitations() {
        if !init() {
            return;
        }

        let changed_occurrence = {
            let day = glib::DateTime::now_utc().unwrap().add_days(10).unwrap().format("%Y%m%d").unwrap();
            invitation("series", "Moved choir", 11, &format!("RECURRENCE-ID:{day}T100000Z\r\n"))
        };
        let server = CaldavServer::start(&[
            ("dinner", invitation("dinner", "Dinner", 2, "X-CUSTOM:kept\r\n")),
            ("series", invitation("series", "Choir", 3, "RRULE:FREQ=WEEKLY;COUNT=10\r\n") + &changed_occurrence),
            ("moving", invitation("moving", "Moving day", 5, "")),
            // Invited to one occurrence only, the series is not here
            ("once", invitation("once", "Guest evening", 12, "RECURRENCE-ID:20300101T100000Z\r\n")),
            ("answered", invitation("answered", "Answered", 2, "").replace("NEEDS-ACTION;RSVP", "ACCEPTED;RSVP")),
            ("own", invitation("own", "Own party", 2, "").replace("ORGANIZER;CN=Ana:mailto:ana", "ORGANIZER:mailto:me")),
            ("past", invitation("past", "Past", -9, "")),
        ]);

        let app = application();
        let manager = app.context().manager();
        let now = glib::DateTime::now_local().unwrap();
        let window = present_window(&app, &now);
        let inbox = find::<GcalInbox>(&window);
        let sidebar_stack = inbox.parent().and_downcast::<gtk::Stack>().unwrap();
        // The pages of the sidebar switcher
        let sidebar_pages = find_all::<adw::InlineViewSwitcher>(&window)
            .into_iter()
            .filter_map(|switcher| switcher.stack())
            .find(|stack| stack.child_by_name("inbox").is_some())
            .unwrap();
        let listed = || -> Vec<String> {
            find_all::<GcalInvitationRow>(&inbox).iter().map(|row| row.event().summary().to_string()).collect()
        };
        // The number on the sidebar switcher
        let inbox_page = sidebar_pages.page(&sidebar_pages.child_by_name("inbox").unwrap());
        let count = || -> Option<String> {
            let number = inbox_page.badge_number();
            (number > 0).then(|| number.to_string())
        };
        assert!(listed().is_empty());
        assert_eq!(count(), None);

        let source = eds::ESource::new_scratch().unwrap();
        source.set_parent(Some("caldav-stub"));
        source.set_display_name("Invitations");
        source.get_extension::<eds::ESourceCalendar>(eds::E_SOURCE_EXTENSION_CALENDAR).set_backend_name(Some("caldav"));
        let webdav = source.get_extension::<eds::ESourceWebdav>(eds::E_SOURCE_EXTENSION_WEBDAV_BACKEND);
        webdav.set_uri(Some(&server.uri()));
        webdav.set_email_address(Some("me@example.org"));
        let registry = eds::ESourceRegistry::new_sync(gio::Cancellable::NONE).unwrap().unwrap();
        registry.commit_source_sync(&source, gio::Cancellable::NONE).unwrap();

        // Sorted by date, the series once and its changed occurrence by itself
        wait_or(
            "the invitations",
            60,
            || listed() == ["Dinner", "Choir", "Moving day", "Moved choir", "Guest evening"],
            || format!("{:?} {}", listed(), server.log()),
        );
        assert_eq!(count().as_deref(), Some("5"));
        assert!(has_label(&inbox, "From Ana"));
        let calendar = manager.calendars().into_iter().find(|calendar| calendar.name().as_deref() == Some("Invitations")).unwrap();
        assert_eq!(calendar.user_address().as_deref(), Some("me@example.org"));

        // The sidebar starts with the calendars
        assert_eq!(sidebar_stack.visible_child_name().as_deref(), Some("calendars"));
        save_png(&window, "invitations-calendars.png");
        // The switcher slides the inbox in
        let settings = gtk::Settings::default().unwrap();
        settings.set_gtk_enable_animations(true);
        sidebar_pages.set_visible_child_name("inbox");
        assert_eq!(sidebar_stack.visible_child_name().as_deref(), Some("inbox"));
        assert_eq!(sidebar_stack.transition_type(), gtk::StackTransitionType::SlideLeftRight);
        assert!(sidebar_stack.is_transition_running());
        wait_for("the inbox", 10, || inbox.is_mapped() && !sidebar_stack.is_transition_running());
        settings.set_gtk_enable_animations(false);
        save_png(&window, "invitations-window.png");
        save_png(&inbox, "invitations-inbox.png");

        let answer = |summary: &str, label: &str| {
            let row = find_all::<GcalInvitationRow>(&inbox).into_iter().find(|row| row.event().summary() == summary).unwrap();
            button_labelled(&row, label).unwrap().emit_clicked();
        };

        answer("Guest evening", "_Accept");
        wait_for("the answer to the single occurrence", 30, || server.puts().len() == 1 && listed().len() == 4);
        let put = server.puts().remove(0);
        assert_eq!((put.name.as_str(), put.status), ("once", 204));
        assert_eq!(put.body.matches("BEGIN:VEVENT").count(), 1, "{}", put.body);
        assert!(put.body.contains("RECURRENCE-ID:20300101T100000Z"), "{}", put.body);
        assert_eq!(statuses(&put.body, "me@example.org"), ["ACCEPTED"]);

        // Only the own answer changes, and the save depends on the version it was based on
        answer("Dinner", "_Accept");
        wait_for("the answer", 30, || server.puts().len() == 2 && listed() == ["Choir", "Moving day", "Moved choir"]);
        let put = server.puts().remove(1);
        assert_eq!((put.name.as_str(), put.if_match.as_deref(), put.status), ("dinner", Some("\"1\""), 204));
        assert_eq!(statuses(&put.body, "me@example.org"), ["ACCEPTED"]);
        assert_eq!(statuses(&put.body, "ana@example.org"), ["ACCEPTED"]);
        assert_eq!(statuses(&put.body, "bo@example.org"), ["NEEDS-ACTION"]);
        assert!(put.body.contains("SEQUENCE:3\r\n") && put.body.contains("X-CUSTOM:kept\r\n"), "{}", put.body);
        assert!(!put.body.contains("SCHEDULE-AGENT"), "{}", put.body);
        assert_eq!(count().as_deref(), Some("3"));

        // The series and its changed occurrence are answered separately
        answer("Choir", "_Tentative");
        wait_for("the answer to the series", 30, || server.puts().len() == 3 && listed() == ["Moving day", "Moved choir"]);
        let put = server.puts().remove(2);
        assert_eq!((put.name.as_str(), put.status), ("series", 204));
        assert_eq!(put.body.matches("BEGIN:VEVENT").count(), 2, "{}", put.body);
        let mut answers = statuses(&put.body, "me@example.org");
        answers.sort();
        assert_eq!(answers, ["NEEDS-ACTION", "TENTATIVE"]);

        answer("Moved choir", "_Decline");
        wait_for("the answer to the occurrence", 30, || server.puts().len() == 4 && listed() == ["Moving day"]);
        let put = server.puts().remove(3);
        assert_eq!(put.body.matches("BEGIN:VEVENT").count(), 2, "{}", put.body);
        assert_eq!(put.body.matches("RRULE").count(), 1, "{}", put.body);
        let mut answers = statuses(&put.body, "me@example.org");
        answers.sort();
        assert_eq!(answers, ["DECLINED", "TENTATIVE"]);
        // Declined events stay in the calendar
        let month_view = find::<GcalMonthView>(&window);
        wait_for("the declined event", 30, || {
            let widgets = find_all::<GcalEventWidget>(&month_view);
            widgets.iter().any(|widget| widget.is_mapped() && widget.has_css_class("declined"))
        });
        save_png(&window, "invitations-declined.png");

        // The organizer changed the event meanwhile: nothing is overwritten, the new version arrives
        server.set("moving", &invitation("moving", "Moving day, new address", 6, ""));
        answer("Moving day", "_Accept");
        wait_for("the newer version", 30, || listed() == ["Moving day, new address"]);
        assert_eq!(server.puts().last().map(|put| put.status), Some(412));
        assert!(server.get("moving").contains("new address"));
        wait_for("the toast", 10, || has_label(&window, "Could not save the answer. Try again after the calendar has synchronized."));
        let buttons = find::<GcalResponseButtons>(&inbox);
        assert!(buttons.is_sensitive() && find_all::<gtk::ToggleButton>(&buttons).iter().all(|button| !button.is_active()));
        answer("Moving day, new address", "_Accept");
        wait_for("the answer to the newer version", 30, || listed().is_empty());
        assert_eq!(statuses(&server.get("moving"), "me@example.org"), ["ACCEPTED"]);
        assert_eq!(count(), None);
        save_png(&inbox, "invitations-empty.png");

        // The preview of an event shows the answer and can change it, for the series from any occurrence
        let subscriber = TestSubscriber::new(&app, &local_range(&now, &now.add_days(80).unwrap()));
        let occurrences = || subscriber.named("Choir");
        wait_or("the series", 30, || occurrences().len() == 9, || subscriber.describe_all());
        let event = occurrences().into_iter().max_by_key(|event| event.date_start()).unwrap();
        window.set_property("active-date", event.date_start().to_local().unwrap());
        let widget = || month_view.children_by_uuid(GcalRecurrenceModType::ThisOnly, &event.uid()).into_iter().next();
        wait_for("the event widget", 30, || widget().is_some());
        assert!(widget().unwrap().has_css_class("tentative"));
        save_png(&window, "invitations-month.png");
        window.open_event_by_uuid(&event.uid());
        let preview = find::<GcalEventPopover>(&widget().unwrap());
        let buttons = find::<GcalResponseButtons>(&preview);
        assert!(buttons.is_mapped());
        let active = || -> Vec<String> {
            let buttons = find_all::<gtk::ToggleButton>(&buttons);
            buttons.iter().filter(|button| button.is_active()).map(|button| button.label().unwrap().to_string()).collect()
        };
        assert_eq!(active(), ["_Tentative"]);
        save_png(&preview, "invitations-preview.png");

        // The current answer again saves nothing
        let n_puts = server.puts().len();
        button_labelled(&buttons, "_Tentative").unwrap().emit_clicked();
        assert_eq!(active(), ["_Tentative"]);
        iterate_for(500);
        assert_eq!(server.puts().len(), n_puts);

        button_labelled(&buttons, "_Accept").unwrap().emit_clicked();
        wait_for("the changed answer", 30, || server.puts().len() == n_puts + 1);
        let put = server.puts().pop().unwrap();
        assert_eq!(put.status, 204);
        let mut answers = statuses(&put.body, "me@example.org");
        answers.sort();
        assert_eq!(answers, ["ACCEPTED", "DECLINED"]);
        wait_for("the accepted series", 30, || {
            occurrences().len() == 9 && widget().is_some_and(|widget| !widget.has_css_class("tentative"))
        });
        // Answering closes the preview
        assert!(!preview.is_mapped());

        // A new invitation arrives with a sync
        server.set("new", &invitation("new", "New", 4, ""));
        manager.refresh();
        wait_for("the new invitation", 30, || listed() == ["New"]);

        // The organizer cancels: the server keeps the event, as cancelled. It is listed whatever the
        // answer was, also when it started earlier today
        let midnight = glib::DateTime::from_local(now.year(), now.month(), now.day_of_month(), 0, 0, 0.0).unwrap();
        let early = |minutes: i32| {
            let time = midnight.add_minutes(minutes).unwrap().to_utc().unwrap();
            time.format("%Y%m%dT%H%M%SZ").unwrap().to_string()
        };
        let day = glib::DateTime::now_utc().unwrap().format("%Y%m%d").unwrap();
        let called_off = invitation("called-off", "Called off", 0, "STATUS:CANCELLED\r\n")
            .replace("NEEDS-ACTION;RSVP", "TENTATIVE;RSVP")
            .replace(&format!("DTSTART:{day}T100000Z"), &format!("DTSTART:{}", early(1)))
            .replace(&format!("DTEND:{day}T110000Z"), &format!("DTEND:{}", early(2)));
        assert!(called_off.contains(&early(1)) && called_off.contains(&early(2)), "{called_off}");
        let answered = |text: String| text.replace("NEEDS-ACTION;RSVP", "ACCEPTED;RSVP");
        let guest_evening = |lines: &str| {
            answered(invitation("once", "Guest evening", 12, &format!("RECURRENCE-ID:20300101T100000Z\r\n{lines}")))
        };
        server.set("called-off", &called_off);
        server.set("dinner", &answered(invitation("dinner", "Dinner", 2, "STATUS:CANCELLED\r\n")));
        server.set("once", &guest_evening("STATUS:CANCELLED\r\n"));
        manager.refresh();
        wait_or(
            "the cancelled events",
            30,
            || listed() == ["Called off", "Dinner", "New", "Guest evening"],
            || format!("{:?} {}", listed(), server.log()),
        );
        assert_eq!(count().as_deref(), Some("4"));
        let row = |summary: &str| {
            find_all::<GcalInvitationRow>(&inbox).into_iter().find(|row| row.event().summary() == summary).unwrap()
        };
        // What a row offers: to answer, to delete
        let offers = |summary: &str| {
            let row = row(summary);
            (find::<GcalResponseButtons>(&row).get_visible(), button_labelled(&row, "_Delete Event").unwrap().get_visible())
        };
        assert_eq!(offers("New"), (true, false));
        assert!(has_label(&row("New"), "From Ana"));
        for summary in ["Called off", "Dinner"] {
            assert_eq!(offers(summary), (false, true), "{summary}");
            assert!(has_label(&row(summary), "Cancelled by Ana"), "{summary}");
        }
        // A cancelled occurrence is only shown
        assert_eq!(offers("Guest evening"), (false, false));
        save_png(&inbox, "invitations-cancelled.png");

        // Deleting goes through the undo toast, and the card is hidden meanwhile
        let n_puts = server.puts().len();
        button_labelled(&row("Dinner"), "_Delete Event").unwrap().emit_clicked();
        wait_for("the undo toast", 10, || has_label(&window, "Event deleted"));
        assert!(!row("Dinner").get_visible() && row("Called off").get_visible());
        button_labelled(&window, "_Undo").expect("the undo button").emit_clicked();
        assert!(row("Dinner").get_visible());
        iterate_for(500);
        assert!(server.deletes().is_empty());

        button_labelled(&row("Dinner"), "_Delete Event").unwrap().emit_clicked();
        assert!(!row("Dinner").get_visible());
        button_labelled(&row("Called off"), "_Delete Event").unwrap().emit_clicked();
        wait_or(
            "the deleted events",
            30,
            || server.deletes() == ["dinner", "called-off"] && listed() == ["New", "Guest evening"],
            || format!("{:?} {:?} {}", server.deletes(), listed(), server.log()),
        );
        assert_eq!(server.puts().len(), n_puts);

        // The organizer takes the cancellation back
        server.set("once", &guest_evening(""));
        manager.refresh();
        wait_for("the event that takes place", 30, || listed() == ["New"]);
        assert_eq!(count().as_deref(), Some("1"));

        // On a new day the calendars are looked through again
        let (added, removed) = count_changes(&app.context().invitations().model());
        app.context().clock().emit_by_name::<()>("day-changed", &[]);
        wait_for("the new day's invitations", 30, || listed() == ["New"] && (added.get(), removed.get()) == (1, 1));

        subscriber.unsubscribe(&app);
        calendar.source().remove_sync(gio::Cancellable::NONE).unwrap();
        wait_for("the removal", 30, || listed().is_empty());
        window.destroy();
    }

    /*
     * Search: a query typed while the previous one runs replaces its results
     */

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t6_search() {
        if !init() {
            return;
        }

        let app = application();
        let manager = app.context().manager();
        let calendar = manager.default_calendar().unwrap();

        // The search covers six months around now
        let now = glib::DateTime::now_local().unwrap();
        let day = |days: i32, hour: i32| {
            let date = now.add_days(days).unwrap();
            local(date.year(), date.month(), date.day_of_month(), hour, 0)
        };
        let subscriber = TestSubscriber::new(&app, &local_range(&day(0, 0), &day(4, 0)));
        manager.create_event(&new_event(&calendar, "Kiwi apple", &day(1, 10), &day(1, 11)));
        manager.create_event(&new_event(&calendar, "Kiwi banana", &day(2, 10), &day(2, 11)));
        wait_for("the two events", 30, || {
            subscriber.named("Kiwi apple").len() == 1 && subscriber.named("Kiwi banana").len() == 1
        });

        let window = present_window(&app, &now);
        let search_button = find::<GcalSearchButton>(&window);
        let results = || -> Vec<String> {
            let Some(list_view) = find_all::<gtk::ListView>(&search_button).into_iter().next() else {
                return Vec::new();
            };
            let model = list_view.model().unwrap();
            (0..model.n_items())
                .filter_map(|i| model.item(i).and_downcast::<GcalSearchHit>())
                .map(|hit| hit.title().unwrap_or_default().to_string())
                .collect()
        };

        // The entry waits 500 ms before it searches; the second query starts right after the first
        window.set_search_query("Kiwi apple");
        iterate_for(600);
        window.set_search_query("Kiwi banana");
        wait_or("the second query's results", 30, || results() == ["Kiwi banana"], || format!("{:?}", results()));
        iterate_for(1000);
        assert_eq!(results(), ["Kiwi banana"]);

        // Characters with a meaning in the query are searched for as typed
        let special = r#"Kiwi "big" \ it's"#;
        manager.create_event(&new_event(&calendar, special, &day(3, 10), &day(3, 11)));
        wait_for("the third event", 30, || subscriber.named(special).len() == 1);
        for text in [r#""big""#, r"\ it", "it's"] {
            window.set_search_query("Kiwi banana");
            wait_or("the other results", 30, || results() == ["Kiwi banana"], || format!("{:?}", results()));
            window.set_search_query(text);
            wait_or(text, 10, || results() == [special], || format!("{:?}", results()));
        }

        window.destroy();
        let created = ["Kiwi apple", "Kiwi banana", special];
        for event in created.iter().flat_map(|summary| subscriber.named(summary)) {
            manager.remove_event(&event, GcalRecurrenceModType::All);
        }
        wait_for("the removal", 30, || created.iter().all(|summary| subscriber.named(summary).is_empty()));
        subscriber.unsubscribe(&app);
    }

    /*
     * Flow 4: importing tests/calendar.ics
     */

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t6_import() {
        if !init() {
            return;
        }

        let app = application();
        let manager = app.context().manager();
        let subscriber = TestSubscriber::new(&app, &local_range(&local(2013, 8, 1, 0, 0), &local(2013, 9, 1, 0, 0)));
        assert!(subscriber.events().is_empty());

        let window = present_window(&app, &local(2013, 8, 2, 0, 0));
        window.import_files(&[gio::File::for_path(repo_file("tests/calendar.ics"))]);
        let dialog = window.visible_dialog().and_downcast::<GcalImportDialog>().expect("the import dialog");
        wait_for("the parsed file", 30, || dialog.title() == "Import 2 events");
        let combo_row = find::<GcalCalendarComboRow>(&dialog);
        assert_eq!(combo_row.calendar(), manager.default_calendar());

        button_labelled(&dialog, "_Import").expect("the import button").emit_clicked();
        wait_for("the dialog to close", 30, || window.visible_dialog().is_none());
        wait_for("the imported events", 30, || subscriber.named("Access-A-Ride Pickup").len() == 2);

        // DTSTART;TZID=America/New_York:20130802T103400 and T200000
        let mut starts: Vec<String> = subscriber
            .named("Access-A-Ride Pickup")
            .iter()
            .map(|event| event.date_start().to_utc().unwrap().format("%F %R").unwrap().to_string())
            .collect();
        starts.sort();
        assert_eq!(starts, ["2013-08-02 14:34", "2013-08-03 00:00"]);
        for event in subscriber.named("Access-A-Ride Pickup") {
            assert_eq!(event.calendar(), manager.default_calendar());
            assert!(event.has_alarms());
        }

        for event in subscriber.events() {
            manager.remove_event(&event, GcalRecurrenceModType::All);
        }
        wait_for("the removal", 30, || subscriber.events().is_empty());
        window.destroy();
        subscriber.unsubscribe(&app);
    }

    /*
     * Flow 5: tests that need EDS, moved here
     */

    // From tests/widgets_g4.rs; the event belongs to the default calendar instead of a stub
    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t7_summary_section_validation() {
        if !init() {
            return;
        }

        let app = application();
        let calendar = app.context().manager().default_calendar().unwrap();

        let dialog = GcalEventEditorDialog::new();
        // A dialog that is not presented keeps its child outside its widget tree
        let section = find::<GcalSummarySection>(&dialog.child().unwrap());
        let summary_entry = find::<adw::EntryRow>(&section);

        let requests = Rc::new(Cell::new(0));
        let r = requests.clone();
        dialog.connect_validation_requested(move |_| r.set(r.get() + 1));

        let window = gtk::Window::new();
        let event = new_event(&calendar, "Stub event", &local(2025, 3, 3, 10, 0), &local(2025, 3, 3, 11, 30));
        dialog.present_event(&window, &event, false);

        // Valid to valid: no request
        summary_entry.set_text("Renamed");
        assert_eq!(requests.get(), 0);

        // Valid to invalid and back: one request each
        summary_entry.set_text("");
        assert_eq!(requests.get(), 1);
        summary_entry.set_text("Back");
        assert_eq!(requests.get(), 2);

        window.destroy();
    }

    fn date_time(text: &str) -> glib::DateTime {
        glib::DateTime::from_iso8601(text, None).unwrap()
    }

    fn range(start: &str, end: &str) -> GcalRange {
        GcalRange::new(&date_time(start), &date_time(end), GcalRangeType::Default).unwrap()
    }

    // From core/calendar.rs
    #[test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t8_calendar_new_connects_to_the_default_calendar() {
        if !init_plain() {
            return;
        }

        let context = glib::MainContext::new();
        let calendar = context.block_on(async {
            let registry = eds::ESourceRegistry::new_sync(None).unwrap().unwrap();
            let source = registry.ref_default_calendar().unwrap();
            GcalCalendar::new(&source, None).await
        });
        let calendar = calendar.unwrap();

        assert!(calendar.client().is_some());
        assert_eq!(calendar.id(), calendar.source().get_uid().unwrap());
    }

    // From core/calendar_monitor.rs
    #[test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t8_monitor_completes_on_a_visible_calendar() {
        if !init_plain() {
            return;
        }

        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let calendar = context
                    .block_on(async {
                        let registry = eds::ESourceRegistry::new_sync(None).unwrap().unwrap();
                        let source = registry
                            .list_enabled(Some("Calendar"))
                            .into_iter()
                            .find(|source| {
                                source.get_extension::<eds::ESourceSelectable>("Calendar").get_selected()
                            })
                            .expect("a visible calendar");
                        GcalCalendar::new(&source, None).await
                    })
                    .unwrap();

                let monitor = GcalCalendarMonitor::new(&calendar);

                // A day without events, so no GcalEvent is built
                monitor.set_range(Some(&range("1900-01-01T00:00:00Z", "1900-01-02T00:00:00Z")));

                let deadline = std::time::Instant::now() + Duration::from_secs(30);
                while !monitor.complete() && std::time::Instant::now() < deadline {
                    if !context.iteration(false) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
                assert!(monitor.complete());
                assert_eq!(monitor.n_items(), 0);

                // A new range restarts the view
                monitor.set_range(Some(&range("1900-02-01T00:00:00Z", "1900-02-02T00:00:00Z")));
                let deadline = std::time::Instant::now() + Duration::from_secs(30);
                while !monitor.complete() && std::time::Instant::now() < deadline {
                    if !context.iteration(false) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }

                let weak = monitor.downgrade();
                drop(monitor);
                assert!(weak.upgrade().is_none());
            })
            .unwrap();
    }

    /*
     * Flow 6: screenshots of the views with events of the current week
     */

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn t9_screenshots() {
        if !init() {
            return;
        }

        let app = application();
        let manager = app.context().manager();
        let personal = manager.default_calendar().unwrap();
        // From t5_calendars_and_moving
        let work = manager
            .calendars()
            .into_iter()
            .find(|calendar| calendar.name().as_deref() == Some("Kiwi Work"))
            .expect("the work calendar");
        work.set_color(&gtk::gdk::RGBA::parse("#e66100").unwrap());

        let now = glib::DateTime::now_local().unwrap();
        let today = local(now.year(), now.month(), now.day_of_month(), 0, 0);
        let window = present_window(&app, &today);
        window.set_property("active-view", GcalWindowView::Week);
        let week_view = find::<GcalWeekView>(&window);
        let month_view = find::<GcalMonthView>(&window);
        let week_start = week_view.range().start().to_local().unwrap();
        let day = |n: i32, hour: i32, minute: i32| {
            let date = week_start.add_days(n).unwrap();
            local(date.year(), date.month(), date.day_of_month(), hour, minute)
        };
        let date = |n: i32| {
            let date = week_start.add_days(n).unwrap();
            glib::DateTime::from_utc(date.year(), date.month(), date.day_of_month(), 0, 0, 0.0).unwrap()
        };
        let today_index = (today.day_of_year() - week_start.day_of_year()).rem_euclid(365);
        println!("week starts {}, today is day {today_index}", week_start.format("%F").unwrap());

        let month_range = month_view.range();
        let subscriber = TestSubscriber::new(&app, &local_range(&month_range.start(), &month_range.end()));

        let standup = new_event(&personal, "Team standup", &day(1, 9, 0), &day(1, 9, 30));
        standup.set_recurrence(Some(&daily(5)));
        let events = [
            standup,
            new_event(&work, "Design review", &day(2, 10, 0), &day(2, 11, 30)),
            new_event(&personal, "Lunch with Ana", &day(2, 11, 0), &day(2, 12, 30)),
            new_event(&work, "Release day", &date(3), &date(4)),
            new_event(&personal, "Kiwi conference", &date(3), &date(6)),
            new_event(&work, "Flight to Riga", &day(4, 18, 0), &day(5, 8, 30)),
            new_event(&personal, "Dentist", &day(today_index, 12, 0), &day(today_index, 13, 0)),
        ];
        let n_events = events.len() + 4;
        for event in &events {
            manager.create_event(event);
        }
        wait_for("the events", 30, || subscriber.events().len() == n_events);
        println!("events: {}", subscriber.describe());
        let uids: Vec<String> = subscriber.events().iter().map(|event| event.uid().to_string()).collect();
        let shown = |view: &dyn Fn(&str) -> usize| uids.iter().filter(|uid| view(uid) > 0).count();

        // Week view
        wait_for("the week view's events", 30, || {
            shown(&|uid| week_view.children_by_uuid(GcalRecurrenceModType::ThisOnly, uid).len()) == n_events
        });
        // The grid scrolls to the current time once mapped; show the morning instead
        iterate_for(1000);
        let grid_scrolled_window = find::<GcalWeekGrid>(&week_view)
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
            .expect("the grid's scrolled window");
        let vadjustment = grid_scrolled_window.vadjustment();
        vadjustment.set_value(vadjustment.upper() * 8.5 / 24.0);
        save_png(&window, "week.png");

        // Month view
        window.set_property("active-view", GcalWindowView::Month);
        wait_for("the month view's events", 30, || {
            shown(&|uid| month_view.children_by_uuid(GcalRecurrenceModType::ThisOnly, uid).len()) == n_events
        });
        save_png(&window, "month.png");

        // The event editor on the design review
        let editor = open_editor(&window, &subscriber.named("Design review").remove(0));
        iterate_for(500);
        save_png(&window, "editor.png");
        editor.force_close();
        wait_for("the editor to close", 10, || window.visible_dialog().is_none());

        // Agenda: a new narrow window (a narrow initial size; resizing a mapped window is up to
        // the compositor), starting two days into the week
        window.destroy();
        let window = present_window_sized(&app, &day(2, 0, 0), 480, 860);
        let views_stack = find::<adw::ViewStack>(&window);
        let state = || {
            format!(
                "{}x{} breakpoint {} view {:?} stack {:?}",
                window.width(),
                window.height(),
                window.current_breakpoint().is_some(),
                window.property::<GcalWindowView>("active-view"),
                views_stack.visible_child_name()
            )
        };
        wait_or(
            "the agenda",
            10,
            || window.property::<GcalWindowView>("active-view") == GcalWindowView::Agenda
                && views_stack.visible_child_name().as_deref() == Some("agenda"),
            state,
        );
        println!("agenda: {}", state());
        iterate_for(1000);
        println!("agenda after a second: {}", state());
        let agenda_view = find::<GcalAgendaView>(&window);
        wait_for("the agenda's events", 30, || find_all::<GcalEventWidget>(&agenda_view).len() >= 4);
        println!("agenda event widgets: {}", find_all::<GcalEventWidget>(&agenda_view).len());
        save_png(&window, "agenda.png");
        println!("agenda after the screenshot: {}", state());

        window.destroy();
        subscriber.unsubscribe(&app);
    }

    /*
     * Proof of isolation: the processes on the private bus
     */

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through isolated_eds"]
    fn tz_isolation_report() {
        if !init() {
            return;
        }

        let names = bus_call("ListNames", None, "(as)").get::<(Vec<String>,)>().unwrap().0;
        let mut pids = Vec::new();
        for name in names.iter().filter(|name| !name.starts_with(':')) {
            let pid = connection_pid(name);
            println!("{name}: pid {pid}, {}", process_command(pid));
            pids.push(pid);
        }
        for service in ["org.gnome.evolution.dataserver.Sources5", "org.gnome.evolution.dataserver.Calendar8"] {
            assert!(names.iter().any(|name| name == service), "{service} never started");
        }

        // Every process on the bus runs in the temporary directory, on the private bus
        let bus = std::env::var(EDS_BUS_ENV).unwrap();
        for name in names.iter().filter(|name| name.starts_with(':')) {
            let pid = connection_pid(name);
            if pid == std::process::id() {
                continue;
            }
            let environment = process_environment(pid);
            let command = process_command(pid);
            assert!(
                environment.contains(&format!("DBUS_SESSION_BUS_ADDRESS={bus}"))
                    || environment.contains(&format!("DBUS_STARTER_ADDRESS={bus}")),
                "{command} is not on the private bus"
            );
            assert_isolated_process(pid);
            if !pids.contains(&pid) {
                println!("{name}: pid {pid}, {command}");
                pids.push(pid);
            }
        }
    }
}

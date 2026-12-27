// Tests for gcal-window.c. No C test exists for it.
//
// GcalWindow subscribes its views to the manager's timeline, which only exists after
// GcalContext::startup(), and startup connects to evolution-data-server on the session bus. So,
// as in tests/application.rs, these tests run in a child process connected to a private session
// bus without services (see `private_session_bus`): the registered application finds no
// calendar and never touches the user's data. The tests in `private_bus` are ignored in the
// normal run and skip themselves when they are not in that child.
//
// Building the window builds the month view, the week view's week grid and the agenda view, so
// `private_session_bus` is ignored while they are stubs.
//
// Not tested: the hardware forward
// button, zooming, the date and time settings (they need GNOME Settings) and opening an event
// by uuid once the month view shows it.

mod common;

use std::ffi::OsString;
use std::process::Command;

const PRIVATE_BUS_ENV: &str = "KIWI_TEST_PRIVATE_BUS";

/// The tests `private_session_bus` runs in the child process; add new `private_bus` tests here.
const PRIVATE_BUS_TESTS: &[&str] = &[
    "private_bus::template_and_actions",
    "private_bus::switch_views",
    "private_bus::today_next_previous",
    "private_bus::calendar_management_dialog",
    "private_bus::import_files_and_drop",
    "private_bus::quick_add_popover",
    "private_bus::event_editor",
    "private_bus::without_evolution_data_server",
    "private_bus::breakpoints",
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
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use adw::prelude::*;
    use glib::translate::{ToGlibPtr, ToGlibPtrMut};
    use gtk::gdk;

    use super::common::stub_calendar::GcalStubCalendar;
    use super::PRIVATE_BUS_ENV;
    use kiwi_calendar::config::{APPLICATION_ID, PROFILE};
    use kiwi_calendar::core::event::GcalEvent;
    use kiwi_calendar::core::range::{GcalRange, GcalRangeType};
    use kiwi_calendar::core::recurrence::GcalRecurrenceModType;
    use kiwi_calendar::enums::GcalWindowView;
    use kiwi_calendar::gui::application::GcalApplication;
    use kiwi_calendar::gui::calendar_list::GcalCalendarList;
    use kiwi_calendar::gui::calendar_management::calendar_management_dialog::GcalCalendarManagementDialog;
    use kiwi_calendar::gui::calendar_navigation_button::GcalCalendarNavigationButton;
    use kiwi_calendar::gui::common::date_chooser::GcalDateChooser;
    use kiwi_calendar::gui::drop_overlay::GcalDropOverlay;
    use kiwi_calendar::gui::event_editor::event_editor_dialog::GcalEventEditorDialog;
    use kiwi_calendar::gui::event_popover::GcalEventPopover;
    use kiwi_calendar::gui::event_widget::GcalEventWidget;
    use kiwi_calendar::gui::importer::import_dialog::GcalImportDialog;
    use kiwi_calendar::gui::quick_add_popover::GcalQuickAddPopover;
    use kiwi_calendar::gui::search_button::GcalSearchButton;
    use kiwi_calendar::gui::sync_indicator::GcalSyncIndicator;
    use kiwi_calendar::gui::views::agenda_view::GcalAgendaView;
    use kiwi_calendar::gui::views::month_view::GcalMonthView;
    use kiwi_calendar::gui::views::view::GcalViewExt;
    use kiwi_calendar::gui::views::week_view::GcalWeekView;
    use kiwi_calendar::gui::window::GcalWindow;

    const STUB_EVENT: &str = "BEGIN:VEVENT\n\
                              SUMMARY:Stub event\n\
                              UID:example@uid\n\
                              DTSTAMP:19970114T170000Z\n\
                              DTSTART:20180714T170000Z\n\
                              DTEND:20180715T035959Z\n\
                              END:VEVENT\n";

    const CALENDAR_ICS: &str = "BEGIN:VCALENDAR\n\
                                VERSION:2.0\n\
                                BEGIN:VEVENT\n\
                                SUMMARY:Imported\n\
                                UID:imported@uid\n\
                                DTSTAMP:19970114T170000Z\n\
                                DTSTART:20250314T100000Z\n\
                                DTEND:20250314T110000Z\n\
                                END:VEVENT\n\
                                END:VCALENDAR\n";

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

    /// A registered default `GcalApplication` with an application id of its own: registered
    /// applications of earlier tests stay alive and keep their object path exported.
    fn registered_application() -> GcalApplication {
        static COUNT: AtomicU32 = AtomicU32::new(0);

        let app = GcalApplication::new();
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        app.set_application_id(Some(&format!("{APPLICATION_ID}.WindowTest{n}")));
        app.set_default();
        app.register(gio::Cancellable::NONE).expect("registration");
        app
    }

    fn local(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> glib::DateTime {
        glib::DateTime::from_local(year, month, day, hour, minute, 0.0).unwrap()
    }

    fn midnight(date: &glib::DateTime) -> String {
        date.format("%F").unwrap().to_string() + " 00:00:00"
    }

    fn active_date(window: &GcalWindow) -> String {
        window.property::<glib::DateTime>("active-date").format("%F %T").unwrap().to_string()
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

    /// The button with `action_name`.
    fn action_button(window: &GcalWindow, action_name: &str) -> gtk::Button {
        find_all::<gtk::Button>(window)
            .into_iter()
            .find(|button| button.action_name().as_deref() == Some(action_name))
            .expect("a button for the action")
    }

    /// Activates `win.<name>` as the window's widgets do.
    fn activate(window: &GcalWindow, name: &str, parameter: Option<&glib::Variant>) {
        WidgetExt::activate_action(window, &format!("win.{name}"), parameter).unwrap();
    }

    /// The first event controller of `T` on `widget` matching `f`.
    fn controller<T: IsA<gtk::EventController> + IsA<glib::Object>>(widget: &impl IsA<gtk::Widget>, f: impl Fn(&T) -> bool) -> T {
        widget
            .as_ref()
            .observe_controllers()
            .iter::<glib::Object>()
            .filter_map(|controller| controller.ok()?.downcast::<T>().ok())
            .find(|controller| f(controller))
            .expect("a controller of the requested type")
    }

    /// Iterates the default main context until `done` or about five seconds pass.
    fn iterate_until(done: impl Fn() -> bool) -> bool {
        let main_context = glib::MainContext::default();
        for _ in 0..1000 {
            while main_context.iteration(false) {}
            if done() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }

    fn count_notify(object: &impl IsA<glib::Object>, name: &str) -> Rc<Cell<u32>> {
        let count = Rc::new(Cell::new(0));
        let c = count.clone();
        object.connect_notify_local(Some(name), move |_, _| c.set(c.get() + 1));
        count
    }

    fn event_from_ics(calendar: Option<&kiwi_calendar::core::calendar::GcalCalendar>, ics: &str) -> GcalEvent {
        let component = eds::ECalComponent::new_from_string(ics).expect("valid iCalendar string");
        GcalEvent::new(calendar, &component).unwrap()
    }

    /// A temporary directory, removed when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> TempDir {
            TempDir(glib::mkdtemp(glib::tmp_dir().join("kiwi-calendar-window-XXXXXX")).unwrap())
        }

        fn file(&self, name: &str, contents: &str) -> gio::File {
            let path = self.0.join(name);
            std::fs::write(&path, contents).unwrap();
            gio::File::for_path(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn template_and_actions() {
        if !init() {
            return;
        }

        // The settings are shared by the tests in this process
        let app = registered_application();
        let settings = app.context().settings();
        for key in ["active-view", "window-size", "window-maximized"] {
            settings.reset(key);
        }
        let window = GcalWindow::new_with_date(&app, &local(2025, 3, 14, 10, 30));

        assert_eq!(window.application().as_ref(), Some(app.upcast_ref::<gtk::Application>()));

        // The active date is the start of the day
        assert_eq!(active_date(&window), "2025-03-14 00:00:00");
        assert_eq!(window.property::<GcalWindowView>("active-view"), GcalWindowView::Month);
        assert!(!window.property::<bool>("new-event-mode"));

        // The template and its children
        for name in [
            "change-view",
            "zoom-in",
            "zoom-out",
            "next-date",
            "new-event",
            "open-date-time-settings",
            "previous-date",
            "show-calendars",
            "today",
            "undo-delete-event",
        ] {
            assert!(window.has_action(name), "win.{name} missing");
        }
        assert_eq!(window.action_parameter_type("change-view").as_deref(), Some(glib::VariantTy::INT32));
        assert!(window.is_action_enabled("today"));

        let views_stack = find::<adw::ViewStack>(&window);
        assert_eq!(views_stack.visible_child_name().as_deref(), Some("month"));

        let month_view = find::<GcalMonthView>(&window);
        let week_view = find::<GcalWeekView>(&window);
        let agenda_view = find::<GcalAgendaView>(&window);
        assert!(!views_stack.page(&agenda_view).is_visible());
        for date in [
            month_view.property::<glib::DateTime>("active-date"),
            week_view.property::<glib::DateTime>("active-date"),
            find::<GcalDateChooser>(&window).property::<glib::DateTime>("active-date"),
            find::<GcalCalendarNavigationButton>(&window).property::<glib::DateTime>("active-date"),
        ] {
            assert_eq!(date.format("%F").unwrap(), "2025-03-14");
        }
        find::<GcalCalendarList>(&window);
        find::<GcalSearchButton>(&window);
        find::<GcalSyncIndicator>(&window);
        find::<GcalDropOverlay>(&window);

        // The header bar holds the add event button and the view switcher, the top toolbar the rest
        let header_bar = action_button(&window, "win.new-event")
            .ancestor(adw::HeaderBar::static_type())
            .expect("the add event button in a header bar");
        find::<adw::ViewSwitcher>(&header_bar);
        let action_bar = find::<gtk::ActionBar>(&window);
        assert!(std::iter::successors(action_bar.parent(), |w| w.parent()).any(|w| w.has_css_class("top-bar")),
            "the toolbar is a top bar");
        find::<GcalCalendarNavigationButton>(&action_bar);
        for action in ["win.show-calendars", "win.today", "win.previous-date", "win.next-date"] {
            assert!(action_button(&window, action).is_ancestor(&action_bar), "{action} in the toolbar");
        }

        // The quick add popover is a child of the window
        let quick_add_popover = find::<GcalQuickAddPopover>(&window);
        assert_eq!(quick_add_popover.parent().as_ref(), Some(window.upcast_ref::<gtk::Widget>()));

        assert_eq!(action_button(&window, "win.previous-date").tooltip_text().as_deref(), Some("Previous Month"));
        assert_eq!(action_button(&window, "win.next-date").tooltip_text().as_deref(), Some("Next Month"));

        // Geometry from the settings
        assert_eq!(window.default_size(), (768, 600));
        assert_eq!(window.has_css_class("devel"), PROFILE == "Devel");

        // The month view is not visible yet: no event to open, so it retries later
        window.open_event_by_uuid("example@uid");
        assert_eq!(views_stack.visible_child_name().as_deref(), Some("month"));

        window.set_search_query("Stub");

        window.destroy();
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn switch_views() {
        if !init() {
            return;
        }

        let app = registered_application();
        let settings = app.context().settings();
        settings.set_string("active-view", "month").unwrap();

        let window = GcalWindow::new_with_date(&app, &local(2025, 3, 14, 10, 30));
        let views_stack = find::<adw::ViewStack>(&window);
        let active_view_notifications = count_notify(&window, "active-view");

        // An explicit view
        activate(&window, "change-view", Some(&1i32.to_variant()));
        assert_eq!(window.property::<GcalWindowView>("active-view"), GcalWindowView::Week);
        assert_eq!(views_stack.visible_child_name().as_deref(), Some("week"));
        assert!(active_view_notifications.get() > 0);
        assert_eq!(settings.string("active-view"), "week");
        assert_eq!(action_button(&window, "win.previous-date").tooltip_text().as_deref(), Some("Previous Week"));
        assert_eq!(action_button(&window, "win.next-date").tooltip_text().as_deref(), Some("Next Week"));

        // -1 is the next view, the hidden agenda; -2 the previous one; <Alt>3 clamps to the agenda
        activate(&window, "change-view", Some(&(-1i32).to_variant()));
        assert_eq!(window.property::<GcalWindowView>("active-view"), GcalWindowView::Week);
        activate(&window, "change-view", Some(&3i32.to_variant()));
        assert_eq!(window.property::<GcalWindowView>("active-view"), GcalWindowView::Week);
        activate(&window, "change-view", Some(&(-2i32).to_variant()));
        assert_eq!(window.property::<GcalWindowView>("active-view"), GcalWindowView::Month);
        activate(&window, "change-view", Some(&(-2i32).to_variant()));
        assert_eq!(window.property::<GcalWindowView>("active-view"), GcalWindowView::Month);

        // The property and the setting
        window.set_property("active-view", GcalWindowView::Week);
        assert_eq!(views_stack.visible_child_name().as_deref(), Some("week"));
        settings.set_string("active-view", "month").unwrap();
        assert_eq!(window.property::<GcalWindowView>("active-view"), GcalWindowView::Month);
        assert_eq!(views_stack.visible_child_name().as_deref(), Some("month"));

        // Once shown (as the narrow breakpoint does), the agenda is reachable
        let agenda_view = find::<GcalAgendaView>(&window);
        views_stack.page(&agenda_view).set_visible(true);
        activate(&window, "change-view", Some(&2i32.to_variant()));
        assert_eq!(window.property::<GcalWindowView>("active-view"), GcalWindowView::Agenda);
        assert_eq!(views_stack.visible_child_name().as_deref(), Some("agenda"));
        assert_eq!(action_button(&window, "win.previous-date").tooltip_text().as_deref(), Some("Yesterday"));
        assert_eq!(action_button(&window, "win.next-date").tooltip_text().as_deref(), Some("Tomorrow"));

        // Hiding it again moves the stack, and the window follows
        views_stack.page(&agenda_view).set_visible(false);
        assert_ne!(window.property::<GcalWindowView>("active-view"), GcalWindowView::Agenda);
        assert_ne!(views_stack.visible_child_name().as_deref(), Some("agenda"));

        // The week start day reaches every view
        app.context().notify("week-start-day");

        window.destroy();
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn today_next_previous() {
        if !init() {
            return;
        }

        let app = registered_application();
        app.context().settings().set_string("active-view", "month").unwrap();

        let window = GcalWindow::new_with_date(&app, &local(2025, 3, 14, 10, 30));
        let month_view = find::<GcalMonthView>(&window);
        let week_view = find::<GcalWeekView>(&window);
        let date_chooser = find::<GcalDateChooser>(&window);
        let active_date_notifications = count_notify(&window, "active-date");

        // Setting the same day again changes nothing
        window.set_property("active-date", local(2025, 3, 14, 18, 0));
        assert_eq!(active_date_notifications.get(), 0);

        // Next and previous follow the active view, and the views follow the window
        let expected = midnight(&month_view.next_date());
        activate(&window, "next-date", None);
        assert_eq!(active_date(&window), expected);
        assert_eq!(active_date_notifications.get(), 1);
        assert_eq!(midnight(&month_view.property::<glib::DateTime>("active-date")), expected);
        assert_eq!(midnight(&date_chooser.property::<glib::DateTime>("active-date")), expected);

        let expected = midnight(&month_view.previous_date());
        activate(&window, "previous-date", None);
        assert_eq!(active_date(&window), expected);

        window.set_property("active-view", GcalWindowView::Week);
        let expected = midnight(&week_view.next_date());
        activate(&window, "next-date", None);
        assert_eq!(active_date(&window), expected);
        assert_eq!(midnight(&week_view.property::<glib::DateTime>("active-date")), expected);

        // The hardware back button
        let expected = midnight(&week_view.previous_date());
        let back_button = controller::<gtk::GestureClick>(&window, |gesture| gesture.button() == 8);
        back_button.emit_by_name::<()>("pressed", &[&1i32, &0.0f64, &0.0f64]);
        assert_eq!(active_date(&window), expected);

        // A view changing its date moves the window
        date_chooser.set_property("active-date", local(2024, 2, 29, 0, 0));
        assert_eq!(active_date(&window), "2024-02-29 00:00:00");
        assert!(window.is_action_enabled("today"));

        // Today
        let now = glib::DateTime::now_local().unwrap();
        activate(&window, "today", None);
        assert_eq!(active_date(&window), midnight(&now));
        assert!(!window.is_action_enabled("today"));

        let notifications = active_date_notifications.get();
        activate(&window, "today", None);
        assert_eq!(active_date_notifications.get(), notifications);

        window.destroy();
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn calendar_management_dialog() {
        if !init() {
            return;
        }

        let app = registered_application();
        let window = GcalWindow::new_with_date(&app, &local(2025, 3, 14, 10, 30));

        assert!(window.visible_dialog().is_none());
        activate(&window, "show-calendars", None);

        let dialog = window.visible_dialog().expect("a dialog");
        assert!(dialog.is::<GcalCalendarManagementDialog>());
        dialog.force_close();
        assert!(window.visible_dialog().is_none());

        window.destroy();
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn import_files_and_drop() {
        if !init() {
            return;
        }

        let app = registered_application();
        let window = GcalWindow::new_with_date(&app, &local(2025, 3, 14, 10, 30));

        let dir = TempDir::new();
        let ics = dir.file("calendar.ics", CALENDAR_ICS);
        let text = dir.file("notes.txt", "Not a calendar\n");

        // Files from the command line are not filtered
        window.import_files(&[ics.clone()]);
        let dialog = window.visible_dialog().expect("the import dialog");
        assert!(dialog.is::<GcalImportDialog>());
        dialog.force_close();
        assert!(iterate_until(|| window.visible_dialog().is_none()));

        // A drop accepts only files from other applications
        let drop_target = controller::<gtk::DropTarget>(&find::<adw::OverlaySplitView>(&window), |_| true);
        assert_eq!(drop_target.types().as_slice(), &[gdk::FileList::static_type()]);

        let drop = |files: &[gio::File]| {
            let file_list = gdk::FileList::from_array(files).to_value();
            // The "drop" argument is a G_TYPE_VALUE boxing the dropped value
            let mut value;
            // SAFETY: G_TYPE_VALUE boxes a copy of `file_list`
            unsafe {
                value = glib::Value::from_type(glib::translate::from_glib(glib::gobject_ffi::g_value_get_type()));
                glib::gobject_ffi::g_value_set_boxed(
                    value.to_glib_none_mut().0,
                    file_list.to_glib_none().0 as glib::ffi::gconstpointer,
                );
            }
            assert!(drop_target.emit_by_name::<bool>("drop", &[&value, &0.0f64, &0.0f64]));
        };

        // Only invalid files: a toast on the window, no dialog
        drop(&[text.clone()]);
        assert!(iterate_until(|| find_all::<gtk::Label>(&window)
            .iter()
            .any(|label| label.label() == "Could not import “notes.txt”: Not an ICS file")));
        assert!(window.visible_dialog().is_none());

        // ICS files open the import dialog, which shows the error toast
        drop(&[ics.clone(), text.clone(), text.clone()]);
        assert!(iterate_until(|| window.visible_dialog().is_some()));
        let dialog = window.visible_dialog().unwrap();
        assert!(dialog.is::<GcalImportDialog>());
        assert!(iterate_until(|| find_all::<gtk::Label>(&dialog)
            .iter()
            .any(|label| label.label() == "Could not import some files: Not ICS files")));
        dialog.force_close();
        assert!(iterate_until(|| window.visible_dialog().is_none()));

        window.destroy();
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn quick_add_popover() {
        if !init() {
            return;
        }

        let app = registered_application();
        app.context().settings().set_string("active-view", "month").unwrap();

        app.context().settings().set_boolean("window-maximized", false).unwrap();

        // Popovers only show in a mapped window
        let window = GcalWindow::new_with_date(&app, &local(2025, 3, 14, 10, 30));
        window.present();
        let month_view = find::<GcalMonthView>(&window);
        let quick_add_popover = find::<GcalQuickAddPopover>(&window);
        let new_event_mode_notifications = count_notify(&window, "new-event-mode");

        // A view asks for a new event in a range
        let range = GcalRange::new(&local(2025, 3, 20, 0, 0), &local(2025, 3, 21, 0, 0), GcalRangeType::DateOnly).unwrap();
        month_view.create_event(&range, 10.0, 20.0);

        assert!(window.property::<bool>("new-event-mode"));
        assert!(new_event_mode_notifications.get() > 0);
        assert!(quick_add_popover.is_visible());
        assert_eq!(quick_add_popover.range().map(|range| range.start()), Some(range.start()));
        let (has_position, pointing_to) = quick_add_popover.pointing_to();
        assert!(has_position);
        assert_eq!((pointing_to.width(), pointing_to.height()), (1, 1));

        // Leaving new-event mode hides it
        window.set_property("new-event-mode", false);
        assert!(!quick_add_popover.is_visible());

        // Closing the popover leaves new-event mode
        month_view.create_event(&range, 10.0, 20.0);
        assert!(window.property::<bool>("new-event-mode"));
        quick_add_popover.popdown();
        assert!(iterate_until(|| !window.property::<bool>("new-event-mode")));

        // win.new-event opens the editor with a new event on the active day
        assert!(window.visible_dialog().is_none());
        activate(&window, "new-event", None);
        let editor = window.visible_dialog().and_downcast::<GcalEventEditorDialog>().expect("the event editor");
        assert_eq!(editor.event().map(|event| event.date_start().format("%F").unwrap().to_string()).as_deref(), Some("2025-03-14"));
        editor.force_close();
        assert!(iterate_until(|| window.visible_dialog().is_none()));

        window.destroy();
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn event_editor() {
        if !init() {
            return;
        }

        let app = registered_application();
        app.context().settings().set_string("active-view", "month").unwrap();

        let window = GcalWindow::new_with_date(&app, &local(2025, 3, 14, 10, 30));
        let month_view = find::<GcalMonthView>(&window);
        let quick_add_popover = find::<GcalQuickAddPopover>(&window);
        let calendar = GcalStubCalendar::new().unwrap();
        let event = event_from_ics(Some(&calendar), STUB_EVENT);

        // The quick add popover's "edit-event" opens the editor
        quick_add_popover.emit_by_name::<()>("edit-event", &[&event]);
        let editor = window.visible_dialog().and_downcast::<GcalEventEditorDialog>().expect("the event editor");
        assert_eq!(editor.event().map(|event| event.summary().to_string()).as_deref(), Some("Stub event"));
        editor.force_close();
        assert!(iterate_until(|| window.visible_dialog().is_none()));

        // An activated event shows its preview, whose edit button opens the editor. The preview
        // popover needs a mapped parent; the month view's event widgets are not available here.
        let event_widget = GcalEventWidget::new(&event);
        let event_window = gtk::Window::builder().child(&event_widget).build();
        event_window.present();
        month_view.event_activated(&event_widget);
        let preview = find::<GcalEventPopover>(&event_widget);
        preview.emit_by_name::<()>("edit", &[]);
        let editor = window.visible_dialog().and_downcast::<GcalEventEditorDialog>().expect("the event editor");
        assert_eq!(editor.event().map(|event| event.summary().to_string()).as_deref(), Some("Stub event"));

        // Removing shows an undo toast; undoing keeps the event (removing a stub calendar's
        // event would panic, as it has no client)
        let has_label = |text: &str| find_all::<gtk::Label>(&window).iter().any(|label| label.label() == text);
        editor.emit_by_name::<()>("remove-event", &[&event, &GcalRecurrenceModType::ThisOnly]);
        assert!(iterate_until(|| has_label("Event deleted")));
        // The toast's button activates win.undo-delete-event, then dismisses the toast
        let undo_button = find_all::<gtk::Button>(&window)
            .into_iter()
            .find(|button| button.label().as_deref() == Some("_Undo"))
            .expect("the toast's undo button");
        assert_eq!(undo_button.action_name().as_deref(), Some("win.undo-delete-event"));
        undo_button.emit_clicked();
        editor.force_close();
        assert!(iterate_until(|| window.visible_dialog().is_none()));

        // A second removal before the toast goes away removes the first event; events without
        // a calendar are skipped by the manager
        let first = event_from_ics(None, STUB_EVENT);
        let second = event_from_ics(None, &STUB_EVENT.replace("example@uid", "second@uid"));
        editor.emit_by_name::<()>("remove-event", &[&first, &GcalRecurrenceModType::All]);
        editor.emit_by_name::<()>("remove-event", &[&second, &GcalRecurrenceModType::ThisOnly]);
        assert!(iterate_until(|| has_label("Another event deleted")));

        // Destroying the window removes the pending event
        event_window.destroy();
        window.destroy();
    }

    /// This bus has no evolution-data-server: the window says so, and adding things does nothing.
    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn without_evolution_data_server() {
        if !init() {
            return;
        }

        let app = registered_application();
        app.context().settings().set_string("active-view", "month").unwrap();
        app.context().settings().set_boolean("window-maximized", false).unwrap();
        let window = GcalWindow::new_with_date(&app, &local(2025, 3, 14, 10, 30));
        window.present();
        let manager = app.context().manager();
        let click = |widget: &gtk::Widget, label: &str| {
            let buttons = find_all::<gtk::Button>(widget);
            let button = buttons.iter().find(|button| button.label().as_deref() == Some(label)).expect(label);
            assert!(button.is_sensitive(), "{label}");
            button.emit_clicked();
        };

        // A new event in the editor
        activate(&window, "new-event", None);
        let editor = window.visible_dialog().expect("the event editor");
        find::<adw::EntryRow>(&editor).set_text("Lost");
        click(editor.upcast_ref(), "_Save");
        assert!(iterate_until(|| window.visible_dialog().is_none()));

        // A new event in the quick add popover
        let range = GcalRange::new(&local(2025, 3, 20, 0, 0), &local(2025, 3, 21, 0, 0), GcalRangeType::DateOnly).unwrap();
        find::<GcalMonthView>(&window).create_event(&range, 10.0, 20.0);
        let popover = find::<GcalQuickAddPopover>(&window);
        find::<adw::EntryRow>(&popover).set_text("Lost");
        click(popover.upcast_ref(), "_Save Event");
        assert!(iterate_until(|| !popover.is_visible()));

        // A new local calendar
        activate(&window, "show-calendars", None);
        let dialog = window.visible_dialog().expect("the calendars dialog");
        let navigation_view = find::<adw::NavigationView>(&dialog);
        navigation_view.push_by_tag("new-local-calendar");
        let page = navigation_view.visible_page().expect("the new calendar page");
        find::<adw::EntryRow>(&page).set_text("Lost");
        click(page.upcast_ref(), "Add Calendar");
        assert_eq!(manager.calendars().len(), 0);
        dialog.force_close();
        assert!(iterate_until(|| window.visible_dialog().is_none()));

        assert!(find::<adw::Banner>(&window).is_revealed());

        window.destroy();
    }

    #[gtk::test]
    #[ignore = "runs on a private D-Bus session bus through private_session_bus"]
    fn breakpoints() {
        if !init() {
            return;
        }

        let app = registered_application();
        let settings = app.context().settings();
        settings.set_string("active-view", "week").unwrap();
        settings.set_boolean("window-maximized", false).unwrap();

        // Each window is resized once: the compositor may delay or drop a second resize
        let present = |width: i32| {
            settings.set("window-size", (width, 700)).unwrap();
            let window = GcalWindow::new_with_date(&app, &local(2025, 3, 14, 10, 30));
            window.present();
            assert!(iterate_until(|| window.width() == width));
            window
        };
        let resize = |window: &GcalWindow, width: i32| {
            window.set_default_size(width, 800);
            assert!(iterate_until(|| window.width() == width), "resized to {width}, got {}", window.width());
        };
        let title_active = |window: &GcalWindow| find::<GcalCalendarNavigationButton>(window).property::<bool>("active");
        // The sidebar changes once AdwBreakpointBin maps the split view again, a frame later, and
        // the compositor may hold back frames of the test window for seconds
        let next_frames = |done: &dyn Fn() -> bool| (0..3).any(|_| iterate_until(done));

        // Narrow: only the agenda is left, and the window switches to it, without the sidebar
        let window = present(500);
        let views_stack = find::<adw::ViewStack>(&window);
        let split_view = find::<adw::OverlaySplitView>(&window);
        assert!(iterate_until(|| window.current_breakpoint().is_some()
            && window.property::<GcalWindowView>("active-view") == GcalWindowView::Agenda));
        assert_eq!(views_stack.visible_child_name().as_deref(), Some("agenda"));
        assert_eq!(settings.string("active-view"), "agenda");
        assert!(split_view.is_collapsed() && !split_view.shows_sidebar());
        assert!(!find::<GcalCalendarNavigationButton>(&window).is_visible());

        // Wide again: back to a month or week, with the sidebar
        window.set_default_size(1300, 800);
        assert!(iterate_until(|| window.current_breakpoint().is_none()
            && window.property::<GcalWindowView>("active-view") != GcalWindowView::Agenda));
        assert_ne!(views_stack.visible_child_name().as_deref(), Some("agenda"));
        assert!(next_frames(&|| !split_view.is_collapsed() && split_view.shows_sidebar() && !title_active(&window)));

        window.destroy();

        // Unmapping saves the geometry
        assert_eq!(settings.get::<(i32, i32)>("window-size"), (1300, 800));
        assert!(!settings.boolean("window-maximized"));

        // Back from the narrow layout the sidebar stays hidden, and the title offers the date chooser
        let window = present(500);
        resize(&window, 900);
        let split_view = find::<adw::OverlaySplitView>(&window);
        assert!(split_view.is_collapsed() && !split_view.shows_sidebar() && title_active(&window));
        window.destroy();

        // Collapsed below 1200sp; an overlay sidebar opened by hand closes in the narrow layout
        let window = present(1100);
        let split_view = find::<adw::OverlaySplitView>(&window);
        assert!(split_view.is_collapsed() && !split_view.shows_sidebar());
        split_view.set_show_sidebar(true);
        resize(&window, 500);
        assert!(next_frames(&|| !split_view.shows_sidebar()));
        window.destroy();
    }
}

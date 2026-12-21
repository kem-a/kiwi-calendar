// Widget tests for the fourth GUI batch (event editor part A): date-time chooser, time zone
// dialog and row, notes row, and the notes, summary and schedule sections. The unit tests of
// gcal-event-schedule.c and gcal-schedule-section.c are `#[cfg(test)]` tests in their modules.
//
// Tests that reach a module that is still a stub are ignored with the module named. The
// sections' templates bind `template.dialog as <$GcalEventEditorDialog>.writable`, so they
// cannot even be built before GcalEventEditorSection has "dialog" and GcalEventEditorDialog
// has "writable". The date-time chooser holds a GcalDateChooserRow, whose GcalDateChooser reads
// the application's context.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::subclass::prelude::*;

use common::stub_calendar::GcalStubCalendar;
use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::core::recurrence::{GcalRecurrenceFrequency, GcalRecurrenceLimitType};
use kiwi_calendar::enums::GcalTimeFormat;
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::gui::event_editor::date_chooser_row::GcalDateChooserRow;
use kiwi_calendar::gui::event_editor::date_time_chooser::GcalDateTimeChooser;
use kiwi_calendar::gui::event_editor::event_editor_section::GcalEventEditorSectionExt;
use kiwi_calendar::gui::event_editor::notes_row::GcalNotesRow;
use kiwi_calendar::gui::event_editor::notes_section::GcalNotesSection;
use kiwi_calendar::gui::event_editor::schedule_section::GcalScheduleSection;
use kiwi_calendar::gui::event_editor::summary_section::GcalSummarySection;
use kiwi_calendar::gui::event_editor::time_zone_dialog::GcalTimeZoneDialog;
use kiwi_calendar::gui::event_editor::time_zone_dialog_row::GcalTimeZoneDialogRow;
use kiwi_calendar::gui::gizmo::GcalGizmo;

fn init() {
    kiwi_calendar::testing::init_gtk();
    glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL);
}

/// Counts "notify::<name>" emissions.
fn count_notify(object: &impl IsA<glib::Object>, name: &str) -> Rc<Cell<u32>> {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    object.connect_notify_local(Some(name), move |_, _| c.set(c.get() + 1));
    count
}

/// Iterates the default main context until `done` or about two seconds pass.
fn iterate_until(done: impl Fn() -> bool) -> bool {
    let main_context = glib::MainContext::default();
    for _ in 0..400 {
        while main_context.iteration(false) {}
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

/// Every descendant of type `T`, depth first (popovers are children of their buttons).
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

fn create_event(ics: &str) -> GcalEvent {
    let component = eds::ECalComponent::new_from_string(ics).expect("valid iCalendar string");
    let calendar = GcalStubCalendar::new().unwrap();
    GcalEvent::new(Some(&calendar), &component).unwrap()
}

fn utc(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> glib::DateTime {
    glib::DateTime::from_utc(year, month, day, hour, minute, 0.0).unwrap()
}

const TIMED_EVENT: &str = "BEGIN:VEVENT\n\
                           SUMMARY:Stub event\n\
                           LOCATION:Somewhere\n\
                           DESCRIPTION:First line\\nSecond line\n\
                           UID:example@uid\n\
                           DTSTAMP:19970114T170000Z\n\
                           DTSTART:20250303T100000Z\n\
                           DTEND:20250303T113000Z\n\
                           END:VEVENT\n";

const ALL_DAY_EVENT: &str = "BEGIN:VEVENT\n\
                             SUMMARY:Stub all day\n\
                             UID:example@uid\n\
                             DTSTART;VALUE=DATE:20231108\n\
                             DTEND;VALUE=DATE:20231109\n\
                             END:VEVENT\n";

/// Stands in for GcalEventEditorDialog: GcalEventEditorSection only needs a widget with an
/// "event" property (the "writable" lookup in the templates then evaluates to nothing).
mod test_dialog {
    use super::*;

    mod imp {
        use super::*;

        #[derive(Default, glib::Properties)]
        #[properties(wrapper_type = super::TestDialog)]
        pub struct TestDialog {
            #[property(get, set, nullable)]
            event: RefCell<Option<GcalEvent>>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for TestDialog {
            const NAME: &'static str = "GcalTestG4Dialog";
            type Type = super::TestDialog;
            type ParentType = gtk::Widget;
        }

        #[glib::derived_properties]
        impl ObjectImpl for TestDialog {}
        impl WidgetImpl for TestDialog {}
    }

    glib::wrapper! {
        pub struct TestDialog(ObjectSubclass<imp::TestDialog>)
            @extends gtk::Widget,
            @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
    }

    impl TestDialog {
        pub fn new() -> TestDialog {
            glib::Object::new()
        }
    }
}

use test_dialog::TestDialog;

/// Runs `f` with a default GcalApplication, on a fresh main context (see docs/PORTING.md).
fn with_application(f: impl FnOnce()) {
    glib::MainContext::new()
        .with_thread_default(|| {
            let app = GcalApplication::new();
            app.set_default();
            f();
        })
        .unwrap();
}

/*
 * gcal-time-zone-dialog-row.c
 */

fn tokyo_city() -> gweather::Location {
    let world = gweather::Location::world().expect("the GWeather locations database");
    let city = world.find_nearest_city(35.68, 139.69);
    assert_eq!(city.level(), gweather::LocationLevel::City);
    city
}

#[gtk::test]
fn time_zone_dialog_row() {
    init();

    let location = tokyo_city();
    let row = GcalTimeZoneDialogRow::new(&location);

    assert_eq!(row.location(), location);
    assert!(row.is_activatable());
    assert!(row.has_css_class("property"));
}

/*
 * gcal-time-zone-dialog.c
 */

fn dialog_rows(listbox: &gtk::ListBox) -> Vec<GcalTimeZoneDialogRow> {
    let mut rows = Vec::new();
    let mut i = 0;
    while let Some(row) = listbox.row_at_index(i) {
        rows.push(row.downcast::<GcalTimeZoneDialogRow>().unwrap());
        i += 1;
    }
    rows
}

/// The search entry, the stack and the results list of `dialog`. An AdwDialog that is not
/// presented keeps its child outside its widget tree, so search from the child.
fn dialog_parts(dialog: &GcalTimeZoneDialog) -> (gtk::SearchEntry, gtk::Stack, gtk::ListBox) {
    let content = dialog.child().unwrap();
    // The preferences group has its own list box; the results list is the one set to expand.
    let listbox = find_all::<gtk::ListBox>(&content)
        .into_iter()
        .find(|listbox| listbox.is_hexpand_set())
        .unwrap();
    (find::<gtk::SearchEntry>(&content), find::<gtk::Stack>(&content), listbox)
}

fn search(entry: &gtk::SearchEntry, text: &str) {
    entry.set_text(text);
    // GtkSearchEntry delays "search-changed"; emit it right away.
    entry.emit_by_name::<()>("search-changed", &[]);
}

#[gtk::test]
fn time_zone_dialog_search_filtering() {
    init();

    // In winter Tokyo is UTC+9 and Berlin UTC+1.
    let dialog = GcalTimeZoneDialog::new(&utc(2025, 1, 15, 12, 0));
    assert_eq!(dialog.time_zone(), None);
    assert_eq!(dialog.title(), "Select Timezone");

    let (entry, stack, listbox) = dialog_parts(&dialog);
    let is_empty_page = |stack: &gtk::Stack| stack.visible_child().unwrap().is::<adw::StatusPage>();

    assert!(is_empty_page(&stack));

    // A city found by name, case-insensitively, with its country and UTC offset
    let tokyo = tokyo_city();
    let tokyo_name = tokyo.name().unwrap();
    search(&entry, &tokyo_name.to_uppercase());

    assert!(!is_empty_page(&stack));
    let rows = dialog_rows(&listbox);
    assert!(!rows.is_empty() && rows.len() <= 12);

    let search_folded = glib::casefold(glib::normalize(&tokyo_name, glib::NormalizeMode::All));
    for row in &rows {
        let location = row.location();
        assert!(location.timezone().is_some());
        let matches = |name: Option<glib::GString>| {
            name.is_some_and(|n| glib::casefold(glib::normalize(&n, glib::NormalizeMode::All)).contains(search_folded.as_str()))
        };
        assert!(matches(location.name()) || matches(location.country_name()));
    }

    let tokyo_row = rows.iter().find(|row| row.location().equal(&tokyo)).expect("Tokyo is listed");
    assert_eq!(tokyo_row.title(), "UTC+9");
    let expected_subtitle = format!("{}, {}", tokyo_name, tokyo.country_name().unwrap());
    assert_eq!(tokyo_row.subtitle().as_deref(), Some(expected_subtitle.as_str()));

    // Results are capped at 12
    search(&entry, "a");
    assert_eq!(dialog_rows(&listbox).len(), 12);
    assert!(!is_empty_page(&stack));

    // Nothing found
    search(&entry, "zzqqxxjj");
    assert!(dialog_rows(&listbox).is_empty());
    assert!(is_empty_page(&stack));

    // Empty search
    search(&entry, "berlin");
    assert!(!dialog_rows(&listbox).is_empty());
    search(&entry, "");
    assert!(dialog_rows(&listbox).is_empty());
    assert!(is_empty_page(&stack));
}

#[gtk::test]
fn time_zone_dialog_select_row() {
    init();

    let dialog = GcalTimeZoneDialog::new(&utc(2025, 1, 15, 12, 0));
    let selected = Rc::new(RefCell::new(None));
    let s = selected.clone();
    dialog.connect_timezone_selected(move |dialog| {
        s.replace(dialog.time_zone());
    });
    let closed = Rc::new(Cell::new(false));
    let c = closed.clone();
    dialog.connect_closed(move |_| c.set(true));

    dialog.present(None::<&gtk::Widget>);

    let (entry, _, listbox) = dialog_parts(&dialog);

    let tokyo = tokyo_city();
    search(&entry, &tokyo.name().unwrap());
    let row = dialog_rows(&listbox)
        .into_iter()
        .find(|row| row.location().equal(&tokyo))
        .unwrap();

    listbox.emit_by_name::<()>("row-activated", &[row.upcast_ref::<gtk::ListBoxRow>()]);

    let time_zone = dialog.time_zone().expect("a zone was selected");
    assert_eq!(time_zone.identifier(), tokyo.timezone().unwrap().identifier());
    assert_eq!(selected.borrow().as_ref().map(|tz| tz.identifier()), Some(time_zone.identifier()));

    assert!(iterate_until(|| closed.get()));
}

#[gtk::test]
fn time_zone_dialog_stop_search_closes() {
    init();

    let dialog = GcalTimeZoneDialog::new(&utc(2025, 1, 15, 12, 0));
    let closed = Rc::new(Cell::new(false));
    let c = closed.clone();
    dialog.connect_closed(move |_| c.set(true));

    dialog.present(None::<&gtk::Widget>);

    let (entry, _, _) = dialog_parts(&dialog);
    entry.emit_by_name::<()>("stop-search", &[]);

    assert!(iterate_until(|| closed.get()));
    assert_eq!(dialog.time_zone(), None);
}

/*
 * gcal-notes-row.c
 */

#[gtk::test]
fn notes_row_text_and_editable() {
    init();

    let row = GcalNotesRow::new();
    let text_view = find::<gtk::TextView>(&row);
    let text_notify = count_notify(&row, "text");
    let editable_notify = count_notify(&row, "editable");

    assert_eq!(row.text(), "");
    assert!(!row.editable());
    assert!(!text_view.is_editable());
    // GTK's default until the first update, as in C
    assert!(text_view.is_cursor_visible());

    // The buffer's "notify::text" and set_text() itself both notify, as in C.
    row.set_text("First line\nSecond line");
    assert_eq!(row.text(), "First line\nSecond line");
    assert_eq!(row.property::<String>("text"), "First line\nSecond line");
    assert_eq!(text_notify.get(), 2);
    assert!(text_view.is_cursor_visible());

    // Same text: nothing happens
    row.set_text("First line\nSecond line");
    assert_eq!(text_notify.get(), 2);

    // Typing notifies once, through the buffer
    text_view.buffer().insert_at_cursor("!");
    assert_eq!(text_notify.get(), 3);
    assert_eq!(row.text(), "First line\nSecond line!");

    // Editable is bound to the text view
    row.set_editable(true);
    row.set_editable(true);
    assert!(row.editable());
    assert!(text_view.is_editable());
    assert_eq!(editable_notify.get(), 1);

    row.set_property("editable", false);
    assert!(!text_view.is_editable());
    assert_eq!(editable_notify.get(), 2);

    // No text and not editable: no cursor
    row.set_property("text", "");
    assert_eq!(row.text(), "");
    assert!(!text_view.is_cursor_visible());
    row.set_editable(true);
    assert!(text_view.is_cursor_visible());

    // NULL becomes the empty text (C hands NULL to gtk_text_buffer_set_text())
    row.set_text("x");
    row.set_property("text", None::<&str>);
    assert_eq!(row.text(), "");

    // The titles follow the row title
    row.set_title("Notes");
    let labels = find_all::<gtk::Label>(&row);
    assert_eq!(labels.len(), 2);
    assert!(labels.iter().all(|label| label.label() == "Notes"));
}

#[gtk::test]
fn notes_row_layout_focus_and_press() {
    init();

    let row = GcalNotesRow::new();
    row.set_title("Notes");
    row.set_editable(true);
    row.set_text("Some notes");

    let list = gtk::ListBox::new();
    list.append(&row);
    let window = gtk::Window::new();
    window.set_default_size(400, 200);
    window.set_child(Some(&list));
    window.present();

    assert!(iterate_until(|| row.is_mapped() && row.width() > 0));

    let text_view = find::<gtk::TextView>(&row);
    let edit_icon = find::<gtk::Image>(&row);
    let gizmo = find::<GcalGizmo>(&row);

    // The gizmo's measure, allocate and snapshot functions ran
    assert!(gizmo.width() > 0);
    assert!(text_view.width() > 0);
    let snapshot = gtk::Snapshot::new();
    WidgetImpl::snapshot(gizmo.imp(), &snapshot);
    assert!(snapshot.to_node().is_some());

    // Focus goes to the text view
    assert!(row.grab_focus());
    assert_eq!(gtk::prelude::RootExt::focus(&window).as_ref(), Some(text_view.upcast_ref::<gtk::Widget>()));
    gtk::prelude::RootExt::set_focus(&window, None::<&gtk::Widget>);

    // Pressing the row focuses the text view
    let gesture = row
        .observe_controllers()
        .iter::<glib::Object>()
        .filter_map(Result::ok)
        .find_map(|controller| controller.downcast::<gtk::GestureClick>().ok())
        .expect("the row's click gesture");
    gesture.emit_by_name::<()>("pressed", &[&1i32, &0.0f64, &0.0f64]);
    assert_eq!(gtk::prelude::RootExt::focus(&window).as_ref(), Some(text_view.upcast_ref::<gtk::Widget>()));

    // Focus state: the "focused" style and the hidden edit icon while editable
    row.set_state_flags(gtk::StateFlags::FOCUS_WITHIN, false);
    assert!(row.has_css_class("focused"));
    assert!(!edit_icon.is_child_visible());

    row.unset_state_flags(gtk::StateFlags::FOCUS_WITHIN | gtk::StateFlags::FOCUSED | gtk::StateFlags::FOCUS_VISIBLE);
    assert!(!row.has_css_class("focused"));
    assert!(edit_icon.is_child_visible());

    // Not editable: the icon stays visible even when focused
    row.set_editable(false);
    row.set_state_flags(gtk::StateFlags::FOCUS_WITHIN, false);
    assert!(edit_icon.is_child_visible());

    // Snapshot with the edit icon visible pushes the radial mask
    let snapshot = gtk::Snapshot::new();
    WidgetImpl::snapshot(gizmo.imp(), &snapshot);
    assert!(snapshot.to_node().is_some());

    window.destroy();
}

/*
 * gcal-date-time-chooser.c
 */

/// The time row: the chooser's AdwEntryRow that is not the date row.
fn time_row(chooser: &GcalDateTimeChooser) -> adw::EntryRow {
    find_all::<adw::EntryRow>(chooser)
        .into_iter()
        .find(|row| !row.is::<GcalDateChooserRow>())
        .unwrap()
}

#[gtk::test]
fn date_time_chooser_labels_format_and_editable() {
    init();

    with_application(|| {
        let chooser = GcalDateTimeChooser::new();

        // Template defaults
        assert_eq!(chooser.date_label(), "Date");
        assert_eq!(chooser.time_label(), "Time");

        chooser.set_date_label("Start Date");
        assert_eq!(chooser.date_label(), "Start Date");
        assert_eq!(chooser.property::<String>("date-label"), "Start Date");
        chooser.set_property("time-label", "Start Time");
        assert_eq!(chooser.time_label(), "Start Time");
        assert_eq!(find::<GcalDateChooserRow>(&chooser).title(), "Start Date");
        assert_eq!(time_row(&chooser).title(), "Start Time");

        // Starts at the current local time
        let now = glib::DateTime::now_local().unwrap();
        let date_time = chooser.date_time();
        assert!(now.difference(&date_time).as_seconds().abs() < 60);
        assert_eq!(chooser.property::<glib::DateTime>("date-time"), date_time);

        let date = chooser.date();
        assert_eq!(
            (date.year(), date.month(), date.day_of_month()),
            (date_time.year(), date_time.month(), date_time.day_of_month())
        );
        assert_eq!((date.hour(), date.minute(), date.seconds()), (0, 0, 0.0));
        assert_eq!(date.utc_offset().as_seconds(), 0);

        // Editable is bound to both rows and the time button
        let menu_button = find::<gtk::MenuButton>(&chooser);
        assert!(!chooser.property::<bool>("editable"));
        assert!(!time_row(&chooser).is_editable());
        assert!(!menu_button.is_sensitive());
        chooser.set_property("editable", true);
        assert!(time_row(&chooser).is_editable());
        assert!(find::<GcalDateChooserRow>(&chooser).is_editable());
        assert!(menu_button.is_sensitive());

        // Time formats
        let period = find::<adw::ToggleGroup>(&chooser);
        let spin_buttons = find_all::<gtk::SpinButton>(&chooser);
        assert_eq!(spin_buttons.len(), 2);
        let hour_adjustment = spin_buttons[0].adjustment();

        chooser.set_time_format(GcalTimeFormat::Format24h);
        assert_eq!(time_row(&chooser).text(), date_time.format("%R").unwrap());
        assert!(!period.get_visible());
        assert_eq!((hour_adjustment.lower(), hour_adjustment.upper()), (0.0, 23.0));

        chooser.set_time_format(GcalTimeFormat::Format12h);
        assert_eq!(time_row(&chooser).text(), date_time.format("%I:%M %p").unwrap());
        assert!(period.get_visible());
        assert_eq!((hour_adjustment.lower(), hour_adjustment.upper()), (1.0, 12.0));

        // The spin buttons show two digits (changing their value needs set_date_time())
        let minute_spin = &spin_buttons[1];
        assert!(minute_spin.emit_by_name::<bool>("output", &[]));
        assert_eq!(minute_spin.text(), format!("{:02}", minute_spin.adjustment().value() as i32));
        assert_eq!(minute_spin.text().len(), 2);
    });
}

#[gtk::test]
fn date_time_chooser_set_date_time() {
    init();

    with_application(|| {
        let chooser = GcalDateTimeChooser::new();
        chooser.set_time_format(GcalTimeFormat::Format24h);
        let notify = count_notify(&chooser, "date-time");

        let tokyo = glib::TimeZone::from_identifier(Some("Asia/Tokyo")).unwrap();
        let date_time = glib::DateTime::new(&tokyo, 2025, 3, 3, 14, 30, 0.0).unwrap();
        chooser.set_date_time(&date_time);

        assert_eq!(chooser.date_time(), date_time);
        assert_eq!(notify.get(), 1);
        // Another zone than the local one shows its offset
        if glib::TimeZone::local().identifier() != "Asia/Tokyo" {
            assert_eq!(time_row(&chooser).text(), "14:30 (UTC+9)");
        }
        let button_content = find::<adw::ButtonContent>(&chooser);
        assert_eq!(button_content.label(), "Asia/Tokyo (UTC+9)");
        let date_row = find::<GcalDateChooserRow>(&chooser);
        assert_eq!(date_row.date().day_of_month(), 3);

        // The spinners follow
        let spin_buttons = find_all::<gtk::SpinButton>(&chooser);
        assert_eq!(spin_buttons[0].adjustment().value(), 14.0);
        assert_eq!(spin_buttons[1].adjustment().value(), 30.0);
        assert_eq!(find::<adw::ToggleGroup>(&chooser).active_name().as_deref(), Some("pm"));

        // UTC is shown as such
        chooser.set_date_time(&utc(2025, 3, 3, 9, 0));
        assert_eq!(button_content.label(), "UTC");

        // set_date() keeps the time and zone
        chooser.set_date_time(&date_time);
        chooser.set_date(&utc(2025, 12, 24, 23, 59));
        let changed = chooser.date_time();
        assert_eq!((changed.year(), changed.month(), changed.day_of_month()), (2025, 12, 24));
        assert_eq!((changed.hour(), changed.minute()), (14, 30));
        assert_eq!(changed.timezone().identifier(), "Asia/Tokyo");
        assert_eq!(chooser.date(), utc(2025, 12, 24, 0, 0));

        // A new date in the date row keeps the time
        date_row.set_date(&utc(2026, 1, 2, 0, 0));
        let changed = chooser.date_time();
        assert_eq!((changed.year(), changed.month(), changed.day_of_month()), (2026, 1, 2));
        assert_eq!((changed.hour(), changed.minute()), (14, 30));
    });
}

/// Validates the time entry, as losing focus does.
fn validate_time_entry(chooser: &GcalDateTimeChooser, text: &str) {
    let row = time_row(chooser);
    row.set_text(text);
    let focus_controller = row
        .observe_controllers()
        .iter::<glib::Object>()
        .filter_map(Result::ok)
        .find_map(|controller| controller.downcast::<gtk::EventControllerFocus>().ok())
        .expect("the time row's focus controller");
    focus_controller.notify("contains-focus");
}

#[gtk::test]
fn date_time_chooser_time_entry() {
    init();

    with_application(|| {
        let local = glib::TimeZone::local();
        let chooser = GcalDateTimeChooser::new();
        chooser.set_date_time(&glib::DateTime::new(&local, 2025, 3, 3, 10, 0, 0.0).unwrap());

        // 24h
        chooser.set_time_format(GcalTimeFormat::Format24h);
        validate_time_entry(&chooser, "14.45");
        assert_eq!((chooser.date_time().hour(), chooser.date_time().minute()), (14, 45));
        assert_eq!(time_row(&chooser).text(), "14:45");

        validate_time_entry(&chooser, "7");
        assert_eq!((chooser.date_time().hour(), chooser.date_time().minute()), (7, 0));
        assert_eq!(time_row(&chooser).text(), "07:00");

        // Out of range or not a time: the entry is reset to the last time
        validate_time_entry(&chooser, "25:00");
        assert_eq!(time_row(&chooser).text(), "07:00");
        validate_time_entry(&chooser, "lunch");
        assert_eq!(time_row(&chooser).text(), "07:00");
        assert_eq!(chooser.date_time().hour(), 7);

        // 12h
        chooser.set_time_format(GcalTimeFormat::Format12h);
        validate_time_entry(&chooser, "2:30 pm");
        assert_eq!((chooser.date_time().hour(), chooser.date_time().minute()), (14, 30));
        assert_eq!(time_row(&chooser).text(), "02:30 PM");

        validate_time_entry(&chooser, "12 AM");
        assert_eq!(chooser.date_time().hour(), 0);

        validate_time_entry(&chooser, "14:00");
        assert_eq!(time_row(&chooser).text(), "12:00 AM");

        // An hour above 12 or 0 is rejected: the entry is reset to the last time.
        validate_time_entry(&chooser, "13:15 AM");
        assert_eq!((chooser.date_time().hour(), chooser.date_time().minute()), (0, 0));
        assert_eq!(time_row(&chooser).text(), "12:00 AM");
        validate_time_entry(&chooser, "0:30 PM");
        assert_eq!((chooser.date_time().hour(), chooser.date_time().minute()), (0, 0));
        assert_eq!(time_row(&chooser).text(), "12:00 AM");
    });
}

#[gtk::test]
fn date_time_chooser_time_popover() {
    init();

    with_application(|| {
        let local = glib::TimeZone::local();
        let chooser = GcalDateTimeChooser::new();
        chooser.set_time_format(GcalTimeFormat::Format12h);
        chooser.set_date_time(&glib::DateTime::new(&local, 2025, 3, 3, 0, 20, 0.0).unwrap());

        let spin_buttons = find_all::<gtk::SpinButton>(&chooser);
        let hour_adjustment = spin_buttons[0].adjustment();
        let minute_adjustment = spin_buttons[1].adjustment();
        let period = find::<adw::ToggleGroup>(&chooser);

        // Midnight is 12 AM
        assert_eq!(hour_adjustment.value(), 12.0);
        assert_eq!(period.active_name().as_deref(), Some("am"));

        hour_adjustment.set_value(9.0);
        assert_eq!(chooser.date_time().hour(), 9);
        minute_adjustment.set_value(45.0);
        assert_eq!(chooser.date_time().minute(), 45);

        period.set_active_name(Some("pm"));
        assert_eq!(chooser.date_time().hour(), 21);
        period.set_active_name(Some("am"));
        assert_eq!(chooser.date_time().hour(), 9);

        // Wrapping the hour switches the period
        spin_buttons[0].emit_by_name::<()>("wrapped", &[]);
        assert_eq!(period.active_name().as_deref(), Some("pm"));
        assert_eq!(chooser.date_time().hour(), 21);

        // 24h
        chooser.set_time_format(GcalTimeFormat::Format24h);
        hour_adjustment.set_value(23.0);
        assert_eq!(chooser.date_time().hour(), 23);
    });
}

#[gtk::test]
fn date_time_chooser_time_zone_dialog() {
    init();

    with_application(|| {
        let chooser = GcalDateTimeChooser::new();
        chooser.set_time_format(GcalTimeFormat::Format24h);
        chooser.set_date_time(&utc(2025, 1, 15, 10, 30));

        let window = adw::Window::new();
        window.set_content(Some(&chooser));
        window.present();

        let button = find_all::<gtk::Button>(&chooser)
            .into_iter()
            .find(|button| button.child().is_some_and(|child| child.is::<adw::ButtonContent>()))
            .unwrap();
        button.emit_clicked();

        let dialog = window
            .visible_dialog()
            .and_downcast::<GcalTimeZoneDialog>()
            .expect("the time zone dialog");

        let tokyo = tokyo_city();
        let (entry, _, listbox) = dialog_parts(&dialog);
        search(&entry, &tokyo.name().unwrap());
        let row = dialog_rows(&listbox)
            .into_iter()
            .find(|row| row.location().equal(&tokyo))
            .unwrap();
        listbox.emit_by_name::<()>("row-activated", &[row.upcast_ref::<gtk::ListBoxRow>()]);

        // Same wall-clock time in the new zone
        let date_time = chooser.date_time();
        assert_eq!(date_time.timezone().identifier(), tokyo.timezone().unwrap().identifier());
        assert_eq!((date_time.day_of_month(), date_time.hour(), date_time.minute()), (15, 10, 30));

        window.destroy();
    });
}

/*
 * gcal-notes-section.c
 */

#[gtk::test]
fn notes_section_round_trip() {
    init();

    let section = glib::Object::new::<GcalNotesSection>();
    assert!(section.has_css_class("notes-section"));
    let notes_row = find::<GcalNotesRow>(&section);
    assert_eq!(notes_row.title(), "Notes");

    let dialog = TestDialog::new();
    section.set_dialog(Some(&dialog));
    assert_eq!(section.dialog().as_ref(), Some(dialog.upcast_ref::<gtk::Widget>()));

    let event = create_event(TIMED_EVENT);
    let description_notify = count_notify(&event, "description");
    dialog.set_event(Some(&event));
    assert_eq!(section.event().as_ref(), Some(&event));

    // Loading the event does not write back
    assert_eq!(notes_row.text(), "First line\nSecond line");
    assert_eq!(description_notify.get(), 0);

    // Editing writes the description
    notes_row.set_text("New notes");
    assert_eq!(event.description(), "New notes");

    // No event: empty notes
    dialog.set_event(None::<&GcalEvent>);
    assert_eq!(notes_row.text(), "");
    assert_eq!(event.description(), "New notes");
}

/*
 * gcal-summary-section.c
 */

#[gtk::test]
fn summary_section_round_trip() {
    init();

    let section = glib::Object::new::<GcalSummarySection>();
    let entries = find_all::<adw::EntryRow>(&section);
    let (summary_entry, location_entry) = (&entries[0], &entries[1]);
    assert_eq!(summary_entry.title(), "Title");
    assert_eq!(location_entry.title(), "Location");

    let dialog = TestDialog::new();
    section.set_dialog(Some(&dialog));

    let event = create_event(TIMED_EVENT);
    let summary_notify = count_notify(&event, "summary");
    dialog.set_event(Some(&event));

    assert_eq!(summary_entry.text(), "Stub event");
    assert_eq!(location_entry.text(), "Somewhere");
    assert_eq!(summary_notify.get(), 0);

    // Edits reach the event
    location_entry.set_text("Elsewhere");
    assert_eq!(event.location(), "Elsewhere");
    summary_entry.set_text("Renamed");
    assert_eq!(event.summary(), "Renamed");
    assert!(!summary_entry.has_css_class("error"));

    // An invalid name is flagged
    summary_entry.set_text("   ");
    assert!(summary_entry.has_css_class("error"));
    assert_eq!(event.summary(), "   ");

    // A new event clears the flag
    dialog.set_event(Some(&create_event(ALL_DAY_EVENT)));
    assert!(!summary_entry.has_css_class("error"));
    assert_eq!(summary_entry.text(), "Stub all day");
    assert_eq!(location_entry.text(), "");

    dialog.set_event(None::<&GcalEvent>);
    assert_eq!(summary_entry.text(), "");

    // grab_focus() goes to the summary entry
    let window = gtk::Window::new();
    window.set_child(Some(&section));
    window.present();
    assert!(section.grab_focus());
    assert!(gtk::prelude::RootExt::focus(&window).is_some_and(|focus| focus.is_ancestor(summary_entry)));
    window.destroy();
}

// summary_section_validation needs a started application with manager calendars: it runs as
// eds::t7_summary_section_validation in tests/eds.rs.

/*
 * gcal-schedule-section.c
 */

struct ScheduleWidgets {
    stack: adw::ViewStack,
    start_chooser: GcalDateTimeChooser,
    end_chooser: GcalDateTimeChooser,
    start_date_row: GcalDateChooserRow,
    end_date_row: GcalDateChooserRow,
    until_date_row: GcalDateChooserRow,
    repeat_combo: adw::ComboRow,
    repeat_duration_combo: adw::ComboRow,
    number_of_occurrences_row: adw::SpinRow,
}

fn schedule_widgets(section: &GcalScheduleSection) -> ScheduleWidgets {
    let choosers = find_all::<GcalDateTimeChooser>(section);
    // The choosers' own date rows come after the section's rows in the tree.
    let date_rows: Vec<GcalDateChooserRow> = find_all::<GcalDateChooserRow>(section)
        .into_iter()
        .filter(|row| row.ancestor(GcalDateTimeChooser::static_type()).is_none())
        .collect();
    let combos = find_all::<adw::ComboRow>(section);

    ScheduleWidgets {
        stack: find::<adw::ViewStack>(section),
        start_chooser: choosers[0].clone(),
        end_chooser: choosers[1].clone(),
        start_date_row: date_rows[0].clone(),
        end_date_row: date_rows[1].clone(),
        until_date_row: date_rows[2].clone(),
        repeat_combo: combos[0].clone(),
        repeat_duration_combo: combos[1].clone(),
        number_of_occurrences_row: find::<adw::SpinRow>(section),
    }
}

#[gtk::test]
fn schedule_section_load_and_all_day() {
    init();

    with_application(|| {
        let section = glib::Object::new::<GcalScheduleSection>();
        let w = schedule_widgets(&section);
        let dialog = TestDialog::new();
        section.set_dialog(Some(&dialog));

        let event = create_event(TIMED_EVENT);
        dialog.set_event(Some(&event));

        assert_eq!(w.stack.visible_child_name().as_deref(), Some("time-slot"));
        assert_eq!(w.start_chooser.date_time(), utc(2025, 3, 3, 10, 0));
        assert_eq!(w.end_chooser.date_time(), utc(2025, 3, 3, 11, 30));
        assert_eq!(w.start_chooser.date_label(), "Start Date");
        assert_eq!(w.end_chooser.time_label(), "End Time");
        assert_eq!(w.repeat_combo.selected(), 0);
        assert!(!w.repeat_duration_combo.get_visible());
        assert!(!w.number_of_occurrences_row.get_visible());
        assert!(!w.until_date_row.get_visible());

        // To all-day: midnight to the next midnight; the end row shows the last day
        w.stack.set_visible_child_name("all-day");
        assert!(event.all_day());
        assert_eq!(event.date_start(), utc(2025, 3, 3, 0, 0));
        assert_eq!(event.date_end(), utc(2025, 3, 4, 0, 0));
        assert_eq!(w.end_date_row.date().day_of_month(), 3);

        // Back to a time slot restores the times
        w.stack.set_visible_child_name("time-slot");
        assert!(!event.all_day());
        assert_eq!(event.date_start(), utc(2025, 3, 3, 10, 0));
        assert_eq!(event.date_end(), utc(2025, 3, 3, 11, 30));

        // An all-day event
        let all_day = create_event(ALL_DAY_EVENT);
        dialog.set_event(Some(&all_day));
        assert_eq!(w.stack.visible_child_name().as_deref(), Some("all-day"));
        assert_eq!(w.start_date_row.date().day_of_month(), 8);
        assert_eq!(w.end_date_row.date().day_of_month(), 8);

        // A two-day all-day event ends on the third midnight
        w.end_date_row.set_date(&utc(2023, 11, 9, 0, 0));
        assert_eq!(all_day.date_end().day_of_month(), 10);
    });
}

#[gtk::test]
fn schedule_section_date_time_and_time_zone() {
    init();

    with_application(|| {
        let section = glib::Object::new::<GcalScheduleSection>();
        let w = schedule_widgets(&section);
        let dialog = TestDialog::new();
        section.set_dialog(Some(&dialog));

        let event = create_event(TIMED_EVENT);
        dialog.set_event(Some(&event));

        // A start after the end moves the end one hour after it
        w.start_chooser.set_date_time(&utc(2025, 3, 3, 12, 0));
        assert_eq!(event.date_start(), utc(2025, 3, 3, 12, 0));
        assert_eq!(event.date_end(), utc(2025, 3, 3, 13, 0));
        assert_eq!(w.end_chooser.date_time(), utc(2025, 3, 3, 13, 0));

        // An end before the start moves the start one hour before it
        w.end_chooser.set_date_time(&utc(2025, 3, 3, 9, 0));
        assert_eq!(event.date_end(), utc(2025, 3, 3, 9, 0));
        assert_eq!(event.date_start(), utc(2025, 3, 3, 8, 0));

        // Another zone for the start keeps the end's zone
        let tokyo = glib::TimeZone::from_identifier(Some("Asia/Tokyo")).unwrap();
        let start_in_tokyo = glib::DateTime::new(&tokyo, 2025, 3, 3, 16, 0, 0.0).unwrap();
        w.start_chooser.set_date_time(&start_in_tokyo);
        assert_eq!(event.date_start(), start_in_tokyo);
        assert_eq!(event.date_start().timezone().identifier(), "Asia/Tokyo");
        assert_eq!(event.date_end().timezone().identifier(), "UTC");
    });
}

#[gtk::test]
fn schedule_section_recurrence() {
    init();

    with_application(|| {
        let section = glib::Object::new::<GcalScheduleSection>();
        let w = schedule_widgets(&section);
        let dialog = TestDialog::new();
        section.set_dialog(Some(&dialog));

        let event = create_event(TIMED_EVENT);
        dialog.set_event(Some(&event));
        assert!(!event.has_recurrence());

        // Nothing is printed to stdout while showing the number of occurrences
        let printed = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let p = printed.clone();
        glib::set_print_handler(move |message| p.lock().unwrap().push(message.to_owned()));

        // Daily, forever
        w.repeat_combo.set_selected(1);
        let recur = event.recurrence().unwrap();
        assert_eq!(recur.frequency, GcalRecurrenceFrequency::Daily);
        assert_eq!(recur.limit_type, GcalRecurrenceLimitType::Forever);
        assert!(event.has_recurrence());
        assert!(w.repeat_duration_combo.get_visible());

        // A number of occurrences starts at 2
        w.repeat_duration_combo.set_selected(1);
        let recur = event.recurrence().unwrap();
        assert_eq!(recur.limit_type, GcalRecurrenceLimitType::Count);
        assert_eq!(recur.limit.count, 2);
        assert!(w.number_of_occurrences_row.get_visible());
        assert_eq!(w.number_of_occurrences_row.value(), 2.0);

        w.number_of_occurrences_row.set_value(5.0);
        assert_eq!(event.recurrence().unwrap().limit.count, 5);

        glib::unset_print_handler();
        assert!(printed.lock().unwrap().is_empty(), "{:?}", printed.lock().unwrap());

        // Until a date starts at the event start
        w.repeat_duration_combo.set_selected(2);
        let recur = event.recurrence().unwrap();
        assert_eq!(recur.limit_type, GcalRecurrenceLimitType::Until);
        assert_eq!(recur.limit.until, Some(utc(2025, 3, 3, 10, 0)));
        assert!(w.until_date_row.get_visible());
        assert!(!w.number_of_occurrences_row.get_visible());

        w.until_date_row.set_date(&utc(2025, 4, 1, 0, 0));
        assert_eq!(event.recurrence().unwrap().limit.until.unwrap().month(), 4);

        // Weekly keeps the limit
        w.repeat_combo.set_selected(3);
        let recur = event.recurrence().unwrap();
        assert_eq!(recur.frequency, GcalRecurrenceFrequency::Weekly);
        assert_eq!(recur.limit_type, GcalRecurrenceLimitType::Until);

        // No repeat removes the RRULE and the event's recurrence
        w.repeat_combo.set_selected(0);
        assert!(!event.has_recurrence());
        assert!(event.recurrence().is_none());
        assert!(!w.repeat_duration_combo.get_visible());
        assert!(!w.until_date_row.get_visible());

        // So repeating as before adds the RRULE again
        w.repeat_combo.set_selected(1);
        w.repeat_combo.set_selected(0);
        w.repeat_combo.set_selected(1);
        assert!(event.has_recurrence());
        assert_eq!(event.recurrence().unwrap().frequency, GcalRecurrenceFrequency::Daily);
    });
}

#[gtk::test]
fn schedule_section_other_recurrence() {
    init();

    with_application(|| {
        let section = glib::Object::new::<GcalScheduleSection>();
        let w = schedule_widgets(&section);
        let dialog = TestDialog::new();
        section.set_dialog(Some(&dialog));

        // The section is reused: start from another event repeating weekly
        let weekly = create_event(TIMED_EVENT);
        dialog.set_event(Some(&weekly));
        w.repeat_combo.set_selected(3);

        // An hourly rule has no entry in the repeat combo. Selecting past the end keeps the
        // old item (the selection autoselects), so nothing asserts.
        let event = create_event(&TIMED_EVENT.replace("END:VEVENT", "RRULE:FREQ=HOURLY;COUNT=3\nEND:VEVENT"));
        assert_eq!(event.recurrence().unwrap().frequency, GcalRecurrenceFrequency::Other);
        dialog.set_event(Some(&event));

        assert_ne!(w.repeat_combo.selected(), gtk::INVALID_LIST_POSITION);
        assert_eq!(event.recurrence().unwrap().frequency, GcalRecurrenceFrequency::Other);
        assert!(event.has_recurrence());
        assert!(w.repeat_duration_combo.get_visible());
        assert!(w.number_of_occurrences_row.get_visible());
        assert_eq!(w.number_of_occurrences_row.value(), 3.0);

        // Editing something else keeps the rule
        w.end_chooser.set_date_time(&utc(2025, 3, 3, 12, 0));
        assert_eq!(event.recurrence().unwrap().frequency, GcalRecurrenceFrequency::Other);
        assert!(event.has_recurrence());

        // Picking a frequency replaces it
        w.repeat_combo.set_selected(4);
        assert_eq!(event.recurrence().unwrap().frequency, GcalRecurrenceFrequency::Monthly);
    });
}


// Widget tests for the calendar management and importer batch: GcalCalendarManagementDialog,
// GcalCalendarsPage, GcalEditCalendarPage, GcalNewLocalCalendarPage, GcalNewOnlineCalendarPage,
// the importer, GcalImportFileRow and GcalImportDialog. No C test exists for these.
//
// Nothing here reaches evolution-data-server: the application is never registered, so the
// manager has no source registry (saving sources does nothing), and the calendars are stub
// calendars on scratch sources, which are neither writable nor removable. Importing into a
// calendar, removing a calendar, exporting and committing new sources need a running
// evolution-data-server and are not tested.

mod common;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;

use common::simple_server::GcalSimpleServer;
use common::stub_calendar::GcalStubCalendar;
use eds::prelude::*;
use kiwi_calendar::core::calendar::{GcalCalendar, GcalCalendarExt};
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::gui::calendar_management::calendar_management_dialog::GcalCalendarManagementDialog;
use kiwi_calendar::gui::calendar_management::calendar_management_page::{
    GcalCalendarManagementPage, GcalCalendarManagementPageExt,
};
use kiwi_calendar::gui::calendar_management::calendars_page::GcalCalendarsPage;
use kiwi_calendar::gui::calendar_management::edit_calendar_page::GcalEditCalendarPage;
use kiwi_calendar::gui::calendar_management::new_local_calendar_page::GcalNewLocalCalendarPage;
use kiwi_calendar::gui::calendar_management::new_online_calendar_page::GcalNewOnlineCalendarPage;
use kiwi_calendar::gui::importer::import_dialog::GcalImportDialog;
use kiwi_calendar::gui::importer::import_file_row::GcalImportFileRow;
use kiwi_calendar::gui::importer::importer::{gcal_importer_import_file, i_cal_error_quark};
use kiwi_calendar::utils::utils::gcal_default_application;

/// The contents of tests/calendar.ics.
const CALENDAR_ICS: &str = "BEGIN:VCALENDAR\n\
VERSION:2.0\n\
CALSCALE:GREGORIAN\n\
BEGIN:VEVENT\n\
SUMMARY:Access-A-Ride Pickup\n\
DTSTART;TZID=America/New_York:20130802T103400\n\
DTEND;TZID=America/New_York:20130802T110400\n\
LOCATION:1000 Broadway Ave.\\, Brooklyn\n\
DESCRIPTION: Access-A-Ride trip to 900 Jay St.\\, Brooklyn\n\
STATUS:CONFIRMED\n\
SEQUENCE:3\n\
BEGIN:VALARM\n\
TRIGGER:-PT10M\n\
DESCRIPTION:Pickup Reminder\n\
ACTION:DISPLAY\n\
END:VALARM\n\
END:VEVENT\n\
BEGIN:VEVENT\n\
SUMMARY:Access-A-Ride Pickup\n\
DTSTART;TZID=America/New_York:20130802T200000\n\
DTEND;TZID=America/New_York:20130802T203000\n\
LOCATION:900 Jay St.\\, Brooklyn\n\
DESCRIPTION: Access-A-Ride trip to 1000 Broadway Ave.\\, Brooklyn\n\
STATUS:CONFIRMED\n\
SEQUENCE:3\n\
BEGIN:VALARM\n\
TRIGGER:-PT10M\n\
DESCRIPTION:Pickup Reminder\n\
ACTION:DISPLAY\n\
END:VALARM\n\
END:VEVENT\n\
END:VCALENDAR\n";

/// One all-day event and a VTIMEZONE.
const TIMEZONE_ICS: &str = "BEGIN:VCALENDAR\n\
VERSION:2.0\n\
BEGIN:VTIMEZONE\n\
TZID:Europe/Riga\n\
BEGIN:STANDARD\n\
DTSTART:19701025T040000\n\
TZOFFSETFROM:+0300\n\
TZOFFSETTO:+0200\n\
RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\n\
END:STANDARD\n\
BEGIN:DAYLIGHT\n\
DTSTART:19700329T030000\n\
TZOFFSETFROM:+0200\n\
TZOFFSETTO:+0300\n\
RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\n\
END:DAYLIGHT\n\
END:VTIMEZONE\n\
BEGIN:VEVENT\n\
UID:all-day@kiwi\n\
SUMMARY:Holiday\n\
DTSTART;VALUE=DATE:20240618\n\
DTEND;VALUE=DATE:20240619\n\
END:VEVENT\n\
END:VCALENDAR\n";

/*
 * Auxiliary methods
 */

fn init() {
    kiwi_calendar::testing::init_gtk();
    glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL);
}

/// Runs `f` with a default `GcalApplication`, on a context of its own (see "Testing trap"
/// in docs/PORTING.md). The application is never registered, so its context does not start up and
/// needs no evolution-data-server: the manager has no calendars, registry or timeline.
fn with_application(f: impl FnOnce()) {
    glib::MainContext::new()
        .with_thread_default(|| {
            let app = GcalApplication::new();
            app.set_default();
            f();
        })
        .unwrap();
}

/// Iterates the default and the thread-default main contexts until `done` or about five
/// seconds pass. Timeouts go to the default context, futures and GTask results to the
/// thread-default one.
fn iterate_until(done: impl Fn() -> bool) -> bool {
    let default_context = glib::MainContext::default();
    let thread_default_context = glib::MainContext::ref_thread_default();

    for _ in 0..1000 {
        while default_context.iteration(false) {}
        while thread_default_context.iteration(false) {}
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

/// A temporary directory, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        TempDir(glib::mkdtemp(glib::tmp_dir().join("kiwi-calendar-g7-XXXXXX")).unwrap())
    }

    fn file(&self, name: &str, contents: &[u8]) -> gio::File {
        let path = self.0.join(name);
        std::fs::write(&path, contents).unwrap();
        gio::File::for_path(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// All descendants of `widget` of type `T`, depth first, in child order.
fn descendants<T: IsA<gtk::Widget>>(widget: &impl IsA<gtk::Widget>) -> Vec<T> {
    let mut out = Vec::new();
    let mut child = widget.first_child();

    while let Some(c) = child {
        if let Some(c) = c.downcast_ref::<T>() {
            out.push(c.clone());
        }
        out.extend(descendants::<T>(&c));
        child = c.next_sibling();
    }

    out
}

/// The widgets of an `AdwDialog`, which keeps its child out of the widget tree until presented.
fn dialog_descendants<T: IsA<gtk::Widget>>(dialog: &impl IsA<adw::Dialog>) -> Vec<T> {
    let child = dialog.as_ref().child().unwrap();
    let mut out: Vec<T> = child.downcast_ref::<T>().into_iter().cloned().collect();
    out.extend(descendants::<T>(&child));
    out
}

fn children(widget: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    let mut out = Vec::new();
    let mut child = widget.first_child();

    while let Some(c) = child {
        child = c.next_sibling();
        out.push(c);
    }

    out
}

fn label_texts(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    descendants::<gtk::Label>(widget).iter().map(|label| label.label().to_string()).collect()
}

/// Records the "switch-page" emissions of `page`.
fn record_switch_page(page: &impl IsA<GcalCalendarManagementPage>) -> Rc<RefCell<Vec<(String, Option<GcalCalendar>)>>> {
    let switches = Rc::new(RefCell::new(Vec::new()));
    let s = switches.clone();
    page.connect_switch_page(move |_, page_name, calendar| {
        s.borrow_mut().push((page_name.to_owned(), calendar.cloned()));
    });
    switches
}

fn stub_calendar(name: &str) -> GcalCalendar {
    let calendar = GcalStubCalendar::new().unwrap();
    calendar.source().set_display_name(name);
    calendar
}

/// The pill "Add Calendar" button of the new calendar pages.
fn add_button(page: &impl IsA<gtk::Widget>) -> gtk::Button {
    descendants::<gtk::Button>(page).into_iter().find(|button| button.has_css_class("pill")).unwrap()
}

/*
 * gcal-importer.c
 */

fn import(file: &gio::File) -> Result<eds::ICalComponent, glib::Error> {
    glib::MainContext::default().block_on(gcal_importer_import_file(file))
}

fn count_events(component: &eds::ICalComponent) -> usize {
    let mut n = 0;
    let mut aux = component.get_first_component(eds::ffi::I_CAL_VEVENT_COMPONENT);
    while aux.is_some() {
        n += 1;
        aux = component.get_next_component(eds::ffi::I_CAL_VEVENT_COMPONENT);
    }
    n
}

#[gtk::test]
fn importer_import_file() {
    init();

    let dir = TempDir::new();
    let file = dir.file("calendar.ics", CALENDAR_ICS.as_bytes());

    let component = import(&file).unwrap();
    assert_eq!(component.isa(), eds::ffi::I_CAL_VCALENDAR_COMPONENT);
    assert_eq!(count_events(&component), 2);

    // UTF-16 files (with a byte order mark) are converted first
    let mut utf16 = vec![0xFF, 0xFE];
    utf16.extend(CALENDAR_ICS.encode_utf16().flat_map(u16::to_le_bytes));
    let file = dir.file("utf16.ics", &utf16);
    let component = import(&file).unwrap();
    assert_eq!(count_events(&component), 2);
}

#[gtk::test]
fn importer_errors() {
    init();

    let dir = TempDir::new();

    // Not an iCalendar file
    let file = dir.file("calendar.txt", b"Nothing to see here\n");
    let error = import(&file).unwrap_err();
    assert!(error.matches(glib::FileError::Failed), "{error:?}");
    assert_eq!(error.message(), "File is not an iCalendar (.ics) file");

    // A missing file fails in g_file_query_info()
    let error = import(&gio::File::for_path(dir.path().join("missing.ics"))).unwrap_err();
    assert!(error.matches(gio::IOErrorEnum::NotFound), "{error:?}");

    // Not UTF-8: C asserts, the port reports malformed data
    let file = dir.file("latin1.ics", b"BEGIN:VCALENDAR\nSUMMARY:Caf\xE9\nEND:VCALENDAR\n");
    let error = import(&file).unwrap_err();
    assert_eq!(error.domain(), i_cal_error_quark());
    assert_eq!(error.message(), "File is malformed, invalid, or corrupted");

    // Garbage with the .ics extension reaches the parser, which returns no component (and
    // leaves i_cal_errno_return() at I_CAL_NO_ERROR)
    let file = dir.file("garbage.ics", b"garbage\n");
    let error = import(&file).unwrap_err();
    assert_eq!(error.domain(), i_cal_error_quark());
    assert_eq!(error.message(), "File is malformed, invalid, or corrupted");

    // A valid file still imports afterwards
    let file = dir.file("calendar.ics", CALENDAR_ICS.as_bytes());
    assert_eq!(count_events(&import(&file).unwrap()), 2);
}

/*
 * gcal-import-file-row.c
 */

#[gtk::test]
fn import_file_row_without_file() {
    init();

    let row = glib::Object::new::<GcalImportFileRow>();
    assert!(row.ical_components().is_empty());
    assert!(row.timezones().is_empty());
}

#[gtk::test]
fn import_file_row_loads_events() {
    init();

    with_application(|| {
        let dir = TempDir::new();
        let file = dir.file("calendar.ics", CALENDAR_ICS.as_bytes());
        let sizegroup = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);

        let row = GcalImportFileRow::new(&file, &sizegroup);

        let loaded = Rc::new(Cell::new(None));
        let l = loaded.clone();
        row.connect_file_loaded(move |_, events| l.set(Some(events.len())));

        assert!(iterate_until(|| loaded.get().is_some()));
        assert_eq!(loaded.get(), Some(2));
        assert!(row.is_sensitive());

        let components = row.ical_components();
        assert_eq!(components.len(), 2);
        assert!(components.iter().all(|c| c.isa() == eds::ffi::I_CAL_VEVENT_COMPONENT));
        assert_eq!(components[0].get_location().as_deref(), Some("1000 Broadway Ave., Brooklyn"));
        assert!(row.timezones().is_empty());

        // One listbox row per event, with the event details
        let listbox = row.child().and_downcast::<gtk::ListBox>().unwrap();
        assert!(listbox.has_css_class("boxed-list"));
        let rows = children(&listbox);
        assert_eq!(rows.len(), 2);

        let texts = label_texts(&rows[0]);
        for expected in ["Title", "Access-A-Ride Pickup", "Location", "1000 Broadway Ave., Brooklyn", "Starts", "Ends", "Description"] {
            assert!(texts.iter().any(|text| text == expected), "{expected} missing in {texts:?}");
        }
        assert!(texts.iter().any(|text| text.contains("Access-A-Ride trip to 900 Jay St., Brooklyn")), "{texts:?}");

        // The titles join the size group and are dimmed
        let title_label = descendants::<gtk::Label>(&rows[0]).into_iter().find(|l| l.label() == "Title").unwrap();
        assert!(title_label.has_css_class("dimmed"));
        assert!(sizegroup.widgets().contains(title_label.upcast_ref()));
    });
}

#[gtk::test]
fn import_file_row_timezones_and_all_day_events() {
    init();

    with_application(|| {
        let dir = TempDir::new();
        let file = dir.file("holiday.ics", TIMEZONE_ICS.as_bytes());
        let row = GcalImportFileRow::new(&file, &gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal));

        assert!(iterate_until(|| !row.ical_components().is_empty()));
        assert_eq!(row.ical_components().len(), 1);

        let timezones = row.timezones();
        assert_eq!(timezones.len(), 1);
        assert_eq!(timezones[0].get_tzid().as_deref(), Some("Europe/Riga"));

        // All-day events show the inclusive end date
        let listbox = row.child().unwrap();
        let texts = label_texts(&listbox);
        let date = glib::DateTime::from_utc(2024, 6, 18, 0, 0, 0.0).unwrap().format("%x").unwrap();
        let starts = texts.iter().position(|text| text == "Starts").unwrap();
        let ends = texts.iter().position(|text| text == "Ends").unwrap();
        assert_eq!(texts[starts + 1], date.as_str());
        assert_eq!(texts[ends + 1], date.as_str());
        // No location or description: those rows are skipped
        assert!(!texts.iter().any(|text| text == "Location" || text == "Description"));
    });
}

#[gtk::test]
fn import_file_row_invalid_file() {
    init();

    with_application(|| {
        let dir = TempDir::new();
        let file = dir.file("notes.txt", b"Nothing to see here\n");
        let row = GcalImportFileRow::new(&file, &gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal));

        let loaded = Rc::new(Cell::new(false));
        let l = loaded.clone();
        row.connect_file_loaded(move |_, _| l.set(true));

        // C makes the row insensitive and never emits "file-loaded"
        assert!(row.is_sensitive());
        assert!(iterate_until(|| !row.is_sensitive()));
        assert!(!loaded.get());
        assert!(row.ical_components().is_empty());
        assert!(children(&row.child().unwrap()).is_empty());
    });
}

/*
 * gcal-import-dialog.c
 */

#[gtk::test]
fn import_dialog_for_files() {
    init();

    with_application(|| {
        let dir = TempDir::new();
        let first = dir.file("first.ics", CALENDAR_ICS.as_bytes());
        let second = dir.file("second.ics", TIMEZONE_ICS.as_bytes());

        let dialog = GcalImportDialog::new_for_files(&[first, second]);
        assert_eq!(dialog.title(), "Import Files…");

        let rows = dialog_descendants::<GcalImportFileRow>(&dialog);
        assert_eq!(rows.len(), 2);

        // Several files: each group is titled with the file name
        let titles: Vec<String> = dialog_descendants::<adw::PreferencesGroup>(&dialog).iter().map(|g| g.title().to_string()).collect();
        assert!(titles.contains(&"first.ics".to_owned()), "{titles:?}");
        assert!(titles.contains(&"second.ics".to_owned()), "{titles:?}");

        // The spinner is hidden once files are added
        let spinner = dialog_descendants::<adw::Spinner>(&dialog).pop().unwrap();
        assert!(!spinner.is_visible());

        assert!(iterate_until(|| dialog.title() == "Import 3 events"), "{}", dialog.title());

        // No writable calendar: nothing is selected, so nothing can be imported
        let combo_row = dialog_descendants::<adw::ComboRow>(&dialog).pop().unwrap();
        assert_eq!(combo_row.model().map(|model| model.n_items()), Some(0));
        let import_button =
            dialog_descendants::<gtk::Button>(&dialog).into_iter().find(|b| b.label().as_deref() == Some("_Import")).unwrap();
        assert!(!import_button.is_sensitive());

        // A writable calendar (the stub stands in for one in the manager's GListStore) is selected
        let calendar = stub_calendar("Stub");
        let manager = gcal_default_application().context().manager();
        manager.calendars_model().downcast::<gio::ListStore>().unwrap().append(&calendar);
        assert_eq!(combo_row.selected_item().as_ref(), Some(calendar.upcast_ref::<glib::Object>()));
        assert!(import_button.is_sensitive());

        dialog.add_toast(&adw::Toast::new("Toast"));
    });
}

#[gtk::test]
fn import_dialog_for_file_list() {
    init();

    with_application(|| {
        let dir = TempDir::new();
        let file = dir.file("calendar.ics", CALENDAR_ICS.as_bytes());

        let dialog = GcalImportDialog::new_for_file_list(&[file]);
        assert_eq!(dialog_descendants::<GcalImportFileRow>(&dialog).len(), 1);

        // One file: no group title
        assert!(dialog_descendants::<adw::PreferencesGroup>(&dialog).iter().all(|group| group.title().is_empty()));

        assert!(iterate_until(|| dialog.title() == "Import 2 events"), "{}", dialog.title());

        // An invalid file adds no events
        let invalid = dir.file("notes.txt", b"Nothing to see here\n");
        let dialog = GcalImportDialog::new_for_file_list(&[invalid]);
        let row = dialog_descendants::<GcalImportFileRow>(&dialog).pop().unwrap();
        assert!(iterate_until(|| !row.is_sensitive()));
        assert_eq!(dialog.title(), "Import Files…");
    });
}

/*
 * gcal-calendars-page.c
 */

fn calendar_rows(page: &GcalCalendarsPage) -> Vec<adw::ActionRow> {
    let listbox = descendants::<gtk::ListBox>(page).into_iter().find(|l| l.has_css_class("calendars-list")).unwrap();
    children(&listbox).into_iter().filter_map(|row| row.downcast::<adw::ActionRow>().ok()).collect()
}

#[gtk::test]
fn calendars_page() {
    init();

    with_application(|| {
        let manager = gcal_default_application().context().manager();

        let page = glib::Object::new::<GcalCalendarsPage>();
        assert_eq!(page.tag().as_deref(), Some("calendars"));
        assert!(calendar_rows(&page).is_empty());
        let switches = record_switch_page(&page);

        // Calendars added to the manager get a row, once
        let work = stub_calendar("Work");
        manager.emit_by_name::<()>("calendar-added", &[&work]);
        manager.emit_by_name::<()>("calendar-added", &[&work]);
        let rows = calendar_rows(&page);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title(), "Work");
        assert_eq!(rows[0].subtitle().as_deref(), Some(""));

        // Sorted by name, ignoring case
        let personal = stub_calendar("personal");
        manager.emit_by_name::<()>("calendar-added", &[&personal]);
        let titles: Vec<String> = calendar_rows(&page).iter().map(|row| row.title().to_string()).collect();
        assert_eq!(titles, ["personal", "Work"]);

        // The visibility switch follows the calendar
        let sw = descendants::<gtk::Switch>(&calendar_rows(&page)[1]).pop().unwrap();
        assert_eq!(sw.is_active(), work.visible());

        // Activating a row edits its calendar
        // (activating an unrooted row warns in AdwActionRow, so emit the listbox signal)
        let row = calendar_rows(&page)[1].clone();
        let listbox = row.parent().and_downcast::<gtk::ListBox>().unwrap();
        listbox.emit_by_name::<()>("row-activated", &[&row]);
        assert_eq!(switches.borrow().last(), Some(&("edit-calendar".to_owned(), Some(work.clone()))));

        // The "Add Calendar" menu actions
        page.activate_action("calendar-management.new-local-calendar", None).unwrap();
        assert_eq!(switches.borrow().last(), Some(&("new-local-calendar".to_owned(), None)));
        page.activate_action("calendar-management.new-online-calendar", None).unwrap();
        assert_eq!(switches.borrow().last(), Some(&("new-online-calendar".to_owned(), None)));

        // Activation without a calendar does nothing
        GcalCalendarManagementPageExt::activate(&page, None);
        assert_eq!(calendar_rows(&page).len(), 2);

        // Activation with a calendar removes it and offers to undo
        GcalCalendarManagementPageExt::activate(&page, Some(&work));
        let titles: Vec<String> = calendar_rows(&page).iter().map(|row| row.title().to_string()).collect();
        assert_eq!(titles, ["personal"]);

        let undo = descendants::<gtk::Button>(&page).into_iter().find(|button| button.label().as_deref() == Some("_Undo"));
        let undo = undo.expect("the toast's undo button");
        undo.emit_clicked();
        assert!(iterate_until(|| calendar_rows(&page).len() == 2));

        // Removing a second calendar dismisses the first toast; stub calendars are not
        // removable, so nothing is deleted
        GcalCalendarManagementPageExt::activate(&page, Some(&work));
        GcalCalendarManagementPageExt::activate(&page, Some(&personal));
        assert!(calendar_rows(&page).is_empty());

        // Calendars removed from the manager lose their row
        manager.emit_by_name::<()>("calendar-added", &[&work]);
        assert_eq!(calendar_rows(&page).len(), 1);
        manager.emit_by_name::<()>("calendar-removed", &[&work]);
        assert!(calendar_rows(&page).is_empty());
    });
}

/*
 * gcal-edit-calendar-page.c
 */

#[gtk::test]
fn edit_calendar_page() {
    init();

    with_application(|| {
        let page = glib::Object::new::<GcalEditCalendarPage>();
        assert_eq!(page.tag().as_deref(), Some("edit-calendar"));
        let switches = record_switch_page(&page);

        let calendar = stub_calendar("Stub");
        GcalCalendarManagementPageExt::activate(&page, Some(&calendar));

        let entry = descendants::<adw::EntryRow>(&page).pop().unwrap();
        assert_eq!(entry.text(), "Stub");

        let action_rows = descendants::<adw::ActionRow>(&page);
        let account_row = action_rows.iter().find(|row| row.title() == "Account").unwrap();
        assert!(!account_row.is_visible());

        // Neither a file nor remote: a calendar on this computer
        let url_row = action_rows.iter().find(|row| row.title() == "Location").unwrap();
        assert!(url_row.is_visible());
        assert_eq!(url_row.subtitle().as_deref(), Some("On This Computer"));

        // Scratch sources are not removable
        let remove_row = descendants::<adw::ButtonRow>(&page).into_iter().find(|row| row.has_css_class("destructive-action")).unwrap();
        assert!(!remove_row.is_visible());

        let visible_row = descendants::<adw::SwitchRow>(&page).pop().unwrap();
        assert_eq!(visible_row.is_active(), calendar.visible());

        // The remove row switches back to the calendar list with the calendar
        remove_row.emit_by_name::<()>("activated", &[]);
        assert_eq!(switches.borrow().last(), Some(&("calendars".to_owned(), Some(calendar.clone()))));

        // Deactivating renames the calendar
        entry.set_text("Renamed");
        page.deactivate();
        assert_eq!(calendar.name().as_deref(), Some("Renamed"));

        // A local file calendar links its file
        let dir = TempDir::new();
        let file = dir.file("local.ics", CALENDAR_ICS.as_bytes());
        let local_calendar = stub_calendar("Local");
        let local = local_calendar.source().get_extension::<eds::ESourceLocal>(eds::E_SOURCE_EXTENSION_LOCAL_BACKEND);
        local.set_property("custom-file", &file);
        GcalCalendarManagementPageExt::activate(&page, Some(&local_calendar));
        let expected = format!("<a title=\"local.ics\" href=\"{}\">local.ics</a>", file.uri());
        assert_eq!(url_row.subtitle().as_deref(), Some(expected.as_str()));
        page.deactivate();

        // A remote calendar shows its URL
        let remote_calendar = stub_calendar("Remote");
        let source = remote_calendar.source();
        let auth = source.get_extension::<eds::ESourceAuthentication>(eds::E_SOURCE_EXTENSION_AUTHENTICATION);
        auth.set_host(Some("example.com"));
        let webdav = source.get_extension::<eds::ESourceWebdav>(eds::E_SOURCE_EXTENSION_WEBDAV_BACKEND);
        webdav.set_uri(Some(&glib::Uri::parse("https://example.com/cal.ics", glib::UriFlags::NONE).unwrap()));
        GcalCalendarManagementPageExt::activate(&page, Some(&remote_calendar));
        assert_eq!(url_row.title(), "Calendar URL");
        // (EDS adds the port of the authentication extension, 0 here)
        let subtitle = url_row.subtitle().unwrap();
        assert!(subtitle.starts_with("<a title=\"https://example.com"), "{subtitle}");
        assert!(subtitle.ends_with("/cal.ics</a>"), "{subtitle}");
        page.deactivate();

        // A file calendar after it is titled as a location again
        GcalCalendarManagementPageExt::activate(&page, Some(&local_calendar));
        assert_eq!(url_row.title(), "Location");
        assert_eq!(url_row.subtitle().as_deref(), Some(expected.as_str()));
        page.deactivate();

        // Markup characters in the file name are escaped
        let file = dir.file("Tom & Jerry.ics", CALENDAR_ICS.as_bytes());
        local.set_property("custom-file", &file);
        GcalCalendarManagementPageExt::activate(&page, Some(&local_calendar));
        let expected = format!(
            "<a title=\"Tom &amp; Jerry.ics\" href=\"{}\">Tom &amp; Jerry.ics</a>",
            glib::markup_escape_text(&file.uri())
        );
        assert_eq!(url_row.subtitle().as_deref(), Some(expected.as_str()));
        page.deactivate();
    });
}

/*
 * gcal-new-local-calendar-page.c
 */

#[gtk::test]
fn new_local_calendar_page() {
    init();

    with_application(|| {
        let page = glib::Object::new::<GcalNewLocalCalendarPage>();
        assert_eq!(page.tag().as_deref(), Some("new-local-calendar"));
        let switches = record_switch_page(&page);

        let entry = descendants::<adw::EntryRow>(&page).pop().unwrap();
        let button = add_button(&page);
        assert!(!button.is_sensitive());
        assert_eq!(button.label().as_deref(), Some("Add Calendar"));

        // Blank names are not valid
        entry.set_text("   ");
        assert!(!button.is_sensitive());

        entry.set_text(" Work ");
        assert!(button.is_sensitive());
        assert_eq!(button.label().as_deref(), Some("Add Calendar"));

        // Changing the color keeps it valid
        let color_button = descendants::<gtk::ColorDialogButton>(&page).pop().unwrap();
        color_button.set_rgba(&gtk::gdk::RGBA::RED);
        assert!(button.is_sensitive());

        // Without a source registry, saving does nothing; the page returns to the list
        button.emit_clicked();
        assert_eq!(switches.borrow().last(), Some(&("calendars".to_owned(), None)));
        assert!(!button.is_sensitive());

        page.deactivate();
        assert_eq!(entry.text(), "");
        assert!(!button.is_sensitive());
    });
}

/*
 * gcal-new-online-calendar-page.c
 */

fn address_entry(page: &GcalNewOnlineCalendarPage) -> gtk::Entry {
    descendants::<gtk::Entry>(page).pop().unwrap()
}

#[gtk::test]
fn new_online_calendar_page_invalid_urls() {
    init();

    with_application(|| {
        let page = glib::Object::new::<GcalNewOnlineCalendarPage>();
        assert_eq!(page.tag().as_deref(), Some("new-online-calendar"));
        let entry = address_entry(&page);
        let button = add_button(&page);

        // No scheme or host: rejected without discovery
        entry.set_text("not a url");
        entry.emit_activate();
        assert!(entry.has_css_class("error"));
        assert_eq!(
            entry.icon_tooltip_text(gtk::EntryIconPosition::Secondary).as_deref(),
            Some("The URL you have entered appears to be invalid.")
        );
        assert!(!button.is_sensitive());

        // file:// has an empty host, which C does not reject; discovery then fails
        // (as in C, the error stays until the next validation)
        entry.set_text("file:///nonexistent/calendar.ics");
        assert!(entry.has_css_class("error"));
        entry.emit_activate();
        assert!(!entry.has_css_class("error"));
        assert!(iterate_until(|| entry.has_css_class("error")));
        assert_eq!(entry.icon_tooltip_text(gtk::EntryIconPosition::Secondary).as_deref(), Some("Invalid URI"));
        assert_eq!(entry.icon_name(gtk::EntryIconPosition::Secondary).as_deref(), Some("dialog-error"));
        assert!(!button.is_sensitive());
        assert_eq!(entry.progress_fraction(), 0.0);

        // Clearing the entry clears the error
        entry.set_text("");
        assert!(!entry.has_css_class("error"));
        assert_eq!(entry.icon_name(gtk::EntryIconPosition::Secondary), None);

        // Typing validates after a delay
        entry.set_text("no-url");
        assert!(!entry.has_css_class("error"));
        assert!(iterate_until(|| entry.has_css_class("error")));

        page.deactivate();
        assert_eq!(entry.text(), "");
    });
}

#[gtk::test]
fn new_online_calendar_page_discovers_sources() {
    init();

    let mut server = GcalSimpleServer::new();
    server.start();
    let mut uri = server.uri();
    eds::e_util_change_uri_component(&mut uri, eds::SOUP_URI_PATH, Some("/public/lf-calendar"));
    let uri = uri.to_string_partial(glib::UriHideFlags::PASSWORD);

    with_application(|| {
        let page = glib::Object::new::<GcalNewOnlineCalendarPage>();
        let switches = record_switch_page(&page);
        let entry = address_entry(&page);
        let button = add_button(&page);

        entry.set_text(&uri);
        entry.emit_activate();
        assert!(!button.is_sensitive());
        assert!(entry.progress_fraction() > 0.0);

        assert!(iterate_until(|| button.is_sensitive()));
        assert_eq!(button.label().as_deref(), Some("Add Calendar"));
        assert!(!entry.has_css_class("error"));
        assert_eq!(entry.progress_fraction(), 0.0);

        // Without a source registry, saving does nothing; the page returns to the list
        button.emit_clicked();
        assert_eq!(switches.borrow().last(), Some(&("calendars".to_owned(), None)));
        assert!(!button.is_sensitive());
    });
}

#[gtk::test]
fn new_online_calendar_page_asks_for_credentials() {
    init();

    let mut server = GcalSimpleServer::new();
    server.start();
    let mut uri = server.uri();
    eds::e_util_change_uri_component(&mut uri, eds::SOUP_URI_PATH, Some("/secret-area/lf-calendar"));
    let uri = uri.to_string_partial(glib::UriHideFlags::PASSWORD);

    with_application(|| {
        let page = glib::Object::new::<GcalNewOnlineCalendarPage>();
        let entry = address_entry(&page);
        let button = add_button(&page);
        let window = adw::Window::builder().content(&page).build();
        window.present();

        let credentials_dialog = || window.visible_dialog().and_downcast::<adw::AlertDialog>();
        let respond = |label: &str| {
            let dialog = credentials_dialog().expect("the credentials dialog");
            let buttons = dialog_descendants::<gtk::Button>(&dialog);
            buttons.iter().find(|button| button.label().as_deref() == Some(label)).expect(label).emit_clicked();
        };

        // Without a password the calendar cannot be added
        entry.set_text(&uri);
        entry.emit_activate();
        assert!(iterate_until(|| credentials_dialog().is_some()));
        respond("_Cancel");
        assert!(entry.has_css_class("error"));
        assert!(iterate_until(|| credentials_dialog().is_none()));
        assert!(!button.is_sensitive());
        let account_hints = || -> Vec<bool> {
            let labels = descendants::<gtk::Label>(&page);
            labels.iter().filter(|label| label.label().contains("GOA")).map(|label| label.get_visible()).collect()
        };
        assert_eq!(account_hints(), [true, false]);

        // A Google address that failed gets a hint of its own (set here without looking it up)
        entry.emit_activate();
        assert!(iterate_until(|| credentials_dialog().is_some()));
        let dialog = credentials_dialog().unwrap();
        assert_eq!(dialog.body(), "");
        entry.set_text("https://calendar.google.com/calendar/u/0/r");
        respond("_Cancel");
        assert_eq!(account_hints(), [false, true]);
        assert!(dialog.body().contains("Google"));
        entry.set_text(&uri);
        assert!(iterate_until(|| credentials_dialog().is_none()));

        // The dialog can be shown again, and its credentials are used
        entry.emit_activate();
        assert!(iterate_until(|| credentials_dialog().is_some()));
        let rows = dialog_descendants::<adw::EntryRow>(&credentials_dialog().unwrap());
        rows.iter().find(|row| row.title() == "User").unwrap().set_text("unicorn");
        rows.iter().find(|row| row.title() == "Password").unwrap().set_text("iamnotahorse");
        respond("_Connect");
        assert!(iterate_until(|| button.is_sensitive()));
        assert!(!entry.has_css_class("error"));
        assert_eq!(account_hints(), [true, false]);
        assert_eq!(dialog.body(), "");
        assert!(rows.iter().all(|row| row.text().is_empty()));

        window.destroy();
    });
}

/*
 * gcal-calendar-management-dialog.c
 */

fn visible_tag(navigation_view: &adw::NavigationView) -> Option<String> {
    navigation_view.visible_page().and_then(|page| page.tag()).map(|tag| tag.to_string())
}

#[gtk::test]
fn calendar_management_dialog_switches_pages() {
    init();

    with_application(|| {
        let dialog = GcalCalendarManagementDialog::new();
        assert_eq!(dialog.title(), "Calendar Settings");

        let navigation_view = dialog_descendants::<adw::NavigationView>(&dialog).pop().unwrap();
        assert_eq!(visible_tag(&navigation_view).as_deref(), Some("calendars"));

        let calendars_page = navigation_view.find_page("calendars").and_downcast::<GcalCalendarsPage>().unwrap();
        let local_page = navigation_view.find_page("new-local-calendar").and_downcast::<GcalNewLocalCalendarPage>().unwrap();
        let edit_page = navigation_view.find_page("edit-calendar").and_downcast::<GcalEditCalendarPage>().unwrap();
        assert!(navigation_view.find_page("new-online-calendar").and_downcast::<GcalNewOnlineCalendarPage>().is_some());

        // A page asks for another one
        calendars_page.switch_page("new-local-calendar", None);
        assert_eq!(visible_tag(&navigation_view).as_deref(), Some("new-local-calendar"));

        let entry = descendants::<adw::EntryRow>(&local_page).pop().unwrap();
        entry.set_text("Work");

        // Going back pops (and deactivates) the page
        local_page.switch_page("calendars", None);
        assert_eq!(visible_tag(&navigation_view).as_deref(), Some("calendars"));
        assert_eq!(entry.text(), "");

        // Editing a calendar activates the edit page with it
        let calendar = stub_calendar("Stub");
        calendars_page.switch_page("edit-calendar", Some(&calendar));
        assert_eq!(visible_tag(&navigation_view).as_deref(), Some("edit-calendar"));
        let name_entry = descendants::<adw::EntryRow>(&edit_page).pop().unwrap();
        assert_eq!(name_entry.text(), "Stub");

        // Removing it goes back to the list, which offers to undo
        name_entry.set_text("Renamed");
        edit_page.switch_page("calendars", Some(&calendar));
        assert_eq!(visible_tag(&navigation_view).as_deref(), Some("calendars"));
        assert_eq!(calendar.name().as_deref(), Some("Renamed"));
        assert!(descendants::<gtk::Button>(&calendars_page).iter().any(|button| button.label().as_deref() == Some("_Undo")));

        // Switching to the visible page keeps it
        calendars_page.switch_page("calendars", None);
        assert_eq!(visible_tag(&navigation_view).as_deref(), Some("calendars"));

        // Closing the dialog (unmap) returns to the calendar list
        let window = gtk::Window::new();
        window.present();
        dialog.present(Some(&window));
        assert!(iterate_until(|| dialog.is_mapped()));
        calendars_page.switch_page("new-online-calendar", None);
        assert_eq!(visible_tag(&navigation_view).as_deref(), Some("new-online-calendar"));
        dialog.force_close();
        assert!(iterate_until(|| !dialog.is_mapped()));
        assert_eq!(visible_tag(&navigation_view).as_deref(), Some("calendars"));
        window.destroy();
    });
}

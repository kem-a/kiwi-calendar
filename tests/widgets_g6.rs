// Widget tests for the event editor part B batch: GcalAlarmRow, GcalRemindersSection,
// GcalAttendeeRow, GcalOrganizerRow, GcalAttendeeSummaryRow, GcalAttendeeDetailsPage,
// GcalAttendeesSection and GcalEventEditorDialog. No C test exists for these widgets.
//
// Tests that reach a module that is still a stub are ignored with the module named. Most section
// tests call the event_set_cb vfunc directly, as the base class does on the dialog's
// "notify::event"; reminders_section_add_remove_alarms goes through a real "dialog".
//
// The copy-email actions are not activated: they would overwrite the desktop clipboard.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::subclass::prelude::*;

use common::stub_calendar::GcalStubCalendar;
use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::core::event_attendee::GcalEventAttendee;
use kiwi_calendar::core::recurrence::GcalRecurrenceModType;
use kiwi_calendar::enums::GcalEventAttendeeTypeFilterFlags;
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::gui::event_editor::alarm_row::GcalAlarmRow;
use kiwi_calendar::gui::event_editor::attendee_details_page::GcalAttendeeDetailsPage;
use kiwi_calendar::gui::event_editor::attendee_row::GcalAttendeeRow;
use kiwi_calendar::gui::event_editor::attendee_summary_row::GcalAttendeeSummaryRow;
use kiwi_calendar::gui::event_editor::attendees_section::GcalAttendeesSection;
use kiwi_calendar::gui::event_editor::event_editor_dialog::GcalEventEditorDialog;
use kiwi_calendar::gui::event_editor::event_editor_section::{
    GcalEventEditorSection, GcalEventEditorSectionClass, GcalEventEditorSectionExt,
};
use kiwi_calendar::gui::event_editor::organizer_row::GcalOrganizerRow;
use kiwi_calendar::gui::event_editor::reminders_section::GcalRemindersSection;
use kiwi_calendar::utils::utils::gcal_util_get_alarm_trigger_minutes;

/*
 * Auxiliary methods
 */

fn init() {
    kiwi_calendar::testing::init_gtk();
    glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL);
}

/// Runs `f` with a default `GcalApplication`, on a context of its own (see "Testing trap"
/// in docs/PORTING.md).
fn with_application(f: impl FnOnce()) {
    glib::MainContext::new()
        .with_thread_default(|| {
            let app = GcalApplication::new();
            app.set_default();
            f();
        })
        .unwrap();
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

/// The reminders section's GtkModelButtons, in template order (event start ... 1 week).
fn alarm_buttons(section: &GcalRemindersSection) -> Vec<gtk::Widget> {
    descendants::<gtk::Widget>(section).into_iter().filter(|w| w.type_().name() == "GtkModelButton").collect()
}

/// The rows of the alarms list box (the new alarm row's parent; AdwPreferencesGroup has a list
/// box of its own).
fn listbox_rows(section: &GcalRemindersSection) -> Vec<gtk::ListBoxRow> {
    let listbox = new_alarm_row(section).parent().and_downcast::<gtk::ListBox>().expect("the alarms list box");
    descendants::<gtk::ListBoxRow>(&listbox)
}

fn new_alarm_row(section: &GcalRemindersSection) -> adw::ButtonRow {
    descendants::<adw::ButtonRow>(section).into_iter().next().expect("the new alarm row")
}

/// Calls the section's event_set_cb vfunc, as the base class does on the dialog's "notify::event".
fn call_event_set_cb(section: &impl IsA<GcalEventEditorSection>, event: Option<&GcalEvent>) {
    let section = section.upcast_ref::<GcalEventEditorSection>();
    let klass: &GcalEventEditorSectionClass = section.class().as_ref();

    (klass.event_set_cb.expect("event_set_cb is set"))(section, event);
}

fn event_from_string(string: &str) -> GcalEvent {
    let component = eds::ECalComponent::new_from_string(string).expect("valid iCalendar string");
    GcalEvent::new(None, &component).expect("a valid event")
}

/// An event without a calendar, with one VALARM per trigger.
fn event_with_alarms(triggers: &[&str]) -> GcalEvent {
    let mut ics = String::from(
        "BEGIN:VEVENT\n\
         SUMMARY:Stub event\n\
         UID:alarms@uid\n\
         DTSTAMP:19970114T170000Z\n\
         DTSTART:20180714T170000Z\n\
         DTEND:20180714T180000Z\n",
    );
    for (i, trigger) in triggers.iter().enumerate() {
        ics.push_str(&format!(
            "BEGIN:VALARM\n\
             X-EVOLUTION-ALARM-UID:alarm-{i}\n\
             ACTION:DISPLAY\n\
             TRIGGER;RELATED=START:{trigger}\n\
             DESCRIPTION:Stub event\n\
             END:VALARM\n"
        ));
    }
    ics.push_str("END:VEVENT\n");

    event_from_string(&ics)
}

fn alarm_for_trigger(trigger: &str) -> (GcalEvent, eds::ECalComponentAlarm) {
    let event = event_with_alarms(&[trigger]);
    let alarm = event.alarms().into_iter().next().expect("one alarm");
    (event, alarm)
}

fn alarm_minutes(event: &GcalEvent) -> Vec<i32> {
    let mut minutes: Vec<i32> =
        event.alarms().iter().map(|alarm| gcal_util_get_alarm_trigger_minutes(event, alarm)).collect();
    minutes.sort();
    minutes
}

const ATTENDEES_EVENT: &str = "BEGIN:VEVENT\n\
                               UID:attendees@example.com\n\
                               DTSTAMP:20240210T120000Z\n\
                               DTSTART:20240215T150000Z\n\
                               DTEND:20240215T160000Z\n\
                               SUMMARY:Project Meeting\n\
                               ORGANIZER;CN=Alice Smith:mailto:alice@example.com\n\
                               ATTENDEE;CUTYPE=INDIVIDUAL;CN=Bob Johnson;PARTSTAT=ACCEPTED;ROLE=REQ-PARTICIPANT:mailto:bob@example.com\n\
                               ATTENDEE;CUTYPE=INDIVIDUAL;CN=Carol Lee;PARTSTAT=TENTATIVE;ROLE=OPT-PARTICIPANT:mailto:carol@example.com\n\
                               ATTENDEE;CUTYPE=GROUP;CN=dave@example.com;PARTSTAT=DECLINED:mailto:dave@example.com\n\
                               ATTENDEE;CUTYPE=INDIVIDUAL;CN=Eve;PARTSTAT=DELEGATED;DELEGATED-TO=\"mailto:frank@example.com\":mailto:eve@example.com\n\
                               ATTENDEE;CUTYPE=INDIVIDUAL;CN=Frank;PARTSTAT=NEEDS-ACTION:mailto:frank@example.com\n\
                               ATTENDEE;CUTYPE=ROOM;CN=Room 1;PARTSTAT=ACCEPTED:mailto:room1@example.com\n\
                               ATTENDEE;CUTYPE=RESOURCE;CN=Projector:mailto:projector@example.com\n\
                               ATTENDEE;CN=Grace:mailto:grace@example.com\n\
                               END:VEVENT\n";

fn attendee_named(attendees: &gio::ListModel, name: &str) -> GcalEventAttendee {
    attendees
        .iter::<GcalEventAttendee>()
        .map_while(Result::ok)
        .find(|attendee| attendee.name().as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no attendee {name}"))
}

/// AdwActionRow reads a NULL subtitle back as "".
fn subtitle(row: &impl IsA<adw::ActionRow>) -> String {
    row.subtitle().unwrap_or_default().to_string()
}

fn counts(row: &GcalAttendeeSummaryRow) -> [u32; 5] {
    ["num-accepted", "num-tentative", "num-declined", "num-delegated", "num-unknown"].map(|name| row.property(name))
}

/// Attendee rows per group: accepted, tentative, declined, delegated, not responded.
fn rows_per_group(page: &GcalAttendeeDetailsPage) -> Vec<Vec<String>> {
    descendants::<adw::PreferencesGroup>(page)
        .iter()
        .map(|group| descendants::<GcalAttendeeRow>(group).iter().map(|row| row.title().to_string()).collect())
        .collect()
}

mod fake_dialog {
    use super::*;

    mod imp {
        use super::*;

        /// The smallest widget with the "event" property a section needs from its dialog.
        #[derive(Default, glib::Properties)]
        #[properties(wrapper_type = super::GcalTestDialog)]
        pub struct GcalTestDialog {
            #[property(get, set, nullable)]
            event: RefCell<Option<GcalEvent>>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for GcalTestDialog {
            const NAME: &'static str = "GcalTestDialog";
            type Type = super::GcalTestDialog;
            type ParentType = gtk::Widget;
        }

        #[glib::derived_properties]
        impl ObjectImpl for GcalTestDialog {}
        impl WidgetImpl for GcalTestDialog {}
    }

    glib::wrapper! {
        pub struct GcalTestDialog(ObjectSubclass<imp::GcalTestDialog>)
            @extends gtk::Widget,
            @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
    }
}

use fake_dialog::GcalTestDialog;

/*
 * GcalAlarmRow
 */

#[gtk::test]
fn alarm_row_text() {
    init();

    let cases = [
        ("-PT0S", "Event start time"),
        ("-PT1M", "1 minute before"),
        ("-PT5M", "5 minutes before"),
        ("-PT1H", "1 hour before"),
        ("-PT2H", "2 hours before"),
        ("-PT1H1M", "1 hour and 1 minute before"),
        ("-PT2H30M", "2 hours and 30 minutes before"),
        ("-P1D", "1 day before"),
        ("-P3D", "3 days before"),
        ("-P1W", "7 days before"),
        ("-P1DT1H", "1 day and 1 hour before"),
        ("-P2DT3H", "2 days and 3 hours before"),
        ("-P1DT5M", "1 day and 5 minutes before"),
        ("-P2DT1M", "2 days and 1 minute before"),
        ("-P1DT1H1M", "1 day, 1 hour, and 1 minute before"),
        ("-P2DT2H2M", "2 days, 2 hours, and 2 minutes before"),
        // The row ignores seconds.
        ("-P1DT1H5M10S", "1 day, 1 hour, and 5 minutes before"),
    ];

    for (trigger, text) in cases {
        let (_, alarm) = alarm_for_trigger(trigger);
        let row = GcalAlarmRow::new(&alarm);

        assert_eq!(row.title(), text, "trigger {trigger}");
    }
}

#[gtk::test]
fn alarm_row_alarm_and_signals() {
    init();

    let (event, alarm) = alarm_for_trigger("-PT15M");
    let row = GcalAlarmRow::new(&alarm);

    // The row keeps a copy of the alarm.
    let row_alarm = row.alarm();
    assert_eq!(gcal_util_get_alarm_trigger_minutes(&event, &row_alarm), 15);
    assert_eq!(row_alarm.get_uid(), alarm.get_uid());
    assert!(!row.property::<glib::Pointer>("alarm").is_null());

    let removed = Rc::new(Cell::new(0));
    let r = removed.clone();
    row.connect_remove_alarm(move |_| r.set(r.get() + 1));

    let updated = Rc::new(Cell::new(0));
    let u = updated.clone();
    row.connect_update_alarm(move |_| u.set(u.get() + 1));

    let remove_button = descendants::<gtk::Button>(&row)
        .into_iter()
        .find(|button| button.icon_name().as_deref() == Some("edit-delete-symbolic"))
        .expect("the remove button");
    remove_button.emit_clicked();
    assert_eq!(removed.get(), 1);

    // C never emits "update-alarm".
    row.emit_by_name::<()>("update-alarm", &[]);
    assert_eq!(updated.get(), 1);
    assert_eq!(removed.get(), 1);
}

#[gtk::test]
fn alarm_trigger_minutes_seconds_bug() {
    init();

    // C bug kept for parity (docs/known-issues.md): non-zero seconds break the trigger minutes, so such an
    // alarm matches no reminder button.
    let (event, alarm) = alarm_for_trigger("-P1DT1H5M10S");
    assert_eq!(gcal_util_get_alarm_trigger_minutes(&event, &alarm), -71581283);
}

/*
 * GcalRemindersSection
 */

#[gtk::test]
fn reminders_section_instantiate() {
    init();

    let section = glib::Object::new::<GcalRemindersSection>();

    let rows = listbox_rows(&section);
    let new_alarm_row = new_alarm_row(&section);
    assert_eq!(rows.len(), 1);
    assert_eq!(&rows[0], new_alarm_row.upcast_ref::<gtk::ListBoxRow>());
    assert_eq!(new_alarm_row.start_icon_name().as_deref(), Some("add-reminder-symbolic"));

    let buttons = alarm_buttons(&section);
    assert_eq!(buttons.len(), 10);
    assert!(buttons.iter().all(|button| button.is_sensitive()));

    // The popover hangs from the new alarm row.
    let popover = descendants::<gtk::Popover>(&new_alarm_row).into_iter().next().expect("the alarms popover");
    assert!(popover.has_css_class("alarms"));
}

#[gtk::test]
fn reminders_section_event_set_cb() {
    init();

    let section = glib::Object::new::<GcalRemindersSection>();

    // No dialog, so no event to sort two alarm rows by: one alarm only.
    let event = event_with_alarms(&["-PT15M"]);
    call_event_set_cb(&section, Some(&event));

    let rows = listbox_rows(&section);
    assert_eq!(rows.len(), 2);
    let alarm_row = rows[0].downcast_ref::<GcalAlarmRow>().expect("an alarm row first");
    assert_eq!(alarm_row.title(), "15 minutes before");
    assert_eq!(&rows[1], new_alarm_row(&section).upcast_ref::<gtk::ListBoxRow>());
    assert_eq!(new_alarm_row(&section).start_icon_name().as_deref(), Some("list-add-symbolic"));

    let sensitive: Vec<bool> = alarm_buttons(&section).iter().map(|b| b.is_sensitive()).collect();
    assert_eq!(sensitive, [true, true, true, false, true, true, true, true, true, true]);

    // An alarm with seconds matches no button (C bug kept for parity).
    let event = event_with_alarms(&["-P1DT1H5M10S"]);
    call_event_set_cb(&section, Some(&event));
    assert_eq!(listbox_rows(&section).len(), 2);
    assert!(alarm_buttons(&section).iter().all(|b| b.is_sensitive()));

    // Without an event, only the new alarm row stays.
    call_event_set_cb(&section, None);
    let rows = listbox_rows(&section);
    assert_eq!(rows.len(), 1);
    assert_eq!(new_alarm_row(&section).start_icon_name().as_deref(), Some("add-reminder-symbolic"));
    assert!(alarm_buttons(&section).iter().all(|b| b.is_sensitive()));
}

#[gtk::test]
fn reminders_section_add_remove_alarms() {
    init();

    let section = glib::Object::new::<GcalRemindersSection>();
    let dialog = glib::Object::new::<GcalTestDialog>();
    section.set_dialog(Some(&dialog));

    let event = event_with_alarms(&["-PT1H", "-PT15M"]);
    dialog.set_event(Some(&event));
    assert_eq!(section.event().as_ref(), Some(&event));

    // Sorted by trigger minutes, the new alarm row last.
    let titles: Vec<String> = listbox_rows(&section)
        .iter()
        .filter_map(|row| row.downcast_ref::<GcalAlarmRow>().map(|row| row.title().to_string()))
        .collect();
    assert_eq!(titles, ["15 minutes before", "1 hour before"]);

    // Adding goes straight to the event.
    let buttons = alarm_buttons(&section);
    buttons[1].emit_by_name::<()>("clicked", &[]);
    assert_eq!(alarm_minutes(&event), [5, 15, 60]);
    assert!(!buttons[1].is_sensitive());

    let rows = listbox_rows(&section);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].downcast_ref::<GcalAlarmRow>().unwrap().title(), "5 minutes before");
    assert!(rows[3].is::<adw::ButtonRow>());

    // Removing too.
    let one_hour_row = rows[2].downcast_ref::<GcalAlarmRow>().unwrap().clone();
    assert!(!buttons[5].is_sensitive());
    one_hour_row.emit_by_name::<()>("remove-alarm", &[]);
    assert_eq!(alarm_minutes(&event), [5, 15]);
    assert!(buttons[5].is_sensitive());
    assert_eq!(listbox_rows(&section).len(), 3);

    // A new event replaces the rows.
    dialog.set_event(None::<&GcalEvent>);
    assert_eq!(listbox_rows(&section).len(), 1);
    assert!(alarm_buttons(&section).iter().all(|b| b.is_sensitive()));
}

/*
 * GcalAttendeeRow
 */

#[gtk::test]
fn attendee_row() {
    init();

    let event = event_from_string(ATTENDEES_EVENT);
    let attendees = event.attendees().expect("attendees");

    let check = |name: &str, title: &str, sub: &str, role: &str| {
        let attendee = attendee_named(&attendees, name);
        let row = GcalAttendeeRow::new(&attendee);

        assert_eq!(row.attendee(), attendee);
        assert_eq!(row.title(), title, "{name}");
        assert_eq!(subtitle(&row), sub, "{name}");

        let role_label = descendants::<gtk::Label>(&row)
            .into_iter()
            .find(|label| label.has_css_class("dimmed"))
            .expect("the role label");
        assert_eq!(role_label.label(), role, "{name}");

        // The context menu hangs from the row.
        assert_eq!(descendants::<gtk::PopoverMenu>(&row).len(), 1);
    };

    check("Bob Johnson", "Bob Johnson", "bob@example.com", "");
    check("Carol Lee", "Carol Lee", "carol@example.com", "optional");
    // No subtitle when the name is the email.
    check("dave@example.com", "dave@example.com", "", "");
    check("Eve", "Eve (eve@example.com)", "Delegated to: frank@example.com", "");
}

/*
 * GcalOrganizerRow
 */

#[gtk::test]
fn organizer_row() {
    init();

    let event = event_from_string(ATTENDEES_EVENT);
    let organizer = event.organizer().expect("an organizer");

    let row = glib::Object::new::<GcalOrganizerRow>();
    assert_eq!(row.title(), "Organizer");
    assert_eq!(subtitle(&row), "");
    assert!(row.has_css_class("property"));
    assert_eq!(descendants::<gtk::PopoverMenu>(&row).len(), 1);

    row.set_property("organizer", &organizer);
    assert_eq!(row.property::<Option<glib::Object>>("organizer"), Some(organizer.clone().upcast()));
    assert_eq!(row.subtitle().as_deref(), Some("Alice Smith (alice@example.com)"));

    row.set_property("organizer", None::<&glib::Object>);
    assert_eq!(subtitle(&row), "");

    // g_strdup_printf ("%s") prints a missing name as "(null)" (kept for parity).
    let event = event_from_string(
        "BEGIN:VEVENT\n\
         UID:organizer@example.com\n\
         DTSTART:20240215T150000Z\n\
         DTEND:20240215T160000Z\n\
         ORGANIZER:mailto:alice@example.com\n\
         END:VEVENT\n",
    );
    row.set_property("organizer", event.organizer().expect("an organizer"));
    assert_eq!(row.subtitle().as_deref(), Some("(null) (alice@example.com)"));
}

/*
 * GcalAttendeeSummaryRow
 */

#[gtk::test]
fn attendee_summary_row() {
    init();

    let event = event_from_string(ATTENDEES_EVENT);
    let attendees = event.attendees().expect("attendees");

    let persons = glib::Object::builder::<GcalAttendeeSummaryRow>()
        .property("filter-flags", GcalEventAttendeeTypeFilterFlags::PERSON)
        .build();
    assert_eq!(persons.action_name().as_deref(), Some("event-editor.show-attendees-detail-page"));
    assert_eq!(persons.action_target_value(), Some(1u32.to_variant()));
    assert!(!persons.is_visible());

    let n_accepted = Rc::new(Cell::new(0));
    let n = n_accepted.clone();
    persons.connect_notify_local(Some("num-accepted"), move |_, _| n.set(n.get() + 1));

    persons.set_property("attendees", &attendees);
    assert_eq!(n_accepted.get(), 1);
    // Grace has no CUTYPE, which EDS reads as INDIVIDUAL.
    assert_eq!(counts(&persons), [1, 1, 1, 1, 2]);
    assert_eq!(subtitle(&persons), "1 accepted, 1 maybe, 1 declined, 1 delegated, 2 not responded");
    let filtered = persons.property::<gtk::FilterListModel>("filtered-list");
    assert_eq!(filtered.n_items(), 6);
    assert!(persons.is_visible());
    let count_label = descendants::<gtk::Label>(&persons)
        .into_iter()
        .find(|label| label.has_css_class("participants-count-label"))
        .expect("the count label");
    assert_eq!(count_label.label(), "6");

    let resources = glib::Object::builder::<GcalAttendeeSummaryRow>()
        .property("filter-flags", GcalEventAttendeeTypeFilterFlags::RESOURCE)
        .property("attendees", &attendees)
        .build();
    assert_eq!(resources.action_target_value(), Some(2u32.to_variant()));
    assert_eq!(counts(&resources), [1, 0, 0, 0, 1]);
    assert_eq!(subtitle(&resources), "1 accepted, 1 not responded");
    assert_eq!(resources.property::<gtk::FilterListModel>("filtered-list").n_items(), 2);

    // No flag (or both) shows everyone.
    let everyone = glib::Object::builder::<GcalAttendeeSummaryRow>().property("attendees", &attendees).build();
    assert_eq!(everyone.property::<GcalEventAttendeeTypeFilterFlags>("filter-flags"), GcalEventAttendeeTypeFilterFlags::empty());
    assert_eq!(counts(&everyone), [2, 1, 1, 1, 3]);
    assert_eq!(everyone.property::<gtk::FilterListModel>("filtered-list").n_items(), 8);

    // Changing the flags refilters the list but keeps the counts (as in C).
    everyone.set_property("filter-flags", GcalEventAttendeeTypeFilterFlags::PERSON);
    assert_eq!(everyone.property::<gtk::FilterListModel>("filtered-list").n_items(), 6);
    assert_eq!(counts(&everyone), [2, 1, 1, 1, 3]);

    // NULL attendees clears the list and counts, but neither the subtitle nor notifies.
    persons.set_property("attendees", None::<&gio::ListModel>);
    assert_eq!(n_accepted.get(), 1);
    assert_eq!(counts(&persons), [0, 0, 0, 0, 0]);
    assert_eq!(filtered.n_items(), 0);
    assert!(!persons.is_visible());
    assert_eq!(subtitle(&persons), "1 accepted, 1 maybe, 1 declined, 1 delegated, 2 not responded");
}

/*
 * GcalAttendeeDetailsPage
 */

#[gtk::test]
fn attendee_details_page() {
    init();

    let event = event_from_string(ATTENDEES_EVENT);
    let attendees = event.attendees().expect("attendees");

    let page = glib::Object::new::<GcalAttendeeDetailsPage>();
    assert_eq!(page.title(), "Participants");
    assert_eq!(rows_per_group(&page), vec![Vec::<String>::new(); 5]);
    assert!(descendants::<adw::PreferencesGroup>(&page).iter().all(|group| !group.is_visible()));

    page.set_attendees(Some(&attendees));
    page.set_type_filter(GcalEventAttendeeTypeFilterFlags::PERSON);
    assert_eq!(
        rows_per_group(&page),
        [
            vec!["Bob Johnson"],
            vec!["Carol Lee"],
            vec!["dave@example.com"],
            vec!["Eve (eve@example.com)"],
            vec!["Frank", "Grace"]
        ]
    );
    assert!(descendants::<adw::PreferencesGroup>(&page).iter().all(|group| group.is_visible()));
    assert_eq!(page.property::<gtk::FilterListModel>("model-accepted").n_items(), 1);

    page.set_type_filter(GcalEventAttendeeTypeFilterFlags::RESOURCE);
    let empty = Vec::<String>::new();
    assert_eq!(
        rows_per_group(&page),
        [vec!["Room 1".to_owned()], empty.clone(), empty.clone(), empty.clone(), vec!["Projector".to_owned()]]
    );
    let visible: Vec<bool> = descendants::<adw::PreferencesGroup>(&page).iter().map(|g| g.is_visible()).collect();
    assert_eq!(visible, [true, false, false, false, true]);

    // The property sets the same filter.
    page.set_property("attendee-type-filter-flags", GcalEventAttendeeTypeFilterFlags::empty());
    assert_eq!(
        page.property::<GcalEventAttendeeTypeFilterFlags>("attendee-type-filter-flags"),
        GcalEventAttendeeTypeFilterFlags::empty()
    );
    let n_items: Vec<u32> = ["model-accepted", "model-tentative", "model-declined", "model-delegated", "model-not-responded"]
        .iter()
        .map(|name| page.property::<gtk::FilterListModel>(name).n_items())
        .collect();
    assert_eq!(n_items, [2, 1, 1, 1, 3]);

    page.set_attendees(None);
    assert_eq!(rows_per_group(&page), vec![Vec::<String>::new(); 5]);
}

/*
 * GcalAttendeesSection
 */

#[gtk::test]
fn attendees_section() {
    init();

    let event = event_from_string(ATTENDEES_EVENT);

    let section = glib::Object::new::<GcalAttendeesSection>();
    let organizer_row = descendants::<GcalOrganizerRow>(&section).into_iter().next().expect("the organizer row");
    let summary_rows = descendants::<GcalAttendeeSummaryRow>(&section);
    let titles: Vec<String> = summary_rows.iter().map(|row| row.title().to_string()).collect();
    assert_eq!(titles, ["Participants", "Resources"]);

    let n_attendees = Rc::new(Cell::new(0));
    let n = n_attendees.clone();
    section.connect_notify_local(Some("attendees"), move |_, _| n.set(n.get() + 1));

    call_event_set_cb(&section, Some(&event));
    assert_eq!(n_attendees.get(), 1);
    assert_eq!(section.property::<Option<gio::ListModel>>("attendees"), event.attendees());
    assert_eq!(
        section.property::<Option<glib::Object>>("organizer"),
        event.organizer().map(|organizer| organizer.upcast())
    );
    assert_eq!(subtitle(&organizer_row), "Alice Smith (alice@example.com)");
    assert_eq!(counts(&summary_rows[0]), [1, 1, 1, 1, 2]);
    assert_eq!(counts(&summary_rows[1]), [1, 0, 0, 0, 1]);
    assert_eq!(summary_rows[1].action_target_value(), Some(2u32.to_variant()));

    call_event_set_cb(&section, None);
    assert_eq!(n_attendees.get(), 2);
    assert_eq!(section.property::<Option<gio::ListModel>>("attendees"), None);
    assert_eq!(subtitle(&organizer_row), "");
    // NULL attendees keep the old counts' subtitle (as in C), but reset the counts.
    assert_eq!(counts(&summary_rows[0]), [0, 0, 0, 0, 0]);
}

/*
 * GcalEventEditorSection
 */

#[gtk::test]
fn event_editor_section_dialog() {
    init();

    let section = glib::Object::new::<GcalAttendeesSection>();
    let dialog = glib::Object::new::<GcalTestDialog>();
    assert_eq!(section.dialog(), None);
    assert_eq!(section.event(), None);

    let n_dialog = Rc::new(Cell::new(0));
    let n = n_dialog.clone();
    section.connect_notify_local(Some("dialog"), move |_, _| n.set(n.get() + 1));
    let n_event = Rc::new(Cell::new(0));
    let n = n_event.clone();
    section.connect_notify_local(Some("event"), move |_, _| n.set(n.get() + 1));

    section.set_dialog(Some(&dialog));
    assert_eq!(n_dialog.get(), 1);
    assert_eq!(section.dialog(), Some(dialog.clone().upcast()));
    assert_eq!(section.property::<Option<gtk::Widget>>("dialog"), Some(dialog.clone().upcast()));
    section.set_dialog(Some(&dialog));
    assert_eq!(n_dialog.get(), 1);

    // The dialog's "event" reaches event_set_cb and the section's "event".
    let event = event_from_string(ATTENDEES_EVENT);
    dialog.set_event(Some(&event));
    assert_eq!(n_event.get(), 1);
    assert_eq!(section.event(), Some(event.clone()));
    assert_eq!(section.property::<Option<GcalEvent>>("event"), Some(event.clone()));
    let organizer = event.organizer().map(|organizer| organizer.upcast::<glib::Object>());
    assert_eq!(section.property::<Option<glib::Object>>("organizer"), organizer);

    // Without a dialog, changes no longer arrive.
    section.set_property("dialog", None::<&gtk::Widget>);
    assert_eq!(n_dialog.get(), 2);
    assert_eq!(section.event(), None);
    dialog.set_event(None::<&GcalEvent>);
    assert_eq!(n_event.get(), 1);
    assert_eq!(section.property::<Option<glib::Object>>("organizer"), organizer);

    // Built with the property, as the dialog template does.
    let section = glib::Object::builder::<GcalAttendeesSection>().property("dialog", &dialog).build();
    dialog.set_event(Some(&event));
    assert_eq!(section.event(), Some(event));
}

/*
 * GcalEventEditorDialog
 */

fn stub_calendar_event(string: &str) -> GcalEvent {
    let component = eds::ECalComponent::new_from_string(string).expect("valid iCalendar string");
    let calendar = GcalStubCalendar::new().expect("a stub calendar");
    GcalEvent::new(Some(&calendar), &component).expect("a valid event")
}

fn dialog_button(dialog: &GcalEventEditorDialog, label: &str) -> Option<gtk::Button> {
    descendants::<gtk::Button>(dialog).into_iter().find(|button| button.label().as_deref() == Some(label))
}

// The dialog template holds the summary, schedule and notes sections (part A).
#[gtk::test]
fn event_editor_dialog() {
    init();

    with_application(|| {
        // GcalWindow is an AdwApplicationWindow. Over a plain GtkWindow (libadwaita's floating
        // mode) a closed AdwDialog cannot be presented again without a GTK critical.
        let window = adw::Window::new();
        window.present();
        let dialog = GcalEventEditorDialog::new();
        assert_eq!(dialog.event(), None);
        assert!(!dialog.property::<bool>("writable"));

        let n_event = Rc::new(Cell::new(0));
        let n = n_event.clone();
        dialog.connect_notify_local(Some("event"), move |_, _| n.set(n.get() + 1));

        // An existing event in a writable calendar.
        let event = stub_calendar_event(ATTENDEES_EVENT);
        dialog.present_event(&window, &event, false);
        assert_eq!(n_event.get(), 1);

        let edited_event = dialog.event().expect("the edited copy");
        assert_ne!(edited_event, event);
        assert_eq!(edited_event.uid(), event.uid());
        assert!(dialog.property::<bool>("writable"));

        let main_page = descendants::<adw::NavigationPage>(&dialog).into_iter().next().expect("the main page");
        assert_eq!(main_page.title(), "Edit Event");

        let save_button = dialog_button(&dialog, "_Save").expect("the done button says _Save");
        assert!(save_button.is_sensitive());
        assert!(dialog_button(&dialog, "_Cancel").expect("the cancel button").is_visible());
        let attendees_section = descendants::<GcalAttendeesSection>(&dialog).into_iter().next().unwrap();
        assert!(attendees_section.is_visible());

        // Validation follows the summary.
        edited_event.set_summary(Some("   "));
        dialog.emit_validation_requested();
        assert!(!save_button.is_sensitive());
        edited_event.set_summary(Some("Renamed"));
        dialog.emit_validation_requested();
        assert!(save_button.is_sensitive());

        // The summary rows open the details page.
        dialog.activate_action("event-editor.show-attendees-detail-page", Some(&1u32.to_variant())).unwrap();
        let nav_view = descendants::<adw::NavigationView>(&dialog).into_iter().next().expect("the navigation view");
        assert!(nav_view.visible_page().and_downcast::<GcalAttendeeDetailsPage>().is_some());
        nav_view.pop();

        // Deleting a non-recurring event emits "remove-event" with the edited copy.
        let removed: Rc<RefCell<Option<(GcalEvent, GcalRecurrenceModType)>>> = Rc::default();
        let r = removed.clone();
        dialog.connect_remove_event(move |_, event, mod_type| {
            r.replace(Some((event.clone(), mod_type)));
        });

        let delete_row = descendants::<adw::ButtonRow>(&dialog)
            .into_iter()
            .find(|row| row.title() == "_Delete Event")
            .expect("the delete row");
        assert!(delete_row.is_visible());
        delete_row.emit_by_name::<()>("activated", &[]);
        assert_eq!(removed.borrow().clone(), Some((edited_event, GcalRecurrenceModType::ThisOnly)));
        assert_eq!(dialog.event(), None);

        // The same dialog edits the next event (GcalWindow keeps one). A new event: no delete row.
        let new_event = stub_calendar_event(ATTENDEES_EVENT);
        dialog.present_event(&window, &new_event, true);
        assert_eq!(main_page.title(), "New Event");
        assert!(!delete_row.is_visible());

        // Cancel clears the event.
        dialog_button(&dialog, "_Cancel").unwrap().emit_clicked();
        assert_eq!(dialog.event(), None);

        window.close();
    });
}

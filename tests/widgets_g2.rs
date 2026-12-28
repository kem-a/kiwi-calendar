// Widget tests for the second GUI batch: event widget, event popover, quick add popover,
// search button and weather settings, plus gcal_util_create_activate_signal_and_shortcuts.
//
// Tests that reach a module that is still a stub are ignored with the module named.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use glib::translate::IntoGlib;
use gtk::gdk;
use gtk::subclass::prelude::*;

use common::stub_calendar::GcalStubCalendar;
use kiwi_calendar::core::calendar::GcalCalendarExt;
use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::core::range::{GcalRange, GcalRangeType};
use kiwi_calendar::enums::GcalTimestampPolicy;
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::gui::event_popover::GcalEventPopover;
use kiwi_calendar::gui::event_widget::{GcalEventPreviewAction, GcalEventWidget};
use kiwi_calendar::gui::quick_add_popover::GcalQuickAddPopover;
use kiwi_calendar::gui::search_button::GcalSearchButton;
use kiwi_calendar::gui::weather_settings::GcalWeatherSettings;
use kiwi_calendar::utils::utils::gcal_util_create_activate_signal_and_shortcuts;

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

/// Counts "notify::<name>" emissions.
fn count_notify(object: &impl IsA<glib::Object>, name: &str) -> Rc<Cell<u32>> {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    object.connect_notify_local(Some(name), move |_, _| c.set(c.get() + 1));
    count
}

const STUB_EVENT: &str = "BEGIN:VEVENT\n\
                          SUMMARY:Stub event\n\
                          UID:example@uid\n\
                          DTSTAMP:19970114T170000Z\n\
                          DTSTART:20180714T170000Z\n\
                          DTEND:20180714T180000Z\n\
                          LOCATION:Downtown, 3rd Avenue\n\
                          DESCRIPTION:Bring <snacks> & drinks\n\
                          END:VEVENT\n";

/// An event without a calendar, which needs no Evolution Data Server.
fn stub_event() -> GcalEvent {
    let component = eds::ECalComponent::new_from_string(STUB_EVENT).expect("valid iCalendar string");
    GcalEvent::new(None, &component).expect("a valid event")
}

/*
 * gcal_util_create_activate_signal_and_shortcuts()
 */

const ACTIVATE_KEYVALS: [gdk::Key; 5] =
    [gdk::Key::space, gdk::Key::KP_Space, gdk::Key::Return, gdk::Key::ISO_Enter, gdk::Key::KP_Enter];

mod activatable {
    use super::*;

    /// The smallest widget using the helper, so it is tested without any stub.
    #[derive(Default)]
    pub struct GcalTestActivatable;

    #[glib::object_subclass]
    impl ObjectSubclass for GcalTestActivatable {
        const NAME: &'static str = "GcalTestActivatable";
        type Type = super::GcalTestActivatable;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            gcal_util_create_activate_signal_and_shortcuts(klass);
        }
    }

    impl ObjectImpl for GcalTestActivatable {}
    impl WidgetImpl for GcalTestActivatable {}
}

glib::wrapper! {
    pub struct GcalTestActivatable(ObjectSubclass<activatable::GcalTestActivatable>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// Counts "activate" emissions.
fn count_activate(widget: &impl IsA<gtk::Widget>) -> Rc<Cell<u32>> {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    widget.connect_local("activate", false, move |_| {
        c.set(c.get() + 1);
        None
    });
    count
}

/// The "activate" bindings among the class shortcuts, as (keyval, modifiers, action).
fn activate_shortcuts(widget: &impl IsA<gtk::Widget>) -> Vec<(gdk::Key, gdk::ModifierType, gtk::ShortcutAction)> {
    let controllers = widget.observe_controllers();
    let controller = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i).and_downcast::<gtk::ShortcutController>())
        .find(|controller| controller.name().as_deref() == Some("gtk-widget-class-shortcuts"))
        .expect("the class shortcut controller");

    (0..controller.n_items())
        .filter_map(|i| controller.item(i).and_downcast::<gtk::Shortcut>())
        .filter(|shortcut| {
            shortcut
                .action()
                .and_downcast::<gtk::SignalAction>()
                .is_some_and(|action| action.signal_name() == "activate")
        })
        .map(|shortcut| {
            let trigger = shortcut.trigger().and_downcast::<gtk::KeyvalTrigger>().expect("a keyval trigger");
            (trigger.keyval(), trigger.modifiers(), shortcut.action().unwrap())
        })
        .collect()
}

/// Checks the signal, its emission through gtk_widget_activate() and the five key bindings.
fn check_activate(widget: &impl IsA<gtk::Widget>) {
    let widget_type = widget.type_();
    let signal = glib::subclass::SignalId::lookup("activate", widget_type).expect("an \"activate\" signal");
    let query = signal.query();
    assert_eq!(query.type_(), widget_type);
    assert!(query.flags().contains(glib::SignalFlags::RUN_FIRST | glib::SignalFlags::ACTION));
    assert!(query.param_types().is_empty());
    assert_eq!(query.return_type().type_(), glib::Type::UNIT);

    let count = count_activate(widget);

    widget.emit_by_name::<()>("activate", &[]);
    assert_eq!(count.get(), 1);

    // It is the class activate signal
    assert!(widget.activate());
    assert_eq!(count.get(), 2);

    let shortcuts = activate_shortcuts(widget);
    let mut keyvals: Vec<gdk::Key> = shortcuts.iter().map(|(keyval, _, _)| *keyval).collect();
    keyvals.sort_by_key(|keyval| keyval.into_glib());
    let mut expected = ACTIVATE_KEYVALS.to_vec();
    expected.sort_by_key(|keyval| keyval.into_glib());
    assert_eq!(keyvals, expected);

    for (_, modifiers, action) in &shortcuts {
        assert_eq!(*modifiers, gdk::ModifierType::empty());
        assert!(action.activate(gtk::ShortcutActionFlags::empty(), widget, None));
    }
    assert_eq!(count.get(), 2 + ACTIVATE_KEYVALS.len() as u32);
}

#[gtk::test]
fn activate_signal_and_shortcuts() {
    init();

    let widget = glib::Object::new::<GcalTestActivatable>();
    check_activate(&widget);
}

/*
 * gcal-event-widget.c
 */

#[gtk::test]
fn event_widget_activate() {
    init();

    let widget = glib::Object::new::<GcalEventWidget>();
    assert_eq!(widget.css_name(), "event");
    assert_eq!(widget.accessible_role(), gtk::AccessibleRole::ToggleButton);
    assert!(widget.layout_manager().and_downcast::<gtk::BoxLayout>().is_some());
    assert_eq!(widget.event(), None);

    check_activate(&widget);
}

#[gtk::test]
fn event_widget_orientation() {
    init();

    let widget = glib::Object::new::<GcalEventWidget>();
    let notify = count_notify(&widget, "orientation");

    // Starts with horizontal
    assert_eq!(widget.property::<gtk::Orientation>("orientation"), gtk::Orientation::Horizontal);
    assert!(widget.has_css_class("horizontal"));

    widget.set_property("orientation", gtk::Orientation::Vertical);
    assert_eq!(widget.property::<gtk::Orientation>("orientation"), gtk::Orientation::Vertical);
    assert_eq!(widget.orientation(), gtk::Orientation::Vertical);
    assert_eq!(notify.get(), 1);

    // As in C, it notifies even when unchanged
    widget.set_orientation(gtk::Orientation::Vertical);
    assert_eq!(notify.get(), 2);

    let policy_notify = count_notify(&widget, "timestamp-policy");
    widget.set_timestamp_policy(GcalTimestampPolicy::Start);
    widget.set_timestamp_policy(GcalTimestampPolicy::Start);
    assert_eq!(policy_notify.get(), 1);
    assert_eq!(widget.property::<GcalTimestampPolicy>("timestamp-policy"), GcalTimestampPolicy::Start);
}

#[gtk::test]
fn event_widget_with_event() {
    init();

    with_application(|| {
        let event = stub_event();
        let widget = GcalEventWidget::new(&event);
        let controllers = widget.observe_controllers();
        let drag_source = (0..controllers.n_items())
            .find_map(|i| controllers.item(i).and_downcast::<gtk::DragSource>())
            .unwrap();

        assert_eq!(widget.event().as_ref(), Some(&event));
        assert_eq!(widget.date_start(), event.date_start());
        assert_eq!(widget.date_end(), event.date_end());

        // A timed event in the past, colored by its (white) default color
        assert!(widget.has_css_class("timed"));
        assert!(widget.has_css_class("past"));
        assert!(widget.has_css_class("color-light"));
        assert!(widget.css_classes().iter().any(|class| class.starts_with("color-") && class != "color-light"));

        // The event signal group follows the event's color
        event.set_color(&gdk::RGBA::BLACK);
        assert!(widget.has_css_class("color-dark"));
        assert!(!widget.has_css_class("color-light"));

        // No calendar, so the read-only binding keeps the default phase
        assert_eq!(drag_source.propagation_phase(), gtk::PropagationPhase::Bubble);

        // A press begins the gesture; the drag icon handler takes a GdkDrag and must not run here
        drag_source.emit_by_name::<()>("begin", &[&None::<gdk::EventSequence>]);

        let tooltip = widget.tooltip_markup().unwrap();
        assert!(tooltip.starts_with("<b>Stub event</b>\n"));
        assert!(tooltip.contains("\n\nAt Downtown, 3rd Avenue"));
        assert!(tooltip.ends_with("\n\nBring &lt;snacks&gt; &amp; drinks"));

        // The visible part cannot start before the event or end after it
        let later = event.date_start().add_minutes(30).unwrap();
        widget.set_date_start(&later);
        assert_eq!(widget.date_start(), later);
        assert!(widget.has_css_class("slanted-start"));
        widget.set_date_start(&event.date_start().add_minutes(-30).unwrap());
        assert_eq!(widget.date_start(), later);
        widget.set_date_end(&event.date_end().add_minutes(30).unwrap());
        assert_eq!(widget.date_end(), event.date_end());

        widget.set_orientation(gtk::Orientation::Vertical);
        assert!(widget.has_css_class("vertical"));
        assert!(!widget.has_css_class("horizontal"));

        assert!(widget.equal(&GcalEventWidget::new(&event)));

        widget.set_event(None);
        assert_eq!(widget.event(), None);
    });
}

#[gtk::test]
fn event_widget_preview() {
    init();

    with_application(|| {
        // Popovers need a realized toplevel; it is never shown
        let widget = GcalEventWidget::new(&stub_event());
        let window = gtk::Window::new();
        window.set_child(Some(&widget));
        WidgetExt::realize(&window);

        let actions = Rc::new(RefCell::new(Vec::new()));
        let a = actions.clone();
        widget.show_preview(move |_, action| a.borrow_mut().push(action));

        // The popover is a child of the widget until it is answered
        let popover = widget.last_child().and_downcast::<GcalEventPopover>().unwrap();
        popover.emit_by_name::<()>("edit", &[]);
        assert_eq!(*actions.borrow(), vec![GcalEventPreviewAction::Edit]);
        assert!(popover.parent().is_none());

        // The callback runs once
        popover.emit_by_name::<()>("closed", &[]);
        assert_eq!(actions.borrow().len(), 1);

        let a = actions.clone();
        widget.show_preview(move |_, action| a.borrow_mut().push(action));
        let popover = widget.last_child().and_downcast::<GcalEventPopover>().unwrap();
        popover.popdown();
        popover.emit_by_name::<()>("closed", &[]);
        assert_eq!(*actions.borrow(), vec![GcalEventPreviewAction::Edit, GcalEventPreviewAction::None]);

        window.destroy();
    });
}

#[gtk::test]
fn event_widget_drag_source_phase() {
    init();

    with_application(|| {
        let component = eds::ECalComponent::new_from_string(STUB_EVENT).unwrap();
        let calendar = GcalStubCalendar::new().unwrap();
        let event = GcalEvent::new(Some(&calendar), &component).unwrap();
        let widget = GcalEventWidget::new(&event);

        let controllers = widget.observe_controllers();
        let drag_source = (0..controllers.n_items())
            .find_map(|i| controllers.item(i).and_downcast::<gtk::DragSource>())
            .unwrap();

        // Bound to the calendar's "read-only" through read_only_to_propagation_phase_cb
        assert!(!calendar.is_read_only());
        assert_eq!(drag_source.propagation_phase(), gtk::PropagationPhase::Bubble);
    });
}

/*
 * gcal-event-popover.c
 */

#[gtk::test]
fn event_popover() {
    init();

    with_application(|| {
        let event = stub_event();
        let popover = GcalEventPopover::new(&event);

        let edits = Rc::new(Cell::new(0));
        let e = edits.clone();
        popover.connect_edit(move |_| e.set(e.get() + 1));
        popover.emit_by_name::<()>("edit", &[]);
        assert_eq!(edits.get(), 1);
    });
}

/// Every descendant of type `T`, depth first.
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

/// The description and location labels of `popover`.
fn popover_labels(popover: &GcalEventPopover) -> (gtk::Label, gtk::Label) {
    let scrolled_window = find_all::<gtk::ScrolledWindow>(popover).pop().unwrap();
    let description = find_all::<gtk::Label>(&scrolled_window).pop().unwrap();
    let location = find_all::<gtk::Label>(popover)
        .into_iter()
        .find(|label| label.is_selectable() && !label.wraps())
        .unwrap();
    (description, location)
}

#[gtk::test]
fn event_popover_description_and_location() {
    init();

    with_application(|| {
        // Plain text shows as is
        let event = stub_event();
        event.set_location(Some("Café & <Bar>"));
        let popover = GcalEventPopover::new(&event);
        let (description, location) = popover_labels(&popover);
        assert_eq!(description.text(), "Bring <snacks> & drinks");
        assert_eq!(location.text(), "Café & <Bar>");

        // Markdown is rendered
        let event = stub_event();
        event.set_description(Some("Bring **snacks**\n- and [drinks](https://example.com)"));
        let popover = GcalEventPopover::new(&event);
        let (description, _) = popover_labels(&popover);
        assert_eq!(description.text(), "Bring snacks\n\n• and drinks");
        assert!(description.label().contains("<b>snacks</b>"), "{}", description.label());

        // The placeholder shows only without notes
        let placeholder = |popover: &GcalEventPopover| {
            find_all::<gtk::Label>(popover).into_iter().find(|label| label.label() == "No event notes").unwrap()
        };
        assert!(!placeholder(&popover).get_visible());
        let event = stub_event();
        event.set_description(None);
        assert!(placeholder(&GcalEventPopover::new(&event)).get_visible());

        // Markup in the description keeps its links; a URL location is linked and escaped
        let url = "https://example.com/?a=1&b=2";
        let event = stub_event();
        event.set_description(Some("Agenda<br><a href=\"https://example.com/notes?a=1&amp;b=2\">Notes</a>"));
        event.set_location(Some(url));
        let popover = GcalEventPopover::new(&event);
        let (description, location) = popover_labels(&popover);
        assert_eq!(description.text(), "Agenda\nNotes");
        assert!(description.label().contains("<a href="), "{}", description.label());
        assert_eq!(location.text(), url);
        assert!(location.label().contains("href=\"https://example.com/?a=1&amp;b=2\""), "{}", location.label());

        // Links GtkLabel rejects show as text rather than nothing
        for link in ["<a href=\"https://example.com/?a=1&b=2\">Notes</a>", "<a href=\"https://example.com\" target=\"_blank\">Notes</a>"] {
            let event = stub_event();
            event.set_description(Some(link));
            let popover = GcalEventPopover::new(&event);
            let (description, _) = popover_labels(&popover);
            assert_eq!(description.text(), link);
        }
    });
}

/*
 * gcal-quick-add-popover.c
 */

#[gtk::test]
fn quick_add_popover_range() {
    init();

    with_application(|| {
        let popover = GcalQuickAddPopover::new();
        assert!(popover.range().is_none());

        let today = glib::DateTime::now_local().unwrap();
        let start = glib::DateTime::from_local(today.year(), today.month(), today.day_of_month(), 0, 0, 0.0).unwrap();
        let range = GcalRange::new(&start, &start.add_days(1).unwrap(), GcalRangeType::DateOnly).unwrap();

        popover.set_range(&range);
        assert!(popover.range().unwrap().compare(&range).is_eq());

        let title = popover.child().and_then(|child| child.first_child()).and_downcast::<gtk::Label>().unwrap();
        assert_eq!(title.label(), "New Event Today");

        // All day ranges end the day after their last day
        let two_days = GcalRange::new(&start, &start.add_days(2).unwrap(), GcalRangeType::DateOnly).unwrap();
        popover.set_range(&two_days);
        assert_eq!(title.label(), "New Event from Today to Tomorrow");
    });
}

#[gtk::test]
fn quick_add_popover_last_day_of_month() {
    init();

    with_application(|| {
        let popover = GcalQuickAddPopover::new();
        let events = Rc::new(RefCell::new(Vec::new()));
        let e = events.clone();
        popover.connect_edit_event(move |_, event| e.borrow_mut().push(event.clone()));

        // A single day, as the week header passes it: start and end are the same
        let day = glib::DateTime::from_local(2025, 1, 31, 0, 0, 0.0).unwrap();
        popover.set_range(&GcalRange::new(&day, &day, GcalRangeType::DateOnly).unwrap());

        let edit_button = find_all::<gtk::Button>(&popover)
            .into_iter()
            .find(|button| button.child().and_downcast::<gtk::Label>().is_some_and(|label| label.label() == "_Edit Details"))
            .unwrap();
        edit_button.emit_clicked();

        let event = events.borrow().first().cloned().unwrap();
        assert!(event.all_day());
        assert_eq!(event.date_start(), glib::DateTime::from_utc(2025, 1, 31, 0, 0, 0.0).unwrap());
        assert_eq!(event.date_end(), glib::DateTime::from_utc(2025, 2, 1, 0, 0, 0.0).unwrap());
    });
}

/// The number of handlers connected to `detailed_signal` on `object`.
fn handler_count(object: &impl IsA<glib::Object>, detailed_signal: &str) -> u32 {
    use glib::gobject_ffi;
    use glib::translate::IntoGlib;

    let object = object.upcast_ref::<glib::Object>();
    let (signal_id, detail) = glib::subclass::SignalId::parse_name(detailed_signal, object.type_(), true).unwrap();
    let detail = detail.map_or(0, |quark| quark.into_glib());
    let mask = gobject_ffi::G_SIGNAL_MATCH_ID | gobject_ffi::G_SIGNAL_MATCH_DETAIL;
    let (instance, signal_id) = (object.as_ptr(), signal_id.into_glib());
    let (closure, func, data) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());

    // SAFETY: a live object; every handler blocked here is unblocked again.
    unsafe {
        let n = gobject_ffi::g_signal_handlers_block_matched(instance, mask, signal_id, detail, closure, func, data);
        gobject_ffi::g_signal_handlers_unblock_matched(instance, mask, signal_id, detail, closure, func, data);
        n
    }
}

#[gtk::test]
fn quick_add_popover_rebinds_without_stacking_handlers() {
    init();

    with_application(|| {
        // The manager's calendars model is a GListStore; the stub stands in for a real calendar.
        let calendar = GcalStubCalendar::new().unwrap();
        let manager = kiwi_calendar::utils::utils::gcal_default_application().context().manager();
        manager.calendars_model().downcast::<gio::ListStore>().unwrap().append(&calendar);

        let popover = GcalQuickAddPopover::new();
        let visible_handlers = handler_count(&calendar, "notify::visible");
        let read_only_handlers = handler_count(&calendar, "notify::read-only");
        assert!(visible_handlers > 0);

        // Closing the popover binds the model again
        for _ in 0..3 {
            popover.emit_by_name::<()>("closed", &[]);
        }
        assert_eq!(handler_count(&calendar, "notify::visible"), visible_handlers);
        assert_eq!(handler_count(&calendar, "notify::read-only"), read_only_handlers);
    });
}

/*
 * gcal-search-button.c
 */

#[gtk::test]
fn search_button() {
    init();

    let search_button = glib::Object::new::<GcalSearchButton>();
    assert_eq!(search_button.css_name(), "searchbutton");

    let stack = search_button.child().and_downcast::<gtk::Stack>().unwrap();
    let button = stack.child_by_name("button").and_downcast::<gtk::Button>().unwrap();
    let entry = stack.child_by_name("entry").and_downcast::<gtk::SearchEntry>().unwrap();
    assert_eq!(stack.visible_child_name().as_deref(), Some("button"));

    // The results popover is parented to the button
    let popover = search_button.last_child().and_downcast::<gtk::Popover>().unwrap();
    let list_view = popover
        .child()
        .and_then(|revealer| revealer.first_child())
        .and_downcast::<gtk::ScrolledWindow>()
        .and_then(|scrolled_window| scrolled_window.child())
        .and_downcast::<gtk::ListView>()
        .unwrap();
    let factory = list_view.factory().and_downcast::<gtk::BuilderListItemFactory>().unwrap();
    assert!(factory.scope().is_some_and(|scope| scope.type_().name() == "GtkBuilderRustScope"));

    button.emit_clicked();
    assert_eq!(stack.visible_child_name().as_deref(), Some("entry"));
    assert_eq!(entry.width_chars(), 1);
    assert_eq!(entry.max_width_chars(), 20);

    // Without results the match navigation does nothing
    entry.emit_by_name::<()>("next-match", &[]);
    entry.emit_by_name::<()>("previous-match", &[]);

    search_button.search("Stub");
    assert_eq!(entry.text(), "Stub");

    // Clearing the entry also drops the pending (delayed) search
    entry.emit_by_name::<()>("stop-search", &[]);
    assert_eq!(stack.visible_child_name().as_deref(), Some("button"));
    assert_eq!(entry.text(), "");
    assert_eq!(entry.width_chars(), 0);
    assert_eq!(entry.max_width_chars(), 0);

    // The width from the template is 0, so the entry keeps the default
    button.emit_clicked();
    assert_eq!(entry.max_width_chars(), 20);
}

/*
 * gcal-weather-settings.c
 */

#[gtk::test]
fn weather_settings() {
    init();

    with_application(|| {
        let settings = glib::Object::new::<GcalWeatherSettings>();

        let show_weather_switch = settings.first_child().and_then(|b| b.last_child()).and_downcast::<gtk::Switch>().unwrap();
        let auto_location_switch = settings
            .first_child()
            .and_then(|b| b.next_sibling())
            .and_then(|b| b.last_child())
            .and_downcast::<gtk::Switch>()
            .unwrap();
        let entry = settings.last_child().and_downcast::<gtk::Entry>().unwrap();

        // Turning the weather off makes the other controls insensitive
        show_weather_switch.set_active(false);
        assert!(!auto_location_switch.is_sensitive());
        assert!(!entry.is_sensitive());

        show_weather_switch.set_active(true);
        auto_location_switch.set_active(false);
        assert!(entry.is_sensitive());

        // An unknown location is marked as an error
        entry.set_text("Nowhere");
        assert!(entry.has_css_class("error"));
    });
}

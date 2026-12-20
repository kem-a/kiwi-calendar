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

        // No calendar, so the read-only binding keeps the default phase
        assert_eq!(drag_source.propagation_phase(), gtk::PropagationPhase::Bubble);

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

        let clone = widget.clone_widget();
        assert!(widget.equal(&clone));
        assert_eq!(clone.compare_by_start_date(&widget), -1);
        assert!(clone.compare_by_length(&widget) < 0);
        assert!(clone.sort_events(&widget) < 0);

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
        assert_eq!(popover.property::<Option<GcalEvent>>("event").as_ref(), Some(&event));

        let edits = Rc::new(Cell::new(0));
        let e = edits.clone();
        popover.connect_edit(move |_| e.set(e.get() + 1));
        popover.emit_by_name::<()>("edit", &[]);
        assert_eq!(edits.get(), 1);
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
        let notify = count_notify(&popover, "range");
        assert!(popover.range().is_none());

        let today = glib::DateTime::now_local().unwrap();
        let start = glib::DateTime::from_local(today.year(), today.month(), today.day_of_month(), 0, 0, 0.0).unwrap();
        let range = GcalRange::new(&start, &start.add_days(1).unwrap(), GcalRangeType::DateOnly).unwrap();

        popover.set_range(&range);
        popover.set_range(&range.copy());
        assert_eq!(notify.get(), 1);
        assert_eq!(popover.range().unwrap().compare(&range), 0);
        assert_eq!(popover.property::<Option<GcalRange>>("range").unwrap().compare(&range), 0);

        let title = popover.child().and_then(|child| child.first_child()).and_downcast::<gtk::Label>().unwrap();
        assert_eq!(title.label(), "New Event Today");

        // All day ranges end the day after their last day
        let two_days = GcalRange::new(&start, &start.add_days(2).unwrap(), GcalRangeType::DateOnly).unwrap();
        popover.set_range(&two_days);
        assert_eq!(title.label(), "New Event from Today to Tomorrow");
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

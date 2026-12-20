// Widget tests for the date chooser batch: GcalDateChooserDay, GcalMultiChoice, GcalDateChooser,
// GcalDateChooserRow and GcalDateSelector. No C test exists for these widgets.
//
// GcalDateChooser reaches the application context (gcal_default_application) and uses
// GcalGizmo and GcalStackLabel, so the tests creating one are ignored until those are ported.

use adw::prelude::*;
use gtk::gdk;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::core::timeline_subscriber::GcalTimelineSubscriberExt;
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::gui::common::date_chooser::GcalDateChooser;
use kiwi_calendar::gui::common::date_chooser_day::GcalDateChooserDay;
use kiwi_calendar::gui::common::stack_label::GcalStackLabel;
use kiwi_calendar::gui::event_editor::date_chooser_row::GcalDateChooserRow;
use kiwi_calendar::gui::event_editor::date_selector::GcalDateSelector;
use kiwi_calendar::gui::event_editor::multi_choice::GcalMultiChoice;
use kiwi_calendar::gui::views::view::GcalViewExt;
use kiwi_calendar::utils::utils::{gcal_default_application, gcal_util_is_workday};

/*
 * Auxiliary methods
 */

fn init() {
    kiwi_calendar::testing::init_gtk();
    glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL);
}

thread_local! {
    static APPLICATION: RefCell<Option<GcalApplication>> = const { RefCell::new(None) };
}

/// GcalDateChooser reads the week start from the default application's context.
fn init_with_application() {
    init();

    APPLICATION.with(|application| {
        if application.borrow().is_none() {
            let app = GcalApplication::new();
            app.set_default();
            application.replace(Some(app));
        }
    });
}

fn local(year: i32, month: i32, day: i32) -> glib::DateTime {
    glib::DateTime::from_local(year, month, day, 0, 0, 0.0).unwrap()
}

fn utc(year: i32, month: i32, day: i32) -> glib::DateTime {
    glib::DateTime::from_utc(year, month, day, 0, 0, 0.0).unwrap()
}

fn ymd(date: &glib::DateTime) -> (i32, i32, i32) {
    date.ymd()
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

fn counter() -> (Rc<Cell<u32>>, impl Fn() + 'static) {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    (count, move || c.set(c.get() + 1))
}

fn notify_counter(object: &impl IsA<glib::Object>, property: &str) -> Rc<Cell<u32>> {
    let (count, inc) = counter();
    object.connect_notify_local(Some(property), move |_, _| inc());
    count
}

/// The shortcut of `widget` triggered by `keyval` without modifiers.
fn shortcut_for_key(widget: &impl IsA<gtk::Widget>, keyval: gdk::Key) -> Option<gtk::Shortcut> {
    let controllers = widget.observe_controllers();

    controllers
        .iter::<glib::Object>()
        .map_while(Result::ok)
        .filter_map(|controller| controller.downcast::<gtk::ShortcutController>().ok())
        .flat_map(|controller| {
            // GtkShortcutController reports G_TYPE_OBJECT as its item type.
            controller
                .iter::<glib::Object>()
                .map_while(Result::ok)
                .filter_map(|shortcut| shortcut.downcast::<gtk::Shortcut>().ok())
                .collect::<Vec<_>>()
        })
        .find(|shortcut| {
            shortcut
                .trigger()
                .and_downcast::<gtk::KeyvalTrigger>()
                .is_some_and(|trigger| trigger.keyval() == keyval && trigger.modifiers().is_empty())
        })
}

fn press(widget: &impl IsA<gtk::Widget>, keyval: gdk::Key) -> bool {
    let shortcut = shortcut_for_key(widget, keyval).unwrap_or_else(|| panic!("no shortcut for {keyval:?}"));
    shortcut
        .action()
        .unwrap()
        .activate(gtk::ShortcutActionFlags::empty(), widget, shortcut.arguments().as_ref())
}

/// Runs the default main context until nothing is pending (the chooser's LOW idle included).
fn flush_main_context() {
    let context = glib::MainContext::default();
    while context.iteration(false) {}
}

/// Runs `f` with LC_TIME set to `locale`; false if the locale is not installed.
fn with_lc_time(locale: &str, f: impl FnOnce()) -> bool {
    let name = std::ffi::CString::new(locale).unwrap();

    // SAFETY: the tests run on one thread; the previous locale is restored below.
    let previous = unsafe {
        let previous = libc::setlocale(libc::LC_TIME, std::ptr::null());
        let previous = std::ffi::CStr::from_ptr(previous).to_owned();
        if libc::setlocale(libc::LC_TIME, name.as_ptr()).is_null() {
            return false;
        }
        previous
    };

    f();

    // SAFETY: as above.
    unsafe { libc::setlocale(libc::LC_TIME, previous.as_ptr()) };
    true
}

/*
 * GcalDateChooserDay
 */

#[gtk::test]
fn date_chooser_day_new() {
    init();

    let day = GcalDateChooserDay::new();

    assert!(day.date().is_none());
    assert!(!day.has_dot());
    assert!(!day.dot_visible());
    assert!(day.has_css_class("day"));
    assert!(day.has_css_class("flat"));
}

#[gtk::test]
fn date_chooser_day_set_date() {
    init();

    let day = GcalDateChooserDay::new();

    // Monday 2024-03-04 to Sunday 2024-03-10
    for d in 4..=10 {
        let date = local(2024, 3, d);
        day.set_date(&date);

        assert_eq!(day.date().unwrap(), date);
        assert!(!day.has_css_class("today"));
        assert_eq!(day.has_css_class("non-workday"), !gcal_util_is_workday(date.day_of_week() as u32));

        let label = descendants::<gtk::Label>(&day).into_iter().next().unwrap();
        assert_eq!(label.label(), d.to_string());
    }

    let now = glib::DateTime::now_local().unwrap();
    day.set_date(&now);
    assert!(day.has_css_class("today"));

    day.set_date(&local(2000, 1, 1));
    assert!(!day.has_css_class("today"));
}

#[gtk::test]
fn date_chooser_day_dot() {
    init();

    let day = GcalDateChooserDay::new();
    let has_dot_notify = notify_counter(&day, "has-dot");
    let dot_visible_notify = notify_counter(&day, "dot-visible");

    day.set_has_dot(true);
    assert!(day.has_dot());
    assert!(day.property::<bool>("has-dot"));
    assert_eq!(has_dot_notify.get(), 1);

    day.set_has_dot(true);
    assert_eq!(has_dot_notify.get(), 1);

    day.set_property("dot-visible", true);
    assert!(day.dot_visible());
    assert_eq!(dot_visible_notify.get(), 1);

    day.set_dot_visible(true);
    assert_eq!(dot_visible_notify.get(), 1);

    day.set_has_dot(false);
    day.set_dot_visible(false);
    assert!(!day.has_dot());
    assert!(!day.dot_visible());
    assert_eq!(has_dot_notify.get(), 2);
    assert_eq!(dot_visible_notify.get(), 2);
}

#[gtk::test]
fn date_chooser_day_selected_and_other_month() {
    init();

    let day = GcalDateChooserDay::new();

    day.set_other_month(true);
    assert!(day.has_css_class("other-month"));
    day.set_other_month(false);
    assert!(!day.has_css_class("other-month"));

    day.set_selected(true);
    assert!(day.state_flags().contains(gtk::StateFlags::SELECTED));
    assert!(!day.has_css_class("flat"));

    day.set_selected(false);
    assert!(!day.state_flags().contains(gtk::StateFlags::SELECTED));
    assert!(day.has_css_class("flat"));
}

/*
 * GcalMultiChoice
 */

#[gtk::test]
fn multi_choice_new_and_properties() {
    init();

    let choice = GcalMultiChoice::new();

    assert_eq!(choice.css_name(), "navigator");
    assert_eq!(choice.value(), 0);
    assert_eq!(choice.min_value(), 0);
    assert_eq!(choice.max_value(), 0);
    assert_eq!(choice.category(), "");
    assert!(choice.previous_button_tooltip().is_none());
    assert!(choice.next_button_tooltip().is_none());
    assert!(choice.popover().is_none());
    assert!(choice.string_list().is_none());
    assert!(choice.is_focusable());

    let min_notify = notify_counter(&choice, "min-value");
    let max_notify = notify_counter(&choice, "max-value");
    choice.set_min_value(-5);
    choice.set_min_value(-5);
    choice.set_property("max-value", 7);
    assert_eq!(choice.min_value(), -5);
    assert_eq!(choice.property::<i32>("max-value"), 7);
    assert_eq!(min_notify.get(), 1);
    assert_eq!(max_notify.get(), 1);

    let category_notify = notify_counter(&choice, "category");
    choice.set_category(Some("Month"));
    choice.set_category(Some("Month"));
    assert_eq!(choice.category(), "Month");
    assert_eq!(choice.property::<String>("category"), "Month");
    assert_eq!(category_notify.get(), 1);

    // The template binds the tooltips of the previous and next buttons.
    choice.set_previous_button_tooltip(Some("Previous Month"));
    choice.set_property("next-button-tooltip", "Next Month");
    let buttons = descendants::<gtk::Button>(&choice);
    assert_eq!(buttons.len(), 2);
    assert_eq!(buttons[0].tooltip_text().unwrap(), "Previous Month");
    assert_eq!(buttons[1].tooltip_text().unwrap(), "Next Month");
    assert_eq!(buttons[0].action_name().unwrap(), "multi-choice.down");
    assert_eq!(buttons[1].action_name().unwrap(), "multi-choice.up");

    // The popover makes the label button targetable.
    let button = descendants::<adw::Bin>(&choice).into_iter().find(|bin| bin.css_name() == "button").unwrap();
    assert!(!button.can_target());

    let popover_notify = notify_counter(&choice, "popover");
    let popover = gtk::Popover::new();
    choice.set_popover(Some(&popover));
    choice.set_popover(Some(&popover));
    assert_eq!(choice.popover().as_ref(), Some(&popover));
    assert_eq!(choice.property::<Option<gtk::Popover>>("popover").as_ref(), Some(&popover));
    assert_eq!(popover_notify.get(), 1);
    assert!(button.can_target());

    choice.set_popover(None);
    assert!(choice.popover().is_none());
    assert!(!button.can_target());
    assert_eq!(popover_notify.get(), 2);
}

#[gtk::test]
fn multi_choice_activate_signal() {
    init();

    let choice = GcalMultiChoice::new();
    let (activated, inc) = counter();
    choice.connect_activate(move |_| inc());

    // gtk_widget_activate() emits the class activate signal.
    assert!(choice.activate());
    assert_eq!(activated.get(), 1);

    choice.emit_by_name::<()>("activate", &[]);
    assert_eq!(activated.get(), 2);

    // gcal_util_create_activate_signal_and_shortcuts binds these keys to "activate".
    for (i, keyval) in [gdk::Key::space, gdk::Key::KP_Space, gdk::Key::Return, gdk::Key::ISO_Enter, gdk::Key::KP_Enter]
        .into_iter()
        .enumerate()
    {
        let shortcut = shortcut_for_key(&choice, keyval).unwrap();
        let action = shortcut.action().and_downcast::<gtk::SignalAction>().unwrap();
        assert_eq!(action.signal_name(), "activate");

        assert!(press(&choice, keyval));
        assert_eq!(activated.get(), 3 + i as u32);
    }
}

#[gtk::test]
fn multi_choice_up_down_key_bindings() {
    init();

    let choice = GcalMultiChoice::new();

    for (keyval, action_name) in [(gdk::Key::Up, "multi-choice.up"), (gdk::Key::Down, "multi-choice.down")] {
        let shortcut = shortcut_for_key(&choice, keyval).unwrap();
        let action = shortcut.action().and_downcast::<gtk::NamedAction>().unwrap();
        assert_eq!(action.action_name(), action_name);
    }

    let (wrapped, inc_wrapped) = counter();
    let (user_changed, inc_user_changed) = counter();
    choice.connect_wrapped(move |_| inc_wrapped());
    choice.connect_user_changed(move |_| inc_user_changed());

    // With min == max == 0 every step wraps back to 0, so the label is not touched.
    assert!(press(&choice, gdk::Key::Up));
    assert_eq!(choice.value(), 0);
    assert_eq!(wrapped.get(), 1);
    assert_eq!(user_changed.get(), 1);

    assert!(press(&choice, gdk::Key::Down));
    assert_eq!(choice.value(), 0);
    assert_eq!(wrapped.get(), 2);
    assert_eq!(user_changed.get(), 2);
}

#[gtk::test]
fn multi_choice_template_callbacks() {
    init();

    let choice = GcalMultiChoice::new();
    let button = descendants::<adw::Bin>(&choice).into_iter().find(|bin| bin.css_name() == "button").unwrap();

    // "released" (swapped with the template object) outside the unallocated widget only resets
    // the gesture.
    let gesture = choice
        .observe_controllers()
        .iter::<glib::Object>()
        .map_while(Result::ok)
        .find_map(|controller| controller.downcast::<gtk::GestureClick>().ok())
        .unwrap();
    let (activated, inc) = counter();
    choice.connect_activate(move |_| inc());
    gesture.emit_by_name::<()>("released", &[&1i32, &5.0f64, &5.0f64]);
    assert_eq!(activated.get(), 0);

    // The state_flags_changed vfunc and the button's "state-flags-changed" handler.
    choice.set_state_flags(gtk::StateFlags::FOCUSED, false);
    assert!(choice.state_flags().contains(gtk::StateFlags::FOCUS_VISIBLE));

    let popover = gtk::Popover::new();
    choice.set_popover(Some(&popover));
    button.set_state_flags(gtk::StateFlags::CHECKED, false);
    assert!(!button.state_flags().contains(gtk::StateFlags::CHECKED));

    choice.set_popover(None);
    button.set_state_flags(gtk::StateFlags::PRELIGHT, false);
    assert!(!button.state_flags().contains(gtk::StateFlags::PRELIGHT));
}

fn stack_label_text(choice: &GcalMultiChoice) -> String {
    descendants::<GcalStackLabel>(choice).into_iter().next().unwrap().label().to_string()
}

#[gtk::test]
fn multi_choice_values_and_wrapping() {
    init();

    let choice = GcalMultiChoice::new();
    choice.set_max_value(11);

    let value_notify = notify_counter(&choice, "value");
    let (wrapped, inc_wrapped) = counter();
    let (user_changed, inc_user_changed) = counter();
    choice.connect_wrapped(move |_| inc_wrapped());
    choice.connect_user_changed(move |_| inc_user_changed());

    choice.set_value(50);
    assert_eq!(choice.value(), 11);
    assert_eq!(value_notify.get(), 1);
    assert_eq!(stack_label_text(&choice), "11");

    choice.set_value(11);
    assert_eq!(value_notify.get(), 1);

    choice.activate_action("multi-choice.up", None).unwrap();
    assert_eq!(choice.value(), 0);
    assert_eq!(wrapped.get(), 1);
    assert_eq!(user_changed.get(), 1);

    assert!(press(&choice, gdk::Key::Down));
    assert_eq!(choice.value(), 11);
    assert_eq!(wrapped.get(), 2);
    assert_eq!(user_changed.get(), 2);

    assert!(press(&choice, gdk::Key::Down));
    assert_eq!(choice.value(), 10);
    assert_eq!(wrapped.get(), 2);
    assert_eq!(user_changed.get(), 3);

    choice.set_value(-3);
    assert_eq!(choice.value(), 0);

    // Labels come from the string list, then from the format callback.
    let list = gtk::StringList::new(&["zero", "one", "two"]);
    let list_notify = notify_counter(&choice, "string-list");
    choice.set_string_list(&list);
    choice.set_string_list(&list);
    assert_eq!(list_notify.get(), 1);
    assert_eq!(choice.string_list().as_ref(), Some(&list));

    choice.set_value(1);
    assert_eq!(stack_label_text(&choice), "one");
    choice.set_value(5);
    assert_eq!(stack_label_text(&choice), "5");

    choice.set_format_callback(|_, value| format!("<{value}>"));
    assert_eq!(stack_label_text(&choice), "<5>");

    // Value callbacks replace the +1/-1 steps.
    fn prev(value: i32) -> i32 {
        value - 4
    }
    fn next(value: i32) -> i32 {
        value + 4
    }
    choice.set_value_callbacks(prev, next);
    choice.activate_action("multi-choice.up", None).unwrap();
    assert_eq!(choice.value(), 9);
    choice.activate_action("multi-choice.up", None).unwrap();
    assert_eq!(choice.value(), 1);
    assert_eq!(wrapped.get(), 3);
    choice.activate_action("multi-choice.down", None).unwrap();
    assert_eq!(choice.value(), 9);
    assert_eq!(wrapped.get(), 4);

    // CLAMP with min > max (a transient state while properties are set) does not panic.
    choice.set_min_value(20);
    choice.set_value(5);
    assert_eq!(choice.value(), 20);
}

/*
 * GcalDateChooser
 */

fn day_widgets(chooser: &GcalDateChooser) -> Vec<GcalDateChooserDay> {
    let days = descendants::<GcalDateChooserDay>(chooser);
    assert_eq!(days.len(), 42);
    days
}

/// The month and year choices outside the popover.
fn split_choices(chooser: &GcalDateChooser) -> (GcalMultiChoice, GcalMultiChoice, GcalMultiChoice) {
    let choices: Vec<GcalMultiChoice> = descendants::<GcalMultiChoice>(chooser)
        .into_iter()
        .filter(|choice| choice.ancestor(gtk::Popover::static_type()).is_none())
        .collect();
    assert_eq!(choices.len(), 3);
    (choices[0].clone(), choices[1].clone(), choices[2].clone())
}

#[gtk::test]
fn date_chooser_new() {
    init_with_application();

    let chooser = GcalDateChooser::new();
    let today = glib::DateTime::now_local().unwrap();

    assert_eq!(chooser.css_name(), "datechooser");
    assert_eq!(ymd(&chooser.date()), ymd(&today));
    assert_eq!(chooser.time_direction(), gtk::Orientation::Vertical);
    assert!(chooser.show_heading());
    assert!(chooser.show_day_names());
    assert!(chooser.show_week_numbers());
    assert!(chooser.show_selected_week());
    assert!(chooser.show_events());
    assert!(chooser.split_month_year());
    assert!(chooser.children_by_uuid(Default::default(), "uid").is_empty());

    let (month_choice, year_choice, combined_choice) = split_choices(&chooser);
    assert!(month_choice.is_visible());
    assert!(year_choice.is_visible());
    assert!(!combined_choice.is_visible());
    assert_eq!(month_choice.value(), today.month() - 1);
    assert_eq!(year_choice.value(), today.year());
    assert_eq!(month_choice.string_list().unwrap().n_items(), 12);
    assert!(combined_choice.popover().is_some());

    chooser.set_split_month_year(false);
    assert!(month_choice.is_visible() == false && combined_choice.is_visible());
    chooser.set_show_heading(false);
    assert!(!month_choice.is_visible() && !combined_choice.is_visible());

    // The selected day is today.
    let selected: Vec<_> = day_widgets(&chooser)
        .into_iter()
        .filter(|day| day.state_flags().contains(gtk::StateFlags::SELECTED))
        .collect();
    assert_eq!(selected.len(), 1);
    assert_eq!(ymd(&selected[0].date().unwrap()), ymd(&today));
    assert!(selected[0].has_css_class("today"));
}

#[gtk::test]
fn date_chooser_month_navigation() {
    init_with_application();

    let chooser = GcalDateChooser::new();
    let (range_changed, inc) = counter();
    chooser.connect_range_changed(move |_| inc());
    let active_date_notify = notify_counter(&chooser, "active-date");

    chooser.set_date(&local(2024, 1, 31));
    assert_eq!(ymd(&chooser.date()), (2024, 1, 31));
    assert_eq!(ymd(&chooser.property::<glib::DateTime>("active-date")), (2024, 1, 31));
    assert_eq!(range_changed.get(), 1);
    assert_eq!(active_date_notify.get(), 1);

    // Same date: nothing happens.
    chooser.set_date(&local(2024, 1, 31));
    assert_eq!(active_date_notify.get(), 1);

    // Another day of the same month keeps the range.
    chooser.set_date(&local(2024, 1, 15));
    assert_eq!(range_changed.get(), 1);
    assert_eq!(active_date_notify.get(), 2);

    chooser.set_date(&local(2024, 1, 31));
    assert_eq!(ymd(&chooser.next_date()), (2024, 2, 29));
    assert_eq!(ymd(&chooser.previous_date()), (2023, 12, 31));

    chooser.set_property("active-date", chooser.next_date());
    assert_eq!(ymd(&chooser.date()), (2024, 2, 29));
    assert_eq!(range_changed.get(), 2);

    let (month_choice, year_choice, combined_choice) = split_choices(&chooser);
    assert_eq!(month_choice.value(), 1);
    assert_eq!(year_choice.value(), 2024);

    // The range covers the 42 visible days.
    let range = chooser.range();
    let days = day_widgets(&chooser);
    assert_eq!(range.start(), days[0].date().unwrap());
    assert_eq!(range.end(), days[0].date().unwrap().add_days(42).unwrap());
    assert!(range.start() <= local(2024, 2, 1));
    assert!(range.end() > local(2024, 2, 29));

    // The month buttons move to the first day of the next or previous month and wrap the year.
    month_choice.activate_action("multi-choice.up", None).unwrap();
    assert_eq!(ymd(&chooser.date()), (2024, 3, 1));

    chooser.set_date(&local(2024, 12, 15));
    month_choice.activate_action("multi-choice.up", None).unwrap();
    assert_eq!(ymd(&chooser.date()), (2025, 1, 1));
    assert_eq!(year_choice.value(), 2025);
    assert_eq!(month_choice.value(), 0);

    month_choice.activate_action("multi-choice.down", None).unwrap();
    assert_eq!(ymd(&chooser.date()), (2024, 12, 1));

    year_choice.activate_action("multi-choice.up", None).unwrap();
    assert_eq!(ymd(&chooser.date()), (2025, 12, 1));

    // The combined choice steps by month through its value callbacks.
    combined_choice.activate_action("multi-choice.up", None).unwrap();
    assert_eq!(ymd(&chooser.date()), (2026, 1, 1));
    combined_choice.activate_action("multi-choice.down", None).unwrap();
    combined_choice.activate_action("multi-choice.down", None).unwrap();
    assert_eq!(ymd(&chooser.date()), (2025, 11, 1));
}

#[gtk::test]
fn date_chooser_day_selection() {
    init_with_application();

    let chooser = GcalDateChooser::new();
    chooser.set_date(&local(2024, 2, 15));

    let days = day_widgets(&chooser);
    let selected = |days: &[GcalDateChooserDay]| -> Vec<(i32, i32, i32)> {
        days.iter()
            .filter(|day| day.state_flags().contains(gtk::StateFlags::SELECTED))
            .map(|day| ymd(&day.date().unwrap()))
            .collect()
    };
    assert_eq!(selected(&days), vec![(2024, 2, 15)]);

    let (range_changed, inc) = counter();
    chooser.connect_range_changed(move |_| inc());

    let day = days.iter().find(|day| ymd(&day.date().unwrap()) == (2024, 2, 10)).unwrap();
    day.emit_clicked();
    assert_eq!(ymd(&chooser.date()), (2024, 2, 10));
    assert_eq!(selected(&days), vec![(2024, 2, 10)]);
    assert!(!day.has_css_class("flat"));
    assert_eq!(range_changed.get(), 0);

    // A day of the next month moves the grid to that month.
    let day = days.iter().find(|day| day.has_css_class("other-month") && day.date().unwrap().month() == 3).unwrap();
    let date = day.date().unwrap();
    day.emit_clicked();
    assert_eq!(ymd(&chooser.date()), ymd(&date));
    assert_eq!(range_changed.get(), 1);
    let first_of_march = days.iter().find(|day| ymd(&day.date().unwrap()) == (2024, 3, 1)).unwrap();
    assert!(!first_of_march.has_css_class("other-month"));

    // The selected week is highlighted unless show-selected-week is off.
    let current_weeks = || {
        descendants::<adw::Bin>(&chooser)
            .into_iter()
            .filter(|bin| bin.has_css_class("current-week") && bin.is_visible())
            .count()
    };
    assert_eq!(current_weeks(), 1);
    chooser.set_show_selected_week(false);
    assert_eq!(current_weeks(), 0);
}

#[gtk::test]
fn date_chooser_first_weekday() {
    init_with_application();

    let context = gcal_default_application().context();
    let week_start = context.week_start_day() as i32 % 7;

    let chooser = GcalDateChooser::new();
    // February 2026 starts on a Sunday.
    chooser.set_date(&local(2026, 2, 14));

    let days = day_widgets(&chooser);
    assert_eq!(days[0].date().unwrap().day_of_week() % 7, week_start);
    for (i, day) in days.iter().enumerate() {
        assert_eq!(day.date().unwrap(), days[0].date().unwrap().add_days(i as i32).unwrap());
        assert_eq!(day.has_css_class("other-month"), day.date().unwrap().month() != 2);
    }
    if week_start == 0 {
        // A month starting on the first weekday gets a full week of the previous month.
        assert_eq!(ymd(&days[0].date().unwrap()), (2026, 1, 25));
        assert_eq!(ymd(&days[7].date().unwrap()), (2026, 2, 1));
    }

    // Weekday names start at the week start ("S M T W T F S" in C for Sunday).
    let names: Vec<String> = descendants::<gtk::Label>(&chooser)
        .into_iter()
        .filter(|label| label.has_css_class("weekday") && !label.label().is_empty())
        .map(|label| label.label().to_string())
        .collect();
    let all = ["S", "M", "T", "W", "T", "F", "S"];
    let expected: Vec<String> = (0..7).map(|i| all[(i + week_start as usize) % 7].to_string()).collect();
    assert_eq!(names, expected);

    // Week numbers are the ISO weeks of each row's last day.
    let week_numbers: Vec<String> = descendants::<gtk::Label>(&chooser)
        .into_iter()
        .filter(|label| label.has_css_class("weeknum") && label.label() != "99")
        .map(|label| label.label().to_string())
        .collect();
    let expected: Vec<String> =
        (0..6).map(|row| days[row * 7 + 6].date().unwrap().week_of_year().to_string()).collect();
    assert_eq!(week_numbers, expected);

    // A change of the week start recomputes the grid.
    context.notify("week-start-day");
    chooser.first_weekday_changed();
    assert_eq!(days[0].date().unwrap().day_of_week() % 7, week_start);
    assert_eq!(ymd(&chooser.date()), (2026, 2, 14));
}

#[gtk::test]
fn date_chooser_show_properties() {
    init_with_application();

    let chooser = GcalDateChooser::new();
    let weeknums = || {
        descendants::<gtk::Label>(&chooser)
            .into_iter()
            .filter(|label| label.has_css_class("weeknum") && label.label() != "99")
            .filter(|label| label.is_visible())
            .count()
    };
    let weekdays = || {
        descendants::<gtk::Label>(&chooser)
            .into_iter()
            .filter(|label| label.has_css_class("weekday") && !label.label().is_empty())
            .filter(|label| label.is_visible())
            .count()
    };
    assert_eq!(weeknums(), 6);
    assert_eq!(weekdays(), 7);

    // show-week-numbers is not explicit-notify (as in C), so every set through the property
    // notifies, as g_object_set does in C. The generated set_show_week_numbers() goes through the
    // property too, unlike the C function, which returns early on an unchanged value.
    let notify = notify_counter(&chooser, "show-week-numbers");
    chooser.set_show_week_numbers(false);
    assert_eq!(notify.get(), 1);
    chooser.set_show_week_numbers(false);
    assert_eq!(notify.get(), 2);
    assert_eq!(weeknums(), 0);

    chooser.set_property("show-day-names", false);
    assert_eq!(weekdays(), 0);

    let heading_notify = notify_counter(&chooser, "show-heading");
    chooser.set_property("show-heading", false);
    chooser.set_property("show-heading", false);
    assert_eq!(heading_notify.get(), 1);

    // has-dot follows show-events.
    assert!(day_widgets(&chooser).iter().all(|day| day.has_dot()));
    chooser.set_show_events(false);
    assert!(day_widgets(&chooser).iter().all(|day| !day.has_dot()));
}

#[gtk::test]
fn date_chooser_event_indicators() {
    init_with_application();

    let chooser = GcalDateChooser::new();
    chooser.set_date(&local(2024, 2, 15));

    let component = eds::ECalComponent::new_from_string(
        "BEGIN:VEVENT\n\
         SUMMARY:Indicator\n\
         UID:indicator@uid\n\
         DTSTART:20240220T100000Z\n\
         DTEND:20240220T110000Z\n\
         END:VEVENT\n",
    )
    .unwrap();
    let event = GcalEvent::new(None, &component).unwrap();

    // GcalTimeline hands subscribers a GtkSortListModel.
    let model = gio::ListStore::new::<GcalEvent>();
    model.append(&event);
    let sorted = gtk::SortListModel::new(Some(model.clone()), None::<gtk::Sorter>);
    chooser.set_model(sorted.upcast_ref());
    flush_main_context();

    let event_day = ymd(&event.date_start().to_local().unwrap());
    for day in day_widgets(&chooser) {
        assert_eq!(day.dot_visible(), ymd(&day.date().unwrap()) == event_day, "{:?}", ymd(&day.date().unwrap()));
    }

    // "items-changed" queues another update.
    model.remove_all();
    flush_main_context();
    assert!(day_widgets(&chooser).iter().all(|day| !day.dot_visible()));
}

#[gtk::test]
fn date_chooser_drop_text() {
    init_with_application();

    let chooser = GcalDateChooser::new();
    chooser.set_date(&local(2024, 2, 15));

    let drop_target = chooser
        .observe_controllers()
        .iter::<glib::Object>()
        .map_while(Result::ok)
        .find_map(|controller| controller.downcast::<gtk::DropTarget>().ok())
        .unwrap();
    let drop = |text: &str| {
        // The "drop" argument is a boxed GValue holding the string.
        let inner = text.to_value();
        // SAFETY: G_TYPE_VALUE is a boxed type; g_value_set_boxed copies `inner`.
        let outer = unsafe {
            use glib::translate::*;
            let mut outer = glib::Value::from_type(from_glib(glib::gobject_ffi::g_value_get_type()));
            glib::gobject_ffi::g_value_set_boxed(outer.to_glib_none_mut().0, inner.to_glib_none().0 as *const _);
            outer
        };
        drop_target.emit_by_name_with_values("drop", &[outer, 0.0f64.to_value(), 0.0f64.to_value()])
            .unwrap()
            .get::<bool>()
            .unwrap()
    };

    assert!(!drop("not a date"));
    assert_eq!(ymd(&chooser.date()), (2024, 2, 15));

    let text = local(2023, 5, 17).format("%x").unwrap();
    assert!(drop(&text));
    assert_eq!(ymd(&chooser.date()), (2023, 5, 17));

    // Without the heading only the day of the dropped date is used.
    chooser.set_show_heading(false);
    let text = local(2021, 8, 9).format("%x").unwrap();
    assert!(drop(&text));
    assert_eq!(ymd(&chooser.date()), (2023, 5, 9));
}

#[gtk::test]
fn date_chooser_keyboard_focus() {
    init_with_application();

    let chooser = GcalDateChooser::new();
    chooser.set_date(&local(2024, 2, 15));
    let window = gtk::Window::new();
    window.set_child(Some(&chooser));

    let gizmo = descendants::<kiwi_calendar::gui::gizmo::GcalGizmo>(&chooser).into_iter().next().unwrap();
    let focused_date = || gtk::prelude::RootExt::focus(&window).and_downcast::<GcalDateChooserDay>().map(|day| ymd(&day.date().unwrap()));

    // Tab enters the grid on the selected day.
    assert!(gizmo.child_focus(gtk::DirectionType::TabForward));
    assert_eq!(focused_date(), Some((2024, 2, 15)));

    // Left and right move between days.
    assert!(gizmo.child_focus(gtk::DirectionType::Right));
    assert_eq!(focused_date(), Some((2024, 2, 16)));
    assert!(gizmo.child_focus(gtk::DirectionType::Left));
    assert!(gizmo.child_focus(gtk::DirectionType::Left));
    assert_eq!(focused_date(), Some((2024, 2, 14)));

    // Tab leaves the grid once a day has the focus.
    assert!(!gizmo.child_focus(gtk::DirectionType::TabForward));

    window.destroy();
}

/*
 * GcalDateChooserRow
 */

fn row_parse(row: &GcalDateChooserRow) {
    // The template parses the text when the focus leaves the row.
    let controller = row
        .observe_controllers()
        .iter::<glib::Object>()
        .map_while(Result::ok)
        .find_map(|controller| controller.downcast::<gtk::EventControllerFocus>().ok())
        .unwrap();
    controller.notify("contains-focus");
}

#[gtk::test]
fn date_chooser_row_text() {
    init_with_application();

    let row = glib::Object::new::<GcalDateChooserRow>();
    let notify = notify_counter(&row, "date");

    let chooser = descendants::<GcalDateChooser>(&row).into_iter().next().unwrap();
    assert!(!chooser.show_events());
    assert!(!chooser.show_selected_week());

    row.set_date(&glib::DateTime::from_local(2024, 3, 5, 15, 30, 0.0).unwrap());
    assert_eq!(row.date(), utc(2024, 3, 5));
    assert_eq!(row.property::<glib::DateTime>("date"), utc(2024, 3, 5));
    assert_eq!(row.text(), utc(2024, 3, 5).format("%x").unwrap());
    // Once from the chooser's active-date, once from set_date.
    assert_eq!(notify.get(), 2);

    // Picking a day in the popover updates the text.
    let day = descendants::<GcalDateChooserDay>(&chooser)
        .into_iter()
        .find(|day| ymd(&day.date().unwrap()) == (2024, 3, 20))
        .unwrap();
    day.emit_clicked();
    assert_eq!(ymd(&row.date()), (2024, 3, 20));
    assert_eq!(row.text(), local(2024, 3, 20).format("%x").unwrap());
}

#[gtk::test]
fn date_chooser_row_parse() {
    init_with_application();

    let row = glib::Object::new::<GcalDateChooserRow>();
    row.set_date(&utc(2024, 3, 5));

    let mut tested = 0;
    for locale in ["C", "en_US.UTF-8", "de_DE.UTF-8", "lv_LV.UTF-8"] {
        tested += with_lc_time(locale, || {
            let typed = utc(2023, 11, 28).format("%x").unwrap();
            row.set_text(&typed);
            row_parse(&row);
            assert_eq!(row.date(), utc(2023, 11, 28), "{locale}: {typed}");
            assert_eq!(row.text(), typed, "{locale}");

            // Invalid text restores the current date.
            row.set_text("not a date");
            row_parse(&row);
            assert_eq!(row.date(), utc(2023, 11, 28), "{locale}");
            assert_eq!(row.text(), typed, "{locale}");

            row.set_date(&utc(2024, 3, 5));
        }) as u32;
    }
    assert!(tested >= 2);
}

/*
 * GcalDateSelector
 */

#[gtk::test]
fn date_selector_text_and_parse() {
    init_with_application();

    let selector = GcalDateSelector::new();
    let notify = notify_counter(&selector, "date");

    // Unlike the row, the selector keeps the time zone of the date it is given.
    let date = local(2024, 7, 9);
    selector.set_date(&date);
    assert_eq!(selector.date(), date);
    assert_eq!(selector.property::<glib::DateTime>("date"), date);
    assert_eq!(selector.text(), date.format("%x").unwrap());
    assert_eq!(notify.get(), 2);

    let mut tested = 0;
    for locale in ["C", "en_US.UTF-8", "de_DE.UTF-8", "lv_LV.UTF-8"] {
        tested += with_lc_time(locale, || {
            let typed = local(2025, 1, 30).format("%x").unwrap();
            selector.set_text(&typed);
            selector.emit_activate();
            assert_eq!(ymd(&selector.date()), (2025, 1, 30), "{locale}: {typed}");
            assert_eq!(selector.text(), typed, "{locale}");

            selector.set_text("not a date");
            selector.emit_activate();
            assert_eq!(ymd(&selector.date()), (2025, 1, 30), "{locale}");
            assert_eq!(selector.text(), typed, "{locale}");

            selector.set_date(&date);
        }) as u32;
    }
    assert!(tested >= 2);

    // The day buttons of the popover set the date.
    let chooser = descendants::<GcalDateChooser>(&selector).into_iter().next().unwrap();
    assert!(!chooser.show_events());
    let day = descendants::<GcalDateChooserDay>(&chooser)
        .into_iter()
        .find(|day| ymd(&day.date().unwrap()) == (2024, 7, 1))
        .unwrap();
    day.emit_clicked();
    assert_eq!(ymd(&selector.date()), (2024, 7, 1));
    assert_eq!(selector.text(), local(2024, 7, 1).format("%x").unwrap());
}

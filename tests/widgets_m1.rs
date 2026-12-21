// Widget tests for batch M1: month view row, month cell and month popover.
//
// The row only builds its event widgets once mapped, so layout tests put it in a window and then
// measure and allocate it by hand at fixed sizes.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use glib::translate::IntoGlib;
use gtk::gdk;
use gtk::prelude::*;

use common::stub_calendar::GcalStubCalendar;
use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::core::range::{GcalRange, GcalRangeType};
use kiwi_calendar::core::recurrence::GcalRecurrenceModType;
use kiwi_calendar::enums::GcalTimestampPolicy;
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::gui::event_widget::GcalEventWidget;
use kiwi_calendar::gui::event_widget_pool::GcalEventWidgetPool;
use kiwi_calendar::gui::views::month_cell::GcalMonthCell;
use kiwi_calendar::gui::views::month_popover::GcalMonthPopover;
use kiwi_calendar::gui::views::month_view_row::GcalMonthViewRow;
use kiwi_calendar::utils::utils::{gcal_default_application, gcal_util_is_workday};

fn init() {
    kiwi_calendar::testing::init_gtk();
    glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL);
}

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

/// Counts "notify::<name>" emissions.
fn count_notify(object: &impl IsA<glib::Object>, name: &str) -> Rc<Cell<u32>> {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    object.connect_notify_local(Some(name), move |_, _| c.set(c.get() + 1));
    count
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

fn find<T: IsA<gtk::Widget>>(widget: &impl IsA<gtk::Widget>) -> T {
    find_all::<T>(widget).into_iter().next().expect("descendant of the requested type")
}

/// The descendant label with CSS class `class`.
fn label_with_class(widget: &impl IsA<gtk::Widget>, class: &str) -> gtk::Label {
    find_all::<gtk::Label>(widget).into_iter().find(|label| label.has_css_class(class)).expect("a styled label")
}

/// Measures both orientations, then allocates `width` x `height`.
fn measure_and_allocate(widget: &impl IsA<gtk::Widget>, width: i32, height: i32) {
    widget.measure(gtk::Orientation::Horizontal, -1);
    widget.measure(gtk::Orientation::Vertical, width);
    widget.allocate(width, height, -1, None);
}

fn create_event(ics: &str) -> GcalEvent {
    let component = eds::ECalComponent::new_from_string(ics).expect("valid iCalendar string");
    let calendar = GcalStubCalendar::new().unwrap();
    GcalEvent::new(Some(&calendar), &component).unwrap()
}

fn local(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> glib::DateTime {
    glib::DateTime::from_local(year, month, day, hour, minute, 0.0).unwrap()
}

fn utc(year: i32, month: i32, day: i32) -> glib::DateTime {
    glib::DateTime::from_utc(year, month, day, 0, 0, 0.0).unwrap()
}

fn ics_time(date_time: &glib::DateTime) -> String {
    date_time.to_utc().unwrap().format("%Y%m%dT%H%M%SZ").unwrap().to_string()
}

/// A timed event; the times are local, written as UTC.
fn timed_event(summary: &str, start: &glib::DateTime, end: &glib::DateTime) -> GcalEvent {
    create_event(&format!(
        "BEGIN:VEVENT\nSUMMARY:{summary}\nUID:{summary}@m1\nDTSTAMP:19970114T170000Z\nDTSTART:{}\nDTEND:{}\nEND:VEVENT\n",
        ics_time(start),
        ics_time(end)
    ))
}

/// An all-day event from `start` to `end` (exclusive), as `YYYYMMDD`.
fn all_day_event(summary: &str, start: &str, end: &str) -> GcalEvent {
    create_event(&format!(
        "BEGIN:VEVENT\nSUMMARY:{summary}\nUID:{summary}@m1\nDTSTAMP:19970114T170000Z\nDTSTART;VALUE=DATE:{start}\nDTEND;VALUE=DATE:{end}\nEND:VEVENT\n"
    ))
}

fn store(events: &[&GcalEvent]) -> gio::ListStore {
    let store = gio::ListStore::new::<GcalEvent>();
    for event in events {
        store.append(*event);
    }
    store
}

/// Monday 2025-03-03 to Monday 2025-03-10, local time, as the month view builds week ranges.
fn week_range() -> GcalRange {
    GcalRange::new(&local(2025, 3, 3, 0, 0), &local(2025, 3, 10, 0, 0), GcalRangeType::Default).unwrap()
}

fn row_cells(row: &GcalMonthViewRow) -> Vec<GcalMonthCell> {
    std::iter::successors(row.first_child(), |child| child.next_sibling())
        .filter_map(|child| child.downcast::<GcalMonthCell>().ok())
        .collect()
}

fn row_event_widgets(row: &GcalMonthViewRow) -> Vec<GcalEventWidget> {
    std::iter::successors(row.first_child(), |child| child.next_sibling())
        .filter_map(|child| child.downcast::<GcalEventWidget>().ok())
        .collect()
}

/// The widgets showing `event`, left to right.
fn widgets_of(row: &GcalMonthViewRow, event: &GcalEvent) -> Vec<GcalEventWidget> {
    let mut widgets = row.children_by_uuid(GcalRecurrenceModType::ThisOnly, &event.uid());
    widgets.sort_by_key(|widget| bounds(row, widget).0);
    widgets
}

/// (x, y, width, height) of `widget` in `row` coordinates.
fn bounds(row: &GcalMonthViewRow, widget: &impl IsA<gtk::Widget>) -> (i32, i32, i32, i32) {
    let rect = widget.compute_bounds(row).unwrap();
    (rect.x() as i32, rect.y() as i32, rect.width() as i32, rect.height() as i32)
}

fn min_height(widget: &impl IsA<gtk::Widget>) -> i32 {
    widget.measure(gtk::Orientation::Vertical, -1).0
}

/// Runs pending tick callbacks as the next frame would. Frames stop coming while the test
/// window is not on screen (a locked session), so waiting for them is not reliable.
fn run_frame(row: &GcalMonthViewRow) {
    row.frame_clock().expect("a realized row").emit_by_name::<()>("update", &[]);
}

/// Puts `row` in a window and waits until it is mapped (which lays out its event widgets).
fn map_in_window(row: &GcalMonthViewRow) -> gtk::Window {
    let window = gtk::Window::new();
    window.set_default_size(700, 600);
    window.set_child(Some(row));
    window.present();
    assert!(iterate_until(|| row.is_mapped()), "window not mapped");
    window
}

/*
 * gcal-month-cell.c
 */

const ACTIVATE_KEYVALS: [gdk::Key; 5] =
    [gdk::Key::space, gdk::Key::KP_Space, gdk::Key::Return, gdk::Key::ISO_Enter, gdk::Key::KP_Enter];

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

#[gtk::test]
fn month_cell_activate() {
    init();

    with_application(|| {
        let cell = GcalMonthCell::new();
        assert_eq!(cell.css_name(), "monthcell");
        assert_eq!(cell.accessible_role(), gtk::AccessibleRole::GridCell);
        assert!(cell.is_focusable());

        let signal = glib::subclass::SignalId::lookup("activate", cell.type_()).expect("an \"activate\" signal");
        let query = signal.query();
        assert_eq!(query.type_(), GcalMonthCell::static_type());
        assert!(query.flags().contains(glib::SignalFlags::RUN_FIRST | glib::SignalFlags::ACTION));
        assert!(query.param_types().is_empty());

        let count = Rc::new(Cell::new(0));
        let c = count.clone();
        cell.connect_activate(move |_| c.set(c.get() + 1));

        cell.emit_by_name::<()>("activate", &[]);
        assert_eq!(count.get(), 1);

        // It is the class activate signal
        assert!(cell.activate());
        assert_eq!(count.get(), 2);

        let shortcuts = activate_shortcuts(&cell);
        let mut keyvals: Vec<gdk::Key> = shortcuts.iter().map(|(keyval, _, _)| *keyval).collect();
        keyvals.sort_by_key(|keyval| keyval.into_glib());
        let mut expected = ACTIVATE_KEYVALS.to_vec();
        expected.sort_by_key(|keyval| keyval.into_glib());
        assert_eq!(keyvals, expected);

        for (_, modifiers, action) in &shortcuts {
            assert_eq!(*modifiers, gdk::ModifierType::empty());
            assert!(action.activate(gtk::ShortcutActionFlags::empty(), &cell, None));
        }
        assert_eq!(count.get(), 2 + ACTIVATE_KEYVALS.len() as u32);

        // Without a focused widget in a root, the cell refuses keyboard focus
        assert!(!cell.child_focus(gtk::DirectionType::TabForward));
    });
}

#[gtk::test]
fn month_cell_date_and_style() {
    init();

    with_application(|| {
        let cell = GcalMonthCell::new();
        let day_label = label_with_class(&cell, "day-label");
        let temp_label = label_with_class(&cell, "temp-label");
        let weather_icon = find::<gtk::Image>(&cell);

        assert_eq!(cell.date(), None);

        // A day in the middle of the month: its number, no separators
        let date = local(2025, 3, 15, 12, 0);
        cell.set_date(&date);
        assert_eq!(cell.date().as_ref(), Some(&date));
        assert_eq!(day_label.text(), "15");
        assert!(!day_label.has_css_class("first-day"));
        assert!(!cell.has_css_class("separator-top"));
        assert!(!cell.has_css_class("separator-side"));
        assert!(!cell.has_css_class("today"));
        assert_eq!(cell.has_css_class("workday"), gcal_util_is_workday(date.day_of_week() as u32));

        // No weather: no icon, no temperature
        assert_eq!(temp_label.text(), "");
        assert_eq!(weather_icon.storage_type(), gtk::ImageType::Empty);

        // The same day at another time changes nothing
        cell.set_date(&local(2025, 3, 15, 18, 0));
        assert_eq!(cell.date().as_ref(), Some(&date));

        // First week of the month: a top separator
        cell.set_date(&local(2025, 3, 5, 0, 0));
        assert_eq!(day_label.text(), "5");
        assert!(cell.has_css_class("separator-top"));
        assert!(!cell.has_css_class("separator-side"));

        // First day: the full month name
        let first = local(2025, 3, 1, 0, 0);
        cell.set_date(&first);
        assert_eq!(day_label.text(), first.format("%OB").unwrap());
        assert!(day_label.has_css_class("first-day"));
        assert!(cell.has_css_class("separator-top"));
        assert!(cell.has_css_class("separator-side"));

        cell.set_date(&local(2025, 3, 8, 0, 0));
        assert_eq!(day_label.text(), "8");
        assert!(!day_label.has_css_class("first-day"));
        assert!(!cell.has_css_class("separator-top"));
        assert!(!cell.has_css_class("separator-side"));

        // Today
        let now = glib::DateTime::now_local().unwrap();
        cell.set_date(&now);
        assert!(cell.has_css_class("today"));
        assert_eq!(cell.has_css_class("workday"), gcal_util_is_workday(now.day_of_week() as u32));

        // A weather change without forecasts keeps the cell empty
        let weather_service = gcal_default_application().context().weather_service();
        weather_service.emit_by_name::<()>("weather-changed", &[]);
        assert_eq!(temp_label.text(), "");
        assert_eq!(weather_icon.storage_type(), gtk::ImageType::Empty);

        // The clock's day change refreshes "today"
        cell.set_date(&local(2025, 3, 8, 0, 0));
        assert!(!cell.has_css_class("today"));
        gcal_default_application().context().clock().emit_by_name::<()>("day-changed", &[]);
        assert!(!cell.has_css_class("today"));
    });
}

#[gtk::test]
fn month_cell_without_date_and_motion() {
    init();

    with_application(|| {
        let cell = GcalMonthCell::new();
        let context = gcal_default_application().context();

        // Rows create their cells before they get a range; C logs criticals here
        context.clock().emit_by_name::<()>("day-changed", &[]);
        context.weather_service().emit_by_name::<()>("weather-changed", &[]);
        assert_eq!(cell.date(), None);
        assert!(!cell.has_css_class("today"));

        // Hovering the overflow button styles the cell
        let controllers = cell.observe_controllers();
        let motion = (0..controllers.n_items())
            .filter_map(|i| controllers.item(i).and_downcast::<gtk::EventControllerMotion>())
            .next()
            .expect("the motion controller");
        motion.emit_by_name::<()>("motion", &[&10.0f64, &10.0f64]);
        assert!(!cell.has_css_class("overflow-hovered"));

        let overflow_button = cell.overflow_button();
        overflow_button.set_state_flags(gtk::StateFlags::PRELIGHT, false);
        motion.emit_by_name::<()>("motion", &[&10.0f64, &10.0f64]);
        assert!(cell.has_css_class("overflow-hovered"));

        overflow_button.unset_state_flags(gtk::StateFlags::PRELIGHT);
        motion.emit_by_name::<()>("motion", &[&10.0f64, &10.0f64]);
        assert!(!cell.has_css_class("overflow-hovered"));
    });
}

#[gtk::test]
#[ignore = "GcalWeatherService has no public way to set forecasts (weather_infos is private to weather_service.rs)"]
fn month_cell_weather() {}

#[gtk::test]
fn month_cell_overflow_and_selection() {
    init();

    with_application(|| {
        let cell = GcalMonthCell::new();
        cell.set_date(&local(2025, 3, 15, 0, 0));
        let inscription = find::<gtk::Inscription>(&cell);
        let overflow_button = cell.overflow_button();

        assert!(overflow_button.is::<gtk::Button>());
        assert!(overflow_button.has_css_class("overflow"));
        assert_eq!(cell.overflow(), 0);
        assert!(!overflow_button.is_child_visible());

        cell.set_overflow(3);
        assert_eq!(cell.overflow(), 3);
        assert_eq!(inscription.text().as_deref(), Some("+3"));
        assert!(overflow_button.is_child_visible());

        cell.set_overflow(0);
        assert_eq!(inscription.text().as_deref(), Some(""));
        assert!(!overflow_button.is_child_visible());

        // "show-overflow" carries the button
        let shown = Rc::new(RefCell::new(None));
        let s = shown.clone();
        cell.connect_show_overflow(move |_, button| *s.borrow_mut() = Some(button.clone()));
        overflow_button.downcast_ref::<gtk::Button>().unwrap().emit_clicked();
        assert_eq!(shown.borrow().as_ref(), Some(&overflow_button));

        // Selection sets the state flag
        assert!(!cell.selected());
        cell.set_selected(true);
        assert!(cell.selected());
        assert!(cell.state_flags().contains(gtk::StateFlags::SELECTED));
        cell.set_selected(false);
        assert!(!cell.selected());
        assert!(!cell.state_flags().contains(gtk::StateFlags::SELECTED));

        // Header, content and overflow areas share the height
        measure_and_allocate(&cell, 120, 200);
        let (header, content, overflow) = (cell.header_height(), cell.content_space(), cell.overflow_height());
        assert!(header > 0 && content > 0 && overflow > 0);
        assert_eq!(header + content + overflow, 200);

        measure_and_allocate(&cell, 120, 300);
        assert_eq!(cell.header_height(), header);
        assert_eq!(cell.overflow_height(), overflow);
        assert_eq!(cell.content_space(), content + 100);
    });
}

/*
 * gcal-month-view-row.c
 */

struct WeekEvents {
    single: GcalEvent,
    multi: GcalEvent,
    all_day: GcalEvent,
    long: GcalEvent,
    split: GcalEvent,
    overlap: GcalEvent,
}

/// Model order matters: "split" comes after events that end inside its span.
fn week_events() -> WeekEvents {
    WeekEvents {
        // Wednesday (cell 2)
        single: timed_event("single", &local(2025, 3, 5, 10, 0), &local(2025, 3, 5, 11, 0)),
        // Previous Friday to Tuesday (cells 0 and 1)
        multi: timed_event("multi", &local(2025, 2, 28, 12, 0), &local(2025, 3, 4, 12, 0)),
        // Thursday (cell 3)
        all_day: all_day_event("allday", "20250306", "20250307"),
        // Saturday to the next Tuesday (cells 5 and 6)
        long: all_day_event("long", "20250308", "20250312"),
        // Tuesday to Friday (cells 1 to 4), broken where fewer events sit above it
        split: timed_event("split", &local(2025, 3, 4, 9, 0), &local(2025, 3, 7, 18, 0)),
        // Overlaps "single"
        overlap: timed_event("overlap", &local(2025, 3, 5, 10, 30), &local(2025, 3, 5, 11, 30)),
    }
}

impl WeekEvents {
    fn model(&self) -> gio::ListStore {
        store(&[&self.single, &self.multi, &self.all_day, &self.long, &self.split, &self.overlap])
    }
}

#[gtk::test]
fn month_view_row_properties_and_cells() {
    init();

    with_application(|| {
        let pool = GcalEventWidgetPool::new();
        let row = GcalMonthViewRow::new(&pool);
        assert_eq!(row.css_name(), "monthviewrow");

        let cells = row_cells(&row);
        assert_eq!(cells.len(), 7);
        assert!(cells.iter().all(|cell| cell.overflow() == 0 && cell.date().is_none()));
        assert!(row.range().is_none());

        // range
        let range_notify = count_notify(&row, "range");
        let range = week_range();
        row.set_range(&range);
        assert_eq!(range_notify.get(), 1);
        assert_eq!(row.range().unwrap().compare(&range), 0);
        assert_eq!(row.property::<Option<GcalRange>>("range").unwrap().compare(&range), 0);
        for (i, cell) in cells.iter().enumerate() {
            assert_eq!(cell.date().unwrap(), local(2025, 3, 3 + i as i32, 0, 0));
        }

        // An equal range is ignored
        row.set_range(&week_range());
        assert_eq!(range_notify.get(), 1);

        // ceiled-height
        let ceiled_notify = count_notify(&row, "ceiled-height");
        assert!(!row.ceiled_height());
        row.set_ceiled_height(true);
        row.set_ceiled_height(true);
        assert!(row.ceiled_height());
        assert!(row.property::<bool>("ceiled-height"));
        assert_eq!(ceiled_notify.get(), 1);
        row.set_property("ceiled-height", false);
        assert!(!row.ceiled_height());
        assert_eq!(ceiled_notify.get(), 2);

        // Selection: Wednesday and Thursday
        let selection = GcalRange::new(&local(2025, 3, 5, 0, 0), &local(2025, 3, 7, 0, 0), GcalRangeType::Default).unwrap();
        row.update_selection(Some(&selection));
        let selected: Vec<bool> = cells.iter().map(|cell| cell.selected()).collect();
        assert_eq!(selected, [false, false, true, true, false, false, false]);
        row.update_selection(None);
        assert!(cells.iter().all(|cell| !cell.selected()));

        // Cell signals are forwarded with the cell
        let activated = Rc::new(RefCell::new(Vec::new()));
        let a = activated.clone();
        row.connect_cell_activated(move |_, cell| a.borrow_mut().push(cell.clone()));
        let overflown = Rc::new(RefCell::new(Vec::new()));
        let o = overflown.clone();
        row.connect_show_overflow(move |_, cell| o.borrow_mut().push(cell.clone()));

        assert!(cells[4].activate());
        cells[2].overflow_button().downcast_ref::<gtk::Button>().unwrap().emit_clicked();
        assert_eq!(*activated.borrow(), [cells[4].clone()]);
        assert_eq!(*overflown.borrow(), [cells[2].clone()]);

        // Cells by position, left to right
        measure_and_allocate(&row, 700, 400);
        assert_eq!(row.cell_at_x(0.0).as_ref(), Some(&cells[0]));
        assert_eq!(row.cell_at_x(150.0).as_ref(), Some(&cells[1]));
        assert_eq!(row.cell_at_x(699.9).as_ref(), Some(&cells[6]));
        assert_eq!(row.cell_at_x(-1.0), None);
        assert_eq!(row.cell_at_x(700.5), None);
        // C reads past the cell array here
        assert_eq!(row.cell_at_x(700.0), None);

        // Cells are allocated round(cell_width * i) apart
        for (i, cell) in cells.iter().enumerate() {
            assert_eq!(bounds(&row, cell), (100 * i as i32, 0, 100, 400));
        }
        measure_and_allocate(&row, 703, 400);
        let cell_width = (703.0f32 / 7.0) as f64;
        for (i, cell) in cells.iter().enumerate() {
            let x = (cell_width * i as f64).round() as i32;
            let width = (cell_width * (i + 1) as f64).round() as i32 - x;
            assert_eq!(bounds(&row, cell), (x, 0, width, 400));
        }

        // Right to left
        row.set_direction(gtk::TextDirection::Rtl);
        measure_and_allocate(&row, 700, 400);
        assert_eq!(row.cell_at_x(0.0).as_ref(), Some(&cells[6]));
        assert_eq!(row.cell_at_x(650.0).as_ref(), Some(&cells[0]));
        assert_eq!(bounds(&row, &cells[0]).0, 600);

        // The row is as wide as its cells and as tall as the tallest
        let (cell_min_w, cell_nat_w, _, _) = cells[0].measure(gtk::Orientation::Horizontal, -1);
        let (row_min_w, row_nat_w, min_baseline, nat_baseline) = row.measure(gtk::Orientation::Horizontal, -1);
        assert_eq!((row_min_w, row_nat_w, min_baseline, nat_baseline), (7 * cell_min_w, 7 * cell_nat_w, -1, -1));
        let (cell_min_h, cell_nat_h, _, _) = cells[0].measure(gtk::Orientation::Vertical, -1);
        assert_eq!(row.measure(gtk::Orientation::Vertical, -1), (cell_min_h, cell_nat_h, -1, -1));
    });
}

#[gtk::test]
fn month_view_row_unmapped_has_no_event_widgets() {
    init();

    with_application(|| {
        let pool = GcalEventWidgetPool::new();
        let row = GcalMonthViewRow::new(&pool);
        let events = week_events();

        row.set_range(&week_range());
        row.set_model(Some(events.model().upcast_ref()));
        measure_and_allocate(&row, 700, 600);

        assert!(row_event_widgets(&row).is_empty());
        assert!(row_cells(&row).iter().all(|cell| cell.overflow() == 0));
    });
}

#[gtk::test]
fn month_view_row_layout() {
    init();

    with_application(|| {
        let pool = GcalEventWidgetPool::new();
        let row = GcalMonthViewRow::new(&pool);
        let events = week_events();
        let model = events.model();

        row.set_range(&week_range());
        row.set_model(Some(model.upcast_ref()));
        let window = map_in_window(&row);

        let cells = row_cells(&row);

        // Blocks: one widget per event, two for "split"
        assert_eq!(row_event_widgets(&row).len(), 7);
        let single = widgets_of(&row, &events.single);
        let multi = widgets_of(&row, &events.multi);
        let all_day = widgets_of(&row, &events.all_day);
        let long = widgets_of(&row, &events.long);
        let split = widgets_of(&row, &events.split);
        let overlap = widgets_of(&row, &events.overlap);
        assert_eq!([single.len(), multi.len(), all_day.len(), long.len(), split.len(), overlap.len()], [1, 1, 1, 1, 2, 1]);

        // Timed single-day events show their start time
        for widget in [&single[0], &overlap[0]] {
            assert_eq!(widget.property::<GcalTimestampPolicy>("timestamp-policy"), GcalTimestampPolicy::Start);
        }
        for widget in [&multi[0], &all_day[0], &long[0], &split[0]] {
            assert_eq!(widget.property::<GcalTimestampPolicy>("timestamp-policy"), GcalTimestampPolicy::None);
        }

        // Multi-day blocks start at their first cell (in the event's time zone)
        let tz = events.multi.date_start().timezone();
        assert_eq!(multi[0].date_start(), glib::DateTime::new(&tz, 2025, 3, 3, 0, 0, 0.0).unwrap());
        let tz = events.split.date_start().timezone();
        assert_eq!(split[1].date_start(), glib::DateTime::new(&tz, 2025, 3, 7, 0, 0, 0.0).unwrap());
        assert_eq!(long[0].date_start(), utc(2025, 3, 8));

        // A tall row shows everything
        measure_and_allocate(&row, 700, 1000);

        let column = |widget: &GcalEventWidget| {
            let (x, _, width, _) = bounds(&row, widget);
            assert_eq!(x % 100, 0);
            // SEPARATOR_OFFSET
            assert_eq!((width + 1) % 100, 0);
            (x / 100, (width + 1) / 100)
        };
        assert_eq!(column(&single[0]), (2, 1));
        assert_eq!(column(&multi[0]), (0, 2));
        assert_eq!(column(&all_day[0]), (3, 1));
        assert_eq!(column(&long[0]), (5, 2));
        assert_eq!(column(&split[0]), (1, 3));
        assert_eq!(column(&split[1]), (4, 1));
        assert_eq!(column(&overlap[0]), (2, 1));

        assert!(row_event_widgets(&row).iter().all(|widget| widget.is_child_visible()));
        assert!(cells.iter().all(|cell| cell.overflow() == 0));

        // Lines: cell_y + header_height + cell_y / height * EVENT_VERTICAL_GAP
        let expected_y = |cell: usize, stacked: &[&GcalEventWidget], widget: &GcalEventWidget| {
            let cell_y: i32 = stacked.iter().map(|w| min_height(*w)).sum();
            let height = min_height(widget) as f64;
            let spacing = (cell_y as f64 / height * 2.0) as i32;
            (cell_y as f64 + cells[cell].header_height() as f64 + spacing as f64) as i32
        };
        // The first event starts right below the header
        assert_eq!(bounds(&row, &multi[0]).1, cells[0].header_height());
        assert_eq!(bounds(&row, &multi[0]).1, expected_y(0, &[], &multi[0]));
        assert_eq!(bounds(&row, &single[0]).1, expected_y(2, &[], &single[0]));
        assert_eq!(bounds(&row, &all_day[0]).1, expected_y(3, &[], &all_day[0]));
        assert_eq!(bounds(&row, &split[0]).1, expected_y(1, &[&multi[0]], &split[0]));
        assert_eq!(bounds(&row, &split[1]).1, expected_y(4, &[], &split[1]));
        assert_eq!(bounds(&row, &overlap[0]).1, expected_y(2, &[&single[0], &split[0]], &overlap[0]));
        assert!(bounds(&row, &single[0]).1 < bounds(&row, &overlap[0]).1);
        for widget in row_event_widgets(&row) {
            assert_eq!(bounds(&row, &widget).3, min_height(&widget));
        }

        // Shorter rows hide events; per cell, the hidden ones are counted. The smallest height
        // leaves no content space.
        let covering: [usize; 7] = [1, 2, 3, 2, 1, 1, 1];
        let fixed = 1000 - cells[0].content_space();
        for height in [fixed, fixed + 20, fixed + 40, 200, 300] {
            measure_and_allocate(&row, 700, height);

            for (i, cell) in cells.iter().enumerate() {
                let x = 100 * i as i32 + 50;
                let visible = row_event_widgets(&row)
                    .iter()
                    .filter(|widget| widget.is_child_visible())
                    .filter(|widget| {
                        let (wx, _, ww, _) = bounds(&row, *widget);
                        wx <= x && x < wx + ww
                    })
                    .count();
                assert_eq!(visible + cell.overflow() as usize, covering[i], "cell {i} at height {height}");
                assert_eq!(cell.overflow_button().is_child_visible(), cell.overflow() > 0);
            }
        }

        // Back to tall: nothing hidden
        measure_and_allocate(&row, 700, 1000);
        assert!(cells.iter().all(|cell| cell.overflow() == 0));

        window.destroy();
    });
}

#[gtk::test]
fn month_view_row_overflow_counts() {
    init();

    with_application(|| {
        let pool = GcalEventWidgetPool::new();
        let row = GcalMonthViewRow::new(&pool);

        // Four equal events on Monday (cell 0) and four on Thursday (cell 3)
        let mut events = Vec::new();
        for (day, name) in [(3, "mon"), (6, "thu")] {
            for i in 0..4 {
                events.push(timed_event(&format!("{name}{i}"), &local(2025, 3, day, 10, 0), &local(2025, 3, day, 11, 0)));
            }
        }
        let model = store(&events.iter().collect::<Vec<_>>());

        row.set_range(&week_range());
        row.set_model(Some(model.upcast_ref()));
        let window = map_in_window(&row);
        let cells = row_cells(&row);

        let widgets = row_event_widgets(&row);
        assert_eq!(widgets.len(), 8);
        let h = min_height(&widgets[0]);
        assert!(widgets.iter().all(|widget| min_height(widget) == h));

        // Fix the content space at 2 event heights, one gap and 1 pixel
        measure_and_allocate(&row, 700, 400);
        let fixed = 400 - cells[0].content_space();
        let content = 2 * h + 2 + 1;
        let height = fixed + content;
        assert!(height >= row.measure(gtk::Orientation::Vertical, 700).0);
        measure_and_allocate(&row, 700, height);
        assert_eq!(cells[0].content_space(), content);
        let overflow_height = cells[0].overflow_height();

        // prepare_layout_blocks for a stack of `n` equal blocks in a cell
        let expected_overflow = |content: i32, n: i32| {
            let combined = content + overflow_height;
            let will_overflow = (1..=n).any(|k| k * h + (k - 1) * 2 > combined);
            let (mut content, mut combined, mut visible) = (content, combined, 0);
            for _ in 0..n {
                // One gap per event already shown
                let available = if will_overflow { content - visible * 2 } else { combined };
                if available > h {
                    visible += 1;
                    content -= h;
                    combined -= h;
                }
            }
            (n - visible) as u32
        };

        // Every weekday overflows the same way
        let overflows = || cells.iter().map(|cell| cell.overflow()).collect::<Vec<u32>>();
        let mon = expected_overflow(content, 4);
        assert_eq!(overflows(), [mon, 0, 0, mon, 0, 0, 0]);
        assert_eq!(mon, 2, "h {h}, overflow height {overflow_height}");
        let inscription = find::<gtk::Inscription>(&cells[0]);
        assert_eq!(inscription.text().unwrap(), format!("+{mon}"));
        let visible = widgets.iter().filter(|widget| widget.is_child_visible()).count() as u32;
        assert_eq!(visible, 8 - 2 * mon);

        // ceiled-height takes one pixel off the content space. Like C, the setter queues
        // nothing: the month view sets it while allocating.
        row.set_ceiled_height(true);
        row.queue_allocate();
        measure_and_allocate(&row, 700, height);
        let ceiled_mon = expected_overflow(content - 1, 4);
        assert_eq!(overflows(), [ceiled_mon, 0, 0, ceiled_mon, 0, 0, 0]);
        assert_eq!(ceiled_mon, mon + 1);

        window.destroy();
    });
}

#[gtk::test]
fn month_view_row_model_changes() {
    init();

    with_application(|| {
        let pool = GcalEventWidgetPool::new();
        let row = GcalMonthViewRow::new(&pool);
        let events = week_events();
        let model = events.model();

        row.set_range(&week_range());
        row.set_model(Some(model.upcast_ref()));
        let window = map_in_window(&row);
        assert_eq!(row_event_widgets(&row).len(), 7);

        // Event widgets are forwarded as "event-activated"
        let activated = Rc::new(RefCell::new(Vec::new()));
        let a = activated.clone();
        row.connect_event_activated(move |_, widget| a.borrow_mut().push(widget.clone()));
        let single = widgets_of(&row, &events.single).remove(0);
        single.emit_by_name::<()>("activate", &[]);
        assert_eq!(*activated.borrow(), [single.clone()]);

        // A new event is laid out on the next frame
        let extra = timed_event("extra", &local(2025, 3, 9, 8, 0), &local(2025, 3, 9, 9, 0));
        model.append(&extra);
        // Laid out on the next frame, not at once
        assert_eq!(row_event_widgets(&row).len(), 7);
        run_frame(&row);
        assert_eq!(row_event_widgets(&row).len(), 8);
        assert_eq!(widgets_of(&row, &extra).len(), 1);
        // Existing widgets are kept
        assert_eq!(widgets_of(&row, &events.single), [single.clone()]);

        // Removed events give their widgets back to the pool, disconnected
        model.remove(0);
        run_frame(&row);
        assert!(single.parent().is_none(), "the removed event kept its widget");
        assert_eq!(single.event(), None);
        single.emit_by_name::<()>("activate", &[]);
        assert_eq!(activated.borrow().len(), 1);

        // Without "single", the counts above "split" change at every cell, so it breaks into
        // one block per day
        assert_eq!(widgets_of(&row, &events.split).len(), 4);
        assert_eq!(row_event_widgets(&row).len(), 9);

        // Out of range events are filtered out
        model.append(&timed_event("later", &local(2025, 3, 20, 8, 0), &local(2025, 3, 20, 9, 0)));
        run_frame(&row);
        assert_eq!(row_event_widgets(&row).len(), 9);

        // The next week only has the end of "long"
        let next_week =
            GcalRange::new(&local(2025, 3, 10, 0, 0), &local(2025, 3, 17, 0, 0), GcalRangeType::Default).unwrap();
        row.set_range(&next_week);
        run_frame(&row);
        assert_eq!(row_event_widgets(&row).len(), 1);
        let long = widgets_of(&row, &events.long);
        assert_eq!(long.len(), 1);
        measure_and_allocate(&row, 700, 600);
        let (x, _, width, _) = bounds(&row, &long[0]);
        assert_eq!((x, width), (0, 2 * 100 - 1));

        // No model: no widgets
        row.set_model(None);
        run_frame(&row);
        assert!(row_event_widgets(&row).is_empty());

        // Unmapped rows wait for the next map
        row.set_visible(false);
        row.set_model(Some(model.upcast_ref()));
        run_frame(&row);
        assert!(row_event_widgets(&row).is_empty());
        row.set_visible(true);
        assert_eq!(row_event_widgets(&row).len(), 1);

        window.destroy();
    });
}

#[gtk::test]
fn month_view_row_focus() {
    init();

    with_application(|| {
        let pool = GcalEventWidgetPool::new();
        let row = GcalMonthViewRow::new(&pool);
        let events = week_events();
        let model = events.model();

        row.set_range(&week_range());
        row.set_model(Some(model.upcast_ref()));

        let outside = gtk::Button::with_label("Outside");
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.append(&outside);
        container.append(&row);
        let window = gtk::Window::new();
        window.set_default_size(700, 600);
        window.set_child(Some(&container));
        window.present();
        assert!(iterate_until(|| row.is_mapped()), "window not mapped");
        measure_and_allocate(&row, 700, 1000);

        let cells = row_cells(&row);
        let single = widgets_of(&row, &events.single).remove(0);
        let multi = widgets_of(&row, &events.multi).remove(0);
        let split = widgets_of(&row, &events.split);
        let overlap = widgets_of(&row, &events.overlap).remove(0);
        let focus = || gtk::prelude::RootExt::focus(&window);

        // Tab into the row: the leftmost, topmost event; back: the rightmost, lowest
        assert!(outside.grab_focus());
        assert!(row.child_focus(gtk::DirectionType::TabForward));
        assert_eq!(focus().as_ref(), Some(multi.upcast_ref::<gtk::Widget>()));
        assert!(outside.grab_focus());
        assert!(row.child_focus(gtk::DirectionType::TabBackward));
        let long = widgets_of(&row, &events.long).remove(0);
        assert_eq!(focus().as_ref(), Some(long.upcast_ref::<gtk::Widget>()));

        // Down from "single": the block below it in the same column
        assert!(single.grab_focus());
        assert!(row.child_focus(gtk::DirectionType::Down));
        assert_eq!(focus().as_ref(), Some(split[0].upcast_ref::<gtk::Widget>()));
        assert!(row.child_focus(gtk::DirectionType::Down));
        // "overlap" sits below "split" in Wednesday
        assert_eq!(focus().as_ref(), Some(overlap.upcast_ref::<gtk::Widget>()));
        assert!(!row.child_focus(gtk::DirectionType::Down));

        // Right from "multi" lands on the nearest event to the right on its line
        assert!(multi.grab_focus());
        assert!(row.child_focus(gtk::DirectionType::Right));
        assert_eq!(focus().as_ref(), Some(single.upcast_ref::<gtk::Widget>()));

        // The underlying cell and back
        assert!(row.focus_underlying_cell(&single));
        assert_eq!(focus().as_ref(), Some(cells[2].upcast_ref::<gtk::Widget>()));
        assert!(row.focus_overlaying_event(&cells[2]));
        assert_eq!(focus().as_ref(), Some(single.upcast_ref::<gtk::Widget>()));

        // From a cell, left and right move between cells
        assert!(cells[2].grab_focus());
        assert!(row.child_focus(gtk::DirectionType::Right));
        assert_eq!(focus().as_ref(), Some(cells[3].upcast_ref::<gtk::Widget>()));
        assert!(row.child_focus(gtk::DirectionType::Left));
        assert_eq!(focus().as_ref(), Some(cells[2].upcast_ref::<gtk::Widget>()));
        // Up and down stay inside a single row
        assert!(!row.child_focus(gtk::DirectionType::Up));

        // RTL: the underlying cell is still the event's first day
        row.set_direction(gtk::TextDirection::Rtl);
        measure_and_allocate(&row, 700, 1000);
        assert!(row.focus_underlying_cell(&single));
        assert_eq!(focus().as_ref(), Some(cells[2].upcast_ref::<gtk::Widget>()));
        assert!(row.focus_underlying_cell(&multi));
        assert_eq!(focus().as_ref(), Some(cells[0].upcast_ref::<gtk::Widget>()));

        window.destroy();
    });
}

#[gtk::test]
fn month_view_row_event_listed_twice() {
    init();

    with_application(|| {
        let pool = GcalEventWidgetPool::new();
        let row = GcalMonthViewRow::new(&pool);
        let event = timed_event("twice", &local(2025, 3, 5, 10, 0), &local(2025, 3, 5, 11, 0));
        let model = store(&[&event]);

        row.set_range(&week_range());
        row.set_model(Some(model.upcast_ref()));
        let window = map_in_window(&row);

        let activated = Rc::new(Cell::new(0));
        let a = activated.clone();
        row.connect_event_activated(move |_, _| a.set(a.get() + 1));
        let old = widgets_of(&row, &event).remove(0);

        // The second listing replaces the blocks of the first one
        model.append(&event);
        run_frame(&row);
        assert_eq!(widgets_of(&row, &event).len(), 1);
        assert!(old.parent().is_none());

        // The replaced widget went back to the pool, disconnected
        assert_eq!(old.event(), None);
        old.emit_by_name::<()>("activate", &[]);
        assert_eq!(activated.get(), 0);
        let other = timed_event("other", &local(2025, 3, 6, 10, 0), &local(2025, 3, 6, 11, 0));
        assert_eq!(pool.take_or_create(&other), old);

        window.destroy();
    });
}

/*
 * gcal-month-popover.c
 */

fn popover_rows(popover: &GcalMonthPopover) -> Vec<gtk::ListBoxRow> {
    find_all::<gtk::ListBoxRow>(&find::<gtk::ListBox>(popover))
}

#[gtk::test]
fn month_popover_shows_day_events() {
    init();

    with_application(|| {
        let popover = GcalMonthPopover::new();
        assert_eq!(popover.css_name(), "monthpopover");
        assert!(!popover.is_visible());

        let timed = timed_event("timed", &local(2025, 3, 5, 10, 0), &local(2025, 3, 5, 11, 0));
        let all_day = all_day_event("allday", "20250305", "20250306");
        let other_day = timed_event("other", &local(2025, 3, 6, 10, 0), &local(2025, 3, 6, 11, 0));
        let model = store(&[&timed, &all_day, &other_day]);

        let closed = Rc::new(Cell::new(0));
        let c = closed.clone();
        popover.connect_closed(move |_| c.set(c.get() + 1));

        popover.set_model(Some(model.upcast_ref()));
        // Hidden popovers do not filter
        assert!(popover_rows(&popover).is_empty());

        let date = local(2025, 3, 5, 15, 0);
        popover.set_date(Some(&date));
        assert_eq!(popover.date().as_ref(), Some(&date));
        let day_label = find_all::<gtk::Label>(&popover)
            .into_iter()
            .find(|label| label.has_css_class("large-title"))
            .unwrap();
        assert_eq!(day_label.label(), "5");

        // Unmapped, the animation skips to its end
        popover.popup();
        assert!(popover.is_visible());
        let main_box = popover.first_child().unwrap();
        assert_eq!(main_box.opacity(), 1.0);

        let rows = popover_rows(&popover);
        assert_eq!(rows.len(), 2);
        let widgets: Vec<GcalEventWidget> = rows.iter().map(|row| row.child().and_downcast().unwrap()).collect();
        assert_eq!(widgets[0].event().as_ref(), Some(&timed));
        assert_eq!(widgets[1].event().as_ref(), Some(&all_day));
        assert!(widgets.iter().all(|widget| !widget.is_focusable()));
        // The all-day widget spans the day in UTC
        assert_eq!(widgets[1].date_start(), utc(2025, 3, 5));
        assert_eq!(widgets[1].date_end(), utc(2025, 3, 6));
        // Not before the timed event's start
        assert_eq!(widgets[0].date_start(), timed.date_start());

        // Row activation activates the event widget
        let activated = Rc::new(RefCell::new(Vec::new()));
        let a = activated.clone();
        popover.connect_event_activated(move |_, widget| a.borrow_mut().push(widget.clone()));
        let listbox = find::<gtk::ListBox>(&popover);
        listbox.emit_by_name::<()>("row-activated", &[&rows[1]]);
        assert_eq!(*activated.borrow(), [widgets[1].clone()]);

        // Another day
        popover.set_date(Some(&local(2025, 3, 6, 0, 0)));
        assert_eq!(day_label.label(), "6");
        let rows = popover_rows(&popover);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].child().and_downcast::<GcalEventWidget>().unwrap().event().as_ref(), Some(&other_day));

        // A new model shows at once while visible
        let model2 = store(&[&other_day, &timed]);
        popover.set_model(Some(model2.upcast_ref()));
        assert_eq!(popover_rows(&popover).len(), 1);

        // No date: nothing matches; the label stays
        popover.set_date(None);
        assert_eq!(popover.date(), None);
        assert!(popover_rows(&popover).is_empty());
        assert_eq!(day_label.label(), "6");

        // Layout: every child gets the whole size, scaled by the animation (1 at the end)
        popover.set_date(Some(&date));
        measure_and_allocate(&popover, 300, 400);
        let rect = main_box.compute_bounds(&popover).unwrap();
        assert_eq!((rect.x(), rect.y(), rect.width(), rect.height()), (0.0, 0.0, 300.0, 400.0));
        let (min, nat, _, _) = popover.measure(gtk::Orientation::Horizontal, -1);
        assert_eq!((min, nat), (main_box.measure(gtk::Orientation::Horizontal, -1).0, main_box.measure(gtk::Orientation::Horizontal, -1).1));

        // popdown: "closed", hidden and emptied once the animation ends
        popover.popdown();
        assert_eq!(closed.get(), 1);
        assert!(!popover.is_visible());
        assert_eq!(main_box.opacity(), 0.0);
        assert!(popover_rows(&popover).is_empty());

        // Escape runs month-popover.popdown
        popover.popup();
        assert_eq!(popover_rows(&popover).len(), 1);
        popover.activate_action("month-popover.popdown", None).unwrap();
        assert_eq!(closed.get(), 2);
        assert!(!popover.is_visible());

        // The close and "New Event…" buttons pop down too
        let buttons = find_all::<gtk::Button>(&popover);
        let close_button =
            buttons.iter().find(|button| button.icon_name().as_deref() == Some("window-close-symbolic")).unwrap();
        let new_event_button = buttons.iter().find(|button| button.label().as_deref() == Some("New Event…")).unwrap();
        popover.popup();
        close_button.emit_clicked();
        assert_eq!(closed.get(), 3);
        popover.popup();
        new_event_button.emit_clicked();
        assert_eq!(closed.get(), 4);
        assert!(!popover.is_visible());
    });
}

/// A popover in a window, popped up for 2025-03-05 with `events`, allocated by hand (frames do
/// not come while the window is off screen).
fn shown_popover(events: &[&GcalEvent]) -> (gtk::Window, GcalMonthPopover, gtk::Button) {
    let popover = GcalMonthPopover::new();
    let model = store(events);
    popover.set_model(Some(model.upcast_ref()));
    popover.set_date(Some(&local(2025, 3, 5, 0, 0)));

    let window = gtk::Window::new();
    window.set_default_size(300, 400);
    window.set_child(Some(&popover));
    window.present();
    assert!(iterate_until(|| window.is_mapped()), "window not mapped");

    popover.popup();
    measure_and_allocate(&popover, 300, 400);

    let new_event_button = find_all::<gtk::Button>(&popover)
        .into_iter()
        .find(|button| button.label().as_deref() == Some("New Event…"))
        .unwrap();
    assert_eq!(gtk::prelude::RootExt::focus(&window).as_ref(), Some(new_event_button.upcast_ref::<gtk::Widget>()));

    (window, popover, new_event_button)
}

#[gtk::test]
fn month_popover_focus_wraps_without_events() {
    init();

    with_application(|| {
        let other_day = timed_event("other", &local(2025, 3, 6, 10, 0), &local(2025, 3, 6, 11, 0));
        let (window, popover, new_event_button) = shown_popover(&[&other_day]);
        assert!(popover_rows(&popover).is_empty());
        let focus = || gtk::prelude::RootExt::focus(&window);

        // Nothing else takes focus: Tab and Shift+Tab wrap around to the button
        assert!(popover.child_focus(gtk::DirectionType::TabForward));
        assert_eq!(focus().as_ref(), Some(new_event_button.upcast_ref::<gtk::Widget>()));
        assert!(popover.child_focus(gtk::DirectionType::TabBackward));
        assert_eq!(focus().as_ref(), Some(new_event_button.upcast_ref::<gtk::Widget>()));
        assert!(popover.child_focus(gtk::DirectionType::Down));
        assert_eq!(focus().as_ref(), Some(new_event_button.upcast_ref::<gtk::Widget>()));

        window.destroy();
    });
}

#[gtk::test]
#[ignore = "needs an active toplevel: in an inactive test window a GtkListBoxRow never has has-focus, keeps returning TRUE for Shift+Tab, and repeat_direction() never ends"]
fn month_popover_focus_wraps_to_events() {
    init();

    with_application(|| {
        let timed = timed_event("timed", &local(2025, 3, 5, 10, 0), &local(2025, 3, 5, 11, 0));
        let (window, popover, _) = shown_popover(&[&timed]);
        let listbox = find::<gtk::ListBox>(&popover);

        // Past the last widget, focus wraps to the list
        assert!(popover.child_focus(gtk::DirectionType::TabForward));
        assert!(gtk::prelude::RootExt::focus(&window).unwrap().is_ancestor(&listbox));

        window.destroy();
    });
}


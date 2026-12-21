// Widget tests for batch M2: the month view.
//
// The month view builds its week rows, cells and overflow popover when it is created, so every
// test that creates one is ignored until those modules are ported. The application context never
// starts up here, so weeks start on Sunday. Settings use the process-wide memory backend: tests
// that change them reset them.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::gdk;
use gtk::prelude::*;

use common::stub_calendar::GcalStubCalendar;
use kiwi_calendar::core::calendar::GcalCalendar;
use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::core::range::{GcalRange, GcalRangeType};
use kiwi_calendar::core::recurrence::GcalRecurrenceModType;
use kiwi_calendar::core::timeline_subscriber::{GcalTimelineSubscriber, GcalTimelineSubscriberExt};
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::gui::event_widget::GcalEventWidget;
use kiwi_calendar::gui::views::month_cell::GcalMonthCell;
use kiwi_calendar::gui::views::month_popover::GcalMonthPopover;
use kiwi_calendar::gui::views::month_view::GcalMonthView;
use kiwi_calendar::gui::views::month_view_row::GcalMonthViewRow;
use kiwi_calendar::gui::views::view::{GcalView, GcalViewExt};
use kiwi_calendar::utils::date_time_utils::{gcal_date_time_compare_date, gcal_date_time_get_start_of_week};
use kiwi_calendar::utils::utils::{gcal_default_application, gcal_util_get_weekday};

const N_WEEK_ROWS_KEY: &str = "month-view-n-week-rows";

fn init() {
    kiwi_calendar::testing::init_gtk();
    glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL);
}

/// Runs `f` with a default `GcalApplication`, on a context of its own (see "Testing trap"
/// in docs/PORTING.md). The application is never registered, so its context does not start up and
/// needs no evolution-data-server.
fn with_application(f: impl FnOnce()) {
    glib::MainContext::new()
        .with_thread_default(|| {
            let app = GcalApplication::new();
            app.set_default();
            f();
        })
        .unwrap();
}

fn iterate() {
    let main_context = glib::MainContext::thread_default().unwrap_or_default();
    while main_context.iteration(false) {}
}

/// Iterates the thread default main context until `done` or about two seconds pass.
fn iterate_until(done: impl Fn() -> bool) -> bool {
    for _ in 0..400 {
        iterate();
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

/// Measures both orientations, then allocates `width` x `height`.
fn measure_and_allocate(widget: &impl IsA<gtk::Widget>, width: i32, height: i32) {
    widget.measure(gtk::Orientation::Horizontal, -1);
    widget.measure(gtk::Orientation::Vertical, width);
    widget.allocate(width, height, -1, None);
}

/// Puts `view` in a window, waits until it is mapped and lays it out at 700x600 by hand:
/// frames stop coming while the window is not on screen (a locked session).
fn map_in_window(view: &GcalMonthView) -> gtk::Window {
    let window = gtk::Window::new();
    window.set_default_size(700, 600);
    window.set_child(Some(view));
    window.present();
    assert!(iterate_until(|| view.is_mapped()), "window not mapped");
    measure_and_allocate(view, 700, 600);
    window
}

fn count_notify(object: &impl IsA<glib::Object>, name: &str) -> Rc<Cell<u32>> {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    object.connect_notify_local(Some(name), move |_, _| c.set(c.get() + 1));
    count
}

fn count_range_changed(view: &GcalMonthView) -> Rc<Cell<u32>> {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    view.connect_range_changed(move |_| c.set(c.get() + 1));
    count
}

fn children(widget: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    std::iter::successors(widget.first_child(), |child| child.next_sibling()).collect()
}

fn descendants<T: IsA<gtk::Widget>>(widget: &impl IsA<gtk::Widget>) -> Vec<T> {
    let mut out = Vec::new();
    for child in children(widget) {
        if let Some(c) = child.downcast_ref::<T>() {
            out.push(c.clone());
        }
        out.extend(descendants::<T>(&child));
    }
    out
}

/// The week rows in child order, which is the view's row order until it shuffles them.
fn rows(view: &GcalMonthView) -> Vec<GcalMonthViewRow> {
    children(view).into_iter().filter_map(|child| child.downcast().ok()).collect()
}

fn row_cells(row: &GcalMonthViewRow) -> Vec<GcalMonthCell> {
    children(row).into_iter().filter_map(|child| child.downcast().ok()).collect()
}

fn popover(view: &GcalMonthView) -> GcalMonthPopover {
    children(view).into_iter().find_map(|child| child.downcast().ok()).expect("an overflow popover")
}

fn rows_per_page() -> u32 {
    gcal_default_application().context().settings().uint(N_WEEK_ROWS_KEY)
}

fn local(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> glib::DateTime {
    glib::DateTime::from_local(year, month, day, hour, minute, 0.0).unwrap()
}

fn stub_event(calendar: &GcalCalendar, ics: &str) -> GcalEvent {
    let component = eds::ECalComponent::new_from_string(ics).expect("valid iCalendar string");
    GcalEvent::new(Some(calendar), &component).expect("a valid event")
}

/// A timed event between two local times; summary and UID are `name`.
fn timed_event(calendar: &GcalCalendar, name: &str, start: &glib::DateTime, end: &glib::DateTime) -> GcalEvent {
    let utc = |dt: &glib::DateTime| dt.to_utc().unwrap().format("%Y%m%dT%H%M%SZ").unwrap();

    stub_event(
        calendar,
        &format!(
            "BEGIN:VEVENT\nUID:{name}\nSUMMARY:{name}\nDTSTAMP:20250101T000000Z\n\
             DTSTART:{}\nDTEND:{}\nEND:VEVENT\n",
            utc(start),
            utc(end)
        ),
    )
}

/// An all-day event from `start` to `end` (exclusive, YYYYMMDD); summary and UID are `name`.
fn all_day_event(calendar: &GcalCalendar, name: &str, start: &str, end: &str) -> GcalEvent {
    stub_event(
        calendar,
        &format!(
            "BEGIN:VEVENT\nUID:{name}\nSUMMARY:{name}\nDTSTAMP:20250101T000000Z\n\
             DTSTART;VALUE=DATE:{start}\nDTEND;VALUE=DATE:{end}\nEND:VEVENT\n"
        ),
    )
}

/// Checks that the rows hold consecutive weeks, `date`'s week first on the visible page.
fn assert_rows_around(view: &GcalMonthView, date: &glib::DateTime, rows_per_page: u32) {
    let rows = rows(view);
    let first = gcal_date_time_get_start_of_week(date).add_weeks(-(rows_per_page as i32)).unwrap();

    assert_eq!(rows.len() as u32, 3 * rows_per_page);

    for (i, row) in rows.iter().enumerate() {
        let range = row.range().expect("a row range");
        assert_eq!(range.start(), first.add_weeks(i as i32).unwrap(), "row {i} start");
        assert_eq!(range.end(), first.add_weeks(i as i32 + 1).unwrap(), "row {i} end");
    }

    let range = view.range();
    assert_eq!(range.start(), first);
    assert_eq!(range.end(), first.add_weeks(3 * rows_per_page as i32).unwrap());
}

#[gtk::test]
fn month_view_type() {
    init();

    let type_ = GcalMonthView::static_type();
    assert_eq!(type_.name(), "GcalMonthView");
    assert!(type_.is_a(gtk::Widget::static_type()));
    assert!(type_.is_a(GcalView::static_type()));
    assert!(type_.is_a(GcalTimelineSubscriber::static_type()));
    assert!(type_.is_a(gtk::Buildable::static_type()));

    // class_init sets the template, its children and callbacks, and the CSS name
    let class = glib::Class::<gtk::Widget>::from_type(type_).unwrap();
    assert_eq!(class.css_name(), "calendar-view");

    assert!(
        gio::resources_lookup_data("/io/github/kem_a/kiwicalendar/ui/views/gcal-month-view.ui", gio::ResourceLookupFlags::NONE)
            .is_ok()
    );

    let object_class = glib::object::ObjectClass::from_type(type_).unwrap();

    let active_date = object_class.find_property("active-date").expect("active-date");
    assert_eq!(active_date.value_type(), glib::DateTime::static_type());
    assert!(active_date.flags().contains(glib::ParamFlags::READWRITE));

    let time_direction = object_class.find_property("time-direction").expect("time-direction");
    assert_eq!(time_direction.value_type(), gtk::Orientation::static_type());
    assert!(time_direction.flags().contains(glib::ParamFlags::READABLE));
    assert!(!time_direction.flags().contains(glib::ParamFlags::WRITABLE));
}

#[gtk::test]
fn month_view_instantiation() {
    init();

    with_application(|| {
        let context = gcal_default_application().context();
        let rows_per_page = rows_per_page();

        let view = glib::Object::new::<GcalMonthView>();

        assert_eq!(view.css_name(), "calendar-view");
        assert!(view.has_css_class("month-view"));
        assert_eq!(view.accessible_role(), gtk::AccessibleRole::Grid);
        assert_eq!(view.time_direction(), gtk::Orientation::Vertical);
        assert_eq!(view.property::<gtk::Orientation>("time-direction"), gtk::Orientation::Vertical);

        // Child order: the rows, then the header, the overflow popover and the drop highlight
        let children = children(&view);
        let n_rows = rows(&view).len();
        assert_eq!(n_rows as u32, 3 * rows_per_page);
        assert_eq!(children.len(), n_rows + 3);
        assert!(children[..n_rows].iter().all(|child| child.is::<GcalMonthViewRow>()));
        assert!(children[n_rows].is::<gtk::WindowHandle>());
        assert!(children[n_rows + 1].is::<GcalMonthPopover>());
        assert_eq!(children[n_rows + 2].css_name(), "droptarget");
        assert!(!children[n_rows + 2].is_visible());

        // Weekday labels, starting on the context's first weekday
        let labels = descendants::<gtk::Label>(&children[n_rows]);
        assert_eq!(labels.len(), 7);
        let first_weekday = context.week_start_day() as i32;
        for (i, label) in labels.iter().enumerate() {
            let weekday = gcal_util_get_weekday((i as i32 + first_weekday) % 7);
            assert_eq!(label.label(), weekday.to_uppercase());
        }

        // The middle page is shown, with one row more on each side kept visible
        for (i, row) in rows(&view).iter().enumerate() {
            let i = i as u32;
            assert_eq!(row.is_visible(), i + 1 >= rows_per_page && i <= 2 * rows_per_page, "row {i}");
            assert_eq!(row.is_child_visible(), i >= rows_per_page && i < 2 * rows_per_page, "row {i}");
        }

        // Today, in the first visible row
        let now = glib::DateTime::now_local().unwrap();
        assert_eq!(gcal_date_time_compare_date(Some(&view.date()), Some(&now)), 0);
        assert_rows_around(&view, &view.date(), rows_per_page);

        // Measuring and allocating works without a window
        view.measure(gtk::Orientation::Horizontal, -1);
        view.measure(gtk::Orientation::Vertical, 700);
        view.allocate(700, 600, -1, None);
        let header_height = children[n_rows].height();
        assert!(header_height > 0);
        let visible = &rows(&view)[rows_per_page as usize];
        let bounds = visible.compute_bounds(&view).unwrap();
        assert_eq!(bounds.y() as i32, header_height);
        assert_eq!(bounds.width() as i32, 700);
    });
}

#[gtk::test]
fn month_view_date_navigation() {
    init();

    with_application(|| {
        let rows_per_page = rows_per_page();
        let view = glib::Object::new::<GcalMonthView>();
        let range_changed = count_range_changed(&view);
        let active_date_notify = count_notify(&view, "active-date");

        // Far from today: the rows are rebuilt around the date
        let date = local(2025, 3, 12, 12, 0);
        view.set_date(&date);
        assert_eq!(view.date(), date);
        assert_eq!(view.property::<Option<glib::DateTime>>("active-date"), Some(date.clone()));
        assert_eq!(range_changed.get(), 1);
        assert_eq!(active_date_notify.get(), 0);
        assert_rows_around(&view, &date, rows_per_page);

        // The same date changes nothing
        view.set_date(&date.clone());
        assert_eq!(range_changed.get(), 1);

        // The same week only changes the date
        let same_week = local(2025, 3, 14, 9, 0);
        view.set_date(&same_week);
        assert_eq!(view.date(), same_week);
        assert_eq!(range_changed.get(), 1);
        assert_rows_around(&view, &date, rows_per_page);

        // Another week in range: the rows move, the range follows
        let next_week = local(2025, 3, 19, 12, 0);
        view.set_date(&next_week);
        assert_eq!(range_changed.get(), 2);
        let range = view.range();
        let first = gcal_date_time_get_start_of_week(&next_week).add_weeks(-(rows_per_page as i32)).unwrap();
        assert_eq!(range.start(), first);
        assert_eq!(range.end(), first.add_weeks(3 * rows_per_page as i32).unwrap());

        // "active-date" goes through gcal_view_set_date() and notifies
        let property_date = local(2025, 3, 26, 8, 0);
        view.set_property("active-date", &property_date);
        assert_eq!(active_date_notify.get(), 1);
        assert_eq!(view.date(), property_date);
        assert_eq!(range_changed.get(), 3);

        // Next and previous are the first day of the next and previous months
        assert_eq!(view.next_date(), local(2025, 4, 1, 0, 0));
        assert_eq!(view.previous_date(), local(2025, 2, 1, 0, 0));

        view.set_date(&local(2025, 1, 31, 12, 0));
        assert_eq!(view.next_date(), local(2025, 2, 1, 0, 0));
        assert_eq!(view.previous_date(), local(2024, 12, 1, 0, 0));
        assert_eq!(view.date(), local(2025, 1, 31, 12, 0));
    });
}

#[gtk::test]
fn month_view_first_weekday_changed() {
    init();

    with_application(|| {
        let rows_per_page = rows_per_page();
        let view = glib::Object::new::<GcalMonthView>();
        let date = local(2025, 6, 18, 12, 0);
        view.set_date(&date);

        let range_changed = count_range_changed(&view);
        let header = children(&view).into_iter().find(|child| child.is::<gtk::WindowHandle>()).unwrap();
        let labels: Vec<_> = descendants::<gtk::Label>(&header).iter().map(|label| label.label()).collect();

        // The week start did not change: same rows and labels, one range-changed
        view.first_weekday_changed();
        assert_eq!(range_changed.get(), 1);
        assert_eq!(view.date(), date);
        assert_rows_around(&view, &date, rows_per_page);
        let new_labels: Vec<_> = descendants::<gtk::Label>(&header).iter().map(|label| label.label()).collect();
        assert_eq!(labels, new_labels);

        // Every row starts on the first weekday
        let first_weekday = gcal_date_time_get_start_of_week(&date).day_of_week();
        for row in rows(&view) {
            assert_eq!(row.range().unwrap().start().day_of_week(), first_weekday);
        }
    });
}

#[gtk::test]
fn month_view_zoom() {
    init();

    with_application(|| {
        let settings = gcal_default_application().context().settings();
        let rows_per_page = rows_per_page();
        assert!(rows_per_page > 2 && rows_per_page < 20);

        let view = glib::Object::new::<GcalMonthView>();
        let date = local(2025, 9, 10, 12, 0);
        view.set_date(&date);
        let range_changed = count_range_changed(&view);

        // One more row per page: the date moves one week on, the rows are rebuilt around it
        view.zoom_out();
        iterate();
        assert_eq!(settings.uint(N_WEEK_ROWS_KEY), rows_per_page + 1);
        assert_eq!(range_changed.get(), 1);
        assert_eq!(view.date(), date.add_days(7).unwrap());
        assert_rows_around(&view, &view.date(), rows_per_page + 1);
        let child_list = children(&view);
        assert_eq!(child_list.len() as u32, 3 * (rows_per_page + 1) + 3);
        assert!(child_list[child_list.len() - 3].is::<gtk::WindowHandle>());

        // And back
        view.zoom_in();
        iterate();
        assert_eq!(settings.uint(N_WEEK_ROWS_KEY), rows_per_page);
        assert_eq!(range_changed.get(), 2);
        assert_eq!(view.date(), date);
        assert_rows_around(&view, &date, rows_per_page);
        assert_eq!(children(&view).len() as u32, 3 * rows_per_page + 3);

        // The limits
        settings.set_uint(N_WEEK_ROWS_KEY, 2).unwrap();
        iterate();
        view.zoom_in();
        iterate();
        assert_eq!(settings.uint(N_WEEK_ROWS_KEY), 2);
        assert_eq!(rows(&view).len(), 6);

        settings.set_uint(N_WEEK_ROWS_KEY, 20).unwrap();
        iterate();
        view.zoom_out();
        iterate();
        assert_eq!(settings.uint(N_WEEK_ROWS_KEY), 20);
        assert_eq!(rows(&view).len(), 60);

        settings.reset(N_WEEK_ROWS_KEY);
        iterate();
        assert_eq!(rows(&view).len() as u32, 3 * rows_per_page);
    });
}

#[gtk::test]
fn month_view_events_from_model() {
    init();

    with_application(|| {
        let calendar = GcalStubCalendar::new().unwrap();
        let timed = timed_event(&calendar, "m2-timed", &local(2025, 3, 12, 10, 0), &local(2025, 3, 12, 11, 0));
        let all_day = all_day_event(&calendar, "m2-all-day", "20250310", "20250312");
        // Outside every row
        let far = all_day_event(&calendar, "m2-far", "20300101", "20300102");

        let store = gio::ListStore::new::<GcalEvent>();
        store.append(&timed);
        store.append(&all_day);
        store.append(&far);

        let view = glib::Object::new::<GcalMonthView>();
        view.set_date(&local(2025, 3, 12, 12, 0));

        // What GcalTimeline does for a subscriber
        GcalTimelineSubscriberExt::set_model(&view, store.upcast_ref());

        // Rows only build their event widgets once mapped
        let window = map_in_window(&view);

        let widgets = |event: &GcalEvent| view.children_by_uuid(GcalRecurrenceModType::ThisOnly, &event.uid());

        assert_eq!(widgets(&timed).len(), 1);
        assert_eq!(widgets(&all_day).len(), 1);
        assert!(widgets(&far).is_empty());
        assert!(widgets(&timed).iter().all(|widget| widget.event().as_ref() == Some(&timed)));

        window.destroy();
    });
}

#[gtk::test]
fn month_view_row_signals() {
    init();

    with_application(|| {
        let calendar = GcalStubCalendar::new().unwrap();
        let rows_per_page = rows_per_page() as usize;
        let view = glib::Object::new::<GcalMonthView>();
        view.set_date(&local(2025, 3, 12, 12, 0));

        let activated: Rc<RefCell<Vec<GcalEventWidget>>> = Rc::default();
        let a = activated.clone();
        view.connect_event_activated(move |_, widget| a.borrow_mut().push(widget.clone()));

        let created: Rc<RefCell<Vec<GcalRange>>> = Rc::default();
        let c = created.clone();
        view.connect_create_event(move |_, range, _, _| c.borrow_mut().push(range.clone()));

        // "event-activated" from a row and from the popover becomes the view's
        let event = timed_event(&calendar, "m2-activated", &local(2025, 3, 12, 10, 0), &local(2025, 3, 12, 11, 0));
        let widget = GcalEventWidget::new(&event);
        let row = rows(&view)[rows_per_page].clone();
        row.emit_by_name::<()>("event-activated", &[&widget]);
        popover(&view).emit_by_name::<()>("event-activated", &[&widget]);
        assert_eq!(*activated.borrow(), vec![widget.clone(), widget.clone()]);

        // "cell-activated" creates an event on that day
        let cells = row_cells(&row);
        assert_eq!(cells.len(), 7);
        let cell = &cells[3];
        let cell_date = cell.date().unwrap();
        row.emit_by_name::<()>("cell-activated", &[cell]);

        let created = created.borrow();
        assert_eq!(created.len(), 1);
        assert_eq!(created[0].range_type(), GcalRangeType::DateOnly);
        assert_eq!(created[0].start(), cell_date);
        assert_eq!(created[0].end(), cell_date.add_days(1).unwrap());

        // Clearing marks unselects every cell
        view.clear_marks();
        assert!(rows(&view).iter().flat_map(row_cells).all(|cell| !cell.selected()));
    });
}

#[gtk::test]
fn month_view_overflow_popover() {
    init();

    with_application(|| {
        let rows_per_page = rows_per_page() as usize;
        let view = glib::Object::new::<GcalMonthView>();
        let date = local(2025, 3, 12, 12, 0);
        view.set_date(&date);

        let popover = popover(&view);
        let closed = Rc::new(Cell::new(0));
        let c = closed.clone();
        popover.connect_closed(move |_| c.set(c.get() + 1));

        // The first visible row asks for the overflow of one of its cells
        let row = rows(&view)[rows_per_page].clone();
        let cell = row_cells(&row)[2].clone();
        row.emit_by_name::<()>("show-overflow", &[&cell]);

        assert!(popover.is_visible());
        assert_eq!(gcal_date_time_compare_date(popover.date().as_ref(), cell.date().as_ref()), 0);

        // Still on the page: the popover stays up
        view.set_date(&date.add_days(1).unwrap());
        assert_eq!(closed.get(), 0);

        // One week on, that row moves above the page and the popover goes down
        view.set_date(&date.add_weeks(1).unwrap());
        assert_eq!(closed.get(), 1);

        // Once closed, it is not closed again
        view.set_date(&date.add_weeks(2).unwrap());
        assert_eq!(closed.get(), 1);
    });
}

#[gtk::test]
fn month_view_zoom_out_rows_get_the_model() {
    init();

    with_application(|| {
        let settings = gcal_default_application().context().settings();
        let calendar = GcalStubCalendar::new().unwrap();
        // Covers every row
        let long = all_day_event(&calendar, "m2-long", "20250101", "20260101");
        let store = gio::ListStore::new::<GcalEvent>();
        store.append(&long);

        let view = glib::Object::new::<GcalMonthView>();
        view.set_date(&local(2025, 6, 11, 12, 0));
        GcalTimelineSubscriberExt::set_model(&view, store.upcast_ref());
        let window = map_in_window(&view);

        // The new rows go last, then move onto the page
        view.zoom_out();
        iterate();
        let rows_per_page = rows_per_page();
        view.set_date(&view.date().add_weeks(rows_per_page as i32).unwrap());
        view.frame_clock().expect("a realized view").emit_by_name::<()>("update", &[]);
        measure_and_allocate(&view, 700, 600);

        let shown: Vec<_> = rows(&view).into_iter().filter(|row| row.is_child_visible()).collect();
        assert_eq!(shown.len() as u32, rows_per_page);
        for row in shown {
            let range = row.range().unwrap();
            let widgets = row.children_by_uuid(GcalRecurrenceModType::ThisOnly, &long.uid());
            assert_eq!(widgets.len(), 1, "row from {}", range.start().format("%F").unwrap());
        }

        settings.reset(N_WEEK_ROWS_KEY);
        iterate();
        window.destroy();
    });
}

#[gtk::test]
fn month_view_measure() {
    init();

    with_application(|| {
        let view = glib::Object::new::<GcalMonthView>();
        let header = children(&view).into_iter().find(|child| child.is::<gtk::WindowHandle>()).unwrap();

        // The header plus the smallest of the rows that are laid out
        for orientation in [gtk::Orientation::Vertical, gtk::Orientation::Horizontal] {
            let (header_min, header_nat, _, _) = header.measure(orientation, -1);
            let shown: Vec<_> = rows(&view).into_iter().filter(|row| row.should_layout()).collect();
            let row_min = shown.iter().map(|row| row.measure(orientation, -1).0).min().unwrap();
            let row_nat = shown.iter().map(|row| row.measure(orientation, -1).1).min().unwrap();
            assert!(row_min > 0);

            let expected = if orientation == gtk::Orientation::Vertical {
                (header_min + row_min, header_nat + row_nat)
            } else {
                (header_min.max(row_min), header_nat.max(row_nat))
            };
            let (min, nat, _, _) = view.measure(orientation, -1);
            assert_eq!((min, nat), expected, "{orientation:?}");
        }
    });
}

#[gtk::test]
fn month_view_click_on_overflow_button() {
    init();

    with_application(|| {
        let calendar = GcalStubCalendar::new().unwrap();
        let store = gio::ListStore::new::<GcalEvent>();
        for i in 0..10 {
            let start = local(2025, 3, 12, 8 + i, 0);
            store.append(&timed_event(&calendar, &format!("m2-busy-{i}"), &start, &start.add_minutes(30).unwrap()));
        }

        let view = glib::Object::new::<GcalMonthView>();
        view.set_date(&local(2025, 3, 12, 12, 0));
        GcalTimelineSubscriberExt::set_model(&view, store.upcast_ref());
        let window = map_in_window(&view);
        measure_and_allocate(&view, 700, 600);

        let cell = rows(&view)
            .iter()
            .filter(|row| row.is_child_visible())
            .flat_map(row_cells)
            .find(|cell| gcal_date_time_compare_date(cell.date().as_ref(), Some(&local(2025, 3, 12, 0, 0))) == 0)
            .unwrap();
        assert!(cell.overflow() > 0);

        // A point on the button itself, beside its label
        let button = cell.overflow_button();
        let rect = button.compute_bounds(&view).unwrap();
        let (x, y) = ((rect.x() + 1.0) as f64, (rect.y() + rect.height() / 2.0) as f64);
        assert_eq!(view.pick(x, y, gtk::PickFlags::DEFAULT).as_ref(), Some(&button));

        let click = controller::<gtk::GestureClick>(&view, |_| true);
        let motion = controller::<gtk::EventControllerMotion>(&view, |_| true);
        click.emit_by_name::<()>("pressed", &[&1i32, &x, &y]);
        assert_eq!(motion.propagation_phase(), gtk::PropagationPhase::None);
        assert!(rows(&view).iter().flat_map(row_cells).all(|cell| !cell.selected()));

        window.destroy();
    });
}

#[gtk::test]
fn month_view_drop_target_hover() {
    init();

    with_application(|| {
        let rows_per_page = rows_per_page() as usize;
        let view = glib::Object::new::<GcalMonthView>();
        view.set_date(&local(2025, 3, 12, 12, 0));
        let window = map_in_window(&view);

        let drop_target = controller::<gtk::DropTarget>(&view, |_| true);
        let dnd_widget = children(&view).last().unwrap().clone();
        assert_eq!(dnd_widget.css_name(), "droptarget");

        // The highlight covers the hovered cell
        for (row_index, cell_index) in [(rows_per_page, 2), (2 * rows_per_page - 1, 5)] {
            let cell = row_cells(&rows(&view)[row_index])[cell_index].clone();
            let (x, y) = center(&view, &cell);
            drop_target.emit_by_name::<gdk::DragAction>("enter", &[&x, &y]);
            assert!(dnd_widget.is_visible());
            measure_and_allocate(&view, 700, 600);
            let expected = cell.compute_bounds(&view).unwrap();
            let actual = dnd_widget.compute_bounds(&view).unwrap();
            assert_eq!((actual.x(), actual.y()), (expected.x(), expected.y()), "row {row_index}");
        }

        drop_target.emit_by_name::<()>("leave", &[]);
        assert!(!dnd_widget.is_visible());
        window.destroy();
    });
}

/// The view's own controller of type `T`, picked by `pick` when there are several.
fn controller<T: IsA<gtk::EventController> + IsA<glib::Object>>(view: &GcalMonthView, pick: impl Fn(&T) -> bool) -> T {
    let controllers = view.observe_controllers();
    (0..controllers.n_items())
        .filter_map(|i| controllers.item(i).and_downcast::<T>())
        .find(|controller| pick(controller))
        .expect("a template controller")
}

/// (x, y) of the center of `widget` in view coordinates.
fn center(view: &GcalMonthView, widget: &impl IsA<gtk::Widget>) -> (f64, f64) {
    let rect = widget.compute_bounds(view).unwrap();
    ((rect.x() + rect.width() / 2.0) as f64, (rect.y() + rect.height() / 2.0) as f64)
}

#[gtk::test]
fn month_view_template_callbacks() {
    init();

    with_application(|| {
        let rows_per_page = rows_per_page() as usize;
        let view = glib::Object::new::<GcalMonthView>();
        view.set_date(&local(2025, 3, 12, 12, 0));

        let created: Rc<RefCell<Vec<GcalRange>>> = Rc::default();
        let c = created.clone();
        view.connect_create_event(move |_, range, _, _| c.borrow_mut().push(range.clone()));

        let window = map_in_window(&view);

        let click = controller::<gtk::GestureClick>(&view, |_| true);
        let motion = controller::<gtk::EventControllerMotion>(&view, |_| true);
        let key = controller::<gtk::EventControllerKey>(&view, |_| true);
        let kinetic = controller::<gtk::EventControllerScroll>(&view, |c| {
            c.flags().contains(gtk::EventControllerScrollFlags::KINETIC)
        });
        let discrete = controller::<gtk::EventControllerScroll>(&view, |c| {
            c.flags().contains(gtk::EventControllerScrollFlags::DISCRETE)
        });

        let cells = row_cells(&rows(&view)[rows_per_page]);
        let (first, second) = (&cells[1], &cells[3]);
        let (first_date, second_date) = (first.date().unwrap(), second.date().unwrap());
        let (start, end) = if first_date <= second_date {
            (first_date.clone(), second_date.clone())
        } else {
            (second_date.clone(), first_date.clone())
        };
        let selected_dates = || {
            let mut dates: Vec<_> = rows(&view)
                .iter()
                .flat_map(row_cells)
                .filter(|cell| cell.selected())
                .map(|cell| cell.date().unwrap())
                .collect();
            dates.sort();
            dates
        };

        // Drag from one cell to another: select, then create an event over the days
        let (x1, y1) = center(&view, first);
        let (x2, y2) = center(&view, second);
        click.emit_by_name::<()>("pressed", &[&1i32, &x1, &y1]);
        assert_eq!(motion.propagation_phase(), gtk::PropagationPhase::Bubble);
        assert_eq!(selected_dates(), vec![first_date.clone()]);

        motion.emit_by_name::<()>("motion", &[&x2, &y2]);
        let days = (end.difference(&start).as_days() + 1) as usize;
        assert_eq!(selected_dates().len(), days);

        click.emit_by_name::<()>("released", &[&1i32, &x2, &y2]);
        assert_eq!(motion.propagation_phase(), gtk::PropagationPhase::None);
        assert_eq!(GtkWindowExt::focus(&window).as_ref(), Some(second.upcast_ref::<gtk::Widget>()));
        {
            let created = created.borrow();
            assert_eq!(created.len(), 1);
            assert_eq!(created[0].range_type(), GcalRangeType::DateOnly);
            assert_eq!(created[0].start(), start);
            assert_eq!(created[0].end(), end.add_days(1).unwrap());
        }

        // Shift+Escape on a focused cell clears the selection
        let stop = key.emit_by_name::<bool>("key-pressed", &[&gdk::Key::Escape, &0u32, &gdk::ModifierType::SHIFT_MASK]);
        assert!(stop);
        assert!(selected_dates().is_empty());

        // Shift+Right extends a selection from the focused cell; releasing Shift creates the event
        let stop = key.emit_by_name::<bool>("key-pressed", &[&gdk::Key::Right, &0u32, &gdk::ModifierType::SHIFT_MASK]);
        assert!(!stop);
        let focused = GtkWindowExt::focus(&window).and_downcast::<GcalMonthCell>().expect("a focused cell");
        let focused_date = focused.date().unwrap();
        assert_ne!(focused_date, second_date);
        key.emit_by_name::<()>("key-released", &[&gdk::Key::Shift_L, &0u32, &gdk::ModifierType::SHIFT_MASK]);
        {
            let created = created.borrow();
            assert_eq!(created.len(), 2);
            let (start, end) =
                if second_date <= focused_date { (&second_date, &focused_date) } else { (&focused_date, &second_date) };
            assert_eq!(created[1].start(), *start);
            assert_eq!(created[1].end(), end.add_days(1).unwrap());
        }

        // Scrolling without a current event: only scroll-begin has an effect
        kinetic.emit_by_name::<()>("scroll-begin", &[]);
        assert!(view.has_css_class("scrolling"));
        assert!(!kinetic.emit_by_name::<bool>("scroll", &[&0.0f64, &10.0f64]));
        assert!(!discrete.emit_by_name::<bool>("scroll", &[&0.0f64, &1.0f64]));
        kinetic.emit_by_name::<()>("decelerate", &[&0.0f64, &500.0f64]);
        kinetic.emit_by_name::<()>("scroll-end", &[]);
        assert_eq!(view.date(), local(2025, 3, 12, 12, 0));

        window.destroy();
    });
}

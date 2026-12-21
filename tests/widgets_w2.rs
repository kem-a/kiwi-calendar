// Widget tests for the week grid and agenda view batch: GcalWeekGrid, GcalAgendaView,
// GcalAgendaViewDay and GcalAgendaViewItem.
//
// The process runs with TZ=UTC so the UTC times of the test events are local times.
// The week grid is laid out inside a container that never draws it, because
// gcal_week_view_common_snapshot_hour_lines belongs to another batch.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::subclass::prelude::*;

use common::stub_calendar::GcalStubCalendar;
use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::core::range::GcalRange;
use kiwi_calendar::core::recurrence::GcalRecurrenceModType;
use kiwi_calendar::core::timeline_subscriber::GcalTimelineSubscriberExt;
use kiwi_calendar::enums::GcalTimestampPolicy;
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::gui::event_widget::GcalEventWidget;
use kiwi_calendar::gui::views::agenda_view::GcalAgendaView;
use kiwi_calendar::gui::views::agenda_view_day::GcalAgendaViewDay;
use kiwi_calendar::gui::views::agenda_view_item::GcalAgendaViewItem;
use kiwi_calendar::gui::views::view::GcalViewExt;
use kiwi_calendar::gui::views::week_grid::GcalWeekGrid;
use kiwi_calendar::gui::views::week_view::GcalWeekView;
use kiwi_calendar::i18n::gettext;
use kiwi_calendar::utils::date_time_utils::gcal_date_time_get_start_of_week;

fn init() {
    static TZ: std::sync::Once = std::sync::Once::new();
    // SAFETY: set once, before the tests read the local timezone; tests run on one thread.
    TZ.call_once(|| unsafe { std::env::set_var("TZ", "UTC") });

    kiwi_calendar::testing::init_gtk();
    glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL);
}

/// Runs `f` with a default `GcalApplication`, on a context of its own (see "Testing trap"
/// in docs/PORTING.md). The application is never registered, so its context does not start up and
/// needs no evolution-data-server: the manager has no calendars, timeline or search engine.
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

fn create_event(ics: &str) -> GcalEvent {
    let component = eds::ECalComponent::new_from_string(ics).expect("valid iCalendar string");
    let calendar = GcalStubCalendar::new().unwrap();
    GcalEvent::new(Some(&calendar), &component).unwrap()
}

fn ics_time(dt: &glib::DateTime) -> String {
    dt.to_utc().unwrap().format("%Y%m%dT%H%M%SZ").unwrap().into()
}

fn timed_event(summary: &str, start: &glib::DateTime, end: &glib::DateTime) -> GcalEvent {
    create_event(&format!(
        "BEGIN:VEVENT\nSUMMARY:{summary}\nUID:{summary}@uid\nDTSTAMP:19970114T170000Z\n\
         DTSTART:{}\nDTEND:{}\nEND:VEVENT\n",
        ics_time(start),
        ics_time(end)
    ))
}

fn all_day_event(summary: &str, day: &glib::DateTime) -> GcalEvent {
    let next_day = day.add_days(1).unwrap();
    create_event(&format!(
        "BEGIN:VEVENT\nSUMMARY:{summary}\nUID:{summary}@uid\nDTSTAMP:19970114T170000Z\n\
         DTSTART;VALUE=DATE:{}\nDTEND;VALUE=DATE:{}\nEND:VEVENT\n",
        day.format("%Y%m%d").unwrap(),
        next_day.format("%Y%m%d").unwrap()
    ))
}

fn store_of(events: &[&GcalEvent]) -> gio::ListStore {
    let store = gio::ListStore::new::<GcalEvent>();
    for event in events {
        store.append(*event);
    }
    store
}

/// A container that maps and allocates its child but never draws it.
mod no_draw_bin {
    use super::*;

    mod imp {
        use super::*;

        #[derive(Default)]
        pub struct NoDrawBin;

        #[glib::object_subclass]
        impl ObjectSubclass for NoDrawBin {
            const NAME: &'static str = "GcalTestW2NoDrawBin";
            type Type = super::NoDrawBin;
            type ParentType = gtk::Widget;

            fn class_init(klass: &mut Self::Class) {
                klass.set_layout_manager_type::<gtk::BinLayout>();
            }
        }

        impl ObjectImpl for NoDrawBin {
            fn dispose(&self) {
                while let Some(child) = self.obj().first_child() {
                    child.unparent();
                }
            }
        }

        impl WidgetImpl for NoDrawBin {
            fn snapshot(&self, _snapshot: &gtk::Snapshot) {}
        }
    }

    glib::wrapper! {
        pub struct NoDrawBin(ObjectSubclass<imp::NoDrawBin>)
            @extends gtk::Widget,
            @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
    }
}

use no_draw_bin::NoDrawBin;

const GRID_WIDTH: i32 = 1400;
const GRID_HEIGHT: i32 = 1440;

/// Forces a new size allocation: GTK skips it when nothing queued one and the size is the same.
fn measure_and_allocate(widget: &impl IsA<gtk::Widget>, width: i32, height: i32) {
    widget.queue_allocate();
    widget.measure(gtk::Orientation::Horizontal, -1);
    widget.measure(gtk::Orientation::Vertical, width);
    widget.allocate(width, height, -1, None);
}

/// The event widgets of `grid` by summary, with their bounds.
fn grid_event_widgets(grid: &GcalWeekGrid) -> Vec<(String, GcalEventWidget)> {
    let mut widgets: Vec<_> = find_all::<GcalEventWidget>(grid)
        .into_iter()
        .map(|widget| (widget.event().unwrap().summary().to_string(), widget))
        .collect();
    widgets.sort_by(|a, b| a.0.cmp(&b.0));
    widgets
}

/// Checks the allocation of `widget` against the C layout formulas.
fn assert_event_bounds(grid: &GcalWeekGrid, widget: &GcalEventWidget, x: i32, y: i32, minutes: i32, width: f64) {
    let bounds = widget.compute_bounds(grid).expect("the widget is inside the grid");

    let (minimum_height, ..) = widget.measure(gtk::Orientation::Vertical, -1);
    let height = minimum_height.max(minutes);
    let (minimum_width, ..) = widget.measure(gtk::Orientation::Horizontal, height);
    let width = (minimum_width as f64).max(width) as i32;

    let summary = widget.event().unwrap().summary();
    assert_eq!(bounds.x() as i32, x, "x of {summary}");
    assert_eq!(bounds.y() as i32, y, "y of {summary}");
    assert_eq!(bounds.width() as i32, width, "width of {summary}");
    assert_eq!(bounds.height() as i32, height, "height of {summary}");
}

/*
 * gcal-week-grid.c
 */

#[gtk::test]
fn week_grid_layout() {
    init();

    with_application(|| {
        // Wednesday; the unstarted context starts weeks on Sunday
        let active_date = glib::DateTime::from_local(2025, 3, 5, 12, 0, 0.0).unwrap();
        let week_start = gcal_date_time_get_start_of_week(&active_date);
        assert_eq!(week_start.day_of_week(), 7);
        let at = |day: i32, hour: i32, minute: i32| {
            week_start.add_days(day).unwrap().add_hours(hour).unwrap().add_minutes(minute).unwrap()
        };

        // Overlapping (A, B), back-to-back with B (C), another day (D), nested (E, F, G)
        let a = timed_event("A", &at(0, 10, 0), &at(0, 11, 0));
        let b = timed_event("B", &at(0, 10, 30), &at(0, 12, 0));
        let c = timed_event("C", &at(0, 12, 0), &at(0, 13, 0));
        let d = timed_event("D", &at(2, 9, 0), &at(2, 10, 0));
        let e = timed_event("E", &at(5, 9, 0), &at(5, 12, 0));
        let f = timed_event("F", &at(5, 9, 30), &at(5, 10, 0));
        let g = timed_event("G", &at(5, 10, 30), &at(5, 11, 0));
        // Not in the grid: crossing midnight, all day, and outside the week
        let midnight = timed_event("Midnight", &at(3, 23, 0), &at(4, 1, 0));
        let all_day = all_day_event("AllDay", &at(1, 0, 0));
        let next_week = timed_event("NextWeek", &at(8, 10, 0), &at(8, 11, 0));
        // Ends exactly at midnight, so it is a single day event
        let late = timed_event("Late", &at(6, 23, 0), &at(7, 0, 0));

        let store = store_of(&[&g, &next_week, &a, &midnight, &c, &all_day, &e, &b, &late, &d, &f]);

        let grid = glib::Object::new::<GcalWeekGrid>();
        assert_eq!(grid.css_name(), "weekgrid");
        grid.set_date(&active_date);
        grid.set_model(Some(store.upcast_ref()));

        // Unmapped, nothing is laid out yet
        assert!(grid_event_widgets(&grid).is_empty());

        let bin = glib::Object::new::<NoDrawBin>();
        grid.set_parent(&bin);
        let window = gtk::Window::new();
        window.set_child(Some(&bin));
        window.present();
        assert!(iterate_until(|| grid.is_mapped()), "window not mapped");

        let widgets = grid_event_widgets(&grid);
        let summaries: Vec<&str> = widgets.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(summaries, ["A", "B", "C", "D", "E", "F", "G", "Late"]);

        for (_, widget) in &widgets {
            assert_eq!(widget.orientation(), gtk::Orientation::Vertical);
            assert_eq!(widget.property::<GcalTimestampPolicy>("timestamp-policy"), GcalTimestampPolicy::Start);
        }

        measure_and_allocate(&grid, GRID_WIDTH, GRID_HEIGHT);

        // 1 minute per pixel, 200 pixels per day
        let column_width = GRID_WIDTH as f64 / 7.0;
        let widget = |summary: &str| widgets.iter().find(|(s, _)| s == summary).unwrap().1.clone();

        // A and B share a block of two columns; A cannot grow into B's column
        let half = column_width / 2.0 - 1.0;
        assert_event_bounds(&grid, &widget("A"), 1, 600, 60, half);
        assert_event_bounds(&grid, &widget("B"), (half + 1.0) as i32, 630, 90, half);
        // C starts when B ends, so it has a block of its own
        assert_event_bounds(&grid, &widget("C"), 1, 720, 60, column_width - 1.0);
        assert_event_bounds(&grid, &widget("D"), (column_width * 2.0 + 1.0) as i32, 540, 60, column_width - 1.0);
        // E fills column 0; F and G stack in column 1
        assert_event_bounds(&grid, &widget("E"), (column_width * 5.0 + 1.0) as i32, 540, 180, half);
        assert_event_bounds(&grid, &widget("F"), (column_width * 5.0 + half + 1.0) as i32, 570, 30, half);
        assert_event_bounds(&grid, &widget("G"), (column_width * 5.0 + half + 1.0) as i32, 630, 30, half);
        assert_event_bounds(&grid, &widget("Late"), (column_width * 6.0 + 1.0) as i32, 1380, 60, column_width - 1.0);

        // RTL mirrors the x position
        grid.set_direction(gtk::TextDirection::Rtl);
        measure_and_allocate(&grid, GRID_WIDTH, GRID_HEIGHT);
        let bounds = widget("D").compute_bounds(&grid).unwrap();
        let x = (column_width * 2.0 + 1.0) as i32;
        assert_eq!(bounds.x() as i32, GRID_WIDTH - (x + bounds.width() as i32));
        grid.set_direction(gtk::TextDirection::Ltr);

        // children_by_uuid() finds the widget of an event
        let found = grid.children_by_uuid(GcalRecurrenceModType::ThisOnly, &d.uid());
        assert_eq!(found, [widget("D")]);

        // Activating an event widget emits "event-activated"
        let activated = Rc::new(RefCell::new(None));
        let a2 = activated.clone();
        grid.connect_event_activated(move |_, event_widget| {
            a2.replace(Some(event_widget.clone()));
        });
        widget("C").emit_by_name::<()>("activate", &[]);
        assert_eq!(activated.borrow().as_ref(), Some(&widget("C")));

        // Removing C keeps the other widgets and unparents C's
        let old_a = widget("A");
        let old_c = widget("C");
        store.remove(store.find(&c).unwrap());
        assert!(iterate_until(|| grid_event_widgets(&grid).len() == 7), "layout not recalculated");
        assert!(old_c.parent().is_none());
        let widgets = grid_event_widgets(&grid);
        assert_eq!(widgets[0].1, old_a);

        // Another date in the same week keeps the layout
        grid.set_date(&active_date.add_days(1).unwrap());
        assert!(iterate_until(|| true));
        assert_eq!(grid_event_widgets(&grid).len(), 7);

        // The next week has only NextWeek
        grid.set_date(&active_date.add_weeks(1).unwrap());
        assert!(iterate_until(|| grid_event_widgets(&grid).len() == 1), "layout not recalculated");
        assert_eq!(grid_event_widgets(&grid)[0].0, "NextWeek");

        // redraw() lays the week out again
        grid.redraw();
        assert!(iterate_until(|| true));
        assert_eq!(grid_event_widgets(&grid).len(), 1);

        window.destroy();
    });
}

#[gtk::test]
fn week_grid_now_strip() {
    init();

    with_application(|| {
        let grid = glib::Object::new::<GcalWeekGrid>();
        let now_strip = find_all::<gtk::Widget>(&grid)
            .into_iter()
            .find(|widget| widget.has_css_class("now-strip"))
            .expect("the now strip");
        assert!(!now_strip.can_target());

        // The grid starts at today
        measure_and_allocate(&grid, GRID_WIDTH, GRID_HEIGHT);
        assert!(now_strip.is_child_visible());

        let now = glib::DateTime::now_local().unwrap();
        let today_column = (now.difference(&gcal_date_time_get_start_of_week(&now)).as_hours() / 24) as f64;
        let bounds = now_strip.compute_bounds(&grid).unwrap();
        assert_eq!(bounds.x() as i32, (today_column * GRID_WIDTH as f64 / 7.0) as i32);
        assert_eq!(bounds.width() as i32, (GRID_WIDTH as f64 / 7.0) as i32);
        let minutes = now.hour() * 60 + now.minute();
        assert!((bounds.y() as i32 - minutes).abs() <= 1);

        // A past week hides it
        grid.set_date(&now.add_weeks(-3).unwrap());
        measure_and_allocate(&grid, GRID_WIDTH, GRID_HEIGHT);
        assert!(!now_strip.is_child_visible());
    });
}

#[gtk::test]
fn week_grid_selection_drag() {
    init();

    with_application(|| {
        let active_date = glib::DateTime::from_local(2025, 3, 5, 12, 0, 0.0).unwrap();
        let week_start = gcal_date_time_get_start_of_week(&active_date);

        let week_view = glib::Object::new::<GcalWeekView>();
        let grid = glib::Object::new::<GcalWeekGrid>();
        week_view.append(&grid);
        grid.set_date(&active_date);
        measure_and_allocate(&grid, GRID_WIDTH, GRID_HEIGHT);

        let controllers: Vec<gtk::EventController> =
            grid.observe_controllers().iter::<glib::Object>().map(|c| c.unwrap().downcast().unwrap()).collect();
        let click = controllers.iter().find_map(|c| c.downcast_ref::<gtk::GestureClick>()).unwrap().clone();
        let motion = controllers.iter().find_map(|c| c.downcast_ref::<gtk::EventControllerMotion>()).unwrap().clone();
        assert_eq!(click.button(), gtk::gdk::BUTTON_PRIMARY);
        assert_eq!(motion.propagation_phase(), gtk::PropagationPhase::None);

        let selection = find_all::<gtk::Widget>(&grid)
            .into_iter()
            .find(|widget| widget.css_name() == "selection")
            .expect("the selection widget");
        assert!(!selection.is_visible());

        let created = Rc::new(RefCell::new(None::<GcalRange>));
        let c2 = created.clone();
        week_view.connect_create_event(move |_, range, _, _| {
            c2.replace(Some(range.clone()));
        });

        // Press on Tuesday 10:00, drag to 11:30
        click.emit_by_name::<()>("pressed", &[&1i32, &450.0f64, &600.5f64]);
        assert!(selection.is_visible());
        assert_eq!(motion.propagation_phase(), gtk::PropagationPhase::Bubble);

        motion.emit_by_name::<()>("motion", &[&455.0f64, &719.0f64]);
        measure_and_allocate(&grid, GRID_WIDTH, GRID_HEIGHT);
        let bounds = selection.compute_bounds(&grid).unwrap();
        assert_eq!(
            (bounds.x() as i32, bounds.y() as i32, bounds.width() as i32, bounds.height() as i32),
            (400, 600, 199, 120)
        );

        click.emit_by_name::<()>("released", &[&1i32, &455.0f64, &719.0f64]);
        assert_eq!(motion.propagation_phase(), gtk::PropagationPhase::None);

        let range = created.borrow().clone().expect("create-event emitted");
        assert_eq!(range.start(), week_start.add_days(2).unwrap().add_hours(10).unwrap());
        assert_eq!(range.end(), week_start.add_days(2).unwrap().add_hours(12).unwrap());

        // Dragging upwards swaps the cells
        grid.clear_marks();
        assert!(!selection.is_visible());
        click.emit_by_name::<()>("pressed", &[&1i32, &50.0f64, &300.0f64]);
        click.emit_by_name::<()>("released", &[&1i32, &50.0f64, &90.0f64]);
        let range = created.borrow().clone().unwrap();
        assert_eq!(range.start(), week_start.add_minutes(90).unwrap());
        assert_eq!(range.end(), week_start.add_minutes(330).unwrap());

        // A new press without clear_marks() starts a new selection
        click.emit_by_name::<()>("pressed", &[&1i32, &650.0f64, &600.5f64]);
        assert!(selection.is_visible());
        click.emit_by_name::<()>("released", &[&1i32, &650.0f64, &600.5f64]);
        let range = created.borrow().clone().unwrap();
        assert_eq!(range.start(), week_start.add_days(3).unwrap().add_hours(10).unwrap());
        assert_eq!(range.end(), week_start.add_days(3).unwrap().add_minutes(630).unwrap());

        // RTL: the rightmost column is the first day, upwards drags keep every cell
        grid.clear_marks();
        grid.set_direction(gtk::TextDirection::Rtl);
        click.emit_by_name::<()>("pressed", &[&1i32, &1250.0f64, &300.0f64]);
        click.emit_by_name::<()>("released", &[&1i32, &1250.0f64, &90.0f64]);
        let range = created.borrow().clone().unwrap();
        assert_eq!(range.start(), week_start.add_minutes(90).unwrap());
        assert_eq!(range.end(), week_start.add_minutes(330).unwrap());

        grid.clear_marks();
        click.emit_by_name::<()>("pressed", &[&1i32, &1250.0f64, &90.0f64]);
        click.emit_by_name::<()>("released", &[&1i32, &1250.0f64, &300.0f64]);
        let range = created.borrow().clone().unwrap();
        assert_eq!(range.start(), week_start.add_minutes(90).unwrap());
        assert_eq!(range.end(), week_start.add_minutes(330).unwrap());

        grid.clear_marks();
        assert!(!selection.is_visible());
    });
}

#[gtk::test]
fn week_grid_narrow_press() {
    init();

    with_application(|| {
        let active_date = glib::DateTime::from_local(2025, 3, 5, 12, 0, 0.0).unwrap();
        let week_start = gcal_date_time_get_start_of_week(&active_date);

        let week_view = glib::Object::new::<GcalWeekView>();
        let grid = glib::Object::new::<GcalWeekGrid>();
        week_view.append(&grid);
        grid.set_date(&active_date);

        // Less than a pixel per day
        measure_and_allocate(&grid, 6, GRID_HEIGHT);

        let click = grid
            .observe_controllers()
            .iter::<glib::Object>()
            .find_map(|c| c.unwrap().downcast::<gtk::GestureClick>().ok())
            .unwrap();
        let created = Rc::new(RefCell::new(None::<GcalRange>));
        let c2 = created.clone();
        week_view.connect_create_event(move |_, range, _, _| {
            c2.replace(Some(range.clone()));
        });

        // 3 px into 6 px is in the fourth day
        click.emit_by_name::<()>("pressed", &[&1i32, &3.0f64, &600.5f64]);
        click.emit_by_name::<()>("released", &[&1i32, &3.0f64, &600.5f64]);
        let range = created.borrow().clone().expect("create-event emitted");
        assert_eq!(range.start(), week_start.add_days(3).unwrap().add_hours(10).unwrap());
        assert_eq!(range.end(), week_start.add_days(3).unwrap().add_minutes(630).unwrap());
        grid.clear_marks();
    });
}

/// A timed event written in the time zone `tzid`.
fn zoned_event(summary: &str, tzid: &str, start: &str, end: &str) -> GcalEvent {
    create_event(&format!(
        "BEGIN:VEVENT\nSUMMARY:{summary}\nUID:{summary}@uid\nDTSTAMP:19970114T170000Z\n\
         DTSTART;TZID={tzid}:{start}\nDTEND;TZID={tzid}:{end}\nEND:VEVENT\n"
    ))
}

#[gtk::test]
fn week_grid_event_zone_column() {
    init();

    with_application(|| {
        // The week of Sunday 2025-03-02, local time being UTC
        let active_date = glib::DateTime::from_local(2025, 3, 5, 12, 0, 0.0).unwrap();

        // Sunday 01:00 here, still Saturday in New York
        let early = zoned_event("Early", "America/New_York", "20250301T200000", "20250301T210000");
        // Saturday 22:00 here, already Sunday in Tokyo
        let late = zoned_event("Late", "Asia/Tokyo", "20250309T070000", "20250309T080000");
        assert_eq!(early.date_start().day_of_month(), 1);
        assert_eq!(late.date_start().day_of_month(), 9);

        let store = store_of(&[&early, &late]);
        let grid = glib::Object::new::<GcalWeekGrid>();
        grid.set_date(&active_date);
        grid.set_model(Some(store.upcast_ref()));

        let bin = glib::Object::new::<NoDrawBin>();
        grid.set_parent(&bin);
        let window = gtk::Window::new();
        window.set_child(Some(&bin));
        window.present();
        assert!(iterate_until(|| grid.is_mapped()), "window not mapped");

        let widgets = grid_event_widgets(&grid);
        assert_eq!(widgets.len(), 2);
        measure_and_allocate(&grid, GRID_WIDTH, GRID_HEIGHT);

        // The column follows the local day, like the y position
        let column_width = GRID_WIDTH as f64 / 7.0;
        let widget = |summary: &str| widgets.iter().find(|(s, _)| s == summary).unwrap().1.clone();
        assert_event_bounds(&grid, &widget("Early"), 1, 60, 60, column_width - 1.0);
        assert_event_bounds(&grid, &widget("Late"), (column_width * 6.0 + 1.0) as i32, 1320, 60, column_width - 1.0);

        window.destroy();
    });
}

#[gtk::test]
fn week_grid_drop_target_feedback() {
    init();

    with_application(|| {
        let grid = glib::Object::new::<GcalWeekGrid>();
        measure_and_allocate(&grid, GRID_WIDTH, GRID_HEIGHT);

        let drop_target = grid
            .observe_controllers()
            .iter::<glib::Object>()
            .find_map(|c| c.unwrap().downcast::<gtk::DropTarget>().ok())
            .expect("the drop target");
        assert_eq!(drop_target.actions(), gtk::gdk::DragAction::COPY);
        assert!(drop_target.is_preload());
        assert_eq!(drop_target.types()[..], [GcalEventWidget::static_type()]);

        let dnd_widget = find_all::<gtk::Widget>(&grid)
            .into_iter()
            .find(|widget| widget.css_name() == "droptarget")
            .expect("the drop target widget");
        assert!(!dnd_widget.is_visible());

        let action = drop_target.emit_by_name::<gtk::gdk::DragAction>("enter", &[&450.0f64, &600.0f64]);
        assert_eq!(action, gtk::gdk::DragAction::COPY);
        assert!(dnd_widget.is_visible());

        // Without a drop the value is not loaded, so the feedback has no height
        let action = drop_target.emit_by_name::<gtk::gdk::DragAction>("motion", &[&650.0f64, &95.0f64]);
        assert_eq!(action, gtk::gdk::DragAction::COPY);
        measure_and_allocate(&grid, GRID_WIDTH, GRID_HEIGHT);
        let bounds = dnd_widget.compute_bounds(&grid).unwrap();
        assert_eq!((bounds.x() as i32, bounds.y() as i32, bounds.width() as i32), (600, 90, 200));

        drop_target.emit_by_name::<()>("leave", &[]);
        assert!(!dnd_widget.is_visible());
    });
}

#[gtk::test]
fn week_grid_snapshot() {
    init();

    with_application(|| {
        let grid = glib::Object::new::<GcalWeekGrid>();
        measure_and_allocate(&grid, GRID_WIDTH, GRID_HEIGHT);

        let snapshot = gtk::Snapshot::new();
        WidgetImpl::snapshot(grid.imp(), &snapshot);
        assert!(snapshot.to_node().is_some());
    });
}

/*
 * gcal-agenda-view-item.c
 */

#[gtk::test]
fn agenda_view_item_event() {
    init();

    let start = glib::DateTime::from_utc(2025, 3, 3, 10, 0, 0.0).unwrap();
    let event = timed_event("Item", &start, &start.add_hours(1).unwrap());

    let item = GcalAgendaViewItem::new();
    let notify = count_notify(&item, "event");
    assert_eq!(item.event(), None);

    item.set_event(Some(&event));
    assert_eq!(item.event().as_ref(), Some(&event));
    assert_eq!(item.property::<Option<GcalEvent>>("event").as_ref(), Some(&event));
    assert_eq!(notify.get(), 1);

    item.set_event(Some(&event));
    assert_eq!(notify.get(), 1);

    item.set_property("event", None::<GcalEvent>);
    assert_eq!(item.event(), None);
    assert_eq!(notify.get(), 2);
}

/*
 * gcal-agenda-view-day.c
 */

#[gtk::test]
fn agenda_view_day_filters_events() {
    init();

    let day_start = glib::DateTime::from_local(2025, 3, 3, 0, 0, 0.0).unwrap();
    let at = |day: i32, hour: i32| day_start.add_days(day).unwrap().add_hours(hour).unwrap();

    let morning = timed_event("Morning", &at(0, 9), &at(0, 10));
    let all_day = all_day_event("AllDay", &day_start);
    let evening = timed_event("Evening", &at(0, 18), &at(0, 19));
    let tomorrow = timed_event("Tomorrow", &at(1, 9), &at(1, 10));
    let overnight = timed_event("Overnight", &at(-1, 22), &at(0, 2));
    let store = store_of(&[&overnight, &morning, &all_day, &evening, &tomorrow]);

    let day = GcalAgendaViewDay::new();
    assert_eq!(day.item_type(), GcalAgendaViewItem::static_type());
    assert_eq!(day.date(), None);
    assert_eq!(day.model(), None);

    let date_notify = count_notify(&day, "date");
    let model_notify = count_notify(&day, "model");
    let n_items_notify = count_notify(&day, "n-items");

    day.set_model(Some(store.upcast_ref()));
    assert_eq!(model_notify.get(), 1);
    assert_eq!(day.model().as_ref(), Some(store.upcast_ref()));
    day.set_model(Some(store.upcast_ref()));
    assert_eq!(model_notify.get(), 1);

    // No date, no events
    assert_eq!(day.n_items(), 0);

    let changes = Rc::new(Cell::new(0));
    let c2 = changes.clone();
    day.connect_items_changed(move |_, _, _, _| c2.set(c2.get() + 1));

    day.set_date(Some(&day_start.add_hours(15).unwrap()));
    assert_eq!(date_notify.get(), 1);
    assert!(changes.get() > 0);
    assert!(n_items_notify.get() > 0);

    let summaries: Vec<String> = (0..day.n_items())
        .map(|i| {
            let item = day.item(i).and_downcast::<GcalAgendaViewItem>().unwrap();
            item.event().unwrap().summary().to_string()
        })
        .collect();
    assert_eq!(summaries, ["Overnight", "Morning", "AllDay", "Evening"]);
    assert_eq!(day.property::<u32>("n-items"), 4);

    // The same instant does not change anything
    day.set_date(Some(&day_start.add_hours(15).unwrap()));
    assert_eq!(date_notify.get(), 1);

    day.set_property("date", day_start.add_days(1).unwrap().to_value());
    assert_eq!(date_notify.get(), 2);
    assert_eq!(day.n_items(), 1);
    let item = day.item(0).and_downcast::<GcalAgendaViewItem>().unwrap();
    assert_eq!(item.event().as_ref(), Some(&tomorrow));

    day.set_date(None);
    assert_eq!(day.date(), None);
    assert_eq!(day.n_items(), 0);

    day.set_model(None);
    assert_eq!(day.model(), None);
    assert_eq!(model_notify.get(), 2);
}

/*
 * gcal-agenda-view.c
 */

/// The flattened events of the agenda view's list, in order.
fn agenda_summaries(view: &GcalAgendaView) -> Vec<String> {
    let list_view = find_all::<gtk::ListView>(view).into_iter().next().unwrap();
    let model = list_view.model().unwrap();
    (0..model.n_items())
        .map(|i| {
            let item = model.item(i).and_downcast::<GcalAgendaViewItem>().unwrap();
            item.event().unwrap().summary().to_string()
        })
        .collect()
}

#[gtk::test]
fn agenda_view_navigation() {
    init();

    with_application(|| {
        let view = glib::Object::new::<GcalAgendaView>();
        assert_eq!(view.css_name(), "agenda-view");
        assert_eq!(view.time_direction(), gtk::Orientation::Vertical);

        let now = glib::DateTime::now_local().unwrap();
        assert!(now.difference(&view.date()).as_seconds() < 60);

        let range_changed = Rc::new(Cell::new(0));
        let r2 = range_changed.clone();
        view.connect_range_changed(move |_| r2.set(r2.get() + 1));

        // Wednesday
        let date = glib::DateTime::from_local(2025, 3, 5, 12, 0, 0.0).unwrap();
        view.set_date(&date);
        assert_eq!(view.date(), date);
        assert_eq!(view.property::<Option<glib::DateTime>>("active-date"), Some(date.clone()));
        assert_eq!(range_changed.get(), 1);

        view.set_date(&date.clone());
        assert_eq!(range_changed.get(), 1);

        assert_eq!(view.next_date(), date.add_weeks(1).unwrap());
        assert_eq!(view.previous_date(), date.add_weeks(-1).unwrap());

        // The seven days the view holds
        let range = view.range();
        assert_eq!(range.start(), date);
        assert_eq!(range.end(), glib::DateTime::from_local(2025, 3, 12, 0, 0, 0.0).unwrap());

        // The "active-date" property goes through set_date()
        let next = view.next_date();
        view.set_property("active-date", &next);
        assert_eq!(view.date(), next);
        assert_eq!(range_changed.get(), 2);

        view.first_weekday_changed();
        assert_eq!(range_changed.get(), 3);

        assert!(view.children_by_uuid(GcalRecurrenceModType::All, "any").is_empty());
        view.clear_marks();

        // Wednesday to the next Tuesday
        view.set_date(&date);
        let at = |day: i32, hour: i32| date.add_days(day).unwrap().add_hours(hour - 12).unwrap();
        let today = timed_event("Wednesday", &at(0, 9), &at(0, 10));
        let all_day = all_day_event("WednesdayAllDay", &at(0, 0));
        let saturday = timed_event("Saturday", &at(3, 9), &at(3, 10));
        let sunday = timed_event("Sunday", &at(4, 9), &at(4, 10));
        let store = store_of(&[&today, &all_day, &saturday, &sunday]);
        view.set_model(store.upcast_ref());
        assert_eq!(agenda_summaries(&view), ["Wednesday", "WednesdayAllDay", "Saturday", "Sunday"]);

        // The previous Sunday shows the whole week but Sunday's event is in the next one
        view.set_date(&view.previous_date().add_days(4).unwrap());
        assert_eq!(view.date().day_of_week(), 7);
        assert_eq!(agenda_summaries(&view), ["Wednesday", "WednesdayAllDay", "Saturday"]);

        // The next week shows Sunday's event
        view.set_date(&date.add_days(4).unwrap());
        assert_eq!(agenda_summaries(&view), ["Sunday"]);

        // An empty model leaves the list empty
        view.set_model(gio::ListStore::new::<GcalEvent>().upcast_ref());
        assert!(agenda_summaries(&view).is_empty());
    });
}

#[gtk::test]
fn agenda_view_headers_and_rows() {
    init();

    with_application(|| {
        let view = glib::Object::new::<GcalAgendaView>();

        let now = glib::DateTime::now_local().unwrap();
        let today = glib::DateTime::from_local(now.year(), now.month(), now.day_of_month(), 0, 0, 0.0).unwrap();
        let tomorrow = today.add_days(1).unwrap();

        let timed = timed_event("Timed", &today.add_hours(9).unwrap(), &today.add_hours(10).unwrap());
        let all_day = all_day_event("AllDay", &today);
        let next = timed_event("Next", &tomorrow.add_hours(9).unwrap(), &tomorrow.add_hours(10).unwrap());
        let store = store_of(&[&timed, &all_day, &next]);

        view.set_date(&now);
        view.set_model(store.upcast_ref());

        let window = gtk::Window::new();
        window.set_default_size(400, 800);
        window.set_child(Some(&view));
        window.present();

        assert!(
            iterate_until(|| find_all::<GcalEventWidget>(&view).len() == 3),
            "rows not created"
        );

        let list_view = find_all::<gtk::ListView>(&view).into_iter().next().unwrap();
        let headers: Vec<String> = find_all::<gtk::Label>(&list_view)
            .into_iter()
            .filter(|label| label.has_css_class("caption-heading"))
            .map(|label| label.label().to_string())
            .collect();
        assert_eq!(headers, [gettext("Today"), gettext("Tomorrow")]);

        // Timed events are vertical with the start time, all day events horizontal with the end
        let rows = find_all::<GcalEventWidget>(&view);
        let row = |summary: &str| rows.iter().find(|w| w.event().unwrap().summary() == summary).unwrap().clone();
        assert_eq!(row("Timed").orientation(), gtk::Orientation::Vertical);
        assert_eq!(row("Timed").property::<GcalTimestampPolicy>("timestamp-policy"), GcalTimestampPolicy::Start);
        assert_eq!(row("AllDay").orientation(), gtk::Orientation::Horizontal);
        assert_eq!(row("AllDay").property::<GcalTimestampPolicy>("timestamp-policy"), GcalTimestampPolicy::End);

        // Activating a row emits the view's "event-activated"
        let activated = Rc::new(RefCell::new(None));
        let a2 = activated.clone();
        view.connect_event_activated(move |_, event_widget| {
            a2.replace(Some(event_widget.clone()));
        });
        row("Timed").emit_by_name::<()>("activate", &[]);
        assert_eq!(activated.borrow().as_ref(), Some(&row("Timed")));

        window.destroy();
    });
}

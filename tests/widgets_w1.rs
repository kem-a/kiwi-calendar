// Widget tests for the week view batch: week view common helpers, hour bar, week header and
// week view.
//
// The application context never starts up here, so weeks start on Sunday and the time
// format stays 24h. Tests that reach the GcalWeekGrid stub are ignored.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gsk};

use common::stub_calendar::GcalStubCalendar;
use kiwi_calendar::core::calendar::GcalCalendar;
use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::core::range::GcalRange;
use kiwi_calendar::core::recurrence::GcalRecurrenceModType;
use kiwi_calendar::core::timeline_subscriber::GcalTimelineSubscriberExt;
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::gui::event_widget::GcalEventWidget;
use kiwi_calendar::gui::views::view::GcalViewExt;
use kiwi_calendar::gui::views::week_header::GcalWeekHeader;
use kiwi_calendar::gui::views::week_hour_bar::GcalWeekHourBar;
use kiwi_calendar::gui::views::week_view::GcalWeekView;
use kiwi_calendar::gui::views::week_view_common::gcal_week_view_common_snapshot_hour_lines;
use kiwi_calendar::utils::date_time_utils::gcal_date_time_get_start_of_week;
use kiwi_calendar::utils::utils::gcal_default_application;

fn init() {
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

/// Counts "notify::<name>" emissions.
fn count_notify(object: &impl IsA<glib::Object>, name: &str) -> Rc<Cell<u32>> {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    object.connect_notify_local(Some(name), move |_, _| c.set(c.get() + 1));
    count
}

/// Measures both orientations, then allocates `width` x `height`.
fn measure_and_allocate(widget: &impl IsA<gtk::Widget>, width: i32, height: i32) {
    widget.measure(gtk::Orientation::Horizontal, -1);
    widget.measure(gtk::Orientation::Vertical, width);
    widget.allocate(width, height, -1, None);
}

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

/// (x, y, width, height) of `widget` relative to `target`.
fn bounds(widget: &impl IsA<gtk::Widget>, target: &impl IsA<gtk::Widget>) -> (i32, i32, i32, i32) {
    let rect = widget.compute_bounds(target).expect("a common ancestor");
    (rect.x() as i32, rect.y() as i32, rect.width() as i32, rect.height() as i32)
}

fn children(widget: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    std::iter::successors(widget.first_child(), |child| child.next_sibling()).collect()
}

/// The color nodes of `node`, depth first.
fn color_nodes(node: &gsk::RenderNode) -> Vec<gsk::ColorNode> {
    if let Some(color) = node.downcast_ref::<gsk::ColorNode>() {
        return vec![color.clone()];
    }

    if let Some(container) = node.downcast_ref::<gsk::ContainerNode>() {
        return (0..container.n_children()).flat_map(|i| color_nodes(&container.child(i))).collect();
    }

    if let Some(transform) = node.downcast_ref::<gsk::TransformNode>() {
        return color_nodes(&transform.child());
    }

    Vec::new()
}

fn local(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> glib::DateTime {
    glib::DateTime::from_local(year, month, day, hour, minute, 0.0).unwrap()
}

fn stub_event(calendar: &GcalCalendar, ics: &str) -> GcalEvent {
    let component = eds::ECalComponent::new_from_string(ics).expect("valid iCalendar string");
    GcalEvent::new(Some(calendar), &component).expect("a valid event")
}

/// An all-day event from `start` to `end` (exclusive, YYYYMMDD); summary and UID are `name`.
fn all_day_event(calendar: &GcalCalendar, name: &str, start: &str, end: &str) -> GcalEvent {
    stub_event(
        calendar,
        &format!(
            "BEGIN:VEVENT\nUID:{name}\nSUMMARY:{name}\nDTSTAMP:20261201T000000Z\n\
             DTSTART;VALUE=DATE:{start}\nDTEND;VALUE=DATE:{end}\nEND:VEVENT\n"
        ),
    )
}

/// A timed event between two local times; summary and UID are `name`.
fn timed_event(calendar: &GcalCalendar, name: &str, start: &glib::DateTime, end: &glib::DateTime) -> GcalEvent {
    let utc = |dt: &glib::DateTime| dt.to_utc().unwrap().format("%Y%m%dT%H%M%SZ").unwrap();

    stub_event(
        calendar,
        &format!(
            "BEGIN:VEVENT\nUID:{name}\nSUMMARY:{name}\nDTSTAMP:20261201T000000Z\n\
             DTSTART:{}\nDTEND:{}\nEND:VEVENT\n",
            utc(start),
            utc(end)
        ),
    )
}

fn header_grid(header: &GcalWeekHeader) -> gtk::Grid {
    descendants::<gtk::Grid>(header).into_iter().next().expect("the header has a grid")
}

/// (summary, column, row, column span, visible) of every event widget, sorted.
fn layout(header: &GcalWeekHeader) -> Vec<(String, i32, i32, i32, bool)> {
    let grid = header_grid(header);
    let mut out: Vec<_> = children(&grid)
        .into_iter()
        .filter_map(|child| child.downcast::<GcalEventWidget>().ok())
        .map(|widget| {
            let (column, row, width, height) = grid.query_child(&widget);
            assert_eq!(height, 1);
            (widget.event().unwrap().summary().to_string(), column, row, width, widget.get_visible())
        })
        .collect();
    out.sort();
    out
}

/// (column, row, text) of every overflow label.
fn overflow_labels(header: &GcalWeekHeader) -> Vec<(i32, i32, String)> {
    let grid = header_grid(header);
    children(&grid)
        .into_iter()
        .filter_map(|child| child.downcast::<gtk::Label>().ok())
        .map(|label| {
            let (column, row, _, _) = grid.query_child(&label);
            (column, row, label.label().to_string())
        })
        .collect()
}

fn event_widgets_of(header: &GcalWeekHeader, summary: &str) -> Vec<GcalEventWidget> {
    descendants::<GcalEventWidget>(header)
        .into_iter()
        .filter(|widget| widget.event().unwrap().summary() == summary)
        .collect()
}

fn s(summary: &str, column: i32, row: i32, span: i32, visible: bool) -> (String, i32, i32, i32, bool) {
    (summary.to_owned(), column, row, span, visible)
}

/// The weekday name and day number labels of the header, per column.
fn title_labels(header: &GcalWeekHeader) -> Vec<(gtk::Label, gtk::Label)> {
    let main_box = children(header)[2].clone();
    let weekdays_box = children(&main_box.first_child().unwrap())[0].clone();
    assert!(weekdays_box.downcast_ref::<gtk::Box>().unwrap().is_homogeneous());

    children(&weekdays_box)
        .into_iter()
        .map(|column| {
            let labels: Vec<gtk::Label> = descendants(&column);
            (labels[0].clone(), labels[1].clone())
        })
        .collect()
}

/// The header's click gesture and motion controller (on the box inside main_box).
fn header_controllers(header: &GcalWeekHeader) -> (gtk::GestureClick, gtk::EventControllerMotion) {
    let main_box = children(header)[2].clone();
    let controllers = main_box.first_child().unwrap().observe_controllers();
    let controllers: Vec<gtk::EventController> =
        (0..controllers.n_items()).map(|i| controllers.item(i).and_downcast().unwrap()).collect();

    let click = controllers.iter().find_map(|c| c.clone().downcast::<gtk::GestureClick>().ok()).unwrap();
    let motion = controllers.iter().find_map(|c| c.clone().downcast::<gtk::EventControllerMotion>().ok()).unwrap();
    (click, motion)
}

fn header_drop_target(header: &GcalWeekHeader) -> gtk::DropTarget {
    let controllers = header.observe_controllers();
    (0..controllers.n_items())
        .find_map(|i| controllers.item(i).and_downcast::<gtk::DropTarget>())
        .expect("a drop target")
}

/*
 * gcal-week-view-common.c
 */

#[gtk::test]
fn week_view_common_hour_lines() {
    init();

    let widget = gtk::Label::new(None);
    assert!(!adw::StyleManager::default().is_high_contrast());

    // Horizontal: one line per day
    let snapshot = gtk::Snapshot::new();
    gcal_week_view_common_snapshot_hour_lines(&widget, &snapshot, gtk::Orientation::Horizontal, 700, 50);
    let nodes = color_nodes(&snapshot.to_node().unwrap());

    let lines: Vec<_> = nodes.iter().map(|n| n.bounds()).map(|b| (b.x(), b.y(), b.width(), b.height())).collect();
    assert_eq!(lines, (0..7).map(|i| (i as f32 * 100.0, 0.0, 1.0, 50.0)).collect::<Vec<_>>());
    assert!(nodes.iter().all(|n| (n.color().alpha() - 0.15).abs() < 1e-6));

    // RTL lines start at the right edge
    widget.set_direction(gtk::TextDirection::Rtl);
    let snapshot = gtk::Snapshot::new();
    gcal_week_view_common_snapshot_hour_lines(&widget, &snapshot, gtk::Orientation::Horizontal, 700, 50);
    let xs: Vec<f32> = color_nodes(&snapshot.to_node().unwrap()).iter().map(|n| n.bounds().x()).collect();
    assert_eq!(xs, (0..7).map(|i| 700.0 - i as f32 * 100.0).collect::<Vec<_>>());

    // Width that is not a multiple of 7: float division, as in C
    widget.set_direction(gtk::TextDirection::Ltr);
    let snapshot = gtk::Snapshot::new();
    gcal_week_view_common_snapshot_hour_lines(&widget, &snapshot, gtk::Orientation::Horizontal, 100, 50);
    let xs: Vec<f32> = color_nodes(&snapshot.to_node().unwrap()).iter().map(|n| n.bounds().x()).collect();
    assert_eq!(xs[3], ((100.0f32 / 7.0) as f64 * 3.0) as f32);

    // Vertical: 23 hour lines, then 24 half-hour lines at half the alpha
    let snapshot = gtk::Snapshot::new();
    gcal_week_view_common_snapshot_hour_lines(&widget, &snapshot, gtk::Orientation::Vertical, 80, 480);
    let nodes = color_nodes(&snapshot.to_node().unwrap());
    assert_eq!(nodes.len(), 23 + 24);

    for (i, node) in nodes.iter().take(23).enumerate() {
        let bounds = node.bounds();
        let expected = (0.0, 20.0 * (i + 1) as f32 + 0.5, 80.0, 1.0);
        assert_eq!((bounds.x(), bounds.y(), bounds.width(), bounds.height()), expected);
        assert!((node.color().alpha() - 0.15).abs() < 1e-6);
    }
    for (i, node) in nodes.iter().skip(23).enumerate() {
        assert_eq!(node.bounds().y(), 20.0 * i as f32 + 10.5);
        assert!((node.color().alpha() - 0.075).abs() < 1e-6);
    }
}

/*
 * gcal-week-hour-bar.c
 */

#[gtk::test]
fn week_hour_bar_labels() {
    init();

    with_application(|| {
        let hour_bar = glib::Object::new::<GcalWeekHourBar>();

        assert_eq!(hour_bar.css_name(), "weekhourbar");
        assert_eq!(hour_bar.orientation(), gtk::Orientation::Vertical);
        assert!(hour_bar.is_homogeneous());
        assert_eq!(hour_bar.spacing(), 1);

        let labels: Vec<gtk::Label> = children(&hour_bar).into_iter().map(|c| c.downcast().unwrap()).collect();
        assert_eq!(labels.len(), 24);

        // The context never starts up, so it keeps the 24h default
        let texts: Vec<String> = labels.iter().map(|l| l.label().to_string()).collect();
        assert_eq!(texts, (0..24).map(|i| format!("{i:02}:00")).collect::<Vec<_>>());

        for label in &labels {
            assert!(label.has_css_class("dimmed"));
            assert!(label.vexpands());
            assert_eq!(label.yalign(), 0.0);
        }

        measure_and_allocate(&hour_bar, 80, 480);
        assert!(labels.windows(2).all(|pair| bounds(&pair[0], &hour_bar).1 < bounds(&pair[1], &hour_bar).1));
    });
}

#[gtk::test]
#[ignore = "the 12h format is only set from the settings portal, which needs a started application"]
fn week_hour_bar_labels_12h() {
    // Covered by the unit test in week_hour_bar.rs (hour_label).
}

/*
 * gcal-week-header.c
 */

#[gtk::test]
fn week_header_instantiate() {
    init();

    with_application(|| {
        let header = glib::Object::new::<GcalWeekHeader>();

        assert_eq!(header.css_name(), "weekheader");
        assert!(!header.can_expand());
        assert!(!header.expanded());
        assert!(!header.property::<bool>("can-expand"));
        assert!(!header.property::<bool>("expanded"));

        // The selection and drop target widgets come before the template's main box
        let children = children(&header);
        assert_eq!(children.len(), 3);
        assert_eq!(children[0].css_name(), "selection");
        assert_eq!(children[1].css_name(), "droptarget");
        assert!(children[2].has_css_class("week-header"));
        assert!(!children[0].get_visible());
        assert!(!children[1].get_visible());

        // Seven empty boxes on row 0 keep the columns apart
        let grid = header_grid(&header);
        let spacers: Vec<_> = children_of_grid(&grid);
        assert_eq!(spacers, (0..7).map(|i| (i, 0)).collect::<Vec<_>>());

        // Week of Sunday 2026-12-27 (weeks start on Sunday without a started context)
        header.set_date(&local(2026, 12, 30, 12, 0));

        let titles = title_labels(&header);
        assert_eq!(titles.len(), 7);
        let week_start = local(2026, 12, 27, 0, 0);
        for (i, (name, number)) in titles.iter().enumerate() {
            let day = week_start.add_days(i as i32).unwrap();
            assert_eq!(number.label(), day.day_of_month().to_string());
            assert_eq!(name.label(), day.format("%a").unwrap().to_uppercase());
            assert!(name.has_css_class("heading"));
            assert!(number.has_css_class("title-2"));
        }
        assert_eq!(titles[5].1.label(), "1");
        assert_eq!(titles[6].1.label(), "2");

        // Today is highlighted
        let now = glib::DateTime::now_local().unwrap();
        header.set_date(&now);
        let today_column = (now.day_of_week() % 7) as usize;
        for (i, (name, number)) in title_labels(&header).iter().enumerate() {
            assert_eq!(name.has_css_class("accent"), i == today_column);
            assert_eq!(number.has_css_class("accent"), i == today_column);
            assert_eq!(name.has_css_class("dimmed"), i != today_column);
            assert_eq!(number.has_css_class("dimmed"), i != today_column);
        }

        // ... and not in another week
        header.set_date(&now.add_weeks(2).unwrap());
        for (name, number) in title_labels(&header) {
            assert!(!name.has_css_class("accent") && !number.has_css_class("accent"));
            assert!(name.has_css_class("dimmed") && number.has_css_class("dimmed"));
        }

        measure_and_allocate(&header, 700, 200);
    });
}

/// (column, row) of the grid's non-event children.
fn children_of_grid(grid: &gtk::Grid) -> Vec<(i32, i32)> {
    children(grid)
        .into_iter()
        .filter(|c| c.is::<gtk::Box>())
        .map(|c| {
            let (column, row, _, _) = grid.query_child(&c);
            (column, row)
        })
        .collect()
}

#[gtk::test]
fn week_header_events() {
    init();

    with_application(|| {
        let calendar = GcalStubCalendar::new().unwrap();
        let header = glib::Object::new::<GcalWeekHeader>();
        let can_expand_notify = count_notify(&header, "can-expand");
        let expanded_notify = count_notify(&header, "expanded");
        let activated = Rc::new(RefCell::new(Vec::new()));
        let a = activated.clone();
        header.connect_event_activated(move |_, widget| a.borrow_mut().push(widget.clone()));

        // Week of Sunday 2026-12-20
        header.set_date(&local(2026, 12, 23, 12, 0));

        let store = gio::ListStore::new::<GcalEvent>();
        // Starts in the previous week
        store.append(&all_day_event(&calendar, "A", "20261218", "20261222"));
        // Overlaps A and C
        store.append(&all_day_event(&calendar, "D", "20261221", "20261224"));
        store.append(&all_day_event(&calendar, "C", "20261222", "20261223"));
        // Ends in the next week
        store.append(&all_day_event(&calendar, "B", "20261225", "20261229"));
        // Timed, crossing midnight
        store.append(&timed_event(&calendar, "T", &local(2026, 12, 23, 22, 0), &local(2026, 12, 24, 2, 0)));
        // Timed single-day events are filtered out
        store.append(&timed_event(&calendar, "S", &local(2026, 12, 22, 10, 0), &local(2026, 12, 22, 11, 0)));

        header.set_model(Some(store.upcast_ref()));

        // Multiday events take a new widget per column where their row changes, then
        // check_mergeable_events() joins neighbours on the same row
        assert_eq!(
            layout(&header),
            vec![
                s("A", 0, 1, 2, true),
                s("B", 5, 1, 2, true),
                s("C", 2, 2, 1, true),
                s("D", 1, 2, 1, true),
                s("D", 2, 1, 2, true),
                s("T", 3, 2, 1, true),
                s("T", 4, 1, 1, true),
            ]
        );
        assert!(overflow_labels(&header).is_empty());
        assert!(!header.can_expand());

        // Widgets cut at the week edges get slanted edges
        let a_widget = &event_widgets_of(&header, "A")[0];
        assert!(a_widget.has_css_class("slanted-start"));
        let b_widget = &event_widgets_of(&header, "B")[0];
        assert!(b_widget.has_css_class("slanted-end"));
        assert_eq!(b_widget.date_end(), local(2026, 12, 27, 0, 0));

        let d_uid = store.item(1).and_downcast::<GcalEvent>().unwrap().uid();
        let d_widgets = header.children_by_uuid(GcalRecurrenceModType::ThisOnly, &d_uid);
        assert_eq!(d_widgets.len(), 2);
        assert!(d_widgets.iter().all(|w| w.event().unwrap().summary() == "D"));

        // Activating an event widget emits "event-activated"
        a_widget.emit_by_name::<()>("activate", &[]);
        assert_eq!(activated.borrow().as_slice(), &[a_widget.clone()]);

        // Allocation follows the columns (700px, 100px each)
        measure_and_allocate(&header, 700, 300);
        let grid = header_grid(&header);
        for (summary, column, _, span, _) in layout(&header) {
            for widget in event_widgets_of(&header, &summary) {
                let (c, _, w, _) = grid.query_child(&widget);
                if c != column || w != span {
                    continue;
                }
                let bounds = widget.compute_bounds(&grid).unwrap();
                assert!((bounds.x() - column as f32 * 100.0).abs() < 10.0, "{summary} at {}", bounds.x());
                assert!((bounds.width() - span as f32 * 100.0).abs() < 20.0, "{summary} is {}", bounds.width());
            }
        }

        // A fourth event on Thursday overflows
        store.append(&all_day_event(&calendar, "E", "20261224", "20261225"));
        store.append(&all_day_event(&calendar, "F", "20261224", "20261225"));
        assert!(overflow_labels(&header).is_empty());
        store.append(&all_day_event(&calendar, "G", "20261224", "20261225"));

        let collapsed = vec![
            s("A", 0, 1, 2, true),
            s("B", 5, 1, 2, true),
            s("C", 2, 2, 1, true),
            s("D", 1, 2, 1, true),
            s("D", 2, 1, 2, true),
            s("E", 4, 2, 1, true),
            s("F", 4, 3, 1, false),
            s("G", 4, 4, 1, false),
            s("T", 3, 2, 1, true),
            s("T", 4, 1, 1, true),
        ];
        assert_eq!(layout(&header), collapsed);
        assert_eq!(overflow_labels(&header), vec![(4, 3, "Other 2 events".to_owned())]);
        assert!(header.can_expand());
        assert_eq!(can_expand_notify.get(), 1);

        // Expanding shows every event and drops the label
        header.set_expanded(true);
        assert!(header.expanded());
        assert_eq!(expanded_notify.get(), 1);
        assert!(overflow_labels(&header).is_empty());
        assert!(layout(&header).iter().all(|(_, _, _, _, visible)| *visible));
        assert!(header.can_expand());
        let scrolled_window = descendants::<gtk::ScrolledWindow>(&header).remove(0);
        assert_eq!(scrolled_window.vscrollbar_policy(), gtk::PolicyType::Automatic);
        assert_eq!(scrolled_window.max_content_height(), 0);
        measure_and_allocate(&header, 700, 300);

        header.set_expanded(true);
        assert_eq!(expanded_notify.get(), 1);

        // Collapsing restores the overflow
        header.set_property("expanded", false);
        assert!(!header.expanded());
        assert_eq!(expanded_notify.get(), 2);
        assert_eq!(layout(&header), collapsed);
        assert_eq!(overflow_labels(&header), vec![(4, 3, "Other 2 events".to_owned())]);
        assert_eq!(scrolled_window.vscrollbar_policy(), gtk::PolicyType::Never);
        assert_eq!(scrolled_window.max_content_height(), -1);
        measure_and_allocate(&header, 700, 300);

        // Removing G drops the label and shows F again
        store.remove(8);
        assert_eq!(store.n_items(), 8);
        assert!(overflow_labels(&header).is_empty());
        assert!(!header.can_expand());
        assert_eq!(can_expand_notify.get(), 2);
        assert!(event_widgets_of(&header, "G").is_empty());
        assert!(event_widgets_of(&header, "F")[0].get_visible());

        // Removing D moves C and T up, and T's two widgets merge
        store.remove(1);
        assert_eq!(
            layout(&header),
            vec![
                s("A", 0, 1, 2, true),
                s("B", 5, 1, 2, true),
                s("C", 2, 1, 1, true),
                s("E", 4, 2, 1, true),
                s("F", 4, 3, 1, true),
                s("T", 3, 1, 2, true),
            ]
        );
        let t_widget = &event_widgets_of(&header, "T")[0];
        assert_eq!(t_widget.date_end(), local(2026, 12, 24, 2, 0));

        // Reclaimed widgets no longer emit "event-activated" on the header
        let d_widget = d_widgets[0].clone();
        assert!(d_widget.parent().is_none());
        activated.borrow_mut().clear();
        d_widget.emit_by_name::<()>("activate", &[]);
        assert!(activated.borrow().is_empty());

        header.set_model(None);
        assert!(layout(&header).is_empty());
        measure_and_allocate(&header, 700, 300);
    });
}

#[gtk::test]
fn week_header_change_week() {
    init();

    with_application(|| {
        let calendar = GcalStubCalendar::new().unwrap();
        let header = glib::Object::new::<GcalWeekHeader>();

        header.set_date(&local(2026, 12, 23, 12, 0));

        let store = gio::ListStore::new::<GcalEvent>();
        store.append(&all_day_event(&calendar, "B", "20261225", "20261229"));
        header.set_model(Some(store.upcast_ref()));
        assert_eq!(layout(&header), vec![s("B", 5, 1, 2, true)]);

        // Same week: nothing moves
        header.set_date(&local(2026, 12, 21, 9, 0));
        assert_eq!(layout(&header), vec![s("B", 5, 1, 2, true)]);

        // The next week (Sunday 2026-12-27) shows the rest of B at its start
        header.set_date(&local(2026, 12, 30, 12, 0));
        assert_eq!(layout(&header), vec![s("B", 0, 1, 2, true)]);
        let b_widget = &event_widgets_of(&header, "B")[0];
        assert!(b_widget.has_css_class("slanted-start"));
        assert_eq!(b_widget.date_start(), local(2026, 12, 27, 0, 0));
        assert_eq!(title_labels(&header)[0].1.label(), "27");

        // redraw() lays the events out again
        header.redraw();
        assert_eq!(layout(&header), vec![s("B", 0, 1, 2, true)]);
    });
}

#[gtk::test]
fn week_header_day_changed() {
    init();

    with_application(|| {
        let header = glib::Object::new::<GcalWeekHeader>();
        let now = glib::DateTime::now_local().unwrap();
        header.set_date(&now);

        let today_column = (now.day_of_week() % 7) as usize;
        let (name, number) = title_labels(&header).remove(today_column);
        assert!(name.has_css_class("accent"));

        // Titles left from the previous day
        name.remove_css_class("accent");
        number.set_label("");

        gcal_default_application().context().clock().emit_by_name::<()>("day-changed", &[]);
        assert!(name.has_css_class("accent"));
        assert_eq!(number.label(), now.day_of_month().to_string());
    });
}

#[gtk::test]
fn week_header_drop_target() {
    init();

    with_application(|| {
        let header = glib::Object::new::<GcalWeekHeader>();
        let dnd_widget = children(&header)[1].clone();
        let drop_target = header_drop_target(&header);
        assert_eq!(drop_target.actions(), gdk::DragAction::COPY);
        assert_eq!(drop_target.types().as_slice(), &[GcalEventWidget::static_type()]);

        measure_and_allocate(&header, 700, 120);

        let action = drop_target.emit_by_name::<gdk::DragAction>("enter", &[&250.0f64, &10.0f64]);
        assert_eq!(action, gdk::DragAction::COPY);
        assert!(dnd_widget.get_visible());

        let action = drop_target.emit_by_name::<gdk::DragAction>("motion", &[&450.0f64, &10.0f64]);
        assert_eq!(action, gdk::DragAction::COPY);
        measure_and_allocate(&header, 700, 120);
        assert_eq!(bounds(&dnd_widget, &header), (400, -6, 100, header.height() + 6));

        drop_target.emit_by_name::<()>("leave", &[]);
        assert!(!dnd_widget.get_visible());

        // RTL: the highlight still follows the pointer (the drop swaps the column)
        header.set_direction(gtk::TextDirection::Rtl);
        drop_target.emit_by_name::<gdk::DragAction>("motion", &[&650.0f64, &10.0f64]);
        measure_and_allocate(&header, 700, 120);
        assert_eq!(bounds(&dnd_widget, &header).0, 600);
        drop_target.emit_by_name::<()>("leave", &[]);
        header.set_direction(gtk::TextDirection::Ltr);

        // Only event widgets are accepted; an event without a calendar is not saved
        let text = glib::BoxedValue("text".to_value());
        let dropped = drop_target.emit_by_name::<bool>("drop", &[&text, &50.0f64, &10.0f64]);
        assert!(!dropped);

        let component = eds::ECalComponent::new_from_string(
            "BEGIN:VEVENT\nUID:x\nSUMMARY:x\nDTSTAMP:20261201T000000Z\n\
             DTSTART;VALUE=DATE:20261222\nDTEND;VALUE=DATE:20261223\nEND:VEVENT\n",
        )
        .unwrap();
        let event = GcalEvent::new(None, &component).unwrap();
        let event_widget = GcalEventWidget::new(&event);
        let value = glib::BoxedValue(event_widget.to_value());
        let dropped = drop_target.emit_by_name::<bool>("drop", &[&value, &350.0f64, &10.0f64]);
        assert!(dropped);
        // The original event is untouched; the copy goes to the manager
        assert_eq!(event.date_start().day_of_month(), 22);
    });
}

/*
 * gcal-week-view.c
 */

#[gtk::test]
fn week_view_instantiate() {
    init();

    with_application(|| {
        let settings = gcal_default_application().context().settings();
        settings.reset("week-view-zoom-level");

        let view = glib::Object::new::<GcalWeekView>();
        assert_eq!(view.css_name(), "calendar-view");
        assert!(view.has_css_class("week-view"));
        assert_eq!(view.time_direction(), gtk::Orientation::Horizontal);

        let header = descendants::<GcalWeekHeader>(&view).remove(0);
        let hour_bar = descendants::<GcalWeekHourBar>(&view);
        assert_eq!(hour_bar.len(), 1);

        // Date navigation
        let date = view.date();
        let now = glib::DateTime::now_local().unwrap();
        assert!(now.difference(&date).as_seconds() < 60);
        assert_eq!(view.property::<Option<glib::DateTime>>("active-date"), Some(date.clone()));
        assert_eq!(view.next_date(), date.add_weeks(1).unwrap());
        assert_eq!(view.previous_date(), date.add_weeks(-1).unwrap());

        let range = view.range();
        let week_start = gcal_date_time_get_start_of_week(&date);
        assert_eq!(range.start(), week_start);
        assert_eq!(range.end(), week_start.add_weeks(1).unwrap());

        // Zoom: content height is HEIGHT_DEFAULT (2927) times the zoom level
        let content = descendants::<gtk::Box>(&view)
            .into_iter()
            .find(|b| b.has_css_class("week-main-content"))
            .unwrap();
        assert_eq!(content.size_request(), (-1, 2927));

        measure_and_allocate(&view, 900, 700);

        view.zoom_in();
        assert_eq!(content.size_request(), (-1, 3219));
        assert!((settings.double("week-view-zoom-level") - 1.1).abs() < 1e-9);

        view.zoom_out();
        assert_eq!(content.size_request(), (-1, 2927));
        assert!((settings.double("week-view-zoom-level") - 1.0).abs() < 1e-9);

        // A saved zoom level is restored by new views
        settings.set_double("week-view-zoom-level", 0.5).unwrap();
        let other = glib::Object::new::<GcalWeekView>();
        let other_content = descendants::<gtk::Box>(&other)
            .into_iter()
            .find(|b| b.has_css_class("week-main-content"))
            .unwrap();
        assert_eq!(other_content.size_request(), (-1, 1463));
        settings.reset("week-view-zoom-level");

        // The expander button follows the header
        let button = descendants::<gtk::ToggleButton>(&view).remove(0);
        assert!(button.has_css_class("week-header-expander"));
        assert!(!button.get_visible());
        assert!(!button.is_active());
        assert_eq!(button.tooltip_text().as_deref(), Some("Show Additional Events"));

        button.set_active(true);
        assert!(header.expanded());
        assert_eq!(button.tooltip_text().as_deref(), Some("Hide Additional Events"));

        header.set_expanded(false);
        assert!(!button.is_active());
        assert_eq!(button.tooltip_text().as_deref(), Some("Show Additional Events"));

        // The header's "event-activated" reaches the view
        let activated = Rc::new(Cell::new(0));
        let a = activated.clone();
        view.connect_event_activated(move |_, _| a.set(a.get() + 1));
        let component = eds::ECalComponent::new_from_string(
            "BEGIN:VEVENT\nUID:x\nSUMMARY:x\nDTSTAMP:20261201T000000Z\n\
             DTSTART;VALUE=DATE:20261222\nDTEND;VALUE=DATE:20261223\nEND:VEVENT\n",
        )
        .unwrap();
        let event_widget = GcalEventWidget::new(&GcalEvent::new(None, &component).unwrap());
        header.emit_by_name::<()>("event-activated", &[&event_widget]);
        assert_eq!(activated.get(), 1);
    });
}

#[gtk::test]
fn week_view_header_selection_creates_event() {
    init();

    with_application(|| {
        let view = glib::Object::new::<GcalWeekView>();
        let header = descendants::<GcalWeekHeader>(&view).remove(0);
        let selection = children(&header)[0].clone();
        let (click, motion) = header_controllers(&header);

        let created: Rc<RefCell<Vec<(GcalRange, f64, f64)>>> = Rc::default();
        let c = created.clone();
        view.connect_create_event(move |_, range, x, y| c.borrow_mut().push((range.clone(), x, y)));

        measure_and_allocate(&view, 900, 700);

        let width = descendants::<gtk::ScrolledWindow>(&header).remove(0).width();
        assert!(width > 0);
        let column_width = (width as f32 / 7.0) as f64;

        assert_eq!(motion.propagation_phase(), gtk::PropagationPhase::None);

        click.emit_by_name::<()>("pressed", &[&1i32, &(column_width * 1.5), &10.0f64]);
        assert!(selection.get_visible());
        assert_eq!(motion.propagation_phase(), gtk::PropagationPhase::Bubble);

        motion.emit_by_name::<()>("motion", &[&(column_width * 2.5), &10.0f64]);
        measure_and_allocate(&view, 900, 700);
        let (x, _, width, _) = bounds(&selection, &header);
        assert_eq!(x, (column_width * 1.0) as i32);
        assert_eq!(width, (2.0 * column_width) as i32 + 1);

        // Dragging backwards from column 3 to column 1
        click.emit_by_name::<()>("released", &[&1i32, &(column_width * 3.5), &10.0f64]);
        assert_eq!(motion.propagation_phase(), gtk::PropagationPhase::None);

        let week_start = gcal_date_time_get_start_of_week(&view.date());
        {
            let created = created.borrow();
            assert_eq!(created.len(), 1);
            let (range, _x, y) = &created[0];
            assert_eq!(range.start(), week_start.add_days(1).unwrap());
            assert_eq!(range.end(), week_start.add_days(4).unwrap());
            assert_eq!(*y, header.height() as f64);
        }

        header.clear_marks();
        assert!(!selection.get_visible());

        // RTL: the left edge is the last day, the next column the day before it
        header.set_direction(gtk::TextDirection::Rtl);
        click.emit_by_name::<()>("pressed", &[&1i32, &0.0f64, &10.0f64]);
        click.emit_by_name::<()>("released", &[&1i32, &(column_width * 1.5), &10.0f64]);
        {
            let created = created.borrow();
            assert_eq!(created.len(), 2);
            let (range, _, _) = &created[1];
            assert_eq!(range.start(), week_start.add_days(5).unwrap());
            assert_eq!(range.end(), week_start.add_days(7).unwrap());
        }
        header.clear_marks();
    });
}

#[gtk::test]
fn week_view_controllers() {
    init();

    with_application(|| {
        let settings = gcal_default_application().context().settings();
        settings.reset("week-view-zoom-level");

        let view = glib::Object::new::<GcalWeekView>();
        let scrolled_window = descendants::<gtk::ScrolledWindow>(&view)
            .into_iter()
            .find(|sw| sw.child().is_some_and(|child| child.is::<gtk::Viewport>()) && sw.vexpands())
            .unwrap();
        let content = descendants::<gtk::Box>(&view)
            .into_iter()
            .find(|b| b.has_css_class("week-main-content"))
            .unwrap();

        // The template's controllers, not the scrolled window's own ones
        let list = scrolled_window.observe_controllers();
        let controllers: Vec<gtk::EventController> =
            (0..list.n_items()).map(|i| list.item(i).and_downcast().unwrap()).collect();
        let scroll = controllers
            .iter()
            .filter_map(|c| c.clone().downcast::<gtk::EventControllerScroll>().ok())
            .find(|c| c.flags() == gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::KINETIC)
            .unwrap();
        let motion = controllers
            .iter()
            .filter_map(|c| c.clone().downcast::<gtk::EventControllerMotion>().ok())
            .find(|c| c.propagation_phase() == gtk::PropagationPhase::Capture)
            .unwrap();
        let zoom = controllers.iter().find_map(|c| c.clone().downcast::<gtk::GestureZoom>().ok()).unwrap();

        measure_and_allocate(&view, 900, 700);

        motion.emit_by_name::<()>("enter", &[&10.0f64, &100.0f64]);
        motion.emit_by_name::<()>("motion", &[&10.0f64, &120.0f64]);

        // Without Ctrl, scrolling does not zoom
        scroll.emit_by_name::<()>("scroll-begin", &[]);
        assert!(!scroll.emit_by_name::<bool>("scroll", &[&0.0f64, &-1.0f64]));
        scroll.emit_by_name::<()>("scroll-end", &[]);
        assert_eq!(content.size_request(), (-1, 2927));

        // "end" saves the zoom level. "begin" and "scale-changed" are not emitted: on an idle
        // gesture GTK's begin handler and gtk_gesture_get_bounding_box_center() (called by both
        // callbacks, as in C) read a missing last event, a GDK critical. The begin callback has
        // the same arguments as the end one.
        settings.set_double("week-view-zoom-level", 2.0).unwrap();
        zoom.emit_by_name::<()>("end", &[&None::<gdk::EventSequence>]);
        assert!((settings.double("week-view-zoom-level") - 1.0).abs() < 1e-9);

        motion.emit_by_name::<()>("leave", &[]);
        settings.reset("week-view-zoom-level");
    });
}

#[gtk::test]
fn week_view_set_date() {
    init();

    with_application(|| {
        let view = glib::Object::new::<GcalWeekView>();
        let range_changed = Rc::new(Cell::new(0));
        let r = range_changed.clone();
        view.connect_range_changed(move |_| r.set(r.get() + 1));

        let date = view.date();
        view.set_date(&date.add_days(1).unwrap());
        view.set_date(&date.add_weeks(1).unwrap());
        assert_eq!(view.date(), date.add_weeks(1).unwrap());
        assert!(range_changed.get() >= 1);

        view.clear_marks();
        assert!(view.children_by_uuid(GcalRecurrenceModType::ThisOnly, "none").is_empty());
    });
}

// gcal-week-header.c
//
// Copyright (C) 2016-2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
//                    Vamsi Krishna Gollapudi <pandu.sonu@yahoo.com>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::sync::OnceLock;

use glib::subclass::Signal;
use glib::translate::{from_glib, from_glib_full, ToGlibPtr};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, graphene, pango};

use crate::core::event::GcalEvent;
use crate::core::range::{GcalRange, GcalRangeType};
use crate::core::recurrence::GcalRecurrenceModType;
use crate::gui::event_widget::GcalEventWidget;
use crate::gui::event_widget_pool::GcalEventWidgetPool;
use crate::gui::views::view::GcalViewExt;
use crate::gui::views::week_view::GcalWeekView;
use crate::gui::views::week_view_common::gcal_week_view_common_snapshot_hour_lines;
use crate::i18n::{c_format, ngettext};
use crate::utils::date_time_utils::{
    gcal_date_time_get_days_in_month, gcal_date_time_get_end_of_week, gcal_date_time_get_start_of_week,
    gcal_date_time_week_equal,
};
use crate::utils::gui_utils::{gcal_create_drop_target_widget, gcal_create_selection_widget};
use crate::utils::utils::{
    gcal_aligned, gcal_default_application, gcal_util_ask_recurrence_modification_type,
    gcal_util_filter_children_by_uid_and_modtype, GCAL_N_WEEKDAYS,
};
use crate::weather::weather_info::GcalWeatherInfo;

const G_LOG_DOMAIN: &str = "GcalWeekHeader";

const N_WEEKDAYS: usize = GCAL_N_WEEKDAYS as usize;

const G_TIME_SPAN_DAY: i64 = 86_400_000_000;
const G_TIME_SPAN_MINUTE: i64 = 60_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MoveDirection {
    Up,
    Down,
}

struct WeekdayHeader {
    day_number_label: gtk::Label,
    weekday_name_label: gtk::Label,
}

/// `width / (float) GCAL_N_WEEKDAYS`: C divides in float precision.
fn cell_width(width: i32) -> f64 {
    (width as f32 / GCAL_N_WEEKDAYS as f32) as f64
}

/// The column under `x`; RTL counts from the right.
fn column_at(x: f64, width: i32, ltr: bool) -> i32 {
    let column_width = cell_width(width);

    (if ltr { x / column_width } else { GCAL_N_WEEKDAYS as f64 - x / column_width }) as i32
}

fn date_month(month: i32) -> glib::DateMonth {
    // SAFETY: from_glib maps every value, out of range ones to __Unknown.
    unsafe { from_glib(month) }
}

/// `g_utf8_strup()`, which has no safe binding (`to_uppercase()` ignores the locale).
fn utf8_strup(s: &str) -> glib::GString {
    // SAFETY: `s` is valid UTF-8; the result is a newly allocated string.
    unsafe { from_glib_full(glib::ffi::g_utf8_strup(s.to_glib_none().0, -1)) }
}

/// `g_set_date_time()`: the value is unchanged when it is the same instant with the same
/// timezone abbreviation (compared by pointer, as GLib does).
fn set_date_time(slot: &RefCell<Option<glib::DateTime>>, new_date_time: &glib::DateTime) -> bool {
    let mut slot = slot.borrow_mut();

    if let Some(old) = slot.as_ref() {
        let old_ptr: *mut glib::ffi::GDateTime = old.to_glib_none().0;
        let new_ptr: *mut glib::ffi::GDateTime = new_date_time.to_glib_none().0;

        // SAFETY: both pointers are valid GDateTimes borrowed for this call.
        let unchanged = old_ptr == new_ptr
            || (old == new_date_time
                && unsafe {
                    glib::ffi::g_date_time_get_timezone_abbreviation(old_ptr)
                        == glib::ffi::g_date_time_get_timezone_abbreviation(new_ptr)
                });

        if unchanged {
            return false;
        }
    }

    *slot = Some(new_date_time.clone());
    true
}

/// `g_date_time_new_utc()` at 00:00 of the day of `dt`.
fn utc_midnight(dt: &glib::DateTime) -> glib::DateTime {
    glib::DateTime::from_utc(dt.year(), dt.month(), dt.day_of_month(), 0, 0, 0.0).expect("a valid date")
}

fn add_days(dt: &glib::DateTime, days: i32) -> glib::DateTime {
    dt.add_days(days).expect("date in the GDateTime range")
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/views/gcal-week-header.ui")]
    pub struct GcalWeekHeader {
        #[template_child]
        pub(super) grid: TemplateChild<gtk::Grid>,
        #[template_child]
        pub(super) scrolledwindow: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub(super) motion_controller: TemplateChild<gtk::EventControllerMotion>,
        #[template_child]
        pub(super) weekdays_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) main_box: TemplateChild<gtk::Widget>,

        pub(super) events_model: OnceCell<gtk::FilterListModel>,
        pub(super) event_array: RefCell<Vec<GcalEvent>>,

        pub(super) event_widget_pool: OnceCell<GcalEventWidgetPool>,

        // Stores the events as they come from the week-view
        // The list will later be iterated after the active date is changed
        // and the events will be placed
        pub(super) events: RefCell<[Vec<GcalEvent>; N_WEEKDAYS]>,
        pub(super) overflow_label: RefCell<[Option<gtk::Label>; N_WEEKDAYS]>,
        pub(super) weekday_header: RefCell<Vec<WeekdayHeader>>,

        // Used for checking if the header is in collapsed state or expand state
        // false is collapse state true is expand state
        pub(super) can_expand: Cell<bool>,
        pub(super) expanded: Cell<bool>,

        pub(super) active_date: RefCell<Option<glib::DateTime>>,

        pub(super) selection_start: Cell<i32>,
        pub(super) selection_end: Cell<i32>,
        pub(super) selection_widget: RefCell<Option<gtk::Widget>>,

        pub(super) dnd_cell: Cell<i32>,
        pub(super) dnd_widget: RefCell<Option<gtk::Widget>>,

        // Nullable weather infos for each day, starting with the first day of the week. C
        // also keeps an icon per day, which is never set.
        pub(super) weather_infos: RefCell<[Option<GcalWeatherInfo>; N_WEEKDAYS]>,

        // "activate" handlers of the event widgets, disconnected when they go back to the pool
        pub(super) activate_handlers: RefCell<HashMap<GcalEventWidget, Vec<glib::SignalHandlerId>>>,

        // g_signal_connect_object() on the clock and the weather service
        pub(super) context_handlers: RefCell<Vec<(glib::WeakRef<glib::Object>, glib::SignalHandlerId)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalWeekHeader {
        const NAME: &'static str = "GcalWeekHeader";
        type Type = super::GcalWeekHeader;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();

            klass.set_css_name("weekheader");
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalWeekHeader {
        /*
         * Auxiliary methods
         */

        #[template_callback]
        fn on_button_pressed(
            _click_gesture: &gtk::GestureClick,
            _n_press: i32,
            x: f64,
            _y: f64,
            header: &super::GcalWeekHeader,
        ) {
            let imp = header.imp();

            let ltr = header.direction() != gtk::TextDirection::Rtl;
            let width = imp.scrolledwindow.width();
            let column = column_at(x, width, ltr);

            imp.selection_start.set(column);
            imp.selection_end.set(column);

            imp.selection_widget().set_visible(true);

            imp.motion_controller.set_propagation_phase(gtk::PropagationPhase::Bubble);
        }

        #[template_callback]
        fn on_motion_notify(
            _motion_event: &gtk::EventControllerMotion,
            x: f64,
            _y: f64,
            header: &super::GcalWeekHeader,
        ) {
            let imp = header.imp();

            let ltr = header.direction() != gtk::TextDirection::Rtl;
            let width = imp.scrolledwindow.width();
            let column = column_at(x, width, ltr);

            imp.selection_end.set(column);

            header.queue_allocate();
        }

        #[template_callback]
        fn on_button_released(
            _click_gesture: &gtk::GestureClick,
            _n_press: i32,
            x: f64,
            _y: f64,
            header: &super::GcalWeekHeader,
        ) {
            let imp = header.imp();

            let ltr = header.direction() != gtk::TextDirection::Rtl;
            let width = imp.scrolledwindow.width();
            let column_width = cell_width(width);
            let column = column_at(x, width, ltr);

            imp.selection_end.set(column);
            header.queue_allocate();

            // Fake the week view's event so we can control the X and Y values
            let weekview = header
                .ancestor(GcalWeekView::static_type())
                .and_downcast::<GcalWeekView>()
                .expect("GcalWeekHeader is inside a GcalWeekView");

            let mut start = imp.selection_start.get();
            let mut end = imp.selection_end.get();

            if start > end {
                std::mem::swap(&mut start, &mut end);
            }

            let week_start = gcal_date_time_get_start_of_week(&imp.active_date());
            let selection_start = add_days(&week_start, start);
            let selection_end = if end == start { selection_start.clone() } else { add_days(&week_start, end + 1) };

            let local_x = if ltr {
                column_width * (column as f64 + 0.5)
            } else {
                width as f64 - column_width * (column as f64 + 0.5)
            };

            let out = header
                .compute_point(&weekview, &graphene::Point::new(local_x as f32, header.height() as f32))
                .expect("the week view is an ancestor");

            let range = GcalRange::new(&selection_start, &selection_end, GcalRangeType::DateOnly)
                .expect("the selection starts before it ends");
            weekview.create_event(&range, out.x() as f64, out.y() as f64);

            imp.motion_controller.set_propagation_phase(gtk::PropagationPhase::None);
        }

        // Bound in C but not used by the template
        #[template_callback]
        fn on_expand_action_activated(&self) {
            if self.expanded.get() {
                self.header_collapse();
            } else {
                self.header_expand();
            }
        }
    }

    impl GcalWeekHeader {
        pub(super) fn active_date(&self) -> glib::DateTime {
            self.active_date.borrow().clone().expect("GcalWeekHeader has an active date")
        }

        pub(super) fn selection_widget(&self) -> gtk::Widget {
            self.selection_widget.borrow().clone().expect("not disposed")
        }

        fn pool(&self) -> &GcalEventWidgetPool {
            self.event_widget_pool.get().expect("constructed")
        }

        pub(super) fn events_model(&self) -> &gtk::FilterListModel {
            self.events_model.get().expect("constructed")
        }

        fn grid_child(&self, widget: &impl IsA<gtk::Widget>) -> gtk::GridLayoutChild {
            self.grid
                .layout_manager()
                .expect("GtkGrid has a layout manager")
                .layout_child(widget)
                .downcast()
                .expect("a GtkGridLayoutChild")
        }

        /* WeatherInfoDay methods */

        fn add_weather_infos(&self, weather_infos: &[GcalWeatherInfo]) -> i32 {
            let week_start_dt = gcal_date_time_get_start_of_week(&self.active_date());
            let week_start = glib::Date::from_dmy(
                week_start_dt.day_of_month() as u8,
                date_month(week_start_dt.month()),
                week_start_dt.year() as u16,
            )
            .expect("a valid date");

            let mut consumed = 0;

            for gwi in weather_infos {
                let gwi_date = gwi.date();

                let day_diff = week_start.days_between(&gwi_date);
                if day_diff >= 0 && (day_diff as usize) < N_WEEKDAYS {
                    self.weather_infos.borrow_mut()[day_diff as usize] = Some(gwi.clone());
                    consumed += 1;
                }
            }

            if consumed > 0 {
                self.obj().queue_draw();
            }

            consumed
        }

        fn clear_weather_infos(&self) {
            *self.weather_infos.borrow_mut() = Default::default();

            self.obj().queue_draw();
        }

        pub(super) fn update_weather_infos(&self) {
            let context = gcal_default_application().context();

            self.clear_weather_infos();

            let service = context.weather_service();

            let weather_infos = service.weather_infos();
            self.add_weather_infos(&weather_infos);
        }

        /* Event activation methods */

        fn set_up_event_widget(&self, widget: &GcalEventWidget) {
            let weak = self.obj().downgrade();
            let handler = widget.connect_activate(move |widget| {
                if let Some(obj) = weak.upgrade() {
                    obj.emit_by_name::<()>("event-activated", &[widget]);
                }
            });

            self.activate_handlers.borrow_mut().entry(widget.clone()).or_default().push(handler);
        }

        fn destroy_event_widget(&self, widget: &GcalEventWidget) {
            let handlers = self.activate_handlers.borrow_mut().remove(widget);
            for handler in handlers.into_iter().flatten() {
                widget.disconnect(handler);
            }
            self.grid.remove(widget);

            self.pool().reclaim(widget);
        }

        fn get_today_column(&self) -> i32 {
            let today = glib::DateTime::now_local().expect("current local time");
            let week_start = gcal_date_time_get_start_of_week(&self.active_date());
            let days_diff = (today.difference(&week_start).as_microseconds() / G_TIME_SPAN_DAY) as i32;

            // Today is out of range
            if today < week_start || days_diff > GCAL_N_WEEKDAYS {
                return -1;
            }

            days_diff
        }

        fn add_event_to_weekday(&self, event: &GcalEvent, weekday: i32) -> i32 {
            let mut events = self.events.borrow_mut();
            let day_events = &mut events[weekday as usize];

            day_events.push(event.clone());
            day_events.sort_by(|event1, event2| {
                // Multiday events should come before single day events
                if event1.is_multiday() != event2.is_multiday() {
                    return (event2.is_multiday() as i32 - event1.is_multiday() as i32).cmp(&0);
                }

                // Compare with respect to start day
                event1.compare(event2).cmp(&0)
            });

            day_events.iter().position(|e| e == event).expect("the event was just added") as i32
        }

        fn is_event_visible(&self, weekday: i32, position: i32) -> bool {
            if self.expanded.get() {
                return true;
            }

            let show_label = self.events.borrow()[weekday as usize].len() > 3;

            if show_label { position < 2 } else { position < 3 }
        }

        /* Grid management */

        fn update_overflow(&self) {
            let mut show_expand = false;

            for i in 0..N_WEEKDAYS {
                let n_events = self.events.borrow()[i].len() as i32;
                let show_label = n_events > 3;
                let label = self.overflow_label.borrow()[i].clone();

                show_expand = show_expand || show_label;

                if show_label && !self.expanded.get() {
                    let text = c_format(
                        &ngettext("Other event", "Other %d events", (n_events - 2) as u32),
                        &[&(n_events - 2)],
                    );

                    // TODO: use a button and show an overflow popover
                    let label = match label {
                        Some(label) => label,
                        None => {
                            let label = gtk::Label::new(Some(""));
                            self.grid.attach(&label, i as i32, 3, 1, 1);

                            self.overflow_label.borrow_mut()[i] = Some(label.clone());
                            label
                        }
                    };

                    label.set_label(&text);
                    label.set_ellipsize(pango::EllipsizeMode::End);
                } else if let Some(label) = label {
                    self.grid.remove(&label);
                    self.overflow_label.borrow_mut()[i] = None;
                }
            }

            if self.can_expand.get() != show_expand {
                self.can_expand.set(show_expand);
                self.obj().notify("can-expand");
            }
        }

        fn merge_events(&self, event: &GcalEventWidget, to_be_removed: &GcalEventWidget) {
            // Set up the new end date of the merged event
            let end_date = to_be_removed.date_end();
            event.set_date_end(&end_date);

            // Retrieve the current sizes
            let deleted_width = self.grid_child(to_be_removed).column_span();

            let layout_child = self.grid_child(event);
            let current_width = layout_child.column_span();

            self.destroy_event_widget(to_be_removed);

            // Update the event's size
            layout_child.set_column_span(current_width + deleted_width);
        }

        pub(super) fn check_mergeable_events(&self) {
            let mut checked_events: [Vec<GcalEvent>; N_WEEKDAYS] = Default::default();

            // We don't need to check the last column
            for weekday in 0..N_WEEKDAYS - 1 {
                let mut index: i32 = 0;

                let day_events = self.events.borrow()[weekday].clone();

                for current_event in &day_events {
                    let mut events_to_merge = 0;

                    if checked_events[weekday].contains(current_event) {
                        index += 1;
                        continue;
                    } else {
                        checked_events[weekday].push(current_event.clone());
                    }

                    // Horizontally check if the next cells have the same event
                    // than the current cell.
                    for j in 1..N_WEEKDAYS - weekday {
                        let next_event = {
                            let events = self.events.borrow();

                            if index as usize >= events[weekday + j].len() {
                                break;
                            }

                            events[weekday + j][index as usize].clone()
                        };

                        if next_event != *current_event {
                            break;
                        }

                        events_to_merge += 1;

                        // Add to the list of checked days so we don't check it more times than necessary
                        checked_events[weekday + j].push(current_event.clone());
                    }

                    // We found events to merge. Lets merge them

                    for j in 0..events_to_merge {
                        let current_widget = self.grid.child_at((weekday + j) as i32, index + 1);
                        let to_be_removed = self.grid.child_at((weekday + j + 1) as i32, index + 1);

                        // We don't want to merge:
                        //  - Overflow labels
                        //  - The same widget
                        //  - Widgets with different visibilities (i.e. broken by overflow
                        let (Some(current_widget), Some(to_be_removed)) = (
                            current_widget.and_downcast::<GcalEventWidget>(),
                            to_be_removed.and_downcast::<GcalEventWidget>(),
                        ) else {
                            continue;
                        };

                        if current_widget == to_be_removed
                            || current_widget.get_visible() != to_be_removed.get_visible()
                        {
                            continue;
                        }

                        self.merge_events(&current_widget, &to_be_removed);

                        current_widget.set_visible(self.is_event_visible((weekday + j) as i32, index));
                    }

                    index += 1;
                }
            }
        }

        fn split_event_widget_at_column(&self, widget: &GcalEventWidget, column: i32) {
            let week_start = gcal_date_time_get_start_of_week(&self.active_date());
            let column_date = add_days(&week_start, column);
            let end_column_date = add_days(&column_date, 1);

            let layout_child = self.grid_child(widget);
            let top_attach = layout_child.row();
            let mut left_attach = layout_child.column();
            let mut old_width = layout_child.column_span();

            let create_before = column > 0 && left_attach < column;
            let create_after =
                column < GCAL_N_WEEKDAYS - 1 && old_width > 1 && left_attach + old_width > column + 1;

            let event = widget.event().expect("event widgets in the grid have an event");

            if create_before {
                let widget_before = self.pool().take_or_create(&event);

                widget_before.set_date_end(&column_date);

                self.set_up_event_widget(&widget_before);

                self.grid.attach(&widget_before, left_attach, top_attach, column - left_attach, 1);

                widget_before.set_visible(self.is_event_visible(left_attach, top_attach - 1));

                let new_width = old_width - column + left_attach;
                old_width = new_width;
                left_attach = column;

                // Update the current event position, size and start date
                layout_child.set_column(left_attach);
                layout_child.set_column_span(new_width);

                widget.set_date_start(&column_date);
                widget.set_visible(self.is_event_visible(left_attach, top_attach - 1));
            }

            // Create a new widget after the current widget
            if create_after {
                let event_end = widget.date_end().to_local().expect("date in the GDateTime range");

                let widget_after = self.pool().take_or_create(&event);

                widget_after.set_date_start(&end_column_date);
                widget_after.set_date_end(&event_end);

                self.set_up_event_widget(&widget_after);

                self.grid.attach(&widget_after, column + 1, top_attach, old_width - 1, 1);

                let new_width = column - left_attach + 1;

                // Only update the current widget's width
                layout_child.set_column_span(new_width);

                widget_after.set_visible(self.is_event_visible(column + 1, top_attach - 1));
            }
        }

        fn move_events_at_column(&self, direction: MoveDirection, column: i32, start_at: i32) {
            // First, lets find the widgets at this column. Widgets attached while splitting
            // are visited too, as in C.
            let mut child = self.grid.first_child();
            while let Some(c) = child {
                // Get the widget's current position...
                let layout_child = self.grid_child(&c);
                let mut top_attach = layout_child.row();
                let left_attach = layout_child.column();
                let width = layout_child.column_span();

                let event_widget = c.downcast_ref::<GcalEventWidget>();

                if left_attach != column || start_at > top_attach - 1 || event_widget.is_none() {
                    child = c.next_sibling();
                    continue;
                }

                // If this is a multiday event, break it
                if width > 1 {
                    self.split_event_widget_at_column(event_widget.unwrap(), column);
                }

                top_attach += if direction == MoveDirection::Down { 1 } else { -1 };

                // And move it to position + 1
                layout_child.set_row(top_attach);

                c.set_visible(self.is_event_visible(left_attach, top_attach - 1));

                child = c.next_sibling();
            }
        }

        fn apply_overflow_at_weekday(&self, weekday: i32) {
            // If we don't need overflow, or we already applied the overflow,
            // we don't need to do anything els.
            if self.expanded.get()
                || self.overflow_label.borrow()[weekday as usize].is_some()
                || self.events.borrow()[weekday as usize].len() < 4
            {
                return;
            }

            let Some(child) = self.grid.child_at(weekday, 3) else {
                return;
            };

            // C passes any child as an event widget; only event widgets can be at row 3 here
            let child = child.downcast::<GcalEventWidget>().expect("an event widget");

            self.split_event_widget_at_column(&child, weekday);
            child.set_visible(false);
        }

        fn add_event_to_grid(&self, event: &GcalEvent, start: i32, end: i32) {
            // Add at least at the first weekday
            let position = self.add_event_to_weekday(event, start);

            self.move_events_at_column(MoveDirection::Down, start, position);

            // Add the event to the grid
            let mut widget = self.pool().take_or_create(event);
            self.set_up_event_widget(&widget);

            self.grid.attach(&widget, start, position + 1, 1, 1);

            // Set up event visibility
            let mut is_visible = self.is_event_visible(start, position);

            widget.set_visible(is_visible);

            // Eventually apply the overflow rules
            self.apply_overflow_at_weekday(start);

            // Single-day events are the simplest case, and the code above is enough to deal with them
            if !event.is_multiday() {
                return;
            }

            let active_date = self.active_date();
            let week_start = gcal_date_time_get_start_of_week(&active_date);
            let week_end = gcal_date_time_get_end_of_week(&active_date);

            widget.set_date_start(&week_start);
            widget.set_date_end(&week_end);

            // In addition to moving the current column's events below, multiday
            // events must also move the events from ~all~ the columns it spans
            // below
            for i in start + 1..=end {
                // Add the event to that day
                let new_position = self.add_event_to_weekday(event, i);

                let was_visible = is_visible;
                is_visible = self.is_event_visible(i, new_position);

                self.move_events_at_column(MoveDirection::Down, i, new_position);

                // Add the event to the grid
                if new_position == position && was_visible == is_visible {
                    self.grid_child(&widget).set_column_span(i - start + 1);
                } else {
                    let cloned_widget_start_dt = add_days(&week_start, i);

                    let cloned_widget = self.pool().take_or_create(event);
                    self.set_up_event_widget(&cloned_widget);

                    self.grid.attach(&cloned_widget, i, new_position + 1, 1, 1);

                    widget.set_date_end(&cloned_widget_start_dt);
                    cloned_widget.set_date_start(&cloned_widget_start_dt);

                    // From now on, let's modify this widget
                    widget = cloned_widget;

                    widget.set_visible(is_visible);
                }

                // Eventually apply the overflow rules
                self.apply_overflow_at_weekday(i);

                // Update the widget's end date
                widget.set_date_end(&week_end);
            }
        }

        fn add_event(&self, event: &GcalEvent) {
            let all_day = event.all_day();
            let active_date = self.active_date();
            let mut week_start = gcal_date_time_get_start_of_week(&active_date);
            let mut week_end = gcal_date_time_get_end_of_week(&active_date);

            // Retrieve the real start and end dates
            let (event_start, event_end) = if all_day {
                // Switch the week start and end by the UTC variants, in
                // order to correctly compare all-day events.
                week_start = utc_midnight(&week_start);
                week_end = utc_midnight(&week_end);

                (event.date_start(), event.date_end())
            } else {
                (
                    event.date_start().to_local().expect("date in the GDateTime range"),
                    event.date_end().to_local().expect("date in the GDateTime range"),
                )
            };

            // C's floor() is applied to an integer division, which truncates
            // Start position
            let start = if event_start >= week_start {
                (event_start.difference(&week_start).as_microseconds() / G_TIME_SPAN_DAY) as i32
            } else {
                0
            };

            // End position
            let end = if event_end < week_end {
                (event_end.difference(&week_start).as_microseconds() / G_TIME_SPAN_DAY) as i32 - all_day as i32
            } else {
                GCAL_N_WEEKDAYS - 1
            };

            // Sanity checks
            if start > end || start > GCAL_N_WEEKDAYS - 1 || end < 0 {
                glib::g_warning!(G_LOG_DOMAIN, "Error adding event '{}' to the week header", event.summary());
                return;
            }

            // Add the event widget to the grid
            self.add_event_to_grid(event, start, end);

            // Check if we eventually can merge events
            self.check_mergeable_events();

            // And also update the overflow labels
            self.update_overflow();
        }

        fn remove_event(&self, event: &GcalEvent) {
            let mut child = self.grid.first_child();
            while let Some(c) = child {
                let next = c.next_sibling();

                if let Some(child_widget) = c.downcast_ref::<GcalEventWidget>() {
                    if child_widget.event().as_ref() == Some(event) {
                        self.destroy_event_widget(child_widget);
                    }
                }

                child = next;
            }

            // Remove from the weekday's GList
            for weekday in 0..N_WEEKDAYS {
                let event_position = self.events.borrow()[weekday].iter().position(|e| e == event);

                let Some(event_position) = event_position else {
                    continue;
                };

                // Remove from the current weekday
                self.events.borrow_mut()[weekday].remove(event_position);

                // Move remaining events up
                self.move_events_at_column(MoveDirection::Up, weekday as i32, event_position as i32);
            }

            // Check if we eventually can merge events
            self.check_mergeable_events();

            // And also update the overflow labels
            self.update_overflow();
        }

        pub(super) fn update_unchanged_events(&self, new_date: &glib::DateTime) {
            // C collects them in a GHashTable, whose iteration order is unspecified; this
            // uses the order they are found in
            let mut events_to_update: Vec<GcalEvent> = Vec::new();

            let new_week_start = gcal_date_time_get_start_of_week(new_date);
            let new_week_end = gcal_date_time_get_end_of_week(new_date);

            let utc_week_start = utc_midnight(&new_week_start);
            let utc_week_end = add_days(&utc_week_start, GCAL_N_WEEKDAYS);

            let events = self.events.borrow().clone();

            for day_events in &events {
                for event in day_events {
                    // When the event is all day, we must be careful to compare its dates
                    // against the UTC variants of the week start and end dates.
                    let (event_start, event_end, week_start, week_end) = if event.all_day() {
                        (event.date_start(), event.date_end(), &utc_week_start, &utc_week_end)
                    } else {
                        (
                            event.date_start().to_local().expect("date in the GDateTime range"),
                            event.date_end().to_local().expect("date in the GDateTime range"),
                            &new_week_start,
                            &new_week_end,
                        )
                    };

                    // Check if the event must be updated. If we're going to the future, updatable events
                    // are events that started somewhere in the past, and are still present. If we're
                    // going to the past, updatable events are events that started
                    if event_start < *week_end && event_end > *week_start && !events_to_update.contains(event) {
                        events_to_update.push(event.clone());
                    }
                }
            }

            for event in &events_to_update {
                self.remove_event(event);
                self.add_event(event);
            }
        }

        /* Header */

        pub(super) fn update_title(&self) {
            let week_start = gcal_date_time_get_start_of_week(&self.active_date());
            let today_column = self.get_today_column();

            for (i, header) in self.weekday_header.borrow().iter().enumerate() {
                let day = add_days(&week_start, i as i32);
                let mut n_day = day.day_of_month();

                let days_in_month = gcal_date_time_get_days_in_month(&week_start) as i32;
                if n_day > days_in_month {
                    n_day -= days_in_month;
                }

                if i as i32 == today_column {
                    header.weekday_name_label.add_css_class("accent");
                    header.day_number_label.add_css_class("accent");
                    header.weekday_name_label.remove_css_class("dimmed");
                    header.day_number_label.remove_css_class("dimmed");
                } else {
                    header.weekday_name_label.remove_css_class("accent");
                    header.day_number_label.remove_css_class("accent");
                    header.weekday_name_label.add_css_class("dimmed");
                    header.day_number_label.add_css_class("dimmed");
                }

                let weekday_date = format!("{}", n_day);
                header.day_number_label.set_label(&weekday_date);

                let weekday = day.format("%a").expect("a valid format");
                let weekday_abv = utf8_strup(&weekday);
                header.weekday_name_label.set_label(&weekday_abv);
            }
        }

        pub(super) fn header_collapse(&self) {
            self.expanded.set(false);

            self.scrolledwindow.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Never);
            self.scrolledwindow.set_max_content_height(-1);

            // Children attached by apply_overflow_at_weekday() are visited too, as in C
            let mut child = self.grid.first_child();
            while let Some(c) = child {
                let layout_child = self.grid_child(&c);
                let left_attach = layout_child.column();
                let top_attach = layout_child.row();

                c.set_visible(self.is_event_visible(left_attach, top_attach - 1));

                self.apply_overflow_at_weekday(left_attach);

                child = c.next_sibling();
            }

            self.update_overflow();
        }

        pub(super) fn header_expand(&self) {
            let obj = self.obj();
            let week_view = obj.ancestor(GcalWeekView::static_type());

            self.expanded.set(true);

            self.scrolledwindow.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);

            // TODO: animate this transition
            // Outside a week view C passes NULL to gtk_widget_get_height() (a critical, 0)
            let week_view_height = week_view.map_or(0, |week_view| week_view.height());
            self.scrolledwindow.set_max_content_height(week_view_height / 2);

            let mut child = self.grid.first_child();
            while let Some(c) = child {
                let next = c.next_sibling();

                // Remove any remaining labels
                if c.is::<gtk::Label>() {
                    let column = self.grid_child(&c).column();

                    self.overflow_label.borrow_mut()[column as usize] = None;
                    self.grid.remove(&c);
                } else {
                    c.set_visible(true);
                }

                child = next;
            }

            // Merge events that were broken because of the overflow label
            self.check_mergeable_events();
        }

        fn get_dnd_cell(&self, x: i32, _y: i32) -> i32 {
            let column_width = cell_width(self.obj().width());

            (x as f64 / column_width) as i32
        }

        fn move_event_to_cell(&self, event: &GcalEvent, mut cell: i32, mod_type: GcalRecurrenceModType) {
            let context = gcal_default_application().context();

            // RTL languages swap the drop cell column
            if self.obj().direction() == gtk::TextDirection::Rtl {
                cell = GCAL_N_WEEKDAYS - 1 - cell;
            }

            // C would dereference NULL when the copy fails
            let Some(changed_event) = event.new_from_event() else {
                return;
            };
            let start_date = changed_event.date_start();
            let end_date = changed_event.date_end();
            let week_start = gcal_date_time_get_start_of_week(&self.active_date());

            let tmp_dt = if !changed_event.all_day() {
                // The only case where we don't touch the timezone is for
                // timed, multiday events.
                glib::DateTime::new(
                    &start_date.timezone(),
                    week_start.year(),
                    week_start.month(),
                    week_start.day_of_month(),
                    start_date.hour(),
                    start_date.minute(),
                    0.0,
                )
                .expect("a valid date")
            } else {
                utc_midnight(&week_start)
            };
            let dnd_date = add_days(&tmp_dt, cell);

            // End date
            let difference = end_date.difference(&start_date).as_microseconds() / G_TIME_SPAN_MINUTE;

            let new_end = dnd_date.add_minutes(difference as i32).expect("date in the GDateTime range");
            changed_event.set_date_end(&new_end);

            // Set the start date ~after~ the end date, so we can compare
            // the event's start and end dates above
            changed_event.set_date_start(&dnd_date);

            // Commit the changes
            context.manager().update_event(&changed_event, mod_type);
        }

        fn on_drop_target_drop_cb(&self, value: &glib::Value, x: f64, y: f64) -> bool {
            let Ok(event_widget) = value.get::<GcalEventWidget>() else {
                return false;
            };

            let cell = self.get_dnd_cell(x as i32, y as i32);
            let event = event_widget.event().expect("a dragged event widget has an event");

            if event.has_recurrence() {
                let weak = self.obj().downgrade();

                gcal_util_ask_recurrence_modification_type(&*self.obj(), &event, false, move |event, mod_type| {
                    let Some(obj) = weak.upgrade() else {
                        return;
                    };

                    if mod_type != GcalRecurrenceModType::None {
                        obj.imp().move_event_to_cell(event, cell, mod_type);
                    }
                });
            } else {
                self.move_event_to_cell(&event, cell, GcalRecurrenceModType::ThisOnly);
            }

            true
        }

        fn on_drop_target_enter_cb(&self, x: f64, y: f64) -> gdk::DragAction {
            self.dnd_cell.set(self.get_dnd_cell(x as i32, y as i32));
            self.dnd_widget().set_visible(self.dnd_cell.get() != -1);

            if self.dnd_cell.get() != -1 { gdk::DragAction::COPY } else { gdk::DragAction::empty() }
        }

        fn on_drop_target_leave_cb(&self) {
            self.dnd_cell.set(-1);
            self.dnd_widget().set_visible(false);
        }

        fn on_drop_target_motion_cb(&self, x: f64, y: f64) -> gdk::DragAction {
            self.dnd_cell.set(self.get_dnd_cell(x as i32, y as i32));
            self.dnd_widget().set_visible(self.dnd_cell.get() != -1);
            self.obj().queue_allocate();

            if self.dnd_cell.get() != -1 { gdk::DragAction::COPY } else { gdk::DragAction::empty() }
        }

        fn dnd_widget(&self) -> gtk::Widget {
            self.dnd_widget.borrow().clone().expect("not disposed")
        }

        fn events_changed_cb(&self, model: &gio::ListModel, position: u32, removed: u32, added: u32) {
            let mut added_events = Vec::with_capacity(added as usize);

            for i in 0..removed {
                let event = self.event_array.borrow()[(position + i) as usize].clone();

                self.remove_event(&event);
            }

            for i in 0..added {
                let event = model.item(position + i).and_downcast::<GcalEvent>().expect("a GcalEvent");

                added_events.push(event.clone());
                self.add_event(&event);
            }

            let start = position as usize;
            self.event_array.borrow_mut().splice(start..start + removed as usize, added_events);
        }

        fn add_context_handler(&self, object: &impl IsA<glib::Object>, handler: glib::SignalHandlerId) {
            self.context_handlers.borrow_mut().push((object.upcast_ref::<glib::Object>().downgrade(), handler));
        }
    }

    impl ObjectImpl for GcalWeekHeader {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecBoolean::builder("can-expand").read_only().build(),
                    glib::ParamSpecBoolean::builder("expanded").build(),
                ]
            })
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![Signal::builder("event-activated")
                    .run_first()
                    .param_types([GcalEventWidget::static_type()])
                    .build()]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "can-expand" => self.can_expand.get().to_value(),
                "expanded" => self.expanded.get().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "expanded" => self.obj().set_expanded(value.get().unwrap()),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let context = gcal_default_application().context();

            let _ = self.event_widget_pool.set(GcalEventWidgetPool::new());

            self.active_date.replace(Some(glib::DateTime::now_local().expect("current local time")));

            let filter = gtk::CustomFilter::new(|item| {
                let event = item.downcast_ref::<GcalEvent>().expect("a GcalEvent");

                event.all_day() || event.is_multiday()
            });

            let events_model = gtk::FilterListModel::new(None::<gio::ListModel>, Some(filter));

            let weak = obj.downgrade();
            events_model.connect_items_changed(move |model, position, removed, added| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().events_changed_cb(model.upcast_ref(), position, removed, added);
                }
            });
            let _ = self.events_model.set(events_model);

            self.expanded.set(false);

            self.selection_start.set(-1);
            self.selection_end.set(-1);
            let selection_widget = gcal_create_selection_widget();
            selection_widget.set_visible(false);

            self.dnd_cell.set(-1);
            let dnd_widget = gcal_create_drop_target_widget();
            dnd_widget.set_visible(false);

            // C parents both before gtk_widget_init_template(), so they come before main_box
            dnd_widget.insert_before(&*obj, obj.first_child().as_ref());
            selection_widget.insert_before(&*obj, Some(&dnd_widget));

            self.selection_widget.replace(Some(selection_widget));
            self.dnd_widget.replace(Some(dnd_widget));

            for i in 0..GCAL_N_WEEKDAYS {
                let gtkbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
                gtkbox.set_margin_start(6);

                let weekday_name_label = gtk::Label::new(Some(""));
                weekday_name_label.set_hexpand(true);
                weekday_name_label.add_css_class("heading");
                weekday_name_label.add_css_class("dimmed");
                weekday_name_label.set_xalign(0.0);
                gtkbox.append(&weekday_name_label);

                let day_number_label = gtk::Label::new(Some(""));
                day_number_label.set_hexpand(true);
                day_number_label.add_css_class("title-2");
                day_number_label.add_css_class("dimmed");
                day_number_label.set_xalign(0.0);
                gtkbox.append(&day_number_label);

                self.weekdays_box.append(&gtkbox);

                self.weekday_header.borrow_mut().push(WeekdayHeader { day_number_label, weekday_name_label });

                // Add GCAL_N_WEEKDAYS empty widget to the grid to ensure proper spacing
                self.grid.attach(&gtk::Box::new(gtk::Orientation::Vertical, 0), i, 0, 1, 1);
            }

            let drop_target = gtk::DropTarget::new(GcalEventWidget::static_type(), gdk::DragAction::COPY);

            let weak = obj.downgrade();
            drop_target.connect_drop(move |_, value, x, y| {
                weak.upgrade().is_some_and(|obj| obj.imp().on_drop_target_drop_cb(value, x, y))
            });
            let weak = obj.downgrade();
            drop_target.connect_enter(move |_, x, y| {
                weak.upgrade().map_or(gdk::DragAction::empty(), |obj| obj.imp().on_drop_target_enter_cb(x, y))
            });
            let weak = obj.downgrade();
            drop_target.connect_leave(move |_| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().on_drop_target_leave_cb();
                }
            });
            let weak = obj.downgrade();
            drop_target.connect_motion(move |_, x, y| {
                weak.upgrade().map_or(gdk::DragAction::empty(), |obj| obj.imp().on_drop_target_motion_cb(x, y))
            });
            obj.add_controller(drop_target);

            let clock = context.clock();
            let weak = obj.downgrade();
            let handler = clock.connect_day_changed(move |_| {
                if let Some(obj) = weak.upgrade() {
                    obj.queue_draw();
                }
            });
            self.add_context_handler(&clock, handler);

            let weather_service = context.weather_service();
            let weak = obj.downgrade();
            let handler = weather_service.connect_weather_changed(move |_| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().update_weather_infos();
                }
            });
            self.add_context_handler(&weather_service, handler);

            self.update_title();
            self.update_weather_infos();
        }

        fn dispose(&self) {
            if let Some(dnd_widget) = self.dnd_widget.take() {
                dnd_widget.unparent();
            }
            if let Some(selection_widget) = self.selection_widget.take() {
                selection_widget.unparent();
            }

            for (object, handler) in self.context_handlers.take() {
                if let Some(object) = object.upgrade() {
                    object.disconnect(handler);
                }
            }

            self.dispose_template();
        }
    }

    impl WidgetImpl for GcalWeekHeader {
        /* Drawing area content and size */

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            self.main_box.measure(orientation, for_size)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let widget = self.obj();

            self.main_box.allocate(width, height, baseline, None);

            let ltr = widget.direction() != gtk::TextDirection::Rtl;
            let cell_width = cell_width(width);

            let selection_widget = self.selection_widget();
            if selection_widget.should_layout() {
                assert!(self.selection_start.get() != -1);
                assert!(self.selection_end.get() != -1);

                let mut start = self.selection_start.get();
                let mut end = self.selection_end.get();

                if start > end {
                    std::mem::swap(&mut start, &mut end);
                }

                let selection_width = ((end - start + 1) as f64 * cell_width) as i32;
                let selection_x = if ltr {
                    (start as f64 * cell_width) as i32
                } else {
                    (width as f64 - (start as f64 * cell_width + selection_width as f64)) as i32
                };

                selection_widget.size_allocate(
                    &gtk::Allocation::new(
                        gcal_aligned(selection_x as f64) as i32,
                        -6,
                        gcal_aligned((selection_width + 1) as f64) as i32,
                        height + 6,
                    ),
                    baseline,
                );
            }

            let dnd_widget = self.dnd_widget();
            if dnd_widget.should_layout() {
                dnd_widget.size_allocate(
                    &gtk::Allocation::new(
                        (self.dnd_cell.get() as f64 * cell_width) as i32,
                        -6,
                        cell_width as i32,
                        height + 6,
                    ),
                    baseline,
                );
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            // Fonts and colour selection
            let widget = self.obj();
            let ltr = widget.direction() != gtk::TextDirection::Rtl;

            let width = widget.width();
            let height = widget.height();
            let x = gcal_aligned(if ltr { 0.0 } else { width as f64 }) as i32;

            snapshot.save();
            snapshot.translate(&graphene::Point::new(x as f32, 0.0));
            gcal_week_view_common_snapshot_hour_lines(&*widget, snapshot, gtk::Orientation::Horizontal, width, height);
            snapshot.restore();

            widget.snapshot_child(&self.selection_widget(), snapshot);
            widget.snapshot_child(&self.dnd_widget(), snapshot);
            widget.snapshot_child(&*self.main_box, snapshot);
        }
    }
}

glib::wrapper! {
    pub struct GcalWeekHeader(ObjectSubclass<imp::GcalWeekHeader>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalWeekHeader {
    pub fn set_model(&self, model: Option<&gio::ListModel>) {
        self.imp().events_model().set_model(model);
    }

    pub fn children_by_uuid(&self, mod_: GcalRecurrenceModType, uuid: &str) -> Vec<GcalEventWidget> {
        gcal_util_filter_children_by_uid_and_modtype(&*self.imp().grid, mod_, uuid)
    }

    pub fn clear_marks(&self) {
        let imp = self.imp();

        imp.selection_start.set(-1);
        imp.selection_end.set(-1);
        imp.selection_widget().set_visible(false);
    }

    pub fn set_date(&self, date: &glib::DateTime) {
        let imp = self.imp();

        if gcal_date_time_week_equal(&imp.active_date(), date) {
            set_date_time(&imp.active_date, date);
            return;
        }

        if !set_date_time(&imp.active_date, date) {
            return;
        }

        imp.update_title();
        self.queue_draw();

        imp.update_unchanged_events(&imp.active_date());

        imp.update_weather_infos();
    }

    pub fn can_expand(&self) -> bool {
        self.imp().can_expand.get()
    }

    pub fn expanded(&self) -> bool {
        self.imp().expanded.get()
    }

    pub fn set_expanded(&self, expanded: bool) {
        let imp = self.imp();

        if imp.expanded.get() == expanded {
            return;
        }

        if expanded {
            imp.header_expand();
        } else {
            imp.header_collapse();
        }

        self.notify("expanded");
    }

    /// Triggers a redraw of the week header after changing the start day of week.
    pub fn redraw(&self) {
        let imp = self.imp();

        imp.update_title();
        self.queue_draw();

        imp.update_unchanged_events(&imp.active_date());
        imp.update_weather_infos();
    }

    pub fn connect_event_activated<F: Fn(&Self, &GcalEventWidget) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("event-activated", false, move |args| {
            let obj = args[0].get::<GcalWeekHeader>().unwrap();
            let event_widget = args[1].get::<GcalEventWidget>().unwrap();
            f(&obj, &event_widget);
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns() {
        // 700px: 100px per column
        assert_eq!(cell_width(700), 100.0);
        assert_eq!(column_at(0.0, 700, true), 0);
        assert_eq!(column_at(99.9, 700, true), 0);
        assert_eq!(column_at(100.0, 700, true), 1);
        assert_eq!(column_at(650.0, 700, true), 6);

        // RTL counts from the right; x = 0 gives 7, as in C
        assert_eq!(column_at(650.0, 700, false), 0);
        assert_eq!(column_at(50.0, 700, false), 6);
        assert_eq!(column_at(0.0, 700, false), 7);

        // float precision, as in C
        assert_eq!(cell_width(100), (100.0f32 / 7.0f32) as f64);
    }

    #[test]
    fn strup() {
        assert_eq!(utf8_strup("pirmd."), "PIRMD.");
        assert_eq!(utf8_strup("Mon"), "MON");
    }
}

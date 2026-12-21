// gcal-month-view.c
//
// Copyright 2023 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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
//
// SPDX-License-Identifier: GPL-3.0-or-later

// C logs only through the tracing macros, which the port drops, so there is no G_LOG_DOMAIN.

use std::cell::{Cell, OnceCell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;

use adw::prelude::*;
use glib::translate::{from_glib_full, ToGlibPtr};
use gtk::subclass::prelude::*;
use gtk::{gdk, graphene};

use crate::core::event::GcalEvent;
use crate::core::range::{GcalRange, GcalRangeType};
use crate::core::recurrence::GcalRecurrenceModType;
use crate::core::timeline_subscriber::{GcalTimelineSubscriber, GcalTimelineSubscriberExt, GcalTimelineSubscriberImpl};
use crate::gui::event_widget::GcalEventWidget;
use crate::gui::event_widget_pool::GcalEventWidgetPool;
use crate::gui::views::month_cell::GcalMonthCell;
use crate::gui::views::month_popover::GcalMonthPopover;
use crate::gui::views::month_view_row::GcalMonthViewRow;
use crate::gui::views::view::{GcalView, GcalViewExt, GcalViewImpl};
use crate::utils::date_time_utils::{
    gcal_date_time_compare_date, gcal_date_time_get_start_of_week, gcal_date_time_week_equal,
};
use crate::utils::gui_utils::gcal_create_drop_target_widget;
use crate::utils::utils::{
    gcal_default_application, gcal_nth_weekday, gcal_util_ask_recurrence_modification_type, gcal_util_get_weekday,
    GCAL_N_WEEKDAYS,
};

const N_PAGES: u32 = 3;
const CELL_ACTIVATED_OFFSET: f64 = 18.0;

// N_PAGES must be an odd number
const _: () = assert!(N_PAGES % 2 != 0);

/// `g_utf8_strup()`, which has no safe binding (`to_uppercase()` ignores the locale).
fn utf8_strup(s: &str) -> glib::GString {
    // SAFETY: g_utf8_strup returns a newly allocated string.
    unsafe { from_glib_full(glib::ffi::g_utf8_strup(s.to_glib_none().0, -1)) }
}

/// The C `CLAMP` macro: tests the upper bound first and never fails, unlike `f64::clamp`.
fn c_clamp(x: f64, low: f64, high: f64) -> f64 {
    if x > high {
        high
    } else if x < low {
        low
    } else {
        x
    }
}

/// The C `MAX` macro.
fn c_max(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

/// Where the overflow popover goes for a cell at `cell`, in a view of `width` x `height`.
fn overflow_popover_allocation(
    cell: &gtk::Allocation,
    popover_min_width: i32,
    popover_nat_width: i32,
    popover_height: i32,
    header_height: i32,
    width: i32,
    height: i32,
) -> gtk::Allocation {
    let popover_width = c_clamp(
        popover_nat_width as f64,
        c_max(popover_min_width as f64, cell.width() as f64 * 1.25),
        cell.width() as f64 * 1.5,
    ) as i32;
    let popover_height = c_clamp(popover_height as f64, cell.height() as f64 * 1.5, height as f64) as i32;

    let mut x = c_max(0.0, cell.x() as f64 - (popover_width - cell.width()) as f64 / 2.0) as i32;
    let mut y = c_max(header_height as f64, cell.y() as f64 - (popover_height - cell.height()) as f64 / 2.0) as i32;

    let popover_x2 = x + popover_width;
    if popover_x2 > width {
        x -= popover_x2 - width;
    }

    let popover_y2 = y + popover_height;
    if popover_y2 > height {
        y -= popover_y2 - height;
    }

    gtk::Allocation::new(x, y, popover_width, popover_height)
}

/// The rows to move and the new row offset when `row_offset` passed half a row, or `None`.
fn shuffle_rows(row_offset: f64) -> Option<(i32, f64)> {
    if row_offset.abs() <= 0.5 {
        return None;
    }

    let rows_to_shuffle = row_offset.abs().round() as i32;

    assert!(rows_to_shuffle > 0);

    if row_offset >= 0.0 {
        Some((rows_to_shuffle, row_offset - rows_to_shuffle as f64))
    } else {
        Some((-rows_to_shuffle, row_offset + rows_to_shuffle as f64))
    }
}

/// The row under `grid_y` (pixels below the header), counted from the first visible row.
/// Rows move up by `row_offset` rows while scrolling, showing part of the row before or after
/// the page.
fn visible_row_at(grid_y: f64, row_height: f64, row_offset: f64, rows_per_page: u32) -> i32 {
    let first = if row_offset < 0.0 { -1 } else { 0 };
    let last = rows_per_page as i32 - if row_offset > 0.0 { 0 } else { 1 };

    ((grid_y / row_height + row_offset).floor() as i32).clamp(first, last)
}

fn cell_date(cell: &GcalMonthCell) -> glib::DateTime {
    cell.date().expect("a month cell in a row has a date")
}

fn row_of(widget: &gtk::Widget) -> Option<GcalMonthViewRow> {
    widget.ancestor(GcalMonthViewRow::static_type()).and_downcast()
}

fn child_focus_from_keyval(widget: &impl IsA<gtk::Widget>, keyval: gdk::Key) -> bool {
    match keyval {
        gdk::Key::Up | gdk::Key::KP_Up => widget.child_focus(gtk::DirectionType::Up),
        gdk::Key::Right | gdk::Key::KP_Right => widget.child_focus(gtk::DirectionType::Right),
        gdk::Key::Down | gdk::Key::KP_Down => widget.child_focus(gtk::DirectionType::Down),
        gdk::Key::Left | gdk::Key::KP_Left => widget.child_focus(gtk::DirectionType::Left),
        _ => false,
    }
}

/// C passes the view too, but never uses it.
fn move_event_to_date(event: &GcalEvent, target_date: &glib::DateTime, mod_type: GcalRecurrenceModType) {
    let context = gcal_default_application().context();

    // C carries on with a NULL event here
    let Some(changed_event) = event.new_from_event() else {
        return;
    };
    let start_dt = changed_event.date_start();
    let end_dt = changed_event.date_end();

    let timespan = end_dt.difference(&start_dt);

    let new_start = glib::DateTime::new(
        &start_dt.timezone(),
        target_date.year(),
        target_date.month(),
        target_date.day_of_month(),
        start_dt.hour(),
        start_dt.minute(),
        start_dt.seconds(),
    )
    .expect("a valid start date");

    changed_event.set_date_start(&new_start);

    let new_end = new_start.add(timespan).expect("a valid end date");
    changed_event.set_date_end(&new_end);

    context.manager().update_event(&changed_event, mod_type);
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/views/gcal-month-view.ui")]
    #[properties(wrapper_type = super::GcalMonthView)]
    pub struct GcalMonthView {
        // Set by the "header" child type in the template
        pub(super) header: RefCell<Option<gtk::Widget>>,

        #[template_child]
        pub(super) label_0: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) label_1: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) label_2: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) label_3: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) label_4: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) label_5: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) label_6: TemplateChild<gtk::Label>,

        #[template_child]
        pub(super) motion_controller: TemplateChild<gtk::EventControllerMotion>,

        pub(super) week_rows: RefCell<Vec<GcalMonthViewRow>>,
        pub(super) model: RefCell<Option<gio::ListModel>>,

        pub(super) event_widget_pool: OnceCell<GcalEventWidgetPool>,

        pub(super) rows_per_page: Cell<u32>,

        pub(super) overflow_popover: RefCell<Option<GcalMonthPopover>>,
        pub(super) overflow_row: RefCell<Option<GcalMonthViewRow>>,
        pub(super) overflow_relative_to: RefCell<Option<gtk::Widget>>,

        pub(super) selection_start: RefCell<Option<glib::DateTime>>,
        pub(super) selection_end: RefCell<Option<glib::DateTime>>,

        // Ranges from [0.0, 1.0]
        pub(super) row_offset: Cell<f64>,
        pub(super) row_offset_animation: RefCell<Option<adw::TimedAnimation>>,

        pub(super) kinetic_scroll_animation: RefCell<Option<adw::TimedAnimation>>,
        pub(super) last_velocity: Cell<f64>,

        pub(super) date: RefCell<Option<glib::DateTime>>,

        pub(super) last_focused_widget: glib::WeakRef<gtk::Widget>,

        // GdkModifierType bits
        pub(super) state: Cell<u32>,

        pub(super) dnd_cell: RefCell<Option<GcalMonthCell>>,
        pub(super) dnd_widget: RefCell<Option<gtk::Widget>>,

        // C connects with g_signal_connect_object()
        pub(super) settings_changed_handler: RefCell<Option<(gio::Settings, glib::SignalHandlerId)>>,

        #[property(name = "active-date", get = Self::active_date, set = Self::set_active_date, override_interface = GcalView)]
        active_date: PhantomData<Option<glib::DateTime>>,
        #[property(name = "time-direction", get = Self::time_direction, override_interface = GcalView)]
        time_direction: PhantomData<gtk::Orientation>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalMonthView {
        const NAME: &'static str = "GcalMonthView";
        type Type = super::GcalMonthView;
        type ParentType = gtk::Widget;
        type Interfaces = (GcalTimelineSubscriber, GcalView, gtk::Buildable);

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();

            klass.set_css_name("calendar-view");
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    /*
     * Callbacks
     */

    #[gtk::template_callbacks]
    impl GcalMonthView {
        #[template_callback]
        fn on_click_gesture_pressed_cb(
            _click_gesture: &gtk::GestureClick,
            _n_press: i32,
            x: f64,
            y: f64,
            view: &super::GcalMonthView,
        ) {
            let imp = view.imp();

            // C passes a NULL pick result on to gtk_widget_get_ancestor()
            let Some(widget_at_position) = view.pick(x, y, gtk::PickFlags::DEFAULT) else {
                return;
            };
            let Some(day_cell) = widget_at_position.ancestor(GcalMonthCell::static_type()).and_downcast::<GcalMonthCell>()
            else {
                return;
            };

            let overflow_button = day_cell.overflow_button();
            if widget_at_position == overflow_button || widget_at_position.is_ancestor(&overflow_button) {
                return;
            }

            imp.selection_start.replace(Some(cell_date(&day_cell)));

            imp.motion_controller.set_propagation_phase(gtk::PropagationPhase::Bubble);

            imp.update_selection_range();
        }

        #[template_callback]
        fn on_click_gesture_released_cb(
            _click_gesture: &gtk::GestureClick,
            _n_press: i32,
            x: f64,
            y: f64,
            view: &super::GcalMonthView,
        ) {
            let imp = view.imp();

            imp.motion_controller.set_propagation_phase(gtk::PropagationPhase::None);

            let widget_at_position = view.pick(x, y, gtk::PickFlags::DEFAULT);
            let selection_start = imp.selection_start.borrow().clone();
            let row = widget_at_position.as_ref().and_then(row_of);

            let (Some(selection_start), Some(row)) = (selection_start, row) else {
                view.clear_marks();
                return;
            };

            let cell = row.cell_at_x(x);
            if let Some(root) = view.root() {
                root.set_focus(cell.as_ref());
            }

            let selection_end = imp.selection_end.borrow().clone().unwrap_or_else(|| selection_start.clone());

            // Swap dates if end is before start
            let (selection_start, selection_end) =
                if gcal_date_time_compare_date(Some(&selection_start), Some(&selection_end)) > 0 {
                    (selection_end, selection_start)
                } else {
                    (selection_start, selection_end)
                };

            let selection_end = selection_end.add_days(1).expect("a valid selection end");

            if let Some(selection_range) = GcalRange::new(&selection_start, &selection_end, GcalRangeType::DateOnly) {
                view.create_event(&selection_range, x, y);
            }
        }

        #[template_callback]
        fn on_motion_controller_motion_cb(
            _motion_controller: &gtk::EventControllerMotion,
            x: f64,
            y: f64,
            view: &super::GcalMonthView,
        ) {
            let imp = view.imp();

            let Some(widget_at_position) = view.pick(x, y, gtk::PickFlags::DEFAULT) else {
                return;
            };

            let Some(row) = row_of(&widget_at_position) else {
                return;
            };

            let day_cell = row.cell_at_x(x).expect("a month cell under the pointer");

            imp.selection_end.replace(Some(cell_date(&day_cell)));

            imp.update_selection_range();
        }

        #[template_callback]
        fn on_key_controller_key_pressed_cb(
            _event_controller: &gtk::EventControllerKey,
            keyval: gdk::Key,
            _keycode: u32,
            state: gdk::ModifierType,
            view: &super::GcalMonthView,
        ) -> bool {
            let imp = view.imp();

            let root = view.root();
            let focused_widget = root.as_ref().and_then(|root| root.focus());

            imp.state.set(state.bits());

            let Some(focused_cell) = focused_widget.and_downcast::<GcalMonthCell>() else {
                return false;
            };

            if state.contains(gdk::ModifierType::SHIFT_MASK) {
                if keyval == gdk::Key::Escape {
                    view.clear_marks();
                    return true;
                }

                if !child_focus_from_keyval(view, keyval) {
                    return false;
                }

                let has_selection_start = imp.selection_start.borrow().is_some();
                if !has_selection_start {
                    imp.selection_start.replace(Some(cell_date(&focused_cell)));

                    imp.update_selection_range();
                }

                let focused_cell = root
                    .and_then(|root| root.focus())
                    .and_downcast::<GcalMonthCell>()
                    .expect("a month cell is focused");

                imp.selection_end.replace(Some(cell_date(&focused_cell)));

                imp.update_selection_range();
            }

            false
        }

        #[template_callback]
        fn on_key_controller_key_released_cb(
            _event_controller: &gtk::EventControllerKey,
            keyval: gdk::Key,
            _keycode: u32,
            _state: gdk::ModifierType,
            view: &super::GcalMonthView,
        ) {
            let imp = view.imp();

            let Some(focused_widget) = view.root().and_then(|root| root.focus()) else {
                return;
            };

            if focused_widget.is::<GcalMonthCell>()
                && matches!(keyval, gdk::Key::Shift_L | gdk::Key::Shift_R | gdk::Key::Shift_Lock)
            {
                let has_selection_end = imp.selection_end.borrow().is_some();
                if has_selection_end {
                    focused_widget.activate();
                }
            }
        }

        #[template_callback]
        fn on_scroll_controller_scroll_begin_cb(
            scroll_controller: &gtk::EventControllerScroll,
            view: &super::GcalMonthView,
        ) {
            let imp = view.imp();

            let event = scroll_controller.current_event();
            let one_finger_hold = event.is_some_and(|event| {
                event.event_type() == gdk::EventType::TouchpadHold
                    && event.downcast_ref::<gdk::TouchpadEvent>().is_some_and(|event| event.n_fingers() <= 1)
            });

            if !one_finger_hold {
                view.add_css_class("scrolling");
                imp.cancel_row_offset_animation();
                imp.cancel_deceleration();
            }
        }

        #[template_callback]
        fn on_scroll_controller_scroll_cb(
            scroll_controller: &gtk::EventControllerScroll,
            _dx: f64,
            dy: f64,
            view: &super::GcalMonthView,
        ) -> bool {
            let imp = view.imp();

            let direction = scroll_controller
                .current_event()
                .and_then(|event| event.downcast::<gdk::ScrollEvent>().ok())
                .map(|event| event.direction());

            match direction {
                Some(gdk::ScrollDirection::Smooth) => {
                    imp.cancel_row_offset_animation();
                    imp.cancel_deceleration();
                    imp.offset_and_shuffle_rows_by_pixels(dy);
                    true
                }
                _ => false,
            }
        }

        #[template_callback]
        fn on_discrete_scroll_controller_scroll_cb(
            scroll_controller: &gtk::EventControllerScroll,
            _dx: f64,
            _dy: f64,
            view: &super::GcalMonthView,
        ) -> bool {
            let direction = scroll_controller
                .current_event()
                .and_then(|event| event.downcast::<gdk::ScrollEvent>().ok())
                .map(|event| event.direction());

            let n_rows = match direction {
                Some(gdk::ScrollDirection::Up) => -1,
                Some(gdk::ScrollDirection::Down) => 1,
                _ => return false,
            };

            view.imp().trigger_scroll(n_rows);

            true
        }

        #[template_callback]
        fn on_scroll_controller_scroll_end_cb(
            scroll_controller: &gtk::EventControllerScroll,
            view: &super::GcalMonthView,
        ) {
            if scroll_controller.current_event().is_some() {
                view.imp().snap_to_top_row();
            }
        }

        #[template_callback]
        fn on_scroll_controller_decelerate_cb(
            scroll_controller: &gtk::EventControllerScroll,
            _velocity_x: f64,
            velocity_y: f64,
            view: &super::GcalMonthView,
        ) {
            let imp = view.imp();

            if scroll_controller.current_event().is_none() {
                return;
            }

            // XXX: I don't understand, but this just feels better
            let mut velocity_y = velocity_y / 2.0;

            imp.cancel_row_offset_animation();
            imp.cancel_deceleration();

            let grid_height = imp.grid_height();
            let rows_per_page = imp.rows_per_page.get() as f64;
            if velocity_y.abs() < (grid_height as f64 / rows_per_page / 5.0) {
                imp.snap_to_top_row();
                return;
            }

            let duration = velocity_y.abs() / view.height() as f64;

            let weak = view.downgrade();
            let animation_target = adw::CallbackAnimationTarget::new(move |value| {
                if let Some(view) = weak.upgrade() {
                    view.imp().decelerate_scroll_cb(value);
                }
            });

            // Hijack the velocity so that it always ends in an actual row
            let row_height = grid_height as f64 / rows_per_page;
            velocity_y -= velocity_y % row_height + imp.row_offset.get() * row_height;

            assert!(imp.kinetic_scroll_animation.borrow().is_none());
            let animation = adw::TimedAnimation::new(
                view,
                velocity_y,
                0.0,
                (duration * 1000.0) as u32, // ms
                animation_target,
            );
            imp.kinetic_scroll_animation.replace(Some(animation.clone()));
            imp.last_velocity.set(velocity_y);
            animation.set_easing(adw::Easing::EaseOutExpo);
            animation.set_follow_enable_animations_setting(false);

            let weak = view.downgrade();
            animation.connect_done(move |_| {
                if let Some(view) = weak.upgrade() {
                    view.imp().snap_to_top_row();
                }
            });

            animation.play();
        }
    }

    impl GcalMonthView {
        fn active_date(&self) -> Option<glib::DateTime> {
            self.date.borrow().clone()
        }

        fn set_active_date(&self, date: Option<glib::DateTime>) {
            // C passes NULL on to gcal_view_set_date(), which does not handle it
            if let Some(date) = date {
                self.obj().set_date(&date);
            }
        }

        fn time_direction(&self) -> gtk::Orientation {
            gtk::Orientation::Vertical
        }

        fn current_date(&self) -> glib::DateTime {
            self.date.borrow().clone().expect("GcalMonthView has a date")
        }

        fn header(&self) -> gtk::Widget {
            self.header.borrow().clone().expect("the template has a header")
        }

        fn overflow_popover(&self) -> GcalMonthPopover {
            self.overflow_popover.borrow().clone().expect("GcalMonthView has an overflow popover")
        }

        fn dnd_widget(&self) -> gtk::Widget {
            self.dnd_widget.borrow().clone().expect("GcalMonthView has a drop target widget")
        }

        /// A copy of the week rows, so no borrow is held while calling into them.
        fn rows(&self) -> Vec<GcalMonthViewRow> {
            self.week_rows.borrow().clone()
        }

        fn row_at(&self, index: u32) -> GcalMonthViewRow {
            self.week_rows.borrow()[index as usize].clone()
        }

        fn row_range(row: &GcalMonthViewRow) -> GcalRange {
            row.range().expect("week rows have a range")
        }

        fn control_held(&self) -> bool {
            gdk::ModifierType::from_bits_retain(self.state.get()).contains(gdk::ModifierType::CONTROL_MASK)
        }

        fn weekday_labels(&self) -> [gtk::Label; GCAL_N_WEEKDAYS as usize] {
            [
                self.label_0.get(),
                self.label_1.get(),
                self.label_2.get(),
                self.label_3.get(),
                self.label_4.get(),
                self.label_5.get(),
                self.label_6.get(),
            ]
        }

        fn n_total_rows(&self) -> u32 {
            self.rows_per_page.get() * N_PAGES
        }

        fn first_visible_row_index(&self) -> u32 {
            self.rows_per_page.get() * (N_PAGES - 1) / 2
        }

        fn last_visible_row_index(&self) -> u32 {
            self.first_visible_row_index() + self.rows_per_page.get() - 1
        }

        /*
         * Auxiliary methods
         */

        fn allocate_overflow_popover(&self, width: i32, height: i32, baseline: i32) {
            let obj = self.obj();

            let relative_to = self.overflow_relative_to.borrow().clone().expect("the overflow popover has a cell");

            let header_height = self.header().height();

            let origin = relative_to
                .compute_point(&*obj, &graphene::Point::new(0.0, 0.0))
                .expect("the overflow cell is inside the view");

            let end = relative_to
                .compute_point(
                    &*obj,
                    &graphene::Point::new(relative_to.width() as f32, relative_to.height() as f32),
                )
                .expect("the overflow cell is inside the view");

            let cell_allocation = gtk::Allocation::new(
                origin.x() as i32,
                origin.y() as i32,
                (end.x() - origin.x()) as i32,
                (end.y() - origin.y()) as i32,
            );

            let popover = self.overflow_popover();

            let (popover_min_width, popover_nat_width, _, _) = popover.measure(gtk::Orientation::Horizontal, -1);
            let (_, popover_height, _, _) = popover.measure(gtk::Orientation::Vertical, -1);

            let popover_allocation = overflow_popover_allocation(
                &cell_allocation,
                popover_min_width,
                popover_nat_width,
                popover_height,
                header_height,
                width,
                height,
            );

            popover.size_allocate(&popover_allocation, baseline);
        }

        fn update_weekday_labels(&self) {
            let context = gcal_default_application().context();

            let first_weekday = context.week_start_day() as i32;

            for (i, label) in self.weekday_labels().iter().enumerate() {
                let weekday_name = utf8_strup(&gcal_util_get_weekday((i as i32 + first_weekday) % GCAL_N_WEEKDAYS));

                label.set_label(&weekday_name);
            }
        }

        pub(super) fn cancel_deceleration(&self) {
            let Some(animation) = self.kinetic_scroll_animation.take() else {
                return;
            };

            animation.pause();
        }

        pub(super) fn cancel_row_offset_animation(&self) {
            let Some(animation) = self.row_offset_animation.take() else {
                return;
            };

            animation.pause();
        }

        fn update_active_date(&self) {
            let top_row = self.row_at(self.first_visible_row_index());
            let top_row_range = Self::row_range(&top_row);

            let top_row_date = top_row_range.start();
            let first_weekday = top_row_date.day_of_week();
            let weekday = self.current_date().day_of_week();

            let date = top_row_date
                .add_days(gcal_nth_weekday(weekday, first_weekday))
                .expect("a date in the GDateTime range");

            let obj = self.obj();
            obj.set_date(&date);
            obj.notify("active-date");
        }

        fn maybe_popdown_overflow_popover(&self) {
            let Some(row) = self.overflow_row.borrow().clone() else {
                return;
            };

            let row_index = self.week_rows.borrow().iter().position(|r| *r == row);

            // C asserts here; the row is gone after a zoom in removed it, and C then holds a
            // dangling pointer. The row is no longer on the page, so the popover goes down.
            let on_page = row_index.is_some_and(|row_index| {
                (row_index as f64 / self.rows_per_page.get() as f64).floor() == (N_PAGES as f64 / 2.0).floor()
            });

            if !on_page {
                self.overflow_popover().popdown();
            }
        }

        fn move_bottom_row_to_top(&self) {
            let first_row = self.row_at(0);
            let first_row_range = Self::row_range(&first_row);
            let first_row_range_start = first_row_range.start();

            let new_range = GcalRange::new_take(
                first_row_range_start.add_weeks(-1).expect("a date in the GDateTime range"),
                first_row_range_start,
                GcalRangeType::Default,
            )
            .expect("a week starts before it ends");

            let last_row = self.week_rows.borrow_mut().pop().expect("GcalMonthView has rows");
            last_row.set_range(&new_range);
            self.week_rows.borrow_mut().insert(0, last_row);
        }

        fn move_top_row_to_bottom(&self) {
            let last_row = self.week_rows.borrow().last().cloned().expect("GcalMonthView has rows");
            let last_row_range = Self::row_range(&last_row);
            let last_row_range_end = last_row_range.end();

            let new_range = GcalRange::new_take(
                last_row_range_end.clone(),
                last_row_range_end.add_weeks(1).expect("a date in the GDateTime range"),
                GcalRangeType::Default,
            )
            .expect("a week starts before it ends");

            let first_row = self.week_rows.borrow_mut().remove(0);
            first_row.set_range(&new_range);
            self.week_rows.borrow_mut().push(first_row);
        }

        fn redraw_month_view_rows(&self) {
            let n_weeks_before = (self.rows_per_page.get() * (N_PAGES - 1) / 2) as i32;
            let current_date = self.current_date();

            for (i, row) in self.rows().iter().enumerate() {
                let date = current_date
                    .add_weeks(i as i32 - n_weeks_before)
                    .expect("a date in the GDateTime range");
                let week_start = gcal_date_time_get_start_of_week(&date);
                let week_end = week_start.add_weeks(1).expect("a date in the GDateTime range");
                let range =
                    GcalRange::new_take(week_start, week_end, GcalRangeType::Default).expect("a week starts before it ends");

                row.set_range(&range);
            }
        }

        fn update_week_ranges(&self, new_date: &glib::DateTime) {
            let current_range = GcalTimelineSubscriberImpl::range(self);

            let current_date = self.date.replace(Some(new_date.clone())).expect("GcalMonthView has a date");

            // The current date corresponds to the week of the first visible row.
            let n_weeks_before = self.rows_per_page.get() * (N_PAGES - 1) / 2;

            if current_range.contains_datetime(new_date) {
                let forward = *new_date > current_date;
                let mut row_range = Self::row_range(&self.row_at(n_weeks_before));

                while !row_range.contains_datetime(new_date) {
                    if forward {
                        self.move_top_row_to_bottom();
                    } else {
                        self.move_bottom_row_to_top();
                    }

                    row_range = Self::row_range(&self.row_at(n_weeks_before));
                }
            } else {
                self.redraw_month_view_rows();
            }

            self.maybe_popdown_overflow_popover();
        }

        fn grid_height(&self) -> i32 {
            self.obj().height() - self.header().height()
        }

        fn update_visible_rows(&self) {
            let row_offset = self.row_offset.get();

            let actual_first_visible_row =
                (self.first_visible_row_index() as i64 - if row_offset < 0.0 { 1 } else { 0 }).max(0);
            let actual_last_visible_row = (self.last_visible_row_index() as i64 + if row_offset > 0.0 { 1 } else { 0 })
                .min(self.n_total_rows() as i64);

            for (i, row) in self.rows().iter().enumerate() {
                let i = i as i64;

                let child_visible = i >= actual_first_visible_row && i <= actual_last_visible_row;
                let visible = i >= actual_first_visible_row - 1 && i <= actual_last_visible_row + 1;

                row.set_visible(visible);
                row.set_child_visible(child_visible);
            }
        }

        fn offset_and_shuffle_rows(&self, dy: f64) {
            self.row_offset.set(self.row_offset.get() + dy);

            if let Some((rows_to_shuffle, row_offset)) = shuffle_rows(self.row_offset.get()) {
                if rows_to_shuffle > 0 {
                    // Positive offset: move top rows to the bottom
                    for _ in 0..rows_to_shuffle {
                        self.move_top_row_to_bottom();
                    }
                } else {
                    // Negative offset: move bottom rows to the top
                    for _ in 0..-rows_to_shuffle {
                        self.move_bottom_row_to_top();
                    }
                }
                self.row_offset.set(row_offset);

                self.maybe_popdown_overflow_popover();
                self.update_active_date();
            }

            self.update_visible_rows();
            self.obj().queue_allocate();
        }

        pub(super) fn offset_and_shuffle_rows_by_pixels(&self, dy_pixels: f64) {
            let grid_height = self.grid_height();
            let row_height = grid_height as f64 / self.rows_per_page.get() as f64;

            self.offset_and_shuffle_rows(dy_pixels / row_height);
        }

        fn animate_row_offset_cb(&self, value: f64) {
            self.row_offset.set(value);

            self.update_visible_rows();
            self.obj().queue_allocate();
        }

        fn on_row_offset_animation_done(&self) {
            self.obj().remove_css_class("scrolling");
            self.cancel_row_offset_animation();

            self.row_offset.set(0.0);

            self.update_visible_rows();
            self.obj().queue_allocate();
        }

        fn connect_row_offset_animation_done(&self, animation: &adw::TimedAnimation) {
            let weak = self.obj().downgrade();
            animation.connect_done(move |_| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().on_row_offset_animation_done();
                }
            });
        }

        pub(super) fn snap_to_top_row(&self) {
            let obj = self.obj();

            self.update_active_date();

            let weak = obj.downgrade();
            let animation_target = adw::CallbackAnimationTarget::new(move |value| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().animate_row_offset_cb(value);
                }
            });

            self.cancel_row_offset_animation();
            let animation = adw::TimedAnimation::new(
                &*obj,
                self.row_offset.get(),
                0.0,
                200, // ms
                animation_target,
            );
            animation.set_easing(adw::Easing::EaseOutSine);
            self.connect_row_offset_animation_done(&animation);

            self.row_offset_animation.replace(Some(animation.clone()));
            animation.play();
        }

        /// `last_offset` replaces C's "last-offset" data on the animation.
        fn animate_row_scroll_cb(&self, last_offset: &Cell<f64>, value: f64) {
            let dy = value - last_offset.get();

            self.offset_and_shuffle_rows(dy);

            last_offset.set(value);
        }

        fn animate_row_scroll(&self, n_rows: i32) {
            let obj = self.obj();

            assert!(n_rows != 0);

            self.update_active_date();

            let current_animation = self.row_offset_animation.borrow().clone();

            match current_animation {
                None => {
                    let settings = obj.settings();

                    // Fallback property in case "gtk-interface-reduced-motion" does not exist
                    let mut increase_duration = settings.is_gtk_enable_animations();

                    let reduced_motion = settings.gtk_interface_reduced_motion();

                    if reduced_motion == gtk::ReducedMotion::Reduce {
                        increase_duration = false;
                    }

                    let last_offset = Rc::new(Cell::new(self.row_offset.get()));

                    let weak = obj.downgrade();
                    let animation_target = adw::CallbackAnimationTarget::new(move |value| {
                        if let Some(obj) = weak.upgrade() {
                            obj.imp().animate_row_scroll_cb(&last_offset, value);
                        }
                    });

                    let animation = adw::TimedAnimation::new(
                        &*obj,
                        self.row_offset.get(),
                        n_rows as f64,
                        if increase_duration { 500 } else { 200 }, // ms
                        animation_target,
                    );
                    animation.set_easing(adw::Easing::EaseOutQuart);
                    animation.set_follow_enable_animations_setting(false);

                    self.connect_row_offset_animation_done(&animation);

                    self.row_offset_animation.replace(Some(animation.clone()));
                    animation.play();
                }
                Some(animation) => {
                    let target_value = animation.value_to();

                    animation.pause();
                    animation.set_value_to(target_value + n_rows as f64);
                    animation.play();
                }
            }
        }

        pub(super) fn update_selection_range(&self) {
            let selection_start = self.selection_start.borrow().clone();
            let selection_end = self.selection_end.borrow().clone();

            let selection_range = match selection_start {
                Some(selection_start) => {
                    let selection_end = selection_end.unwrap_or_else(|| selection_start.clone());

                    // Swap dates if end is before start
                    let (selection_start, selection_end) =
                        if gcal_date_time_compare_date(Some(&selection_start), Some(&selection_end)) > 0 {
                            (selection_end, selection_start)
                        } else {
                            (selection_start, selection_end)
                        };

                    GcalRange::new(&selection_start, &selection_end, GcalRangeType::DateOnly)
                }
                None => {
                    assert!(selection_end.is_none());
                    None
                }
            };

            for row in self.rows() {
                row.update_selection(selection_range.as_ref());
            }
        }

        pub(super) fn trigger_scroll(&self, n_rows: i32) {
            self.obj().add_css_class("scrolling");

            self.maybe_popdown_overflow_popover();
            self.cancel_row_offset_animation();
            self.cancel_deceleration();

            self.animate_row_scroll(n_rows);
        }

        fn compute_horizontal_axis_of_cell(&self, cell: &gtk::Widget) -> i32 {
            let cell_center = cell.width() / 2;

            let point = cell
                .compute_point(&*self.obj(), &graphene::Point::new(cell_center as f32, 0.0))
                .expect("the cell is inside the view");

            point.x() as i32
        }

        fn focus_month_cell(&self, cell: &gtk::Widget, direction: gtk::DirectionType) -> bool {
            let obj = self.obj();

            // C passes a NULL row on
            let Some(row) = row_of(cell) else {
                return false;
            };

            if row.child_focus(direction) {
                return true;
            }

            let is_rtl = obj.direction() == gtk::TextDirection::Rtl;

            let lateral = match direction {
                gtk::DirectionType::Left => {
                    if is_rtl {
                        gtk::DirectionType::Down
                    } else {
                        gtk::DirectionType::Up
                    }
                }
                gtk::DirectionType::Right => {
                    if is_rtl {
                        gtk::DirectionType::Up
                    } else {
                        gtk::DirectionType::Down
                    }
                }
                _ => {
                    assert!(matches!(direction, gtk::DirectionType::Up | gtk::DirectionType::Down));
                    direction
                }
            };

            let row_index =
                self.week_rows.borrow().iter().position(|r| *r == row).expect("the cell's row is a week row") as i64;

            let new_cell_x = if direction == gtk::DirectionType::Left {
                row.width() - cell.width() / 2
            } else if direction == gtk::DirectionType::Right {
                cell.width() / 2
            } else {
                self.compute_horizontal_axis_of_cell(cell)
            };

            let n_rows: i32 = if lateral == gtk::DirectionType::Up { -1 } else { 1 };

            let new_row_index = row_index + n_rows as i64;

            let first_visible_row_index = self.first_visible_row_index() as i64;
            let last_visible_row_index = self.last_visible_row_index() as i64;

            // C looks up the new row and cell before this check, reading out of bounds when
            // the row is the first one; the lookup has no side effects, so it moved below.
            if row_index < first_visible_row_index || row_index > last_visible_row_index {
                return true;
            }

            let new_row = self.row_at(new_row_index as u32);
            let new_cell = new_row.cell_at_x(new_cell_x as f64);

            if new_row_index < first_visible_row_index || new_row_index > last_visible_row_index {
                self.trigger_scroll(n_rows);
            }

            // C passes a NULL cell to gtk_widget_grab_focus()
            new_cell.is_some_and(|new_cell| new_cell.grab_focus())
        }

        fn first_month_cell_in_row(&self, row: &GcalMonthViewRow) -> Option<GcalMonthCell> {
            let cell = row.cell_at_x(0.0);
            let cell_width = cell.as_ref().map_or(0, |cell| cell.width());

            if self.obj().direction() == gtk::TextDirection::Rtl {
                row.cell_at_x(row.width() as f64 - cell_width as f64 / 2.0)
            } else {
                cell
            }
        }

        fn last_month_cell_in_row(&self, row: &GcalMonthViewRow) -> Option<GcalMonthCell> {
            let cell = row.cell_at_x(0.0);
            let cell_width = cell.as_ref().map_or(0, |cell| cell.width());

            if self.obj().direction() == gtk::TextDirection::Rtl {
                cell
            } else {
                row.cell_at_x(row.width() as f64 - cell_width as f64 / 2.0)
            }
        }

        fn month_cell_at_position(&self, x: f64, y: f64) -> Option<GcalMonthCell> {
            let height = self.obj().height();
            let header_height = self.header().height();

            let grid_y = c_max(0.0, y - header_height as f64);
            let grid_height = (height - header_height) as f64;
            let row_height = grid_height / self.rows_per_page.get() as f64;

            let row_idx = visible_row_at(grid_y, row_height, self.row_offset.get(), self.rows_per_page.get());

            let row_widget = self.row_at((self.first_visible_row_index() as i32 + row_idx) as u32);

            row_widget.cell_at_x(x)
        }

        fn on_drop_target_motion_cb(&self, x: f64, y: f64) -> gdk::DragAction {
            let hovered_cell = self.month_cell_at_position(x, y);

            if *self.dnd_cell.borrow() != hovered_cell {
                self.dnd_cell.replace(hovered_cell);
                self.obj().queue_allocate();
            }

            gdk::DragAction::COPY
        }

        fn on_drop_target_enter_cb(&self, x: f64, y: f64) -> gdk::DragAction {
            self.dnd_widget().set_visible(true);
            self.on_drop_target_motion_cb(x, y);

            gdk::DragAction::COPY
        }

        fn on_drop_target_leave_cb(&self) {
            self.dnd_cell.replace(None);
            self.dnd_widget().set_visible(false);
            self.obj().queue_allocate();
        }

        fn on_drop_target_drop_cb(&self, value: &glib::Value, x: f64, y: f64) -> bool {
            let obj = self.obj();

            let Ok(event_widget) = value.get::<GcalEventWidget>() else {
                return false;
            };

            let event = event_widget.event().expect("a dragged event widget has an event");

            let hovered_cell = self.month_cell_at_position(x, y).expect("a month cell under the drop");

            let target_date = cell_date(&hovered_cell);

            if event.has_recurrence() {
                gcal_util_ask_recurrence_modification_type(&*obj, &event, false, move |event, mod_type| {
                    if mod_type != GcalRecurrenceModType::None {
                        move_event_to_date(event, &target_date, mod_type);
                    }
                });
            } else {
                move_event_to_date(&event, &target_date, GcalRecurrenceModType::ThisOnly);
            }

            self.dnd_cell.replace(None);
            self.dnd_widget().set_visible(false);
            obj.queue_allocate();

            true
        }

        fn on_month_row_cell_activated_cb(&self, cell: &GcalMonthCell) {
            let obj = self.obj();

            let date = cell_date(cell);
            self.selection_end.replace(Some(date.clone()));

            let selection_start = self.selection_start.borrow().clone().unwrap_or_else(|| date.clone());
            let selection_end = date;

            // Swap dates if end is before start
            let (selection_start, selection_end) =
                if gcal_date_time_compare_date(Some(&selection_start), Some(&selection_end)) > 0 {
                    (selection_end, selection_start)
                } else {
                    (selection_start, selection_end)
                };

            let cell_width = cell.width();
            let cell_height = cell.height();

            let selection_end = selection_end.add_days(1).expect("a valid selection end");

            let point = cell
                .compute_point(
                    &*obj,
                    &graphene::Point::new(
                        (cell_width / 2) as f32,
                        (cell_height as f64 - CELL_ACTIVATED_OFFSET) as f32,
                    ),
                )
                .expect("the cell is inside the view");

            if let Some(selection_range) = GcalRange::new(&selection_start, &selection_end, GcalRangeType::DateOnly) {
                obj.create_event(&selection_range, point.x() as f64, point.y() as f64);
            }
        }

        fn decelerate_scroll_cb(&self, value: f64) {
            let dy = self.last_velocity.get() - value;
            self.last_velocity.set(value);

            if value.abs() > (self.grid_height() as f64 / self.rows_per_page.get() as f64 / 5.0) {
                self.offset_and_shuffle_rows_by_pixels(dy);
            } else {
                let animation = self.kinetic_scroll_animation.borrow().clone();
                if let Some(animation) = animation {
                    animation.skip();
                }
            }
        }

        fn on_month_row_show_overflow_cb(&self, row: &GcalMonthViewRow, cell: &GcalMonthCell) {
            let obj = self.obj();

            let popover = self.overflow_popover();

            let focused = obj.root().and_then(|root| root.focus());

            self.last_focused_widget.set(focused.as_ref());

            self.overflow_row.replace(Some(row.clone()));
            self.overflow_relative_to.replace(Some(cell.clone().upcast()));

            popover.set_date(cell.date().as_ref());
            popover.popup();

            // FIXME: here we forcefully disable selection, but I wonder if there's a better
            // way to do it.
            self.motion_controller.set_propagation_phase(gtk::PropagationPhase::None);
            obj.clear_marks();
        }

        fn on_month_popover_closed_cb(&self) {
            self.overflow_row.replace(None);

            if let Some(last_focused_widget) = self.last_focused_widget.upgrade() {
                last_focused_widget.grab_focus();
                self.last_focused_widget.set(None);
            }
        }

        /// A new row connected to the view, as C does in two places.
        fn create_row(&self) -> GcalMonthViewRow {
            let pool = self.event_widget_pool.get().expect("constructed");
            let row = GcalMonthViewRow::new(pool);

            let weak = self.obj().downgrade();
            row.connect_event_activated(move |_, event_widget| {
                if let Some(obj) = weak.upgrade() {
                    obj.event_activated(event_widget);
                }
            });

            let weak = self.obj().downgrade();
            row.connect_cell_activated(move |_, cell| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().on_month_row_cell_activated_cb(cell);
                }
            });

            let weak = self.obj().downgrade();
            row.connect_show_overflow(move |row, cell| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().on_month_row_show_overflow_cb(row, cell);
                }
            });

            row
        }

        fn update_accessible_relations(&self) {
            self.obj().update_relation(&[
                gtk::accessible::Relation::ColCount(GCAL_N_WEEKDAYS),
                gtk::accessible::Relation::RowCount(self.rows_per_page.get() as i32),
            ]);
        }

        fn on_settings_month_view_n_week_rows_changed_cb(&self, settings: &gio::Settings) {
            let obj = self.obj();

            let old_rows_per_page = self.rows_per_page.get();

            self.rows_per_page.set(settings.uint("month-view-n-week-rows"));
            assert!(self.rows_per_page.get() > 1 && self.rows_per_page.get() <= 20);

            if self.rows_per_page.get() > old_rows_per_page {
                let new_rows = self.n_total_rows() as usize - self.week_rows.borrow().len();

                assert!(new_rows > 0);

                let header = self.header();
                let model = self.model.borrow().clone();
                for _ in 0..new_rows {
                    let row = self.create_row();
                    row.set_model(model.as_ref());
                    row.insert_before(&*obj, Some(&header));
                    self.week_rows.borrow_mut().push(row);
                }
            } else {
                // GPtrArray unparents the rows it frees
                let removed = self.week_rows.borrow_mut().split_off(self.n_total_rows() as usize);
                for row in removed {
                    row.unparent();
                }
            }

            self.update_accessible_relations();

            let next_date = self
                .current_date()
                .add_days(GCAL_N_WEEKDAYS * (self.rows_per_page.get() as i32 - old_rows_per_page as i32))
                .expect("a date in the GDateTime range");
            self.date.replace(Some(next_date));

            self.update_weekday_labels();
            self.redraw_month_view_rows();
            self.update_week_ranges(&self.current_date());
            self.update_visible_rows();

            obj.range_changed();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalMonthView {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            let settings = gcal_default_application().context().settings();

            self.rows_per_page.set(settings.uint("month-view-n-week-rows"));
            assert!(self.rows_per_page.get() > 1 && self.rows_per_page.get() <= 20);

            let weak = obj.downgrade();
            let handler = settings.connect_changed(Some("month-view-n-week-rows"), move |settings, _| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().on_settings_month_view_n_week_rows_changed_cb(settings);
                }
            });
            self.settings_changed_handler.replace(Some((settings, handler)));

            self.event_widget_pool.set(GcalEventWidgetPool::new()).expect("constructed once");

            // The template was initialized in instance_init()
            self.update_weekday_labels();

            self.update_accessible_relations();

            for _ in 0..self.n_total_rows() {
                let row = self.create_row();
                row.set_parent(&*obj);
                self.week_rows.borrow_mut().push(row);
            }

            self.header().insert_before(&*obj, None::<&gtk::Widget>);

            // Overflow popover
            let popover = GcalMonthPopover::new();

            let weak = obj.downgrade();
            popover.connect_event_activated(move |_, event_widget| {
                if let Some(obj) = weak.upgrade() {
                    obj.event_activated(event_widget);
                }
            });

            let weak = obj.downgrade();
            popover.connect_closed(move |_| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().on_month_popover_closed_cb();
                }
            });

            popover.set_parent(&*obj);
            self.overflow_popover.replace(Some(popover));

            self.date.replace(Some(glib::DateTime::now_local().expect("current local time")));
            self.redraw_month_view_rows();
            self.update_visible_rows();

            let drop_target = gtk::DropTarget::new(GcalEventWidget::static_type(), gdk::DragAction::COPY);

            drop_target.set_preload(true);

            let weak = obj.downgrade();
            drop_target.connect_drop(move |_, value, x, y| {
                weak.upgrade().is_some_and(|obj| obj.imp().on_drop_target_drop_cb(value, x, y))
            });
            let weak = obj.downgrade();
            drop_target.connect_enter(move |_, x, y| {
                weak.upgrade().map_or(gdk::DragAction::empty(), |obj| obj.imp().on_drop_target_enter_cb(x, y))
            });
            let weak = obj.downgrade();
            drop_target.connect_motion(move |_, x, y| {
                weak.upgrade().map_or(gdk::DragAction::empty(), |obj| obj.imp().on_drop_target_motion_cb(x, y))
            });
            let weak = obj.downgrade();
            drop_target.connect_leave(move |_| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().on_drop_target_leave_cb();
                }
            });

            obj.add_controller(drop_target);

            let dnd_widget = gcal_create_drop_target_widget();
            dnd_widget.set_visible(false);
            dnd_widget.set_parent(&*obj);
            self.dnd_widget.replace(Some(dnd_widget));
        }

        fn dispose(&self) {
            let _ = self.kinetic_scroll_animation.take();
            let _ = self.row_offset_animation.take();

            if let Some(popover) = self.overflow_popover.take() {
                popover.unparent();
            }
            if let Some(header) = self.header.take() {
                header.unparent();
            }
            for row in self.week_rows.take() {
                row.unparent();
            }

            self.last_focused_widget.set(None);
            if let Some(dnd_widget) = self.dnd_widget.take() {
                dnd_widget.unparent();
            }

            // C holds these without a reference
            let _ = self.overflow_row.take();
            let _ = self.overflow_relative_to.take();
            let _ = self.dnd_cell.take();

            if let Some((settings, handler)) = self.settings_changed_handler.take() {
                settings.disconnect(handler);
            }
        }
    }

    /*
     * GtkWidget overrides
     */

    impl WidgetImpl for GcalMonthView {
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            let obj = self.obj();
            let widget = obj.upcast_ref::<gtk::Widget>();

            let root = obj.root();
            let focused = root.as_ref().and_then(|root| root.focus());

            if matches!(direction, gtk::DirectionType::TabForward | gtk::DirectionType::TabBackward) {
                // C passes a NULL focus to gtk_widget_is_ancestor()
                let focused_inside = focused.as_ref().is_some_and(|focused| focused.is_ancestor(widget));

                if self.control_held() && focused_inside {
                    let focused = focused.expect("a focused widget");

                    if focused.is::<GcalMonthCell>() {
                        obj.clear_marks();
                        return false;
                    }

                    let popover = self.overflow_popover();
                    popover.popdown();

                    if focused.is_ancestor(&popover) {
                        let relative_to = self.overflow_relative_to.borrow().clone();
                        return relative_to.is_some_and(|relative_to| relative_to.grab_focus());
                    }

                    if direction == gtk::DirectionType::TabBackward {
                        return false;
                    }

                    // C passes a NULL row on
                    return row_of(&focused).is_some_and(|row| row.focus_underlying_cell(&focused));
                } else if let Some(focused) = focused.as_ref() {
                    if focused.is::<GcalMonthCell>() {
                        obj.clear_marks();

                        if direction == gtk::DirectionType::TabForward {
                            return false;
                        }

                        return row_of(focused).is_some_and(|row| row.focus_overlaying_event(focused));
                    }

                    if focused.is::<GcalEventWidget>() {
                        if direction == gtk::DirectionType::TabForward {
                            if self.parent_focus(direction) {
                                return true;
                            }

                            return row_of(focused).is_some_and(|row| row.focus_underlying_cell(focused));
                        } else {
                            return self.parent_focus(direction);
                        }
                    }

                    if self.parent_focus(direction) {
                        return true;
                    }

                    if direction == gtk::DirectionType::TabForward {
                        let row = self.row_at(self.first_visible_row_index());
                        return self.first_month_cell_in_row(&row).is_some_and(|cell| cell.grab_focus());
                    }
                    if direction == gtk::DirectionType::TabBackward {
                        let row = self.row_at(self.last_visible_row_index());
                        return self.last_month_cell_in_row(&row).is_some_and(|cell| cell.grab_focus());
                    }
                }

                return self.parent_focus(direction);
            }

            if focused.as_ref().is_some_and(|focused| !focused.is_ancestor(widget)) {
                return false;
            }

            let mut candidate = None;
            loop {
                if !self.parent_focus(direction) {
                    break;
                }

                candidate = root.as_ref().and_then(|root| root.focus());

                if !self.control_held() {
                    break;
                }
            }

            if candidate.is_none() {
                if let Some(focused) = focused.filter(|focused| focused.is::<GcalMonthCell>() && !self.control_held()) {
                    return self.focus_month_cell(&focused, direction);
                } else {
                    return obj.keynav_failed(direction);
                }
            }

            true
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (minimum_header_size, natural_header_size, _, _) = self.header().measure(orientation, for_size);

            let mut minimum_row_size = 0;
            let mut natural_row_size = 0;
            let mut seeded = false;

            for row in self.rows() {
                if !row.should_layout() {
                    continue;
                }

                let (row_minimum, row_natural, _, _) = row.measure(orientation, for_size);

                // The first row laid out seeds the sizes
                if !seeded {
                    minimum_row_size = row_minimum;
                    natural_row_size = row_natural;
                    seeded = true;
                } else {
                    minimum_row_size = minimum_row_size.min(row_minimum);
                    natural_row_size = natural_row_size.min(row_natural);
                }
            }

            if orientation == gtk::Orientation::Vertical {
                (minimum_header_size + minimum_row_size, natural_header_size + natural_row_size, -1, -1)
            } else {
                (
                    minimum_header_size.max(minimum_row_size),
                    natural_header_size.max(natural_row_size),
                    -1,
                    -1,
                )
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let header = self.header();

            let (header_height, _, _, _) = header.measure(gtk::Orientation::Vertical, width);
            header.allocate(width, header_height, baseline, None);

            let grid_height = height - header_height + 1;
            let row_height = grid_height as f64 / self.rows_per_page.get() as f64;
            let row_scroll_offset = self.row_offset.get() * row_height;
            let y_offset =
                header_height as f64 - row_scroll_offset - (grid_height as f64 * ((N_PAGES - 1) as f64 / 2.0));

            let row_y = |i: usize| row_height * i as f64 + y_offset;

            for (i, row) in self.rows().iter().enumerate() {
                if !row.should_layout() {
                    continue;
                }

                let y = row_y(i).round() as i32;
                let row_allocation = gtk::Allocation::new(0, y, width, row_y(i + 1).round() as i32 - y);
                row.set_ceiled_height(row_height < row_allocation.height() as f64);

                row.size_allocate(&row_allocation, baseline);
            }

            // Overflow popover
            if self.overflow_popover().should_layout() {
                self.allocate_overflow_popover(width, height, baseline);
            }

            let dnd_widget = self.dnd_widget();
            if dnd_widget.should_layout() {
                let dnd_cell = self.dnd_cell.borrow().clone();

                let alloc = dnd_cell
                    .and_then(|dnd_cell| {
                        dnd_cell.compute_point(&*self.obj(), &graphene::Point::new(0.0, 0.0)).map(|p| {
                            gtk::Allocation::new(p.x() as i32, p.y() as i32, dnd_cell.width(), dnd_cell.height())
                        })
                    })
                    .unwrap_or_else(|| gtk::Allocation::new(0, 0, 0, 0));

                dnd_widget.size_allocate(&alloc, baseline);
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();

            // Snapshot rows with a clip
            let width = obj.width();
            let height = obj.height();
            let header = self.header();
            let header_height = header.height();

            snapshot.push_clip(&graphene::Rect::new(
                0.0,
                header_height as f32,
                width as f32,
                (height - header_height) as f32,
            ));
            for row in self.rows() {
                obj.snapshot_child(&row, snapshot);
            }

            snapshot.pop();

            // Snapshot header
            obj.snapshot_child(&header, snapshot);

            // Overflow popover
            obj.snapshot_child(&self.overflow_popover(), snapshot);

            // Render the DND highlight on top of the cells and events
            let dnd_widget = self.dnd_widget.borrow().clone();
            if let Some(dnd_widget) = dnd_widget.filter(|dnd_widget| dnd_widget.is_visible()) {
                obj.snapshot_child(&dnd_widget, snapshot);
            }
        }
    }

    /*
     * GtkBuildable interface
     */

    impl BuildableImpl for GcalMonthView {
        fn add_child(&self, builder: &gtk::Builder, child: &glib::Object, type_: Option<&str>) {
            if type_ == Some("header") {
                let header = child.downcast_ref::<gtk::Widget>().expect("the header is a widget").clone();
                header.set_parent(&*self.obj());
                self.header.replace(Some(header));
            } else {
                self.parent_add_child(builder, child, type_);
            }
        }
    }

    /*
     * GcalView interface
     */

    impl GcalViewImpl for GcalMonthView {
        fn date(&self) -> glib::DateTime {
            self.current_date()
        }

        fn set_date(&self, date: &glib::DateTime) {
            let current_date = self.current_date();

            if current_date == *date {
                return;
            }

            // If the active date changed, but we're still in the same week,
            // there's no need to recalculate visible events.
            if gcal_date_time_week_equal(&current_date, date) {
                self.date.replace(Some(date.clone()));
                return;
            }

            self.update_week_ranges(date);
            self.update_visible_rows();

            self.obj().range_changed();
        }

        fn next_date(&self) -> glib::DateTime {
            let date = self.current_date().add_months(1).expect("a date in the GDateTime range");

            glib::DateTime::from_local(date.year(), date.month(), 1, 0, 0, 0.0).expect("a valid date")
        }

        fn previous_date(&self) -> glib::DateTime {
            let date = self.current_date().add_months(-1).expect("a date in the GDateTime range");

            glib::DateTime::from_local(date.year(), date.month(), 1, 0, 0, 0.0).expect("a valid date")
        }

        fn zoom_in(&self) {
            let settings = gcal_default_application().context().settings();

            if self.rows_per_page.get() > 2 {
                // C ignores the result too
                let _ = settings.set_uint("month-view-n-week-rows", self.rows_per_page.get() - 1);
            }
        }

        fn zoom_out(&self) {
            let settings = gcal_default_application().context().settings();

            if self.rows_per_page.get() < 20 {
                let _ = settings.set_uint("month-view-n-week-rows", self.rows_per_page.get() + 1);
            }
        }

        fn clear_marks(&self) {
            self.selection_start.replace(None);
            self.selection_end.replace(None);

            self.update_selection_range();
        }

        fn children_by_uuid(&self, mod_: GcalRecurrenceModType, uuid: &str) -> Vec<GcalEventWidget> {
            self.rows().iter().flat_map(|row| row.children_by_uuid(mod_, uuid)).collect()
        }

        fn first_weekday_changed(&self) {
            self.update_weekday_labels();
            self.update_week_ranges(&self.current_date());
            self.redraw_month_view_rows();
            self.update_visible_rows();

            self.obj().range_changed();
        }
    }

    /*
     * GcalTimelineSubscriber iface
     */

    impl GcalTimelineSubscriberImpl for GcalMonthView {
        fn range(&self) -> GcalRange {
            let first_row_range = Self::row_range(&self.row_at(0));
            let last_row_range = Self::row_range(&self.week_rows.borrow().last().cloned().expect("GcalMonthView has rows"));

            first_row_range.union(&last_row_range).expect("the rows are in order")
        }

        fn set_model(&self, model: &gio::ListModel) {
            // Kept for the rows added on zoom out
            self.model.replace(Some(model.clone()));

            for row in self.rows() {
                row.set_model(Some(model));
            }

            self.overflow_popover().set_model(Some(model));
        }
    }
}

glib::wrapper! {
    pub struct GcalMonthView(ObjectSubclass<imp::GcalMonthView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, GcalTimelineSubscriber, GcalView;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_clamp_never_fails() {
        assert_eq!(c_clamp(5.0, 0.0, 10.0), 5.0);
        assert_eq!(c_clamp(-1.0, 0.0, 10.0), 0.0);
        assert_eq!(c_clamp(11.0, 0.0, 10.0), 10.0);
        // low > high: the upper bound wins when x is above it, else the lower one
        assert_eq!(c_clamp(20.0, 15.0, 10.0), 10.0);
        assert_eq!(c_clamp(5.0, 15.0, 10.0), 15.0);
    }

    #[test]
    fn popover_allocation() {
        // A 100x80 cell at (200, 150) in a 700x600 view with a 30px header
        let cell = gtk::Allocation::new(200, 150, 100, 80);

        // Natural width 200 is clamped to [125, 150], height 50 to [120, 600]
        let a = overflow_popover_allocation(&cell, 50, 200, 50, 30, 700, 600);
        assert_eq!((a.x(), a.y(), a.width(), a.height()), (175, 130, 150, 120));

        // A minimum above 1.5x the cell width: CLAMP gives the upper bound
        let a = overflow_popover_allocation(&cell, 400, 450, 50, 30, 700, 600);
        assert_eq!((a.width(), a.height()), (150, 120));

        // Kept inside the view on the right and bottom, below the header on top
        let cell = gtk::Allocation::new(620, 540, 80, 60);
        let a = overflow_popover_allocation(&cell, 50, 100, 100, 30, 700, 600);
        assert_eq!((a.x(), a.y(), a.width(), a.height()), (600, 500, 100, 100));

        let cell = gtk::Allocation::new(0, 10, 80, 60);
        let a = overflow_popover_allocation(&cell, 50, 100, 100, 30, 700, 600);
        assert_eq!((a.x(), a.y()), (0, 30));

        // Taller than the view: the height is clamped to it
        let a = overflow_popover_allocation(&cell, 50, 100, 900, 30, 700, 600);
        assert_eq!((a.y(), a.height()), (0, 600));
    }

    #[test]
    fn shuffle() {
        assert_eq!(shuffle_rows(0.5), None);
        assert_eq!(shuffle_rows(-0.5), None);
        assert_eq!(shuffle_rows(0.0), None);

        let (rows, offset) = shuffle_rows(0.75).unwrap();
        assert_eq!(rows, 1);
        assert!((offset - -0.25).abs() < 1e-9);

        let (rows, offset) = shuffle_rows(-0.75).unwrap();
        assert_eq!(rows, -1);
        assert!((offset - 0.25).abs() < 1e-9);

        // Fast scrolls move several rows at once, keeping the rest of the offset
        for row_offset in [0.75, -0.75, 1.0, -1.0, 1.25, -1.25, 1.6, -1.6, 2.4, -2.4] {
            let (rows, offset) = shuffle_rows(row_offset).unwrap();
            assert!((row_offset - rows as f64 - offset).abs() < 1e-9, "{row_offset}: {rows} rows, {offset}");
            assert!(offset.abs() <= 0.5, "{row_offset}: offset {offset}");
        }
        assert_eq!(shuffle_rows(1.25).unwrap().0, 1);
        assert_eq!(shuffle_rows(-2.4).unwrap().0, -2);
    }

    #[test]
    fn visible_row() {
        // 5 rows of 100 px
        assert_eq!(visible_row_at(0.0, 100.0, 0.0, 5), 0);
        assert_eq!(visible_row_at(250.0, 100.0, 0.0, 5), 2);
        assert_eq!(visible_row_at(499.0, 100.0, 0.0, 5), 4);
        assert_eq!(visible_row_at(800.0, 100.0, 0.0, 5), 4);

        // Scrolled down by 0.6 rows: the rows moved up
        assert_eq!(visible_row_at(10.0, 100.0, 0.6, 5), 0);
        assert_eq!(visible_row_at(250.0, 100.0, 0.6, 5), 3);
        // The row after the page shows at the bottom
        assert_eq!(visible_row_at(480.0, 100.0, 0.6, 5), 5);

        // Scrolled up by 0.4 rows: the row before the page shows at the top
        assert_eq!(visible_row_at(30.0, 100.0, -0.4, 5), -1);
        assert_eq!(visible_row_at(250.0, 100.0, -0.4, 5), 2);
        assert_eq!(visible_row_at(480.0, 100.0, -0.4, 5), 4);
    }
}

// gcal-week-view.c
//
// Copyright (C) 2015 - Erick Pérez Castellanos
//
// This program is free software; you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation; either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program. If not, see <http://www.gnu.org/licenses/>.

use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::time::Duration;

use glib::translate::ToGlibPtr;
use gtk::gdk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::core::range::{GcalRange, GcalRangeType};
use crate::core::recurrence::GcalRecurrenceModType;
use crate::core::timeline_subscriber::{GcalTimelineSubscriber, GcalTimelineSubscriberExt, GcalTimelineSubscriberImpl};
use crate::gui::event_widget::GcalEventWidget;
use crate::gui::views::view::{GcalView, GcalViewExt, GcalViewImpl};
use crate::gui::views::week_grid::GcalWeekGrid;
use crate::gui::views::week_header::GcalWeekHeader;
use crate::gui::views::week_hour_bar::GcalWeekHourBar;
use crate::i18n::gettext;
use crate::utils::date_time_utils::{
    gcal_date_time_compare_date, gcal_date_time_get_end_of_week, gcal_date_time_get_start_of_week,
    gcal_date_time_week_equal,
};
use crate::utils::utils::{gcal_default_application, GCAL_MINUTES_PER_DAY};

// 60px * 1 * 48 rows + 1px * 47 lines = 2927px
const HEIGHT_DEFAULT: f64 = 2927.0;

const MIN_ZOOM_LEVEL: f64 = 0.334;
const MAX_ZOOM_LEVEL: f64 = 3.0;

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

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/views/gcal-week-view.ui")]
    #[properties(wrapper_type = super::GcalWeekView)]
    pub struct GcalWeekView {
        #[template_child]
        pub(super) content: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) header: TemplateChild<GcalWeekHeader>,
        #[template_child]
        pub(super) hours_bar: TemplateChild<GcalWeekHourBar>,
        #[template_child]
        pub(super) scrolled_window: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub(super) week_grid: TemplateChild<GcalWeekGrid>,

        // property
        pub(super) date: RefCell<Option<glib::DateTime>>,

        pub(super) scroll_grid_timeout_id: RefCell<Option<glib::SourceId>>,
        pub(super) stack_page_changed_id: RefCell<Option<(glib::WeakRef<adw::ViewStack>, glib::SignalHandlerId)>>,

        pub(super) gesture_zoom_center: Cell<f64>,

        pub(super) pointer_position_valid: Cell<bool>,
        pub(super) pointer_position_y: Cell<f64>,

        pub(super) initial_zoom_level: Cell<f64>,
        pub(super) zoom_level: Cell<f64>,

        #[property(name = "active-date", get = Self::active_date, set = Self::set_active_date, override_interface = GcalView)]
        active_date: PhantomData<Option<glib::DateTime>>,
        #[property(name = "time-direction", get = Self::time_direction, override_interface = GcalView)]
        time_direction: PhantomData<gtk::Orientation>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalWeekView {
        const NAME: &'static str = "GcalWeekView";
        type Type = super::GcalWeekView;
        type ParentType = gtk::Box;
        type Interfaces = (GcalView, GcalTimelineSubscriber);

        fn class_init(klass: &mut Self::Class) {
            GcalWeekGrid::ensure_type();
            GcalWeekHeader::ensure_type();
            GcalWeekHourBar::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();

            klass.set_css_name("calendar-view");
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalWeekView {
        /* Callbacks */

        #[template_callback(function)]
        fn get_header_state_tooltip(expanded: bool) -> String {
            if expanded { gettext("Hide Additional Events") } else { gettext("Show Additional Events") }
        }

        // Connected swapped in the template, so the view comes first
        #[template_callback]
        fn on_event_activated(&self, widget: &gtk::Widget) {
            self.obj().event_activated(widget.downcast_ref::<GcalEventWidget>().expect("an event widget"));
        }

        #[template_callback]
        fn on_motion_controller_enter_cb(
            _controller: &gtk::EventControllerMotion,
            _x: f64,
            y: f64,
            view: &super::GcalWeekView,
        ) {
            let imp = view.imp();

            imp.pointer_position_valid.set(true);
            imp.pointer_position_y.set(y);
        }

        #[template_callback]
        fn on_motion_controller_motion_cb(
            _controller: &gtk::EventControllerMotion,
            _x: f64,
            y: f64,
            view: &super::GcalWeekView,
        ) {
            let imp = view.imp();

            imp.pointer_position_valid.set(true);
            imp.pointer_position_y.set(y);
        }

        #[template_callback]
        fn on_motion_controller_leave_cb(_controller: &gtk::EventControllerMotion, view: &super::GcalWeekView) {
            view.imp().pointer_position_valid.set(false);
        }

        #[template_callback]
        fn on_scroll_controller_scroll_begin_cb(_controller: &gtk::EventControllerScroll, view: &super::GcalWeekView) {
            let imp = view.imp();

            let view_center_y = imp.view_center_y();

            imp.begin_zoom(view_center_y);
        }

        #[template_callback]
        fn on_scroll_controller_scroll_cb(
            controller: &gtk::EventControllerScroll,
            _dx: f64,
            dy: f64,
            view: &super::GcalWeekView,
        ) -> bool {
            let imp = view.imp();

            if !controller.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) {
                return false;
            }

            let event = controller
                .current_event()
                .and_then(|event| event.downcast::<gdk::ScrollEvent>().ok())
                .expect("a scroll event");

            let (scale, discrete) = match event.direction() {
                gdk::ScrollDirection::Smooth => (-dy / 100.0 + 1.0, false),
                gdk::ScrollDirection::Up | gdk::ScrollDirection::Down => (-dy / 10.0 + 1.0, true),
                _ => unreachable!(),
            };

            let view_center_y = imp.view_center_y();

            if discrete {
                imp.begin_zoom(view_center_y);
            }

            imp.apply_zoom(view_center_y, scale);

            if discrete {
                imp.save_zoom_level();
            }

            true
        }

        #[template_callback]
        fn on_scroll_controller_scroll_end_cb(_controller: &gtk::EventControllerScroll, view: &super::GcalWeekView) {
            view.imp().save_zoom_level();
        }

        #[template_callback]
        fn on_zoom_gesture_scale_changed_cb(gesture: &gtk::GestureZoom, scale: f64, view: &super::GcalWeekView) {
            // C leaves the center uninitialized when there is no bounding box
            let (_view_center_x, view_center_y) = gesture.bounding_box_center().unwrap_or_default();

            view.imp().apply_zoom(view_center_y, scale);
        }

        #[template_callback]
        fn on_zoom_gesture_begin_cb(
            gesture: &gtk::Gesture,
            _sequence: Option<gdk::EventSequence>,
            view: &super::GcalWeekView,
        ) {
            let (_view_center_x, view_center_y) = gesture.bounding_box_center().unwrap_or_default();

            view.imp().begin_zoom(view_center_y);
        }

        #[template_callback]
        fn on_zoom_gesture_end_cb(
            _gesture: &gtk::Gesture,
            _sequence: Option<gdk::EventSequence>,
            view: &super::GcalWeekView,
        ) {
            view.imp().save_zoom_level();
        }
    }

    impl GcalWeekView {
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
            gtk::Orientation::Horizontal
        }

        fn current_date(&self) -> glib::DateTime {
            self.date.borrow().clone().expect("GcalWeekView has a date")
        }

        fn view_center_y(&self) -> f64 {
            if self.pointer_position_valid.get() {
                self.pointer_position_y.get()
            } else {
                self.scrolled_window.height() as f64 / 2.0
            }
        }

        /* Auxiliary methods */

        fn update_grid_scroll_position(&self) -> glib::ControlFlow {
            let obj = self.obj();

            // While the scrolled window is not mapped, we keep waiting
            if !self.scrolled_window.is_realized() || !self.scrolled_window.is_mapped() {
                if self.stack_page_changed_id.borrow().is_none() {
                    // C connects to a NULL stack (a critical) when the view is not in one
                    if let Some(stack) = obj.ancestor(adw::ViewStack::static_type()).and_downcast::<adw::ViewStack>() {
                        let weak = obj.downgrade();
                        let handler = stack.connect_visible_child_notify(move |stack| {
                            if let Some(obj) = weak.upgrade() {
                                obj.imp().stack_visible_child_changed_cb(stack);
                            }
                        });

                        self.stack_page_changed_id.replace(Some((stack.downgrade(), handler)));
                    }
                }

                // The source is being removed; drop its id without removing it again
                let _ = self.scroll_grid_timeout_id.take();

                return glib::ControlFlow::Break;
            }

            let date = self.current_date();
            let now = glib::DateTime::now_local().expect("current local time");
            let week_start = gcal_date_time_get_start_of_week(&date);
            let week_end = gcal_date_time_get_end_of_week(&date);

            // Don't animate when not today
            if gcal_date_time_compare_date(Some(&now), Some(&week_start)) >= 0
                && gcal_date_time_compare_date(Some(&now), Some(&week_end)) < 0
            {
                let vadjustment = self.scrolled_window.vadjustment();
                let minutes = (now.hour() * 60 + now.minute()) as f64;
                let page = vadjustment.page_size();
                let max = vadjustment.upper();

                let real_value = max / GCAL_MINUTES_PER_DAY as f64 * minutes - (page / 2.0);
                let page_increment = vadjustment.page_increment();
                let value = vadjustment.value();

                vadjustment.set_page_increment(real_value - value);

                self.scrolled_window.emit_scroll_child(gtk::ScrollType::PageForward, false);

                vadjustment.set_page_increment(page_increment);
            }

            let _ = self.scroll_grid_timeout_id.take();
            glib::ControlFlow::Break
        }

        fn schedule_position_scroll(&self) {
            // Nothing is scheduled, we should do it now
            if let Some(source_id) = self.scroll_grid_timeout_id.take() {
                source_id.remove();
            }

            let weak = self.obj().downgrade();
            let source_id = glib::timeout_add_local(Duration::from_millis(200), move || {
                weak.upgrade()
                    .map_or(glib::ControlFlow::Break, |obj| obj.imp().update_grid_scroll_position())
            });
            self.scroll_grid_timeout_id.replace(Some(source_id));
        }

        fn begin_zoom(&self, view_center_y: f64) {
            let vadjustment = self.scrolled_window.vadjustment();

            let center = vadjustment.value() + view_center_y - vadjustment.lower();
            let height = vadjustment.upper() - vadjustment.lower();

            self.gesture_zoom_center.set(if height != 0.0 { center / height } else { 1.0 });

            self.initial_zoom_level.set(self.zoom_level.get());
        }

        fn apply_zoom(&self, view_center_y: f64, scale: f64) {
            self.zoom_level
                .set((self.initial_zoom_level.get() + (scale - 1.0)).clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL));

            let vadjustment = self.scrolled_window.vadjustment();

            let height = HEIGHT_DEFAULT * self.zoom_level.get();

            self.content.set_size_request(-1, height as i32);
            vadjustment.set_lower(0.0);
            vadjustment.set_upper(height);
            vadjustment.set_value((self.gesture_zoom_center.get() * height) - view_center_y);
        }

        fn save_zoom_level(&self) {
            let context = gcal_default_application().context();
            let settings = context.settings();

            settings
                .set_double("week-view-zoom-level", self.zoom_level.get())
                .expect("week-view-zoom-level is writable");
        }

        fn restore_zoom_level(&self) {
            let context = gcal_default_application().context();
            let settings = context.settings();

            self.zoom_level.set(settings.double("week-view-zoom-level"));

            self.begin_zoom(0.0);
            self.apply_zoom(0.0, 1.0);
        }

        fn stack_visible_child_changed_cb(&self, stack: &adw::ViewStack) {
            if stack.visible_child().as_ref() != Some(self.obj().upcast_ref::<gtk::Widget>()) {
                return;
            }

            self.schedule_position_scroll();

            if let Some((stack, handler)) = self.stack_page_changed_id.take() {
                if let Some(stack) = stack.upgrade() {
                    stack.disconnect(handler);
                }
            }
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalWeekView {
        fn constructed(&self) {
            self.parent_constructed();

            self.zoom_level.set(1.0);

            self.content.set_size_request(-1, HEIGHT_DEFAULT as i32);

            self.date.replace(Some(glib::DateTime::now_local().expect("current local time")));

            self.restore_zoom_level();
        }

        // C connects to the stack with g_signal_connect_object()
        fn dispose(&self) {
            if let Some((stack, handler)) = self.stack_page_changed_id.take() {
                if let Some(stack) = stack.upgrade() {
                    stack.disconnect(handler);
                }
            }
        }
    }

    impl WidgetImpl for GcalWeekView {}
    impl BoxImpl for GcalWeekView {}

    /* GcalView implementation */

    impl GcalViewImpl for GcalWeekView {
        fn date(&self) -> glib::DateTime {
            self.current_date()
        }

        fn set_date(&self, date: &glib::DateTime) {
            let obj = self.obj();

            let week_equal = gcal_date_time_week_equal(&self.current_date(), date);

            if !set_date_time(&self.date, date) {
                return;
            }

            // Propagate the new date
            self.week_grid.set_date(date);
            self.header.set_date(date);

            if week_equal {
                return;
            }

            self.schedule_position_scroll();

            obj.range_changed();
        }

        fn next_date(&self) -> glib::DateTime {
            self.current_date().add_weeks(1).expect("date in the GDateTime range")
        }

        fn previous_date(&self) -> glib::DateTime {
            self.current_date().add_weeks(-1).expect("date in the GDateTime range")
        }

        fn zoom_in(&self) {
            let view_center_y = self.scrolled_window.height() as f64 / 2.0;

            self.begin_zoom(view_center_y);
            self.apply_zoom(view_center_y, 1.1);
            self.save_zoom_level();
        }

        fn zoom_out(&self) {
            let view_center_y = self.scrolled_window.height() as f64 / 2.0;

            self.begin_zoom(view_center_y);
            self.apply_zoom(view_center_y, 0.9);
            self.save_zoom_level();
        }

        fn clear_marks(&self) {
            self.header.clear_marks();
            self.week_grid.clear_marks();
        }

        fn children_by_uuid(&self, mod_: GcalRecurrenceModType, uuid: &str) -> Vec<GcalEventWidget> {
            let mut grid = self.week_grid.children_by_uuid(mod_, uuid);
            let header = self.header.children_by_uuid(mod_, uuid);

            grid.extend(header);
            grid
        }

        fn first_weekday_changed(&self) {
            self.header.redraw();
            self.week_grid.redraw();

            self.obj().range_changed();
        }
    }

    /*
     * GcalTimelineSubscriber iface
     */

    impl GcalTimelineSubscriberImpl for GcalWeekView {
        fn range(&self) -> GcalRange {
            let date = self.current_date();

            GcalRange::new_take(
                gcal_date_time_get_start_of_week(&date),
                gcal_date_time_get_end_of_week(&date),
                GcalRangeType::Default,
            )
            .expect("a week starts before it ends")
        }

        fn set_model(&self, model: &gio::ListModel) {
            self.header.set_model(Some(model));
            self.week_grid.set_model(Some(model));
        }
    }
}

glib::wrapper! {
    pub struct GcalWeekView(ObjectSubclass<imp::GcalWeekView>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable,
            GcalView, GcalTimelineSubscriber;
}

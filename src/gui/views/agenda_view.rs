// gcal-agenda-view.c
//
// Copyright (C) 2022 Purism SPC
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

// G_LOG_DOMAIN "GcalAgendaView": the C file only logs through the dropped tracing macros.

use std::cell::{OnceCell, RefCell};
use std::marker::PhantomData;

use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::core::event::GcalEvent;
use crate::core::range::{GcalRange, GcalRangeType};
use crate::core::recurrence::GcalRecurrenceModType;
use crate::core::timeline_subscriber::{GcalTimelineSubscriber, GcalTimelineSubscriberExt, GcalTimelineSubscriberImpl};
use crate::enums::GcalTimestampPolicy;
use crate::gui::common::date_chooser::GcalDateChooser;
use crate::gui::event_widget::GcalEventWidget;
use crate::gui::views::agenda_view_day::GcalAgendaViewDay;
use crate::gui::views::agenda_view_item::GcalAgendaViewItem;
use crate::gui::views::view::{GcalView, GcalViewExt, GcalViewImpl};
use crate::i18n::gettext;
use crate::utils::date_time_utils::{gcal_date_time_compare_date, gcal_set_date_time};
use crate::utils::utils::GCAL_N_WEEKDAYS;

/*
 * Auxiliary methods
 */

fn new_date_header_string(date: Option<&glib::DateTime>) -> Option<String> {
    let date = date?;

    let today = glib::DateTime::now_local().expect("the current time is a valid date");
    let tomorrow = today.add_days(1).expect("date in the GDateTime range");
    let yesterday = today.add_days(-1).expect("date in the GDateTime range");

    if gcal_date_time_compare_date(Some(date), Some(&today)) == 0 {
        Some(gettext("Today"))
    } else if gcal_date_time_compare_date(Some(date), Some(&tomorrow)) == 0 {
        Some(gettext("Tomorrow"))
    } else if gcal_date_time_compare_date(Some(date), Some(&yesterday)) == 0 {
        Some(gettext("Yesterday"))
    } else {
        // Translators: %A is the full day name, %B is the month name
        // and %d is the day of the month as a number between 0 and 31.
        // More formats can be found on the doc:
        // https://docs.gtk.org/glib/method.DateTime.format.html
        date.format(&gettext("%A %B %d")).ok().map(String::from)
    }
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/views/gcal-agenda-view.ui")]
    #[properties(wrapper_type = super::GcalAgendaView)]
    pub struct GcalAgendaView {
        #[template_child]
        pub(super) scrolled_window: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) list_view: TemplateChild<gtk::ListView>,

        // property
        pub(super) date: RefCell<Option<glib::DateTime>>,
        pub(super) days_model: OnceCell<gio::ListStore>,
        #[template_child]
        pub(super) filtered_days: TemplateChild<gtk::FilterListModel>,
        #[template_child]
        pub(super) flatten_model: TemplateChild<gtk::FlattenListModel>,

        #[property(name = "active-date", get = Self::active_date, set = Self::set_active_date, override_interface = GcalView)]
        active_date: PhantomData<Option<glib::DateTime>>,
        #[property(name = "time-direction", get = Self::time_direction, override_interface = GcalView)]
        time_direction: PhantomData<gtk::Orientation>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalAgendaView {
        const NAME: &'static str = "GcalAgendaView";
        type Type = super::GcalAgendaView;
        type ParentType = gtk::Box;
        type Interfaces = (GcalView, GcalTimelineSubscriber);

        fn class_init(klass: &mut Self::Class) {
            GcalAgendaViewItem::ensure_type();
            // GtkBuilder cannot find the Rust types of the template by symbol
            GcalAgendaViewDay::ensure_type();
            GcalDateChooser::ensure_type();
            GcalEventWidget::ensure_type();
            GcalTimestampPolicy::static_type();

            klass.bind_template();
            klass.bind_template_callbacks();

            klass.set_css_name("agenda-view");
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl GcalAgendaView {
        fn active_date(&self) -> Option<glib::DateTime> {
            self.date.borrow().clone()
        }

        fn set_active_date(&self, date: Option<glib::DateTime>) {
            // C passes NULL on to gcal_view_set_date(), which then fails; the view always has a date
            let Some(date) = date else { return };

            GcalViewImpl::set_date(self, &date);
        }

        fn time_direction(&self) -> gtk::Orientation {
            gtk::Orientation::Vertical
        }

        fn current_date(&self) -> glib::DateTime {
            self.date.borrow().clone().expect("the view always has a date")
        }

        fn days_model(&self) -> &gio::ListStore {
            self.days_model.get().expect("constructed")
        }

        fn days(&self) -> impl Iterator<Item = GcalAgendaViewDay> + '_ {
            let days_model = self.days_model();
            (0..days_model.n_items()).map(|i| days_model.item(i).and_downcast::<GcalAgendaViewDay>().unwrap())
        }

        fn scroll_to_top(&self) {
            if self.flatten_model.n_items() > 0 {
                self.list_view.scroll_to(0, gtk::ListScrollFlags::FOCUS, None);
            }
        }
    }

    /*
     * Callbacks
     */

    #[gtk::template_callbacks]
    impl GcalAgendaView {
        #[template_callback(function)]
        fn n_items_and_date_to_boolean(n_items: u32, date: Option<glib::DateTime>, view: &super::GcalAgendaView) -> bool {
            let imp = view.imp();

            debug_assert!(imp.date.borrow().is_some());

            let Some(date) = date else { return false };

            let view_range = view.range();
            if !view_range.contains_datetime(&date) {
                return false;
            }

            if n_items > 0 {
                return true;
            }

            gcal_date_time_compare_date(Some(&date), imp.date.borrow().as_ref()) == 0
        }

        #[template_callback(function)]
        fn timestamp_policy_from_event(event: Option<GcalEvent>) -> GcalTimestampPolicy {
            let Some(event) = event else {
                return GcalTimestampPolicy::None;
            };

            let is_multiday_or_all_day = event.all_day() || event.is_multiday();
            if is_multiday_or_all_day { GcalTimestampPolicy::End } else { GcalTimestampPolicy::Start }
        }

        #[template_callback(function)]
        fn orientation_from_event(event: Option<GcalEvent>) -> gtk::Orientation {
            let is_multiday_or_all_day = match event {
                Some(event) => event.all_day() || event.is_multiday(),
                None => true,
            };

            if is_multiday_or_all_day { gtk::Orientation::Horizontal } else { gtk::Orientation::Vertical }
        }

        #[template_callback]
        fn on_event_widget_activated_cb(event_widget: &GcalEventWidget) {
            let view = event_widget.ancestor(GcalView::static_type()).and_downcast::<GcalView>();

            if let Some(view) = view {
                view.event_activated(event_widget);
            }
        }

        #[template_callback]
        fn agenda_header_setup_cb(_view: &super::GcalAgendaView, header: &gtk::ListHeader) {
            let row = glib::Object::builder::<gtk::Label>()
                .property("can-focus", false)
                .property("xalign", 0.0f32)
                .property("ellipsize", gtk::pango::EllipsizeMode::End)
                .build();

            row.add_css_class("caption-heading");

            header.set_child(Some(&row));
        }

        #[template_callback]
        fn agenda_header_bind_cb(view: &super::GcalAgendaView, header: &gtk::ListHeader) {
            let day = view.imp().flatten_model.model_for_item(header.start());

            if let Some(day) = day {
                let day = day.downcast::<GcalAgendaViewDay>().expect("a GcalAgendaViewDay");
                let header_label = new_date_header_string(day.date().as_ref());

                let label = header.child().and_downcast::<gtk::Label>().expect("the header label");

                label.set_label(header_label.as_deref().unwrap_or_default());
            }
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalAgendaView {
        fn constructed(&self) {
            self.parent_constructed();

            let date = glib::DateTime::now_local().expect("the current time is a valid date");
            let days_model = gio::ListStore::new::<GcalAgendaViewDay>();

            for i in 0..GCAL_N_WEEKDAYS {
                let date = date.add_days(i).expect("date in the GDateTime range");

                let day = GcalAgendaViewDay::new();
                day.set_date(Some(&date));

                days_model.append(&day);
            }

            self.date.replace(Some(date));
            self.days_model.set(days_model.clone()).unwrap();

            self.filtered_days.set_model(Some(&days_model));
        }

        fn dispose(&self) {
            self.dispose_template();
        }
    }

    impl WidgetImpl for GcalAgendaView {}
    impl BoxImpl for GcalAgendaView {}

    /*
     * GcalView interface
     */

    impl GcalViewImpl for GcalAgendaView {
        fn date(&self) -> glib::DateTime {
            self.current_date()
        }

        fn set_date(&self, date: &glib::DateTime) {
            if !gcal_set_date_time(&self.date, Some(date)) {
                return;
            }

            for (i, day) in self.days().enumerate() {
                let next_date = date.add_days(i as i32).expect("date in the GDateTime range");

                day.set_date(Some(&next_date));
            }

            self.scroll_to_top();

            self.obj().range_changed();
        }

        fn clear_marks(&self) {
            // FIXME Not sure what to do here.
        }

        fn children_by_uuid(&self, _mod_: GcalRecurrenceModType, _uuid: &str) -> Vec<GcalEventWidget> {
            Vec::new()
        }

        fn next_date(&self) -> glib::DateTime {
            self.current_date().add_weeks(1).expect("date in the GDateTime range")
        }

        fn previous_date(&self) -> glib::DateTime {
            self.current_date().add_weeks(-1).expect("date in the GDateTime range")
        }

        fn first_weekday_changed(&self) {
            self.scroll_to_top();

            self.obj().range_changed();
        }
    }

    /*
     * GcalTimelineSubscriber iface
     */

    impl GcalTimelineSubscriberImpl for GcalAgendaView {
        /// The days the view holds: `date` until the midnight after its seventh day, so
        /// navigating by weeks skips no day.
        fn range(&self) -> GcalRange {
            let date = self.current_date();
            let end = glib::DateTime::new(&date.timezone(), date.year(), date.month(), date.day_of_month(), 0, 0, 0.0)
                .and_then(|midnight| midnight.add_days(GCAL_N_WEEKDAYS))
                .expect("date in the GDateTime range");

            GcalRange::new_take(date, end, GcalRangeType::Default).expect("the date is before its end")
        }

        fn set_model(&self, model: &gio::ListModel) {
            for day in self.days() {
                day.set_model(Some(model));
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalAgendaView(ObjectSubclass<imp::GcalAgendaView>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable,
            GcalView, GcalTimelineSubscriber;
}

// gcal-quick-add-popover.c
//
// Copyright (C) 2016-2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use std::cell::RefCell;
use std::sync::OnceLock;

use adw::prelude::*;
use glib::subclass::Signal;
use gtk::subclass::prelude::*;

use crate::core::calendar::GcalCalendar;
use crate::core::context::GcalContext;
use crate::core::event::GcalEvent;
use crate::core::manager::GcalManager;
use crate::core::range::{GcalRange, GcalRangeType};
use crate::enums::GcalTimeFormat;
use crate::gui::common::calendar_row::GcalCalendarRow;
use crate::i18n::{c_format, gettext, gettext_noop};
use crate::utils::date_time_utils::gcal_date_time_compare_date;
use crate::utils::utils::{
    gcal_default_application, gcal_util_build_component_from_details, gcal_util_create_writable_calendars_model,
    gcal_util_is_valid_event_name,
};

const START_DATE_WEEKDAYS_STRINGS: [&str; 7] = [
    gettext_noop("from next Monday"),
    gettext_noop("from next Tuesday"),
    gettext_noop("from next Wednesday"),
    gettext_noop("from next Thursday"),
    gettext_noop("from next Friday"),
    gettext_noop("from next Saturday"),
    gettext_noop("from next Sunday"),
];

const END_DATE_WEEKDAYS_STRINGS: [&str; 7] = [
    gettext_noop("to next Monday"),
    gettext_noop("to next Tuesday"),
    gettext_noop("to next Wednesday"),
    gettext_noop("to next Thursday"),
    gettext_noop("to next Friday"),
    gettext_noop("to next Saturday"),
    gettext_noop("to next Sunday"),
];

const MONTH_NAMES: [&str; 12] = [
    gettext_noop("January"),
    gettext_noop("February"),
    gettext_noop("March"),
    gettext_noop("April"),
    gettext_noop("May"),
    gettext_noop("June"),
    gettext_noop("July"),
    gettext_noop("August"),
    gettext_noop("September"),
    gettext_noop("October"),
    gettext_noop("November"),
    gettext_noop("December"),
];

const EVENT_WEEKDAY_NAMES: [&str; 7] = [
    gettext_noop("New Event next Monday"),
    gettext_noop("New Event next Tuesday"),
    gettext_noop("New Event next Wednesday"),
    gettext_noop("New Event next Thursday"),
    gettext_noop("New Event next Friday"),
    gettext_noop("New Event next Saturday"),
    gettext_noop("New Event next Sunday"),
];

const EVENT_MONTH_NAMES: [&str; 12] = [
    // Translators: %d is the numeric day of month
    gettext_noop("New Event on January %d"),
    gettext_noop("New Event on February %d"),
    gettext_noop("New Event on March %d"),
    gettext_noop("New Event on April %d"),
    gettext_noop("New Event on May %d"),
    gettext_noop("New Event on June %d"),
    gettext_noop("New Event on July %d"),
    gettext_noop("New Event on August %d"),
    gettext_noop("New Event on September %d"),
    gettext_noop("New Event on October %d"),
    gettext_noop("New Event on November %d"),
    gettext_noop("New Event on December %d"),
];

/*
 * Utility functions
 */

/// Midnight UTC of the calendar date of `dt` (C builds a `GDate`).
fn calendar_date(dt: &glib::DateTime) -> glib::DateTime {
    glib::DateTime::from_utc(dt.year(), dt.month(), dt.day_of_month(), 0, 0, 0.0).expect("a valid date")
}

/// Days from the date of `day` to today: -1 is tomorrow.
fn get_number_of_days_from_today(day: &glib::DateTime) -> i32 {
    let now = glib::DateTime::now_local().expect("current local time");

    calendar_date(&now).difference(&calendar_date(day)).as_days() as i32
}

fn get_date_string_for_multiday(start: &glib::DateTime, end: &glib::DateTime) -> String {
    let n_days = get_number_of_days_from_today(start);

    let start_date_str = if n_days == 0 {
        gettext("from Today")
    } else if n_days == -1 {
        gettext("from Tomorrow")
    } else if n_days == 1 {
        gettext("from Yesterday")
    } else if n_days < -1 && n_days > -8 {
        gettext(START_DATE_WEEKDAYS_STRINGS[start.day_of_week() as usize - 1])
    } else {
        let day_number_str = start.day_of_month().to_string();
        // Translators:
        // this is the format string for representing a date consisting of a month
        // name and a date of month.
        c_format(
            &gettext("from %1$s %2$s"),
            &[&gettext(MONTH_NAMES[start.month() as usize - 1]), &day_number_str],
        )
    };

    let n_days = get_number_of_days_from_today(end);

    let end_date_str = if n_days == 0 {
        gettext("to Today")
    } else if n_days == -1 {
        gettext("to Tomorrow")
    } else if n_days == 1 {
        gettext("to Yesterday")
    } else if n_days < -1 && n_days > -8 {
        gettext(END_DATE_WEEKDAYS_STRINGS[end.day_of_week() as usize - 1])
    } else {
        let day_number_str = end.day_of_month().to_string();
        // Translators:
        // this is the format string for representing a date consisting of a month
        // name and a date of month.
        c_format(&gettext("to %1$s %2$s"), &[&gettext(MONTH_NAMES[end.month() as usize - 1]), &day_number_str])
    };

    // Translators: %1$s is the start date (e.g. "from Today") and %2$s is the end date (e.g. "to Tomorrow")
    c_format(&gettext("New Event %1$s %2$s"), &[&start_date_str, &end_date_str])
}

fn get_date_string_for_day(day: &glib::DateTime) -> String {
    let n_days = get_number_of_days_from_today(day);

    if n_days == 0 {
        gettext("New Event Today")
    } else if n_days == -1 {
        gettext("New Event Tomorrow")
    } else if n_days == 1 {
        gettext("New Event Yesterday")
    } else if n_days < -1 && n_days > -8 {
        gettext(EVENT_WEEKDAY_NAMES[day.day_of_week() as usize - 1])
    } else {
        let event_month = gettext(EVENT_MONTH_NAMES[day.month() as usize - 1]);
        c_format(&event_month, &[&day.day_of_month()])
    }
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-quick-add-popover.ui")]
    pub struct GcalQuickAddPopover {
        #[template_child]
        pub(super) add_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) calendars_list_box: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub(super) edit_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) summary_entry: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub(super) title_label: TemplateChild<gtk::Label>,

        // Internal data
        pub(super) range: RefCell<Option<GcalRange>>,

        pub(super) read_write_calendars_model: RefCell<Option<gio::ListModel>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalQuickAddPopover {
        const NAME: &'static str = "GcalQuickAddPopover";
        type Type = super::GcalQuickAddPopover;
        type ParentType = gtk::Popover;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalQuickAddPopover {
        /*
         * Callbacks
         */

        // Connected swapped in the template, so the popover comes first
        #[template_callback]
        fn row_selected_cb(&self, row: Option<&gtk::ListBoxRow>) {
            let Some(row) = row else {
                return;
            };

            let check_button = row
                .downcast_ref::<GcalCalendarRow>()
                .and_then(|row| row.first_suffix_child())
                .and_downcast::<gtk::CheckButton>()
                .expect("calendar rows have a check button");

            check_button.set_active(true);
        }

        // Connected swapped in the template, so the popover comes first
        #[template_callback]
        fn edit_or_create_event(&self, button: &gtk::Widget) {
            let range = self.range.borrow().clone().expect("GcalQuickAddPopover has a range");
            let range_start = range.start();
            let range_end = range.end();

            let context = gcal_default_application().context();
            let manager = context.manager();
            let selected_row = self.calendars_list_box.selected_row();
            let calendar = selected_row.and_downcast_ref::<GcalCalendarRow>().map(|row| row.calendar());

            let single_day = gcal_date_time_compare_date(Some(&range_end), Some(&range_start)) == 0;
            let all_day =
                gcal_date_time_compare_date(Some(&range_end), Some(&range_start)) > 1 || range_end == range_start;
            let tz = if all_day { glib::TimeZone::utc() } else { glib::TimeZone::local() };

            // Gather start date
            let date_start = glib::DateTime::new(
                &tz,
                range_start.year(),
                range_start.month(),
                range_start.day_of_month(),
                range_start.hour(),
                range_start.minute(),
                0.0,
            )
            .expect("a valid start date");

            // Gather date end. As in C, a day past the end of the month gives no end date,
            // and the component then ends a day after the start.
            let date_end = glib::DateTime::new(
                &tz,
                range_end.year(),
                range_end.month(),
                range_end.day_of_month() + if single_day && all_day { 1 } else { 0 },
                range_end.hour(),
                range_end.minute(),
                0.0,
            )
            .ok();

            // Gather the summary
            let summary = self.summary_entry.text();

            // Create an ECalComponent from the data above
            let component = gcal_util_build_component_from_details(&summary, &date_start, date_end.as_ref());

            let event = GcalEvent::new(calendar.as_ref(), &component).expect("a component with a start date");
            event.set_all_day(all_day);

            // If we clicked edit button, send a signal; otherwise, create the event
            if *button == *self.add_button {
                manager.create_event(&event);
            } else {
                self.obj().emit_by_name::<()>("edit-event", &[&event]);
            }

            self.obj().set_visible(false);
        }

        #[template_callback]
        fn summary_entry_text_changed(entry: &adw::EntryRow, _pspec: &glib::ParamSpec, popover: &super::GcalQuickAddPopover) {
            let is_valid_event_name = gcal_util_is_valid_event_name(&entry.text());

            if is_valid_event_name {
                entry.remove_css_class("error");
            } else {
                entry.add_css_class("error");
            }

            popover.imp().add_button.set_sensitive(is_valid_event_name);
        }

        #[template_callback]
        fn summary_entry_activated(entry: &adw::EntryRow, popover: &super::GcalQuickAddPopover) {
            let imp = popover.imp();

            if gcal_util_is_valid_event_name(&entry.text()) {
                imp.edit_or_create_event(&imp.add_button.get());
            } else {
                imp.edit_or_create_event(&imp.edit_button.get());
            }
        }

        // The C handler is the GTK function itself
        #[template_callback(name = "gtk_widget_grab_focus")]
        fn grab_focus_cb(widget: &gtk::Widget) {
            widget.grab_focus();
        }
    }

    impl GcalQuickAddPopover {
        /*
         * Utility functions
         */

        fn emit_changed(&self) {
            let model = self.read_write_calendars_model.borrow().clone();
            let filter = model.and_downcast::<gtk::FilterListModel>().and_then(|model| model.filter());

            if let Some(filter) = filter {
                filter.changed(gtk::FilterChange::Different);
            }
        }

        fn create_row_func(&self, calendar: &GcalCalendar) -> gtk::Widget {
            let obj = self.obj();
            let context = gcal_default_application().context();
            let manager = context.manager();

            let default_calendar = manager.default_calendar();

            // The check button
            let check_button = gtk::CheckButton::new();
            check_button.set_valign(gtk::Align::Center);
            check_button.set_can_focus(false);
            check_button.set_can_target(false);

            // Turn these check buttons into radio buttons
            if let Some(first_row) = self.calendars_list_box.first_child() {
                let first_check_button = first_row
                    .downcast_ref::<GcalCalendarRow>()
                    .and_then(|row| row.first_suffix_child())
                    .and_downcast::<gtk::CheckButton>();

                check_button.set_group(first_check_button.as_ref());
            }

            let row = GcalCalendarRow::new(calendar);
            row.add_header_class();
            row.add_suffix(&check_button);

            if default_calendar.as_ref() == Some(calendar) {
                self.calendars_list_box.select_row(Some(&row));
            }

            // Disconnected with the row, so binding the model again does not stack handlers
            for property in ["notify::visible", "notify::read-only"] {
                calendar.connect_closure(
                    property,
                    false,
                    glib::closure_local!(
                        #[watch(rename_to = _row)]
                        row,
                        #[weak]
                        obj,
                        move |_: GcalCalendar, _: glib::ParamSpec| {
                            obj.imp().emit_changed();
                        }
                    ),
                );
            }

            row.upcast()
        }

        pub(super) fn bind_model(&self) {
            let model = self.read_write_calendars_model.borrow().clone();
            let popover = self.obj().downgrade();

            self.calendars_list_box.bind_model(model.as_ref(), move |item| match popover.upgrade() {
                Some(popover) => {
                    let calendar = item.downcast_ref::<GcalCalendar>().expect("a GcalCalendar");
                    popover.imp().create_row_func(calendar)
                }
                None => gtk::ListBoxRow::new().upcast(),
            });
        }

        pub(super) fn update_header(&self) {
            let Some(range) = self.range.borrow().clone() else {
                return;
            };

            let range_start = range.start();
            let range_end = range.end();

            let multiday_or_timed = range.range_type() == GcalRangeType::Default
                || gcal_date_time_compare_date(Some(&range_start), Some(&range_end)) != 0;

            let title_date = if multiday_or_timed {
                let all_day = range.range_type() == GcalRangeType::DateOnly;

                if all_day && gcal_date_time_compare_date(Some(&range_end), Some(&range_start)) > 1 {
                    let end = range_end.add_days(-1).expect("date in the GDateTime range");

                    get_date_string_for_multiday(&range_start, &end)
                } else {
                    let context = gcal_default_application().context();
                    let time_format = context.time_format();

                    let hour_format = if time_format == GcalTimeFormat::Format24h { "%R" } else { "%I:%M %P" };

                    let start_hour = range_start.format(hour_format).map(String::from).unwrap_or_default();
                    let end_hour = range_end.format(hour_format).map(String::from).unwrap_or_default();

                    let event_date_name = get_date_string_for_day(&range_start);

                    if all_day {
                        event_date_name
                    } else {
                        // Translators: %1$s is the event name, %2$s is the start hour, and %3$s is the end hour.
                        // To avoid spurious line wrapping, use non-breaking space characters around the en dash.
                        c_format(&gettext("%1$s, %2$s – %3$s"), &[&event_date_name, &start_hour, &end_hour])
                    }
                }
            } else {
                get_date_string_for_day(&range_start)
            };

            self.title_label.set_label(&title_date);
        }

        pub(super) fn set_range(&self, range: Option<&GcalRange>) {
            let changed = match (self.range.borrow().as_ref(), range) {
                (None, None) => false,
                (Some(old), Some(range)) => old.compare(range) != 0,
                _ => true,
            };

            if changed {
                self.range.replace(range.cloned());

                self.update_header();

                self.obj().notify("range");
            }
        }
    }

    impl ObjectImpl for GcalQuickAddPopover {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                // Emitted when the user clicks 'Edit event' button.
                vec![Signal::builder("edit-event").param_types([GcalEvent::static_type()]).run_last().build()]
            })
        }

        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                // The range of the new event. C declares it as a GDateTime by mistake.
                vec![
                    glib::ParamSpecBoxed::builder::<GcalRange>("range")
                        .nick("Range of the new event")
                        .blurb("The range of the new event")
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "range" => self.range.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "range" => self.set_range(value.get::<Option<GcalRange>>().unwrap().as_ref()),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let context = gcal_default_application().context();
            let manager = context.manager();

            self.read_write_calendars_model
                .replace(Some(gcal_util_create_writable_calendars_model(&manager)));

            self.bind_model();

            // Connect to the manager signals and keep the list updates
            manager.connect_closure(
                "notify::default-calendar",
                false,
                glib::closure_local!(
                    #[watch]
                    obj,
                    move |_: GcalManager, _: glib::ParamSpec| {
                        obj.imp().bind_model();
                    }
                ),
            );

            context.connect_closure(
                "notify::time-format",
                false,
                glib::closure_local!(
                    #[watch]
                    obj,
                    move |_: GcalContext, _: glib::ParamSpec| {
                        obj.imp().update_header();
                    }
                ),
            );
        }
    }

    impl WidgetImpl for GcalQuickAddPopover {}

    impl PopoverImpl for GcalQuickAddPopover {
        fn closed(&self) {
            // Clear text
            self.summary_entry.set_text("");

            // Remove "error" class
            self.summary_entry.remove_css_class("error");

            self.range.replace(None);

            self.bind_model();
        }
    }
}

glib::wrapper! {
    pub struct GcalQuickAddPopover(ObjectSubclass<imp::GcalQuickAddPopover>)
        @extends gtk::Popover, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native, gtk::ShortcutManager;
}

impl GcalQuickAddPopover {
    pub fn new() -> GcalQuickAddPopover {
        glib::Object::new()
    }

    /// `None` until `set_range` is called.
    pub fn range(&self) -> Option<GcalRange> {
        self.imp().range.borrow().clone()
    }

    /// Sets the range of the to-be-created event.
    pub fn set_range(&self, range: &GcalRange) {
        self.imp().set_range(Some(range));
    }

    /// "edit-event" with the new, unsaved event.
    pub fn connect_edit_event<F: Fn(&Self, &GcalEvent) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("edit-event", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            let event = args[1].get::<GcalEvent>().unwrap();
            f(&obj, &event);
            None
        })
    }
}

impl Default for GcalQuickAddPopover {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn days_from_now(days: i32) -> glib::DateTime {
        glib::DateTime::now_local().unwrap().add_days(days).unwrap()
    }

    fn weekday_name(dt: &glib::DateTime) -> String {
        dt.format("%A").unwrap().to_string()
    }

    #[test]
    fn date_string_for_day() {
        assert_eq!(get_date_string_for_day(&days_from_now(0)), "New Event Today");
        assert_eq!(get_date_string_for_day(&days_from_now(1)), "New Event Tomorrow");
        assert_eq!(get_date_string_for_day(&days_from_now(-1)), "New Event Yesterday");

        let in_three_days = days_from_now(3);
        assert_eq!(
            get_date_string_for_day(&in_three_days),
            format!("New Event next {}", weekday_name(&in_three_days))
        );

        let date = days_from_now(-30);
        assert_eq!(
            get_date_string_for_day(&date),
            format!("New Event on {} {}", MONTH_NAMES[date.month() as usize - 1], date.day_of_month())
        );
    }

    #[test]
    fn date_string_for_multiday() {
        assert_eq!(
            get_date_string_for_multiday(&days_from_now(0), &days_from_now(1)),
            "New Event from Today to Tomorrow"
        );
        assert_eq!(
            get_date_string_for_multiday(&days_from_now(-1), &days_from_now(0)),
            "New Event from Yesterday to Today"
        );

        let start = days_from_now(2);
        let end = days_from_now(20);
        assert_eq!(
            get_date_string_for_multiday(&start, &end),
            format!(
                "New Event from next {} to {} {}",
                weekday_name(&start),
                MONTH_NAMES[end.month() as usize - 1],
                end.day_of_month()
            )
        );
    }
}

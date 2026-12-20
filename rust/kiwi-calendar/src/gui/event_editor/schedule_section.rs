// gcal-schedule-section.c
//
// Copyright 2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use std::cell::{OnceCell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use eds::prelude::*;

use crate::core::context::GcalContext;
use crate::core::event::GcalEvent;
use crate::core::recurrence::{GcalRecurrence, GcalRecurrenceFrequency, GcalRecurrenceLimitType};
use crate::enums::GcalTimeFormat;
use crate::gui::event_editor::date_chooser_row::GcalDateChooserRow;
use crate::gui::event_editor::date_time_chooser::{GcalDateTimeChooser, gcal_template_handler_id};
use crate::gui::event_editor::event_editor_dialog::GcalEventEditorDialog;
use crate::gui::event_editor::event_editor_section::{
    GcalEventEditorSection, GcalEventEditorSectionExt, GcalEventEditorSectionImpl,
};
use crate::gui::event_editor::event_schedule::GcalEventSchedule;
use crate::utils::utils::gcal_default_application;

/// Desired state of the widgets, computed from GcalEventSchedule.
///
/// There is some subtle logic to decide how to update the widgets based on how
/// each of them causes the GcalEventSchedule to be modified.  We encapsulate
/// the desired state in this struct, so we can have tests for it.
#[derive(Debug)]
struct WidgetState {
    schedule_type_all_day: bool,
    // Only read by the tests, as in C.
    #[cfg_attr(not(test), allow(dead_code))]
    date_widgets_visible: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    date_time_widgets_visible: bool,

    time_format: GcalTimeFormat,

    // Note that the displayed date/time may not correspond to the real data in the
    // GcalEventSchedule.  See the comment in widget_state_from_values().
    date_time_start: Option<glib::DateTime>,
    date_time_end: Option<glib::DateTime>,

    recurrence: RecurrenceState,
}

#[derive(Debug, Default)]
struct RecurrenceState {
    duration_combo_visible: bool,
    number_of_occurrences_visible: bool,
    until_date_visible: bool,
    frequency: GcalRecurrenceFrequency,
    limit_type: GcalRecurrenceLimitType,
    limit_count: u32,
    limit_until: Option<glib::DateTime>,
}

fn widget_state_from_values(values: &GcalEventSchedule) -> WidgetState {
    let (date_time_start, date_time_end) = match (&values.curr.date_start, &values.curr.date_end) {
        (Some(date_start), Some(date_end)) => {
            let date_time_end = if values.curr.all_day {
                // While in iCalendar a single-day all-day event goes from $day to $day+1, we don't
                // want to show the user a single-day all-day event as starting on Feb 1 and ending
                // on Feb 2, for example.
                //
                // So, we maintain the "real" data in GcalEventSchedule with the $day+1 as iCalendar wants,
                // but for display purposes, we subtract a day from the end date to show the expected thing to the
                // user.  When the widget changes, we add the day back - see gcal_schedule_values_set_end_date().
                //
                // See https://bugzilla.gnome.org/show_bug.cgi?id=769300 for the original bug about this.
                //
                // Keep in sync with gcal_schedule_values_set_end_date().
                date_end.add_days(-1).ok()
            } else {
                Some(date_end.clone())
            };

            (Some(date_start.clone()), date_time_end)
        }

        // The event editor can be instantiated but not shown yet, and we may get a
        // notification that the time_format changed.  In that case, the event will not be
        // set yet, and so the dates will not be set either - hence the test above for
        // date_start and date_end not being None.  Handle that by setting None dates for
        // the widgets.
        _ => (None, None),
    };

    let recurrence = match &values.curr.recur {
        Some(recur) if recur.frequency != GcalRecurrenceFrequency::NoRepeat => {
            let mut state = RecurrenceState {
                duration_combo_visible: true,
                frequency: recur.frequency,
                limit_type: recur.limit_type,
                ..Default::default()
            };

            match recur.limit_type {
                GcalRecurrenceLimitType::Count => {
                    state.limit_count = recur.limit.count;
                    state.number_of_occurrences_visible = true;
                }

                GcalRecurrenceLimitType::Until => {
                    state.until_date_visible = true;
                    state.limit_until = recur.limit.until.clone();
                }

                GcalRecurrenceLimitType::Forever => {
                    state.limit_count = 0;
                }
            }

            state
        }

        _ => RecurrenceState {
            duration_combo_visible: false,
            number_of_occurrences_visible: false,
            until_date_visible: false,
            frequency: GcalRecurrenceFrequency::NoRepeat,
            limit_type: GcalRecurrenceLimitType::Forever,
            limit_count: 0,
            limit_until: None,
        },
    };

    WidgetState {
        schedule_type_all_day: values.curr.all_day,
        date_widgets_visible: values.curr.all_day,
        date_time_widgets_visible: !values.curr.all_day,
        time_format: values.time_format,
        date_time_start,
        date_time_end,
        recurrence,
    }
}

/// The template handlers C blocks while updating the widgets.
struct TemplateHandlers {
    start_date: glib::SignalHandlerId,
    end_date: glib::SignalHandlerId,
    start_date_time: glib::SignalHandlerId,
    end_date_time: glib::SignalHandlerId,
    number_of_occurrences: glib::SignalHandlerId,
    until_date: glib::SignalHandlerId,
}

fn same_date_time(dt1: Option<&glib::DateTime>, dt2: Option<&glib::DateTime>) -> bool {
    match (dt1, dt2) {
        (Some(dt1), Some(dt2)) => dt1 == dt2 && dt1.timezone().identifier() == dt2.timezone().identifier(),
        (None, None) => true,
        _ => false,
    }
}

/// Whether applying `values2` over `values1` would change nothing.
fn same_schedule(values1: &GcalEventSchedule, values2: &GcalEventSchedule) -> bool {
    values1.time_format == values2.time_format
        && values1.curr.all_day == values2.curr.all_day
        && same_date_time(values1.curr.date_start.as_ref(), values2.curr.date_start.as_ref())
        && same_date_time(values1.curr.date_end.as_ref(), values2.curr.date_end.as_ref())
        && GcalRecurrence::is_equal(values1.curr.recur.as_ref(), values2.curr.recur.as_ref())
}

fn remove_recurrence_properties(event: &GcalEvent) {
    let comp = event.component();

    comp.set_recurid(None);
    comp.set_rrules(&[]);
    comp.commit_sequence();
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-schedule-section.ui")]
    pub struct GcalScheduleSection {
        pub(super) values: RefCell<Option<GcalEventSchedule>>,

        #[template_child]
        pub(super) schedule_type_stack: TemplateChild<adw::ViewStack>,
        #[template_child]
        pub(super) start_date_row: TemplateChild<GcalDateChooserRow>,
        #[template_child]
        pub(super) end_date_row: TemplateChild<GcalDateChooserRow>,
        #[template_child]
        pub(super) start_date_time_chooser: TemplateChild<GcalDateTimeChooser>,
        #[template_child]
        pub(super) end_date_time_chooser: TemplateChild<GcalDateTimeChooser>,
        #[template_child]
        pub(super) number_of_occurrences_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub(super) repeat_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub(super) repeat_duration_combo: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub(super) until_date_row: TemplateChild<GcalDateChooserRow>,

        pub(super) schedule_type_handler: OnceCell<glib::SignalHandlerId>,
        // The template handlers C blocks with g_signal_handlers_block_by_func()
        pub(super) handlers: OnceCell<TemplateHandlers>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalScheduleSection {
        const NAME: &'static str = "GcalScheduleSection";
        type Type = super::GcalScheduleSection;
        type ParentType = GcalEventEditorSection;

        fn class_init(klass: &mut Self::Class) {
            // GtkBuilder cannot resolve Rust types by name; register what the template names.
            GcalDateTimeChooser::ensure_type();
            GcalDateChooserRow::ensure_type();
            GcalEventEditorDialog::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalScheduleSection {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_start_date_changed_cb(_widget: &gtk::Widget, _pspec: &glib::ParamSpec, this: &super::GcalScheduleSection) {
            let imp = this.imp();

            let start = imp.start_date_row.date();
            let updated = imp.current_values().set_start_date(&start);
            imp.update_if_changed(updated);
        }

        #[template_callback]
        fn on_end_date_changed_cb(_widget: &gtk::Widget, _pspec: &glib::ParamSpec, this: &super::GcalScheduleSection) {
            let imp = this.imp();

            let end = imp.end_date_row.date();
            let updated = imp.current_values().set_end_date(&end);
            imp.update_if_changed(updated);
        }

        #[template_callback]
        fn on_start_date_time_changed_cb(
            _widget: &gtk::Widget,
            _pspec: &glib::ParamSpec,
            this: &super::GcalScheduleSection,
        ) {
            let imp = this.imp();

            let start = imp.start_date_time_chooser.date_time();
            let updated = imp.current_values().set_start_date_time(&start);
            imp.update_if_changed(updated);
        }

        #[template_callback]
        fn on_end_date_time_changed_cb(
            _widget: &gtk::Widget,
            _pspec: &glib::ParamSpec,
            this: &super::GcalScheduleSection,
        ) {
            let imp = this.imp();

            let end = imp.end_date_time_chooser.date_time();
            let updated = imp.current_values().set_end_date_time(&end);
            imp.update_if_changed(updated);
        }

        #[template_callback]
        fn on_number_of_occurrences_changed_cb(&self) {
            let count = self.number_of_occurrences_row.value() as i32;
            let updated = self.current_values().set_recurrence_count(count as u32);
            self.update_from_event_schedule(updated);
        }

        #[template_callback]
        fn on_until_date_changed_cb(&self) {
            let until = self.until_date_row.date();
            let updated = self.current_values().set_recurrence_until(&until);
            self.update_if_changed(updated);
        }

        #[template_callback]
        fn on_repeat_duration_changed_cb(
            _widget: &gtk::Widget,
            _pspec: &glib::ParamSpec,
            this: &super::GcalScheduleSection,
        ) {
            let imp = this.imp();

            if imp.recurrence_frequency() != GcalRecurrenceFrequency::NoRepeat {
                let limit_type = imp.recurence_limit_type();
                let updated = imp.current_values().set_recur_limit_type(limit_type);
                imp.update_from_event_schedule(updated);
            }
        }

        #[template_callback]
        fn on_repeat_type_changed_cb(_widget: &gtk::Widget, _pspec: &glib::ParamSpec, this: &super::GcalScheduleSection) {
            let imp = this.imp();

            let frequency = imp.recurrence_frequency();
            let updated = imp.current_values().set_recur_frequency(frequency);
            imp.update_from_event_schedule(updated);
        }
    }

    impl GcalScheduleSection {
        /*
         * Auxiliary methods
         */

        pub(super) fn current_values(&self) -> GcalEventSchedule {
            self.values.borrow().clone().expect("schedule values are set")
        }

        fn all_day_selected(&self) -> bool {
            let active = self.schedule_type_stack.visible_child_name();
            active.as_deref() == Some("all-day")
        }

        fn handlers(&self) -> &TemplateHandlers {
            self.handlers.get().expect("found in constructed()")
        }

        fn block_date_signals(&self) {
            let handlers = self.handlers();

            self.start_date_row.block_signal(&handlers.start_date);
            self.end_date_row.block_signal(&handlers.end_date);

            self.start_date_time_chooser.block_signal(&handlers.start_date_time);
            self.end_date_time_chooser.block_signal(&handlers.end_date_time);
        }

        fn unblock_date_signals(&self) {
            let handlers = self.handlers();

            self.end_date_time_chooser.unblock_signal(&handlers.end_date_time);
            self.start_date_time_chooser.unblock_signal(&handlers.start_date_time);

            self.end_date_row.unblock_signal(&handlers.end_date);
            self.start_date_row.unblock_signal(&handlers.start_date);
        }

        fn update_widgets(&self, state: &WidgetState) {
            let schedule_type_handler = self.schedule_type_handler.get().expect("connected in constructed()");
            let handlers = self.handlers();

            self.schedule_type_stack.block_signal(schedule_type_handler);
            self.number_of_occurrences_row.block_signal(&handlers.number_of_occurrences);
            self.until_date_row.block_signal(&handlers.until_date);
            self.block_date_signals();

            self.schedule_type_stack
                .set_visible_child_name(if state.schedule_type_all_day { "all-day" } else { "time-slot" });

            self.start_date_time_chooser.set_time_format(state.time_format);
            self.end_date_time_chooser.set_time_format(state.time_format);

            // date
            if let Some(date_time_start) = &state.date_time_start {
                self.start_date_row.set_date(date_time_start);
                self.start_date_time_chooser.set_date_time(date_time_start);
            }

            if let Some(date_time_end) = &state.date_time_end {
                self.end_date_row.set_date(date_time_end);
                self.end_date_time_chooser.set_date_time(date_time_end);
            }

            // Recurrences
            self.repeat_duration_combo.set_visible(state.recurrence.duration_combo_visible);

            self.repeat_combo.set_selected(state.recurrence.frequency as u32);
            self.repeat_duration_combo.set_selected(state.recurrence.limit_type as u32);

            if state.recurrence.until_date_visible
                && let Some(limit_until) = &state.recurrence.limit_until
            {
                self.until_date_row.set_date(limit_until);
            }
            self.until_date_row.set_visible(state.recurrence.until_date_visible);

            if state.recurrence.number_of_occurrences_visible {
                glib::g_print!("update widgets: limit_count = {}\n", state.recurrence.limit_count);
                self.number_of_occurrences_row.set_value(state.recurrence.limit_count as f64);
            }
            self.number_of_occurrences_row
                .set_visible(state.recurrence.number_of_occurrences_visible);

            self.unblock_date_signals();
            self.until_date_row.unblock_signal(&handlers.until_date);
            self.number_of_occurrences_row.unblock_signal(&handlers.number_of_occurrences);
            self.schedule_type_stack.unblock_signal(schedule_type_handler);
        }

        /// Recomputes and sets the widget state.  Assumes self.values has already been updated.
        fn refresh(&self) {
            let state = widget_state_from_values(&self.current_values());
            self.update_widgets(&state);
        }

        /// Updates the widgets, and the current values, from the specified ones.
        ///
        /// This replaces the current values with new ones.
        pub(super) fn update_from_event_schedule(&self, values: GcalEventSchedule) {
            let event = self.obj().event();

            self.values.replace(Some(values.clone()));

            if let Some(event) = event {
                event.set_all_day(values.curr.all_day);
                if let Some(date_start) = &values.curr.date_start {
                    event.set_date_start(date_start);
                }
                if let Some(date_end) = &values.curr.date_end {
                    event.set_date_end(date_end);
                }

                // Only apply the new recurrence if it's different from the old one.
                // We don't unconditionally set the recurrence since remove_recurrence_properties()
                // will actually remove all the rrules, not just *a* unique one.
                //
                // That is, here we allow for future support for more than one rrule
                // in the event, given the current capabilities of kiwi-calendar.
                if !GcalRecurrence::is_equal(values.curr.recur.as_ref(), event.recurrence().as_ref()) {
                    remove_recurrence_properties(&event);

                    if let Some(recur) = &values.curr.recur {
                        event.set_recurrence(Some(recur));
                    }
                }
            }

            self.refresh();
        }

        /// For the handlers of the date rows and choosers: update_widgets() sets them again, and as
        /// Rust objects their nested "notify" restarts the emission that called the handler (see
        /// gcal_template_handler_id()). The second run finds nothing to change and stops here.
        fn update_if_changed(&self, values: GcalEventSchedule) {
            if same_schedule(&self.current_values(), &values) {
                return;
            }

            self.update_from_event_schedule(values);
        }

        fn recurence_limit_type(&self) -> GcalRecurrenceLimitType {
            let item = self.repeat_duration_combo.selected();

            match item {
                0 => GcalRecurrenceLimitType::Forever,
                1 => GcalRecurrenceLimitType::Count,
                2 => GcalRecurrenceLimitType::Until,
                _ => panic!("invalid recurrence limit type {item}"),
            }
        }

        fn recurrence_frequency(&self) -> GcalRecurrenceFrequency {
            let item = self.repeat_combo.selected();

            match item {
                0 => GcalRecurrenceFrequency::NoRepeat,
                1 => GcalRecurrenceFrequency::Daily,
                2 => GcalRecurrenceFrequency::MonFri,
                3 => GcalRecurrenceFrequency::Weekly,
                4 => GcalRecurrenceFrequency::Monthly,
                5 => GcalRecurrenceFrequency::Yearly,
                6 => GcalRecurrenceFrequency::Other,
                _ => panic!("invalid recurrence frequency {item}"),
            }
        }

        fn on_schedule_type_changed_cb(&self) {
            let all_day = self.all_day_selected();
            let updated = self.current_values().set_all_day(all_day);
            self.update_from_event_schedule(updated);
        }

        fn on_time_format_changed_cb(&self, context: &GcalContext) {
            // Apparently we can be notified that the time format changed, even when
            // there has not been an event set yet.  This breaks the code downstream.
            if self.obj().event().is_some() {
                let time_format = context.time_format();

                let updated = self.current_values().set_time_format(time_format);

                self.update_from_event_schedule(updated);
            }
        }
    }

    impl ObjectImpl for GcalScheduleSection {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let context = gcal_default_application().context();

            let handlers = TemplateHandlers {
                start_date: gcal_template_handler_id(&*self.start_date_row, "notify::date"),
                end_date: gcal_template_handler_id(&*self.end_date_row, "notify::date"),
                start_date_time: gcal_template_handler_id(&*self.start_date_time_chooser, "notify::date-time"),
                end_date_time: gcal_template_handler_id(&*self.end_date_time_chooser, "notify::date-time"),
                number_of_occurrences: gcal_template_handler_id(&*self.number_of_occurrences_row, "notify::value"),
                until_date: gcal_template_handler_id(&*self.until_date_row, "notify::date"),
            };
            if self.handlers.set(handlers).is_err() {
                unreachable!("constructed once");
            }

            let handler = self.schedule_type_stack.connect_visible_child_name_notify(glib::clone!(
                #[weak]
                obj,
                move |_| obj.imp().on_schedule_type_changed_cb()
            ));
            self.schedule_type_handler.set(handler).expect("constructed once");

            // g_signal_connect_object(): the closure is invalidated with the section.
            context.connect_closure(
                "notify::time-format",
                false,
                glib::closure_local!(
                    #[watch]
                    obj,
                    move |context: GcalContext, _pspec: glib::ParamSpec| obj.imp().on_time_format_changed_cb(&context)
                ),
            );
        }
    }

    impl WidgetImpl for GcalScheduleSection {}
    impl PreferencesGroupImpl for GcalScheduleSection {}

    impl GcalEventEditorSectionImpl for GcalScheduleSection {
        fn event_set_cb(&self, event: Option<&GcalEvent>) {
            let context = gcal_default_application().context();

            let time_format = context.time_format();
            self.values.replace(Some(GcalEventSchedule::from_event(event, time_format)));

            if event.is_some() {
                self.refresh();
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalScheduleSection(ObjectSubclass<imp::GcalScheduleSection>)
        @extends GcalEventEditorSection, adw::PreferencesGroup, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

// gcal_schedule_section_add_tests(), run by gcal_tests_add_internals() in C.
#[cfg(test)]
mod tests {
    use super::*;

    // /event_editor/schedule_section/all_day_displays_sensible_dates_and_roundtrips
    #[test]
    fn all_day_displays_sensible_dates_and_roundtrips() {
        // Start with this, per iCalendar's convention for a single-day all-day event:
        //
        //   start = midnight
        //   end = next midnight
        //   all_day = true
        //
        // Then, pass that on to the widgets, and check that they display the same date for start/end,
        // since users see "all day, start=2025/03/03, end=2025/03/03" and think sure, a single all-day.
        //
        // Then, change the end date to one day later, to get a two-day event.
        //
        // Check that the values gets back end = (start + 2 days)

        let values = GcalEventSchedule::with_date_times("20250303T00:00:00-06:00", "20250304T00:00:00-06:00", true);

        // Compute the widget state from the values; check the displayed dates (should be the same)

        let state = widget_state_from_values(&values);

        assert!(state.schedule_type_all_day);
        assert!(state.date_widgets_visible);
        assert!(!state.date_time_widgets_visible);

        let start = state.date_time_start.as_ref().unwrap();
        assert_eq!(start.year(), 2025);
        assert_eq!(start.month(), 3);
        assert_eq!(start.day_of_month(), 3);

        let end = state.date_time_end.as_ref().unwrap();
        assert_eq!(end.year(), 2025);
        assert_eq!(end.month(), 3);
        assert_eq!(end.day_of_month(), 3);

        // Add a day to the end date

        let displayed_end_date_plus_one_day = glib::DateTime::from_iso8601("20250304T00:00:00-06:00", None).unwrap();
        let new_values = values.set_end_date(&displayed_end_date_plus_one_day);

        // Check the real iCalendar value for the new date, should be different from the displayed value

        assert_eq!(new_values.curr.date_end.as_ref().unwrap().day_of_month(), 5);

        // Roundtrip back to widgets and check the displayed value

        let new_state = widget_state_from_values(&new_values);
        assert_eq!(new_state.date_time_end.as_ref().unwrap().day_of_month(), 4);
    }

    // /event_editor/schedule_section/turning_on_recurrence_count_turns_on_its_widget
    #[test]
    fn turning_on_recurrence_count_turns_on_its_widget() {
        // Start with some configuration
        let values = GcalEventSchedule::with_date_times("20250411T10:00:00-06:00", "20250411T11:30:00-06:00", false);

        // Turn on recurrence
        let with_recur = values.set_recur_frequency(GcalRecurrenceFrequency::Daily);

        // Set it to "count"
        let with_count = with_recur.set_recur_limit_type(GcalRecurrenceLimitType::Count);

        let state = widget_state_from_values(&with_count);
        assert!(state.recurrence.duration_combo_visible);
        assert!(state.recurrence.number_of_occurrences_visible);
        assert!(!state.recurrence.until_date_visible);
    }

    // /event_editor/schedule_section/turning_on_recurrence_until_turns_on_its_widget
    #[test]
    fn turning_on_recurrence_until_turns_on_its_widget() {
        // Start with some configuration
        let values = GcalEventSchedule::with_date_times("20250411T10:00:00-06:00", "20250411T11:30:00-06:00", false);

        // Turn on recurrence
        let with_recur = values.set_recur_frequency(GcalRecurrenceFrequency::Daily);

        // Set it to "count"
        let with_until = with_recur.set_recur_limit_type(GcalRecurrenceLimitType::Until);

        let state = widget_state_from_values(&with_until);
        assert!(state.recurrence.duration_combo_visible);
        assert!(!state.recurrence.number_of_occurrences_visible);
        assert!(state.recurrence.until_date_visible);
    }
}

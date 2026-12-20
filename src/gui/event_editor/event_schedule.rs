// gcal-event-schedule.c - immutable struct for the date and recurrence values of an event
//
// Copyright 2025 Federico Mena Quintero <federico@gnome.org>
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

use crate::core::event::GcalEvent;
use crate::core::recurrence::{GcalRecurrence, GcalRecurrenceFrequency, GcalRecurrenceLimitType};
use crate::enums::GcalTimeFormat;

/// Values from a GcalEvent that the schedule section can manipulate.
///
/// We keep an immutable copy of the original event's values, and later generate
/// a new GcalScheduleValues with the updated data from the widgetry.
/// `gcal_schedule_values_copy` is `Clone`.
#[derive(Debug, Clone, Default)]
pub struct GcalScheduleValues {
    pub all_day: bool,
    pub date_start: Option<glib::DateTime>,
    pub date_end: Option<glib::DateTime>,
    pub recur: Option<GcalRecurrence>,
}

/// The schedule as loaded from the event (`orig`) and as edited (`curr`). Values are
/// immutable: every `set_*` returns a changed copy. `gcal_event_schedule_free` is `Drop`.
#[derive(Debug, Clone)]
pub struct GcalEventSchedule {
    /// original values from event
    pub orig: GcalScheduleValues,
    /// current values, as modified by actions from widgets
    pub curr: GcalScheduleValues,
    /// copied from GcalContext to avoid a dependency on it
    pub time_format: GcalTimeFormat,
}

impl GcalScheduleValues {
    fn start(&self) -> &glib::DateTime {
        self.date_start.as_ref().expect("schedule values have a start date")
    }

    fn end(&self) -> &glib::DateTime {
        self.date_end.as_ref().expect("schedule values have an end date")
    }
}

fn date_time_new(
    tz: &glib::TimeZone,
    year: i32,
    month: i32,
    day: i32,
    hour: i32,
    minute: i32,
    seconds: f64,
) -> glib::DateTime {
    glib::DateTime::new(tz, year, month, day, hour, minute, seconds).expect("valid date")
}

fn date_time_new_local(year: i32, month: i32, day: i32, hour: i32, minute: i32, seconds: f64) -> glib::DateTime {
    glib::DateTime::from_local(year, month, day, hour, minute, seconds).expect("valid date")
}

fn add_days(dt: &glib::DateTime, days: i32) -> glib::DateTime {
    dt.add_days(days).expect("date in range")
}

fn add_hours(dt: &glib::DateTime, hours: i32) -> glib::DateTime {
    dt.add_hours(hours).expect("date in range")
}

fn to_timezone(dt: &glib::DateTime, tz: &glib::TimeZone) -> glib::DateTime {
    dt.to_timezone(tz).expect("date in range")
}

fn recur_change_frequency(old_recur: Option<&GcalRecurrence>, frequency: GcalRecurrenceFrequency) -> Option<GcalRecurrence> {
    if frequency == GcalRecurrenceFrequency::NoRepeat {
        // Invariant: GCAL_RECURRENCE_NO_REPEAT is reduced to a None recurrence
        None
    } else {
        let mut new_recur = match old_recur {
            Some(old_recur) => old_recur.clone(),
            None => GcalRecurrence::new(),
        };

        new_recur.frequency = frequency;

        Some(new_recur)
    }
}

fn recur_change_limit_type(
    old_recur: Option<&GcalRecurrence>,
    limit_type: GcalRecurrenceLimitType,
    date_start: Option<&glib::DateTime>,
) -> GcalRecurrence {
    // An old recurrence would already be present with something other than GCAL_RECURRENCE_NO_REPEAT
    let old_recur = old_recur.expect("an old recurrence is present");
    assert_ne!(old_recur.frequency, GcalRecurrenceFrequency::NoRepeat);

    let mut new_recur = old_recur.clone();

    if limit_type == old_recur.limit_type {
        return new_recur;
    }

    new_recur.limit_type = limit_type;

    match limit_type {
        GcalRecurrenceLimitType::Forever => {}

        GcalRecurrenceLimitType::Count => {
            // Other policies are possible.  This is just "more than once".
            new_recur.limit.count = 2;
        }

        GcalRecurrenceLimitType::Until => {
            // Again, other policies are possible.  For now, leave the decision to the user.
            new_recur.limit.until = Some(date_start.expect("a start date").clone());
        }
    }

    new_recur
}

/// Builds new GcalScheduleValues from two ISO 8601 date-times; be sure to include your
/// timezone if you need it. This function is just to be used from tests.
fn values_with_date_times(start: &str, end: &str, all_day: bool) -> GcalScheduleValues {
    let start_date = glib::DateTime::from_iso8601(start, None).expect("valid ISO 8601 start");
    let end_date = glib::DateTime::from_iso8601(end, None).expect("valid ISO 8601 end");

    assert!(start_date < end_date);

    GcalScheduleValues {
        all_day,
        date_start: Some(start_date),
        date_end: Some(end_date),
        recur: None,
    }
}

impl GcalEventSchedule {
    /// Extracts the values from `event` that are needed to populate GcalScheduleSection.
    /// Empty values when `event` is `None`.
    pub fn from_event(event: Option<&GcalEvent>, time_format: GcalTimeFormat) -> GcalEventSchedule {
        let mut values = GcalScheduleValues::default();

        if let Some(event) = event {
            values.all_day = event.all_day();
            values.date_start = Some(event.date_start());
            values.date_end = Some(event.date_end());
            values.recur = event.recurrence();
        }

        GcalEventSchedule {
            orig: values.clone(),
            curr: values,
            time_format,
        }
    }

    pub fn set_all_day(&self, all_day: bool) -> GcalEventSchedule {
        let mut copy = self.clone();

        if all_day == self.curr.all_day {
            return copy;
        }

        if all_day {
            // We are switching from a time-slot event to an all-day one.  If we had
            //
            //   date_start = $day1 + $time
            //   date_end   = $day2 + $time
            //
            // we want to switch to
            //
            //   date_start = $day1 + 00:00 (midnight)
            //   date_end   = $day2 + 1 day + 00:00 (midnight of the next day)

            let start = self.curr.start();
            let end = self.curr.end();

            let new_start = date_time_new(&start.timezone(), start.year(), start.month(), start.day_of_month(), 0, 0, 0.0);

            let tmp = date_time_new(&end.timezone(), end.year(), end.month(), end.day_of_month(), 0, 0, 0.0);
            let new_end = add_days(&tmp, 1);

            copy.curr.date_start = Some(new_start);
            copy.curr.date_end = Some(new_end);
        } else {
            // We are switching from an all-day event to a time-slot one.  In this case,
            // we want to preserve the current dates but if the original event was
            // time-slot, restore the times of the latter.

            let start = self.curr.start();
            let end = self.curr.end();

            let tmp_end = add_days(end, -1);

            let (new_start, new_end) = if self.orig.all_day {
                let mut end_hour = 0;

                let new_start = date_time_new_local(start.year(), start.month(), start.day_of_month(), 0, 0, 0.0);

                if start.year() == tmp_end.year()
                    && start.month() == tmp_end.month()
                    && start.day_of_month() == tmp_end.day_of_month()
                {
                    end_hour = 1;
                }

                let new_end =
                    date_time_new_local(tmp_end.year(), tmp_end.month(), tmp_end.day_of_month(), end_hour, 0, 0.0);

                (new_start, new_end)
            } else {
                let orig_start = self.orig.start();
                let orig_end = self.orig.end();

                let new_start = date_time_new(
                    &start.timezone(),
                    start.year(),
                    start.month(),
                    start.day_of_month(),
                    orig_start.hour(),
                    orig_start.minute(),
                    orig_start.seconds(),
                );

                let new_end = date_time_new(
                    &tmp_end.timezone(),
                    tmp_end.year(),
                    tmp_end.month(),
                    tmp_end.day_of_month(),
                    orig_end.hour(),
                    orig_end.minute(),
                    orig_end.seconds(),
                );

                (new_start, new_end)
            };

            copy.curr.date_start = Some(new_start);
            copy.curr.date_end = Some(new_end);
        }

        copy.curr.all_day = all_day;
        copy
    }

    pub fn set_time_format(&self, time_format: GcalTimeFormat) -> GcalEventSchedule {
        let mut copy = self.clone();

        copy.time_format = time_format;
        copy
    }

    /// The start_date_row widget has changed.  We need to sync it to the values and
    /// adjust the other values based on it.
    pub fn set_start_date(&self, start: &glib::DateTime) -> GcalEventSchedule {
        let mut copy = self.clone();

        copy.curr.date_start = Some(start.clone());

        if start > copy.curr.end() {
            copy.curr.date_end = Some(start.clone());
        }

        copy
    }

    /// The end_date_row widget has changed.  We need to sync it to the values and
    /// adjust the other values based on it.
    pub fn set_end_date(&self, end: &glib::DateTime) -> GcalEventSchedule {
        let mut copy = self.clone();

        if copy.curr.all_day {
            // See the comment "While in iCalendar..." in widget_state_from_values().  Here we
            // take the human-readable end-date, and turn it into the appropriate value for
            // iCalendar.
            let fake_end_date = add_days(end, 1);
            copy.curr.date_end = Some(fake_end_date);
        } else {
            copy.curr.date_end = Some(end.clone());
        }

        if copy.curr.start() > end {
            copy.curr.date_start = Some(end.clone());
        }

        copy
    }

    pub fn set_start_date_time(&self, start: &glib::DateTime) -> GcalEventSchedule {
        let mut copy = self.clone();

        copy.curr.date_start = Some(start.clone());

        if start > copy.curr.end() {
            let end_tz = copy.curr.end().timezone();
            let new_end = add_hours(start, 1);
            let new_end_in_end_tz = to_timezone(&new_end, &end_tz);

            copy.curr.date_end = Some(new_end_in_end_tz);
        }

        copy
    }

    pub fn set_end_date_time(&self, end: &glib::DateTime) -> GcalEventSchedule {
        let mut copy = self.clone();

        copy.curr.date_end = Some(end.clone());

        if copy.curr.start() > end {
            let start_tz = copy.curr.start().timezone();
            let new_start = add_hours(end, -1);
            let new_start_in_start_tz = to_timezone(&new_start, &start_tz);

            copy.curr.date_start = Some(new_start_in_start_tz);
        }

        copy
    }

    pub fn set_recur_frequency(&self, frequency: GcalRecurrenceFrequency) -> GcalEventSchedule {
        let mut copy = self.clone();

        copy.curr.recur = recur_change_frequency(copy.curr.recur.as_ref(), frequency);

        copy
    }

    pub fn set_recur_limit_type(&self, limit_type: GcalRecurrenceLimitType) -> GcalEventSchedule {
        let mut copy = self.clone();

        let new_recur = recur_change_limit_type(copy.curr.recur.as_ref(), limit_type, self.curr.date_start.as_ref());
        copy.curr.recur = Some(new_recur);

        copy
    }

    /// `curr.recur` must be set.
    pub fn set_recurrence_count(&self, count: u32) -> GcalEventSchedule {
        let mut copy = self.clone();

        // An old recurrence would already be present
        let recur = copy.curr.recur.as_mut().expect("a recurrence is present");
        assert_ne!(recur.frequency, GcalRecurrenceFrequency::NoRepeat);
        assert_eq!(recur.limit_type, GcalRecurrenceLimitType::Count);

        recur.limit.count = count;

        copy
    }

    /// `curr.recur` must be set.
    pub fn set_recurrence_until(&self, until: &glib::DateTime) -> GcalEventSchedule {
        let mut copy = self.clone();

        // An old recurrence would already be present
        let recur = copy.curr.recur.as_mut().expect("a recurrence is present");
        assert_ne!(recur.frequency, GcalRecurrenceFrequency::NoRepeat);
        assert_eq!(recur.limit_type, GcalRecurrenceLimitType::Until);

        recur.limit.until = Some(until.clone());

        copy
    }

    /// This is just for writing tests: ISO 8601 `start`/`end`, 24h time format.
    pub fn with_date_times(start: &str, end: &str, all_day: bool) -> GcalEventSchedule {
        let values = values_with_date_times(start, end, all_day);

        GcalEventSchedule {
            orig: values.clone(),
            curr: values,
            time_format: GcalTimeFormat::Format24h,
        }
    }
}

// gcal_event_schedule_add_tests(), run by gcal_tests_add_internals() in C.
#[cfg(test)]
mod tests {
    use super::*;

    fn iso8601(text: &str) -> glib::DateTime {
        glib::DateTime::from_iso8601(text, None).unwrap()
    }

    // /event_editor/event_schedule/setting_start_date_after_end_date_resets_end_date
    #[test]
    fn setting_start_date_after_end_date_resets_end_date() {
        // We start with
        //   start = 10:00
        //   end   = 11:00
        //
        // Then we set start to 12:00
        //
        // We want to test that end becomes 12:00 as well.
        let values = GcalEventSchedule::with_date_times("20250303T10:00:00-06:00", "20250303T11:00:00-06:00", false);

        let two_hours_later = iso8601("20250303T12:00:00-06:00");

        let new_values = values.set_start_date(&two_hours_later);
        assert_eq!(new_values.curr.date_start.as_ref(), Some(&two_hours_later));
        assert_eq!(new_values.curr.date_end.as_ref(), Some(&two_hours_later));
    }

    // /event_editor/event_schedule/setting_end_date_before_start_date_resets_start_date
    #[test]
    fn setting_end_date_before_start_date_resets_start_date() {
        // We start with
        //   start = 10:00
        //   end   = 11:00
        //
        // Then we set end to 09:00
        //
        // We want to test that start becomes 09:00 as well.
        let values = GcalEventSchedule::with_date_times("20250303T10:00:00-06:00", "20250303T11:00:00-06:00", false);

        let two_hours_earlier = iso8601("20250303T09:00:00-06:00");

        let new_values = values.set_end_date(&two_hours_earlier);
        assert_eq!(new_values.curr.date_start.as_ref(), Some(&two_hours_earlier));
        assert_eq!(new_values.curr.date_end.as_ref(), Some(&two_hours_earlier));
    }

    // /event_editor/event_schedule/setting_start_datetime_preserves_end_timezone
    #[test]
    fn setting_start_datetime_preserves_end_timezone() {
        // Start with
        //   start = 10:00, UTC-6
        //   end   = 11:30, UTC-5  (note the different timezone; event is 30 minutes long)
        //
        // Set the start date to 11:30, UTC-6
        //
        // End date should be 13:30, UTC-5 (i.e. end_date was set to the same as start_date, but in a different tz)
        //
        // (imagine driving for one hour while crossing timezones)
        let values = GcalEventSchedule::with_date_times("20250303T10:00:00-06:00", "20250303T11:30:00-05:00", false);
        assert!(values.curr.date_start < values.curr.date_end);

        let new_start = iso8601("20250303T11:30:00-06:00");
        let expected_end = iso8601("20250303T13:30:00-05:00");

        let new_values = values.set_start_date_time(&new_start);
        assert_eq!(new_values.curr.date_start.as_ref(), Some(&new_start));

        assert_eq!(new_values.curr.date_end.as_ref(), Some(&expected_end));
    }

    // /event_editor/event_schedule/setting_end_datetime_preserves_start_timezone
    #[test]
    fn setting_end_datetime_preserves_start_timezone() {
        // Start with
        //   start = 10:00, UTC-6
        //   end   = 11:30, UTC-5  (note the different timezone; event is 30 minutes long)
        //
        // Set the end date to 09:30, UTC-5
        //
        // Start date should be 07:30, UTC-6 (set to one hour earlier than the end time, with the original start's tz)
        //
        // (imagine driving for one hour while crossing timezones)
        let values = GcalEventSchedule::with_date_times("20250303T10:00:00-06:00", "20250303T11:30:00-05:00", false);
        assert!(values.curr.date_start < values.curr.date_end);

        let new_end = iso8601("20250303T09:30:00-05:00");
        let expected_start = iso8601("20250303T07:30:00-06:00");

        let new_values = values.set_end_date_time(&new_end);
        assert_eq!(new_values.curr.date_end.as_ref(), Some(&new_end));

        assert_eq!(new_values.curr.date_start.as_ref(), Some(&expected_start));
    }

    // /event_editor/event_schedule/43_switching_to_all_day_preserves_timezones
    #[test]
    fn switching_to_all_day_preserves_timezones_43() {
        // https://gitlab.gnome.org/GNOME/gnome-calendar/-/issues/43
        //
        // Given an event that is not all-day, e.g. from $day1-12:00 to $day2-13:00, if one turns it to an
        // all-day event, we want to switch the dates like this:
        //
        //   start: $day1's 00:00
        //   end: $day2's 24:00 (e.g. ($day2 + 1)'s 00:00)
        //
        // Also test that after that, changing the dates and turning off all-day restores the
        // original times.
        let values = GcalEventSchedule::with_date_times("20250303T12:00:00-06:00", "20250304T13:00:00-06:00", false);

        // set all-day and check that this modified the times to midnight

        let all_day_values = values.set_all_day(true);

        let expected_start_date = iso8601("20250303T00:00:00-06:00");
        let expected_end_date = iso8601("20250305T00:00:00-06:00");

        assert_eq!(all_day_values.curr.date_start.as_ref(), Some(&expected_start_date));
        assert_eq!(all_day_values.curr.date_end.as_ref(), Some(&expected_end_date));

        // turn off all-day; check that times were restored

        let not_all_day_values = all_day_values.set_all_day(false);

        let expected_start_date2 = iso8601("20250303T12:00:00-06:00");
        let expected_end_date2 = iso8601("20250304T13:00:00-06:00");

        assert_eq!(not_all_day_values.curr.date_start.as_ref(), Some(&expected_start_date2));
        assert_eq!(not_all_day_values.curr.date_end.as_ref(), Some(&expected_end_date2));
    }

    // /event_editor/event_schedule/recur_changes_to_no_repeat
    #[test]
    fn recur_changes_to_no_repeat() {
        let mut old_recur = GcalRecurrence::new();
        old_recur.frequency = GcalRecurrenceFrequency::Weekly;

        let new_recur = recur_change_frequency(Some(&old_recur), GcalRecurrenceFrequency::NoRepeat);
        assert!(new_recur.is_none());
    }

    // /event_editor/event_schedule/recur_changes_limit_type_to_count
    #[test]
    fn recur_changes_limit_type_to_count() {
        let mut old_recur = GcalRecurrence::new();
        old_recur.frequency = GcalRecurrenceFrequency::Weekly;

        let new_recur = recur_change_limit_type(Some(&old_recur), GcalRecurrenceLimitType::Count, None);
        assert_eq!(new_recur.limit_type, GcalRecurrenceLimitType::Count);
        assert_eq!(new_recur.limit.count, 2);
    }

    // /event_editor/event_schedule/recur_changes_limit_type_to_until
    #[test]
    fn recur_changes_limit_type_to_until() {
        let mut old_recur = GcalRecurrence::new();
        old_recur.frequency = GcalRecurrenceFrequency::Weekly;

        let date = iso8601("20250411T00:00:00-06:00");

        let new_recur = recur_change_limit_type(Some(&old_recur), GcalRecurrenceLimitType::Until, Some(&date));
        assert_eq!(new_recur.limit_type, GcalRecurrenceLimitType::Until);
        assert_eq!(new_recur.limit.until.as_ref(), Some(&date));
    }
}

// gcal-date-time-utils.c
//
// Copyright 2019-2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use std::cell::RefCell;
use std::fmt::Write;

use eds::prelude::*;
use glib::translate::{from_glib, ToGlibPtr};

use crate::utils::utils::{gcal_default_application, gcal_nth_weekday};

fn date_month(month: i32) -> glib::DateMonth {
    // SAFETY: from_glib maps every value, out of range ones to __Unknown.
    unsafe { from_glib(month) }
}

pub fn date_from_date_time(dt: &glib::DateTime) -> glib::Date {
    glib::Date::from_dmy(dt.day_of_month() as u8, date_month(dt.month()), dt.year() as u16)
        .expect("a GDateTime always holds a valid date")
}

/// Retrieves the number of days in the month and year represented by `date`.
pub fn gcal_date_time_get_days_in_month(date: &glib::DateTime) -> u8 {
    glib::Date::days_in_month(date_month(date.month()), date.year() as u16)
}

/// Retrieves the first day of the week `date` is in, at 00:00 of the local timezone.
///
/// This date is inclusive.
pub fn gcal_date_time_get_start_of_week(date: &glib::DateTime) -> glib::DateTime {
    let context = gcal_default_application().context();

    // GDesktopWeekday values are ISO weekdays (MONDAY = 1), like glib::DateTime::day_of_week().
    start_of_week(date, context.week_start_day() as i32)
}

fn start_of_week(date: &glib::DateTime, first_weekday: i32) -> glib::DateTime {
    let weekday = date.day_of_week();
    let n_days_after_week_start = gcal_nth_weekday(weekday, first_weekday);

    let start_of_week = date
        .add_days(-n_days_after_week_start)
        .expect("start of week in the GDateTime range");

    glib::DateTime::from_local(
        start_of_week.year(),
        start_of_week.month(),
        start_of_week.day_of_month(),
        0,
        0,
        0.0,
    )
    .expect("start of week in the GDateTime range")
}

/// Retrieves the last day of the week `date` is in, at 23:59:59 of the local timezone.
///
/// Because this date is exclusive, it actually is start of the next week.
pub fn gcal_date_time_get_end_of_week(date: &glib::DateTime) -> glib::DateTime {
    let week_start = gcal_date_time_get_start_of_week(date);
    week_start.add_weeks(1).expect("end of week in the GDateTime range")
}

/// Compares the dates of `dt1` and `dt2`. The times are ignored.
///
/// Returns negative, 0 or positive.
pub fn gcal_date_time_compare_date(dt1: Option<&glib::DateTime>, dt2: Option<&glib::DateTime>) -> i32 {
    let (dt1, dt2) = match (dt1, dt2) {
        (None, None) => return 0,
        (None, Some(_)) => return -1,
        (Some(_), None) => return 1,
        (Some(dt1), Some(dt2)) => (dt1, dt2),
    };

    let d1 = date_from_date_time(dt1);
    let d2 = date_from_date_time(dt2);

    d2.days_between(&d1)
}

/// Converts `dt` to an `ICalTime`.
pub fn gcal_date_time_to_icaltime(dt: &glib::DateTime) -> eds::ICalTime {
    let idt = eds::ICalTime::new_null_time().expect("i_cal_time_new_null_time");

    idt.set_date(dt.year(), dt.month(), dt.day_of_month());
    idt.set_time(dt.hour(), dt.minute(), dt.second());
    idt.set_is_date(idt.get_hour() == 0 && idt.get_minute() == 0 && idt.get_second() == 0);

    idt
}

/// Checks if `dt` represents a date. A pure date has the values of hour, minutes and
/// seconds set to 0.
pub fn gcal_date_time_is_date(dt: &glib::DateTime) -> bool {
    dt.hour() == 0 && dt.minute() == 0 && dt.seconds() == 0.0
}

/// Creates a `glib::DateTime` from `date`. The timezone is preserved.
///
/// `None` where C `g_date_time_new()` returns NULL (invalid date).
pub fn gcal_date_time_from_icaltime(date: &eds::ICalTime) -> Option<glib::DateTime> {
    let tz = match date.get_timezone() {
        Some(zone) => {
            let date_clone = date.clone_();
            let (offset, _is_daylight) = zone.get_utc_offset(date_clone.as_ref());
            glib::TimeZone::from_offset(offset)
        }
        None => glib::TimeZone::utc(),
    };

    gcal_date_time_new_from_icaltime(&tz, date)
}

/// `g_date_time_new()` in `zone` with the fields of `date`; the time is zero for DATE values.
pub fn gcal_date_time_new_from_icaltime(zone: &glib::TimeZone, date: &eds::ICalTime) -> Option<glib::DateTime> {
    let is_date = date.is_date();

    glib::DateTime::new(
        zone,
        date.get_year(),
        date.get_month(),
        date.get_day(),
        if is_date { 0 } else { date.get_hour() },
        if is_date { 0 } else { date.get_minute() },
        if is_date { 0.0 } else { date.get_second() as f64 },
    )
    .ok()
}

/// Whether `new` equals `old`: the same instant with the same timezone abbreviation
/// (compared by pointer, as GLib does).
pub fn gcal_date_time_unchanged(old: &glib::DateTime, new: &glib::DateTime) -> bool {
    let old_ptr: *mut glib::ffi::GDateTime = old.to_glib_none().0;
    let new_ptr: *mut glib::ffi::GDateTime = new.to_glib_none().0;

    // SAFETY: both pointers are valid GDateTimes borrowed for this call.
    old_ptr == new_ptr
        || (old == new
            && unsafe {
                glib::ffi::g_date_time_get_timezone_abbreviation(old_ptr)
                    == glib::ffi::g_date_time_get_timezone_abbreviation(new_ptr)
            })
}

/// `g_set_date_time()`: stores `new_date_time` in `slot` unless it is unchanged (see
/// `gcal_date_time_unchanged`). Returns whether `slot` changed.
pub fn gcal_set_date_time(slot: &RefCell<Option<glib::DateTime>>, new_date_time: Option<&glib::DateTime>) -> bool {
    let mut slot = slot.borrow_mut();

    let unchanged = match (slot.as_ref(), new_date_time) {
        (None, None) => true,
        (Some(old), Some(new)) => gcal_date_time_unchanged(old, new),
        _ => false,
    };

    if unchanged {
        return false;
    }

    *slot = new_date_time.cloned();
    true
}

/// Returns an `ICalTimezone` corresponding to `tz`, or UTC when libical does not know it.
pub fn gcal_timezone_to_icaltimezone(tz: &glib::TimeZone) -> eds::ICalTimezone {
    gcal_timezone_lookup_icaltimezone(tz)
        .or_else(eds::ICalTimezone::get_utc_timezone)
        .expect("libical always has a UTC timezone")
}

/// The libical builtin zone for `tz`, if any. GLib names the local zone by its tzdata path
/// when that is not under /usr/share/zoneinfo (in containers
/// "/run/host/usr/share/zoneinfo/Europe/Riga"), so the part after "zoneinfo/" is used.
pub fn gcal_timezone_lookup_icaltimezone(tz: &glib::TimeZone) -> Option<eds::ICalTimezone> {
    let tzid = tz.identifier();
    let name = tzid.rsplit_once("zoneinfo/").map_or(tzid.as_str(), |(_, name)| name);

    eds::ICalTimezone::get_builtin_timezone(Some(name))
}

/// Calculates the datetime `initial` + `minutes` without caring about daylight saving
/// changes, so if it's 02:30 + 30 minutes, the result will be 03:00, always, independently
/// of the daylight saving logic.
pub fn gcal_date_time_add_floating_minutes(initial: &glib::DateTime, minutes: i32) -> glib::DateTime {
    let result = initial
        .add_minutes(minutes)
        .expect("date in the GDateTime range");
    let initial_offset = initial.utc_offset().0;
    let result_offset = result.utc_offset().0;
    // offset is in microseconds, convert to seconds
    let offset = (initial_offset - result_offset) / 1_000_000;

    result
        .add_seconds(offset as f64)
        .expect("date in the GDateTime range")
}

/// Creates a string "UTC+-n" where n is the offset to UTC of `date_time`.
pub fn gcal_date_time_format_utc_offset(date_time: &glib::DateTime) -> String {
    let mut utc_str = String::from("UTC");
    let mut utc_offset_seconds = date_time.utc_offset().0 / (1000 * 1000);

    if utc_offset_seconds != 0 {
        let negative = utc_offset_seconds < 0;

        if negative {
            utc_offset_seconds = -utc_offset_seconds;
        }

        let hours = utc_offset_seconds / 3600;
        let minutes = (utc_offset_seconds - hours * 3600) / 60;

        utc_str.push_str(if negative { "-" } else { "+" });
        let _ = write!(utc_str, "{hours}");

        if minutes != 0 {
            let _ = write!(utc_str, ":{minutes:02}");
        }
    }

    utc_str
}

fn date_time_is_local_timezone(date_time: &glib::DateTime) -> bool {
    let local_timezone = glib::TimeZone::local();
    let timezone = date_time.timezone();

    local_timezone.offset(0) == timezone.offset(0)
}

/// Checks whether both dates belong in the same week.
///
/// Both `dt1` and `dt2` must belong in the same timezone.
pub fn gcal_date_time_week_equal(dt1: &glib::DateTime, dt2: &glib::DateTime) -> bool {
    assert!(date_time_is_local_timezone(dt1));
    assert!(date_time_is_local_timezone(dt2));

    let start_of_week_1 = gcal_date_time_get_start_of_week(dt1);
    let start_of_week_2 = gcal_date_time_get_start_of_week(dt2);

    start_of_week_1 == start_of_week_2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> glib::DateTime {
        glib::DateTime::from_local(year, month, day, hour, minute, 0.0).unwrap()
    }

    fn utc(year: i32, month: i32, day: i32, hour: i32, minute: i32, seconds: f64) -> glib::DateTime {
        glib::DateTime::from_utc(year, month, day, hour, minute, seconds).unwrap()
    }

    fn riga() -> glib::TimeZone {
        glib::TimeZone::from_identifier(Some("Europe/Riga")).expect("tzdata has Europe/Riga")
    }

    #[test]
    fn start_of_week_for_first_weekdays() {
        crate::testing::init();

        // Wednesday
        let date = local(2026, 12, 16, 15, 30);
        assert_eq!(start_of_week(&date, 1), local(2026, 12, 14, 0, 0));
        assert_eq!(start_of_week(&date, 3), local(2026, 12, 16, 0, 0));
        assert_eq!(start_of_week(&date, 6), local(2026, 12, 12, 0, 0));
        assert_eq!(start_of_week(&date, 7), local(2026, 12, 13, 0, 0));

        // Friday, week starts in the previous year
        let date = local(2027, 1, 1, 0, 0);
        assert_eq!(start_of_week(&date, 1), local(2026, 12, 28, 0, 0));
        assert_eq!(start_of_week(&date, 5), local(2027, 1, 1, 0, 0));
        assert_eq!(start_of_week(&date, 6), local(2026, 12, 26, 0, 0));
    }

    #[test]
    fn compare_date() {
        crate::testing::init();

        let late = utc(2020, 3, 10, 1, 0, 0.0);
        let early = utc(2020, 3, 5, 23, 0, 0.0);

        assert_eq!(gcal_date_time_compare_date(Some(&late), Some(&early)), 5);
        assert_eq!(gcal_date_time_compare_date(Some(&early), Some(&late)), -5);
        assert_eq!(
            gcal_date_time_compare_date(Some(&early), Some(&utc(2020, 3, 5, 1, 0, 0.0))),
            0
        );
        assert_eq!(gcal_date_time_compare_date(None, None), 0);
        assert_eq!(gcal_date_time_compare_date(None, Some(&early)), -1);
        assert_eq!(gcal_date_time_compare_date(Some(&early), None), 1);
    }

    #[test]
    fn days_in_month() {
        crate::testing::init();

        assert_eq!(gcal_date_time_get_days_in_month(&utc(2024, 2, 10, 0, 0, 0.0)), 29);
        assert_eq!(gcal_date_time_get_days_in_month(&utc(2023, 2, 10, 0, 0, 0.0)), 28);
        assert_eq!(gcal_date_time_get_days_in_month(&utc(2023, 12, 1, 0, 0, 0.0)), 31);
    }

    #[test]
    fn icaltime_round_trip() {
        crate::testing::init();

        let dt = utc(2020, 3, 17, 9, 30, 15.0);
        let itt = gcal_date_time_to_icaltime(&dt);
        assert_eq!(
            (itt.get_year(), itt.get_month(), itt.get_day()),
            (2020, 3, 17)
        );
        assert_eq!(
            (itt.get_hour(), itt.get_minute(), itt.get_second()),
            (9, 30, 15)
        );
        assert!(!itt.is_date());
        assert!(!gcal_date_time_is_date(&dt));
        // No zone set: read back as UTC
        assert_eq!(gcal_date_time_from_icaltime(&itt).unwrap(), dt);

        let midnight = utc(2020, 3, 17, 0, 0, 0.0);
        let itt = gcal_date_time_to_icaltime(&midnight);
        assert!(itt.is_date());
        assert!(gcal_date_time_is_date(&midnight));
        assert_eq!(gcal_date_time_from_icaltime(&itt).unwrap(), midnight);

        // With a zone, the wall clock is kept and the zone's offset applied
        let itt = gcal_date_time_to_icaltime(&utc(2020, 7, 1, 12, 0, 0.0));
        itt.set_timezone(Some(&gcal_timezone_to_icaltimezone(&riga())));
        let dt = gcal_date_time_from_icaltime(&itt).unwrap();
        assert_eq!((dt.hour(), dt.minute()), (12, 0));
        assert_eq!(dt.utc_offset().as_seconds(), 3 * 3600);
    }

    #[test]
    fn timezone_to_icaltimezone() {
        crate::testing::init();

        let zone = gcal_timezone_to_icaltimezone(&riga());
        assert!(zone.get_tzid().unwrap().ends_with("Europe/Riga"));

        // A zone named by its tzdata path, as GLib names the local zone in containers
        let path = glib::TimeZone::from_identifier(Some("/usr/share/zoneinfo/Europe/Riga")).unwrap();
        assert_eq!(path.identifier(), "/usr/share/zoneinfo/Europe/Riga");
        let zone = gcal_timezone_to_icaltimezone(&path);
        assert!(zone.get_tzid().unwrap().ends_with("Europe/Riga"));

        // Offset zones have no builtin match and fall back to UTC
        let offset = glib::TimeZone::from_offset(3600);
        assert!(gcal_timezone_lookup_icaltimezone(&offset).is_none());
        let zone = gcal_timezone_to_icaltimezone(&offset);
        assert_eq!(zone.get_tzid().unwrap(), "UTC");
    }

    #[test]
    fn add_floating_minutes() {
        crate::testing::init();

        let dt = utc(2020, 3, 17, 10, 0, 0.0);
        assert_eq!(gcal_date_time_add_floating_minutes(&dt, 90), utc(2020, 3, 17, 11, 30, 0.0));

        let riga = riga();
        let at = |month, day, hour| glib::DateTime::new(&riga, 2020, month, day, hour, 0, 0.0).unwrap();

        // Clocks go forward at 03:00, wall clock still moves 300 minutes
        let result = gcal_date_time_add_floating_minutes(&at(3, 29, 0), 300);
        assert_eq!((result.day_of_month(), result.hour(), result.minute()), (29, 5, 0));

        // Clocks go back at 04:00
        let result = gcal_date_time_add_floating_minutes(&at(10, 25, 0), 300);
        assert_eq!((result.day_of_month(), result.hour(), result.minute()), (25, 5, 0));
    }

    #[test]
    fn format_utc_offset() {
        crate::testing::init();

        let at = |seconds| {
            glib::DateTime::new(&glib::TimeZone::from_offset(seconds), 2020, 3, 17, 10, 0, 0.0).unwrap()
        };

        assert_eq!(gcal_date_time_format_utc_offset(&at(0)), "UTC");
        assert_eq!(gcal_date_time_format_utc_offset(&at(5 * 3600 + 1800)), "UTC+5:30");
        assert_eq!(gcal_date_time_format_utc_offset(&at(-3 * 3600)), "UTC-3");
        assert_eq!(gcal_date_time_format_utc_offset(&at(-(9 * 3600 + 1800))), "UTC-9:30");
    }
}

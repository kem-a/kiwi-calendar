// gcal-recurrence.c
//
// Copyright (C) 2017 Yash Singh <yashdev10p@gmail.com>
//
// gnome-calendar is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// gnome-calendar is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
// See the GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License along
// with this program.  If not, see <http://www.gnu.org/licenses/>.

use eds::prelude::*;

use crate::utils::date_time_utils::gcal_date_time_from_icaltime;

// `ICalRecurrenceWeekday` values; the eds crate does not export them.
const I_CAL_MONDAY_WEEKDAY: i16 = 2;
const I_CAL_TUESDAY_WEEKDAY: i16 = 3;
const I_CAL_WEDNESDAY_WEEKDAY: i16 = 4;
const I_CAL_THURSDAY_WEEKDAY: i16 = 5;
const I_CAL_FRIDAY_WEEKDAY: i16 = 6;
const I_CAL_SATURDAY_WEEKDAY: i16 = 7;
const I_CAL_SUNDAY_WEEKDAY: i16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum GcalRecurrenceFrequency {
    #[default]
    NoRepeat = 0,
    Daily,
    MonFri,
    Weekly,
    Monthly,
    Yearly,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum GcalRecurrenceLimitType {
    #[default]
    Forever = 0,
    Count,
    Until,
}

/// Values match `ECalObjModType`, so `as i32` converts to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum GcalRecurrenceModType {
    #[default]
    None = 0,
    ThisOnly = eds::ffi::E_CAL_OBJ_MOD_THIS as i32,
    ThisAndFuture = eds::ffi::E_CAL_OBJ_MOD_THIS_AND_FUTURE as i32,
    All = eds::ffi::E_CAL_OBJ_MOD_ALL as i32,
}

/// The reverse of `as i32`, for signals that carry the mod type as a C int.
impl TryFrom<i32> for GcalRecurrenceModType {
    type Error = i32;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        [Self::None, Self::ThisOnly, Self::ThisAndFuture, Self::All]
            .into_iter()
            .find(|mod_type| *mod_type as i32 == value)
            .ok_or(value)
    }
}

/// The anonymous `limit` struct of `struct _GcalRecurrence`.
#[derive(Debug, Clone, Default)]
pub struct GcalRecurrenceLimit {
    pub until: Option<glib::DateTime>,
    pub count: u32,
}

/// Plain value type: the C struct fields are public and callers mutate a fresh copy, so
/// `gcal_recurrence_copy`/`ref`/`unref` all map to `Clone`.
#[derive(Debug, Clone, glib::Boxed)]
#[boxed_type(name = "GcalRecurrence", nullable)]
pub struct GcalRecurrence {
    pub frequency: GcalRecurrenceFrequency,
    pub limit_type: GcalRecurrenceLimitType,
    pub limit: GcalRecurrenceLimit,
}

impl GcalRecurrence {
    pub fn new() -> GcalRecurrence {
        GcalRecurrence {
            frequency: GcalRecurrenceFrequency::NoRepeat,
            limit_type: GcalRecurrenceLimitType::Forever,
            limit: GcalRecurrenceLimit { until: None, count: 0 },
        }
    }

    /// Both arguments may be `None`; two `None`s are equal.
    pub fn is_equal(recur1: Option<&GcalRecurrence>, recur2: Option<&GcalRecurrence>) -> bool {
        let (recur1, recur2) = match (recur1, recur2) {
            (None, None) => return true,
            (Some(r1), Some(r2)) => (r1, r2),
            _ => return false,
        };

        if std::ptr::eq(recur1, recur2) {
            return true;
        }

        if recur1.frequency != recur2.frequency {
            return false;
        }

        if recur1.limit_type != recur2.limit_type {
            return false;
        }

        match recur1.limit_type {
            GcalRecurrenceLimitType::Until => {
                // g_date_time_equal() compares the instants
                if recur1.limit.until != recur2.limit.until {
                    return false;
                }
            }
            GcalRecurrenceLimitType::Count => {
                if recur1.limit.count != recur2.limit.count {
                    return false;
                }
            }
            GcalRecurrenceLimitType::Forever => {}
        }

        true
    }

    /// Returns `None` when `comp` has no recurrences.
    pub fn parse_recurrence_rules(comp: &eds::ECalComponent) -> Option<GcalRecurrence> {
        if !comp.has_recurrences() {
            return None;
        }

        let mut recur = GcalRecurrence::new();
        let icalcomp = comp.get_icalcomponent()?;

        let Some(prop) = icalcomp.get_first_property(eds::ffi::I_CAL_RRULE_PROPERTY) else {
            glib::g_critical!(
                None::<&str>,
                "gcal_recurrence_parse_recurrence_rules: assertion 'prop != NULL' failed"
            );
            return None;
        };

        let rrule = prop.get_rrule()?;

        recur.frequency = match rrule.get_freq() {
            eds::ffi::I_CAL_DAILY_RECURRENCE => GcalRecurrenceFrequency::Daily,

            eds::ffi::I_CAL_WEEKLY_RECURRENCE => {
                if rrule.get_by_day(0) == I_CAL_MONDAY_WEEKDAY
                    && rrule.get_by_day(1) == I_CAL_TUESDAY_WEEKDAY
                    && rrule.get_by_day(2) == I_CAL_WEDNESDAY_WEEKDAY
                    && rrule.get_by_day(3) == I_CAL_THURSDAY_WEEKDAY
                    && rrule.get_by_day(4) == I_CAL_FRIDAY_WEEKDAY
                    && rrule.get_by_day(5) != I_CAL_SATURDAY_WEEKDAY
                    && rrule.get_by_day(6) != I_CAL_SUNDAY_WEEKDAY
                {
                    GcalRecurrenceFrequency::MonFri
                } else {
                    GcalRecurrenceFrequency::Weekly
                }
            }

            eds::ffi::I_CAL_MONTHLY_RECURRENCE => GcalRecurrenceFrequency::Monthly,

            eds::ffi::I_CAL_YEARLY_RECURRENCE => GcalRecurrenceFrequency::Yearly,

            _ => GcalRecurrenceFrequency::Other,
        };

        if rrule.get_count() > 0 {
            recur.limit_type = GcalRecurrenceLimitType::Count;
            recur.limit.count = rrule.get_count() as u32;
        } else {
            let until = rrule.get_until();

            match until {
                Some(until) if until.get_year() != 0 => {
                    recur.limit_type = GcalRecurrenceLimitType::Until;
                    recur.limit.until = gcal_date_time_from_icaltime(&until);
                    if recur.limit.until.is_none() {
                        recur.limit_type = GcalRecurrenceLimitType::Forever;
                    }
                }
                _ => {
                    recur.limit_type = GcalRecurrenceLimitType::Forever;
                }
            }
        }

        Some(recur)
    }

    pub fn to_rrule(&self) -> eds::ICalRecurrence {
        // Initialize and clear the rrule to get rid of unwanted fields
        let rrule = eds::ICalRecurrence::new().expect("i_cal_recurrence_new");

        match self.frequency {
            GcalRecurrenceFrequency::Daily => rrule.set_freq(eds::ffi::I_CAL_DAILY_RECURRENCE),

            GcalRecurrenceFrequency::Weekly => rrule.set_freq(eds::ffi::I_CAL_WEEKLY_RECURRENCE),

            GcalRecurrenceFrequency::Monthly => rrule.set_freq(eds::ffi::I_CAL_MONTHLY_RECURRENCE),

            GcalRecurrenceFrequency::Yearly => rrule.set_freq(eds::ffi::I_CAL_YEARLY_RECURRENCE),

            GcalRecurrenceFrequency::NoRepeat => rrule.set_freq(eds::ffi::I_CAL_NO_RECURRENCE),

            GcalRecurrenceFrequency::MonFri => {
                rrule.set_freq(eds::ffi::I_CAL_WEEKLY_RECURRENCE);
                rrule.set_by_day(0, I_CAL_MONDAY_WEEKDAY);
                rrule.set_by_day(1, I_CAL_TUESDAY_WEEKDAY);
                rrule.set_by_day(2, I_CAL_WEDNESDAY_WEEKDAY);
                rrule.set_by_day(3, I_CAL_THURSDAY_WEEKDAY);
                rrule.set_by_day(4, I_CAL_FRIDAY_WEEKDAY);
            }

            GcalRecurrenceFrequency::Other => rrule.set_freq(eds::ffi::I_CAL_NO_RECURRENCE),
        }

        match self.limit_type {
            GcalRecurrenceLimitType::Count => rrule.set_count(self.limit.count as i32),

            GcalRecurrenceLimitType::Until => {
                let until = eds::ICalTime::new_null_time().expect("i_cal_time_new_null_time");

                // C reads the fields of a NULL date as 0
                if let Some(limit) = &self.limit.until {
                    until.set_date(limit.year(), limit.month(), limit.day_of_month());
                    until.set_time(limit.hour(), limit.minute(), limit.second());
                }

                rrule.set_until(&until);
            }

            GcalRecurrenceLimitType::Forever => {}
        }

        rrule
    }
}

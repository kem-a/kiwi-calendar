// gcal-range.c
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

use std::fmt;
use std::sync::Arc;

/// The possible results of comparing two ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum GcalRangeOverlap {
    /// The ranges don't overlap.
    NoOverlap,
    /// The ranges intersect, but have non-intersected areas.
    Intersects,
    /// The first range is a subset of the second range.
    Subset,
    /// The ranges are exactly equal.
    Equal,
    /// The first range is a superset of the second range.
    Superset,
}

/// The position of `a` relative to `b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum GcalRangePosition {
    Before = -1,
    Match = 0,
    After = 1,
}

/// The type of the range. When comparing ranges, if either one of them is date-only,
/// times are not considered by the comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum GcalRangeType {
    Default,
    DateOnly,
}

/// Immutable `[start, end)` range of time. Cloning shares the same range (C `gcal_range_ref`).
#[derive(Debug, Clone, glib::Boxed)]
#[boxed_type(name = "GcalRange", nullable)]
pub struct GcalRange(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    range_start: glib::DateTime,
    range_end: glib::DateTime,
    range_type: GcalRangeType,

    start_unix_timestamp: i64,
    start_date_timestamp: i64,
    end_unix_timestamp: i64,
    end_date_timestamp: i64,
}

fn date_time_to_date_timestamp(datetime: &glib::DateTime) -> i64 {
    datetime.day_of_month() as i64 + datetime.month() as i64 * 100 + datetime.year() as i64 * 10000
}

/// Returns (start_a, end_a, start_b, end_b).
fn get_start_and_end_timestamps(a: &GcalRange, b: &GcalRange) -> (i64, i64, i64, i64) {
    let (a, b) = (&a.0, &b.0);
    if a.range_type == GcalRangeType::DateOnly || b.range_type == GcalRangeType::DateOnly {
        (a.start_date_timestamp, a.end_date_timestamp, b.start_date_timestamp, b.end_date_timestamp)
    } else {
        (a.start_unix_timestamp, a.end_unix_timestamp, b.start_unix_timestamp, b.end_unix_timestamp)
    }
}

impl GcalRange {
    /// Creates a new range. Returns `None` (with a critical warning, as C) when
    /// `range_start` is after `range_end`.
    pub fn new(
        range_start: &glib::DateTime,
        range_end: &glib::DateTime,
        range_type: GcalRangeType,
    ) -> Option<GcalRange> {
        if range_start > range_end {
            glib::g_critical!(
                None::<&str>,
                "gcal_range_new: assertion 'g_date_time_compare (range_start, range_end) <= 0' failed"
            );
            return None;
        }

        Self::new_take(range_start.clone(), range_end.clone(), range_type)
    }

    /// Creates a new range and takes ownership of `range_start` and `range_end`.
    pub fn new_take(
        range_start: glib::DateTime,
        range_end: glib::DateTime,
        range_type: GcalRangeType,
    ) -> Option<GcalRange> {
        if range_start > range_end {
            glib::g_critical!(
                None::<&str>,
                "gcal_range_new_take: assertion 'g_date_time_compare (range_start, range_end) <= 0' failed"
            );
            return None;
        }

        Some(GcalRange(Arc::new(Inner {
            start_unix_timestamp: range_start.to_unix(),
            start_date_timestamp: date_time_to_date_timestamp(&range_start),
            end_unix_timestamp: range_end.to_unix(),
            end_date_timestamp: date_time_to_date_timestamp(&range_end),
            range_start,
            range_end,
            range_type,
        })))
    }

    /// Makes a deep copy of `self`.
    pub fn copy(&self) -> GcalRange {
        Self::new(&self.0.range_start, &self.0.range_end, self.0.range_type)
            .expect("a valid range copies to a valid range")
    }

    pub fn start(&self) -> glib::DateTime {
        self.0.range_start.clone()
    }

    pub fn end(&self) -> glib::DateTime {
        self.0.range_end.clone()
    }

    pub fn range_type(&self) -> GcalRangeType {
        self.0.range_type
    }

    /// Calculates how `self` (a) and `b` overlap.
    ///
    /// The returned position is always relative to `self`. For example,
    /// `GcalRangePosition::After` means `self` is after `b`. The heuristic for the position is:
    ///
    ///  1. If `self` begins before `b`, `self` comes before `b`.
    ///  2. If `self` and `b` begin at precisely the same moment, but `self` ends before `b`,
    ///     `self` comes before `b`.
    ///  3. Otherwise, `b` comes before `self`.
    pub fn calculate_overlap(&self, b: &GcalRange) -> (GcalRangeOverlap, GcalRangePosition) {
        use GcalRangeOverlap::*;
        use GcalRangePosition::*;

        // There are 11 cases that we need to take care of:
        //
        // 1. Equal
        //
        //   A |------------------------|
        //   B |------------------------|
        //
        // 2. Superset
        //
        // i.
        //   A |------------------------|
        //   B |-------------------|
        //
        // ii.
        //   A |------------------------|
        //   B   |-------------------|
        //
        // iii.
        //   A |------------------------|
        //   B      |-------------------|
        //
        // 3. Subset
        //
        // i.
        //   A |-------------------|
        //   B |------------------------|
        //
        // ii.
        //   A   |-------------------|
        //   B |------------------------|
        //
        // iii.
        //   A      |-------------------|
        //   B |------------------------|
        //
        // 4. Intersection
        //
        // i.
        //   A |--------------------|
        //   B     |--------------------|
        //
        // ii.
        //   A     |--------------------|
        //   B |--------------------|
        //
        // 5) No Overlap
        //
        // i.
        //   A             |------------|
        //   B |-----------|
        //
        // ii.
        //   A |------------|
        //   B              |-----------|

        let (start_timestamp_a, end_timestamp_a, start_timestamp_b, end_timestamp_b) =
            get_start_and_end_timestamps(self, b);

        let a_start_b_start_diff = start_timestamp_a - start_timestamp_b;
        let a_end_b_end_diff = end_timestamp_a - end_timestamp_b;

        if a_start_b_start_diff == 0 && a_end_b_end_diff == 0 {
            // Case 1, the easiest
            (Equal, Match)
        } else if a_start_b_start_diff == 0 {
            if a_end_b_end_diff > 0 {
                // Case 2.i
                (Superset, After)
            } else {
                // Case 3.i
                (Subset, Before)
            }
        } else if a_end_b_end_diff == 0 {
            let a_start_b_end_diff = start_timestamp_a - end_timestamp_b;
            let a_end_b_start_diff = end_timestamp_a - start_timestamp_b;

            if a_start_b_end_diff >= 0 {
                // Case 5.i for zero length A
                (NoOverlap, After)
            } else if a_end_b_start_diff <= 0 {
                // Case 5.ii for zero length B
                (NoOverlap, Before)
            } else if a_start_b_start_diff < 0 {
                // Case 2.iii
                (Superset, Before)
            } else {
                // Case 3.iii
                (Subset, After)
            }
        } else if a_start_b_start_diff < 0 && a_end_b_end_diff > 0 {
            // Case 2.ii
            (Superset, Before)
        } else if a_start_b_start_diff > 0 && a_end_b_end_diff < 0 {
            // Case 3.ii
            (Subset, After)
        } else {
            let a_start_b_end_diff = start_timestamp_a - end_timestamp_b;
            let a_end_b_start_diff = end_timestamp_a - start_timestamp_b;

            // No overlap cases
            if a_start_b_end_diff >= 0 {
                // Case 5.i
                (NoOverlap, After)
            } else if a_end_b_start_diff <= 0 {
                // Case 5.ii
                (NoOverlap, Before)
            } else if a_start_b_start_diff < 0 && a_end_b_start_diff > 0 && a_end_b_end_diff < 0 {
                // Case 4.i
                (Intersects, Before)
            } else if a_start_b_start_diff > 0 && a_start_b_end_diff < 0 && a_end_b_end_diff > 0 {
                // Case 4.ii
                (Intersects, After)
            } else {
                unreachable!()
            }
        }
    }

    /// Compares `self` and `b`. See `calculate_overlap()` for the rules of when a range
    /// comes before or after.
    ///
    /// Returns -1 if `self` comes before `b`, 0 if they're equal, or 1 if `self` comes after `b`.
    pub fn compare(&self, b: &GcalRange) -> i32 {
        let (start_timestamp_a, end_timestamp_a, start_timestamp_b, end_timestamp_b) =
            get_start_and_end_timestamps(self, b);

        let mut result = start_timestamp_a - start_timestamp_b;

        if result == 0 {
            result = end_timestamp_a - end_timestamp_b;
        }

        if result < 0 {
            GcalRangePosition::Before as i32
        } else if result > 0 {
            GcalRangePosition::After as i32
        } else {
            GcalRangePosition::Match as i32
        }
    }

    /// Creates a new range with the union of `self` and `b`. `None` only in the cases
    /// where C `gcal_range_new()` returns NULL.
    pub fn union(&self, b: &GcalRange) -> Option<GcalRange> {
        let (start_timestamp_a, end_timestamp_a, start_timestamp_b, end_timestamp_b) =
            get_start_and_end_timestamps(self, b);

        let start = if start_timestamp_a < start_timestamp_b {
            &self.0.range_start
        } else {
            &b.0.range_start
        };

        let end = if end_timestamp_a > end_timestamp_b {
            &self.0.range_end
        } else {
            &b.0.range_end
        };

        let range_type = if self.0.range_type == GcalRangeType::DateOnly
            || b.0.range_type == GcalRangeType::DateOnly
        {
            GcalRangeType::DateOnly
        } else {
            GcalRangeType::Default
        };

        GcalRange::new(start, end, range_type)
    }

    /// Checks if `datetime` is contained within `self`.
    pub fn contains_datetime(&self, datetime: &glib::DateTime) -> bool {
        match self.0.range_type {
            GcalRangeType::Default => {
                let timestamp = datetime.to_unix();
                timestamp >= self.0.start_unix_timestamp && timestamp < self.0.end_unix_timestamp
            }
            GcalRangeType::DateOnly => {
                let timestamp = date_time_to_date_timestamp(datetime);
                timestamp >= self.0.start_date_timestamp && timestamp <= self.0.end_date_timestamp
            }
        }
    }
}

/// `gcal_range_to_string()`: formats the range using ISO8601 dates, for debugging.
impl fmt::Display for GcalRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let start_string = self.0.range_start.format_iso8601().unwrap_or_default();
        let end_string = self.0.range_end.format_iso8601().unwrap_or_default();

        write!(f, "[{start_string} | {end_string})")
    }
}

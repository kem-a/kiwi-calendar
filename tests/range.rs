// test-range.c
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

use kiwi_calendar::core::range::{GcalRange, GcalRangeOverlap, GcalRangePosition, GcalRangeType};

fn iso(text: &str, tz: &glib::TimeZone) -> glib::DateTime {
    glib::DateTime::from_iso8601(text, Some(tz)).unwrap()
}

#[test]
fn range_new() {
    kiwi_calendar::testing::init();

    let start = glib::DateTime::now_utc().unwrap();
    let end = start.add_seconds(1.0).unwrap();

    let range = GcalRange::new(&start, &end, GcalRangeType::Default);
    assert!(range.is_some());
}

#[test]
fn range_invalid() {
    kiwi_calendar::testing::init();

    let start = glib::DateTime::now_utc().unwrap();
    let end = start.add_seconds(1.0).unwrap();

    // The C NULL start/end cases cannot be expressed: both arguments are references.
    let range = GcalRange::new(&end, &start, GcalRangeType::Default);
    assert!(range.is_none());
}

struct TextRange {
    start: &'static str,
    end: &'static str,
}

struct Case {
    first: TextRange,
    second: TextRange,
    expected_overlap: GcalRangeOverlap,
    expected_position: GcalRangePosition,
}

const fn case(
    first: (&'static str, &'static str),
    second: (&'static str, &'static str),
    expected_overlap: GcalRangeOverlap,
    expected_position: GcalRangePosition,
) -> Case {
    Case {
        first: TextRange { start: first.0, end: first.1 },
        second: TextRange { start: second.0, end: second.1 },
        expected_overlap,
        expected_position,
    }
}

const RANGES: &[Case] = {
    use GcalRangeOverlap::*;
    use GcalRangePosition::*;
    &[
        // Equal
        case(
            ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
            ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
            Equal,
            Match,
        ),
        // Superset
        case(
            ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
            ("2020-03-05T00:00:00", "2020-03-08T00:00:00"),
            Superset,
            After,
        ),
        case(
            ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
            ("2020-03-07T00:00:00", "2020-03-08T00:00:00"),
            Superset,
            Before,
        ),
        case(
            ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
            ("2020-03-07T00:00:00", "2020-03-10T00:00:00"),
            Superset,
            Before,
        ),
        // Subset
        case(
            ("2020-03-05T00:00:00", "2020-03-08T00:00:00"),
            ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
            Subset,
            Before,
        ),
        case(
            ("2020-03-07T00:00:00", "2020-03-08T00:00:00"),
            ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
            Subset,
            After,
        ),
        case(
            ("2020-03-07T00:00:00", "2020-03-10T00:00:00"),
            ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
            Subset,
            After,
        ),
        // Intersection
        case(
            ("2020-03-05T00:00:00", "2020-03-08T00:00:00"),
            ("2020-03-07T00:00:00", "2020-03-10T00:00:00"),
            Intersects,
            Before,
        ),
        case(
            ("2020-03-07T00:00:00", "2020-03-10T00:00:00"),
            ("2020-03-05T00:00:00", "2020-03-08T00:00:00"),
            Intersects,
            After,
        ),
        // No Overlap
        case(
            ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
            ("2020-03-10T00:00:00", "2020-03-15T00:00:00"),
            NoOverlap,
            Before,
        ),
        case(
            ("2020-03-10T00:00:00", "2020-03-15T00:00:00"),
            ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
            NoOverlap,
            After,
        ),
        // Zero length
        case(
            ("2020-03-10T00:00:00", "2020-03-15T00:00:00"),
            ("2020-03-15T00:00:00", "2020-03-15T00:00:00"),
            NoOverlap,
            Before,
        ),
        case(
            ("2020-03-10T00:00:00", "2020-03-15T00:00:00"),
            ("2020-03-10T00:00:00", "2020-03-10T00:00:00"),
            Superset,
            After,
        ),
        case(
            ("2020-03-15T00:00:00", "2020-03-15T00:00:00"),
            ("2020-03-10T00:00:00", "2020-03-15T00:00:00"),
            NoOverlap,
            After,
        ),
        case(
            ("2020-03-10T00:00:00", "2020-03-10T00:00:00"),
            ("2020-03-10T00:00:00", "2020-03-15T00:00:00"),
            Subset,
            Before,
        ),
        case(
            ("2020-03-10T00:00:00", "2020-03-10T00:00:00"),
            ("2020-03-10T00:00:00", "2020-03-10T00:00:00"),
            Equal,
            Match,
        ),
    ]
};

fn ranges_of(case: &Case, utc: &glib::TimeZone) -> (GcalRange, GcalRange) {
    let range_a = GcalRange::new(
        &iso(case.first.start, utc),
        &iso(case.first.end, utc),
        GcalRangeType::Default,
    )
    .expect("range_a");
    let range_b = GcalRange::new(
        &iso(case.second.start, utc),
        &iso(case.second.end, utc),
        GcalRangeType::Default,
    )
    .expect("range_b");
    (range_a, range_b)
}

#[test]
fn range_calculate_overlap() {
    kiwi_calendar::testing::init();

    let utc = glib::TimeZone::utc();
    for (i, case) in RANGES.iter().enumerate() {
        let (range_a, range_b) = ranges_of(case, &utc);

        let (overlap, position) = range_a.calculate_overlap(&range_b);
        assert_eq!(overlap, case.expected_overlap, "case {i}");
        assert_eq!(position, case.expected_position, "case {i}");
    }
}

#[test]
fn range_calculate_overlap_date_only() {
    kiwi_calendar::testing::init();

    let range_a = GcalRange::new_take(
        glib::DateTime::from_utc(1921, 12, 31, 0, 0, 0.0).unwrap(),
        glib::DateTime::from_utc(1922, 1, 1, 0, 0, 0.0).unwrap(),
        GcalRangeType::DateOnly,
    )
    .expect("range_a");

    let range_b = GcalRange::new_take(
        glib::DateTime::from_utc(2121, 10, 31, 0, 0, 0.0).unwrap(),
        glib::DateTime::from_utc(2121, 11, 1, 0, 0, 0.0).unwrap(),
        GcalRangeType::DateOnly,
    )
    .expect("range_b");

    let (overlap, position) = range_a.calculate_overlap(&range_b);
    assert_eq!(overlap, GcalRangeOverlap::NoOverlap);
    assert_eq!(position, GcalRangePosition::Before);
}

// https://gitlab.gnome.org/GNOME/gnome-calendar/-/issues/1615
#[test]
fn range_compare() {
    kiwi_calendar::testing::init();

    let utc = glib::TimeZone::utc();
    for (i, case) in RANGES.iter().enumerate() {
        let (range_a, range_b) = ranges_of(case, &utc);

        let compare = range_a.compare(&range_b);
        assert_eq!(compare as i32, case.expected_position as i32, "case {i}");
    }
}

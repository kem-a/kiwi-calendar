// test-range-tree.c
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

use glib::BoxedAnyObject;
use glib::prelude::*;
use kiwi_calendar::core::range::{GcalRange, GcalRangeType};
use kiwi_calendar::core::range_tree::{GCAL_TRAVERSE_CONTINUE, GTraverseType, GcalRangeTree};

// Stand-ins for the C test's arbitrary pointers (0xdeadbeef, ...): only identity matters.
fn new_data() -> glib::Object {
    glib::Object::new::<glib::Object>()
}

fn local_range(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> GcalRange {
    let start = glib::DateTime::from_local(year, month, day, hour, minute, 0.0).unwrap();
    let end = start.add_hours(1).unwrap();
    GcalRange::new(&start, &end, GcalRangeType::Default).unwrap()
}

fn utc_range(start: &str, end: &str) -> GcalRange {
    let utc = glib::TimeZone::utc();
    GcalRange::new_take(
        glib::DateTime::from_iso8601(start, Some(&utc)).unwrap(),
        glib::DateTime::from_iso8601(end, Some(&utc)).unwrap(),
        GcalRangeType::Default,
    )
    .unwrap()
}

#[test]
fn range_tree_new() {
    kiwi_calendar::testing::init();

    let range_tree = GcalRangeTree::<glib::Object>::new();
    assert!(range_tree.all_data().is_empty());
}

#[test]
fn range_tree_insert() {
    kiwi_calendar::testing::init();

    let range_tree = GcalRangeTree::new();
    let range = local_range(2020, 3, 17, 9, 30);

    range_tree.add_range(&range, new_data());
    assert_eq!(range_tree.count_entries_at_range(&range), 1);

    range_tree.add_range(&range, new_data());
    assert_eq!(range_tree.count_entries_at_range(&range), 2);

    range_tree.add_range(&range, new_data());
    assert_eq!(range_tree.count_entries_at_range(&range), 3);
}

const RANGES: &[(&str, &str)] = &[
    ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
    ("2020-03-05T00:00:00", "2020-03-10T00:00:00"),
    ("2020-03-18T00:00:00", "2020-03-20T00:00:00"),
    ("2020-03-05T00:00:00", "2020-03-20T00:00:00"),
    ("2020-03-05T00:00:00", "2020-03-28T00:00:00"),
    ("2020-03-12T00:00:00", "2020-03-20T00:00:00"),
    ("2020-03-22T00:00:00", "2020-03-28T00:00:00"),
];

fn traverse_func(_range: &GcalRange, data: &glib::Object) -> bool {
    let index = *data.downcast_ref::<BoxedAnyObject>().unwrap().borrow::<usize>();
    assert!(index < RANGES.len());
    GCAL_TRAVERSE_CONTINUE
}

#[test]
fn range_tree_traverse() {
    kiwi_calendar::testing::init();

    let range_tree = GcalRangeTree::new();

    for (i, (start, end)) in RANGES.iter().enumerate() {
        let range = utc_range(start, end);
        range_tree.add_range(&range, BoxedAnyObject::new(i).upcast());
    }

    range_tree.traverse(GTraverseType::PreOrder, traverse_func);
    range_tree.traverse(GTraverseType::InOrder, traverse_func);
    range_tree.traverse(GTraverseType::PostOrder, traverse_func);
}

#[test]
fn range_tree_smaller_range() {
    kiwi_calendar::testing::init();

    let range_tree = GcalRangeTree::new();

    let range1 = local_range(2020, 3, 17, 9, 30);
    range_tree.add_range(&range1, new_data());
    assert_eq!(range_tree.count_entries_at_range(&range1), 1);

    let range2 = local_range(2020, 3, 20, 9, 30);
    assert_eq!(range_tree.count_entries_at_range(&range2), 0);
}

#[test]
fn range_tree_remove_shared_range() {
    kiwi_calendar::testing::init();

    let range_tree = GcalRangeTree::new();
    let range = local_range(2020, 3, 17, 9, 30);
    let deadbeef = new_data();
    let badcafe = new_data();

    range_tree.add_range(&range, deadbeef.clone());
    assert_eq!(range_tree.count_entries_at_range(&range), 1);

    range_tree.add_range(&range, deadbeef.clone());
    assert_eq!(range_tree.count_entries_at_range(&range), 2);

    range_tree.add_range(&range, badcafe.clone());
    assert_eq!(range_tree.count_entries_at_range(&range), 3);

    // Remove the 2 deadbeefs
    range_tree.remove_range(&range, &deadbeef);
    assert_eq!(range_tree.count_entries_at_range(&range), 2);

    range_tree.remove_range(&range, &deadbeef);
    assert_eq!(range_tree.count_entries_at_range(&range), 1);

    // Try again
    range_tree.remove_range(&range, &deadbeef);
    assert_eq!(range_tree.count_entries_at_range(&range), 1);

    // Remove bad cafe
    range_tree.remove_range(&range, &badcafe);
    assert_eq!(range_tree.count_entries_at_range(&range), 0);
}

// https://gitlab.gnome.org/GNOME/gnome-calendar/-/issues/1615
#[test]
fn range_tree_deep_remove() {
    kiwi_calendar::testing::init();

    const RANGES: &[(&str, &str)] = &[
        ("2026-03-05T00:00:00", "2026-03-10T00:00:00"),
        ("2026-03-07T00:00:00", "2026-03-18T00:00:00"),
        ("2026-03-19T00:00:00", "2026-04-02T00:00:00"),
    ];

    let range_tree = GcalRangeTree::new();
    let mut last = None;

    for (start, end) in RANGES {
        let range = utc_range(start, end);
        let data = new_data();
        range_tree.add_range(&range, data.clone());
        last = Some((range, data));
    }

    let (range, data) = last.unwrap();

    assert!(range_tree.has_entries_at_range(&range));

    range_tree.remove_range(&range, &data);

    assert!(!range_tree.has_entries_at_range(&range));
}

#[test]
fn range_tree_remove_unknown_data() {
    kiwi_calendar::testing::init();

    let range_tree = GcalRangeTree::new();
    let range = local_range(2020, 3, 17, 9, 30);
    let data = new_data();

    range_tree.add_range(&range, data.clone());

    // Removing data the range does not hold keeps what it holds
    range_tree.remove_range(&range, &new_data());
    assert_eq!(range_tree.all_data(), [data.clone()]);
    assert_eq!(range_tree.count_entries_at_range(&range), 1);

    range_tree.remove_range(&range, &data);
    assert!(range_tree.all_data().is_empty());
}

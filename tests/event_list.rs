// test-event-list.c
//
// Copyright 2026 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

mod common;

use std::cell::Cell;
use std::rc::Rc;

use gio::prelude::*;

use common::stub_calendar::GcalStubCalendar;
use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::core::event_list::GcalEventList;

macro_rules! event_string_for_date {
    ($uid:literal, $dtstart:literal, $dtend:literal) => {
        concat!(
            "BEGIN:VEVENT\n",
            "SUMMARY:Stub event\n",
            "UID:example@uid",
            $uid,
            "\n",
            "DTSTAMP:19970114T170000Z\n",
            "DTSTART",
            $dtstart,
            "\n",
            "DTEND",
            $dtend,
            "\n",
            "END:VEVENT\n"
        )
    };
}

const EVENT_STRINGS: [&str; 3] = [
    event_string_for_date!("event1", ":20260331T000000Z", ":20260331T030000Z"),
    event_string_for_date!("event2", ":20260401T000000Z", ":20260401T030000Z"),
    event_string_for_date!("event3", ":20260402T000000Z", ":20260403T030000Z"),
];

/*
 * Auxiliary methods
 */

fn init() {
    kiwi_calendar::testing::init();
    // SAFETY: tests run with --test-threads=1.
    unsafe { std::env::set_var("TZ", "UTC") };
}

fn create_event_for_string(string: &str) -> Result<GcalEvent, glib::Error> {
    let component = eds::ECalComponent::new_from_string(string).expect("valid iCalendar string");
    let calendar = GcalStubCalendar::new()?;

    GcalEvent::new(Some(&calendar), &component)
}

#[derive(Default)]
struct ItemsChangedHelper {
    n_items_changed: Cell<u32>,
    position: Cell<u32>,
    added: Cell<u32>,
    removed: Cell<u32>,
}

impl ItemsChangedHelper {
    fn reset(&self) {
        self.n_items_changed.set(0);
        self.position.set(0);
        self.added.set(0);
        self.removed.set(0);
    }

    fn assert(&self, n_items_changed: u32, position: u32, removed: u32, added: u32) {
        assert_eq!(self.n_items_changed.get(), n_items_changed);
        assert_eq!(self.position.get(), position);
        assert_eq!(self.removed.get(), removed);
        assert_eq!(self.added.get(), added);
    }
}

fn connect_items_changed(event_list: &GcalEventList) -> Rc<ItemsChangedHelper> {
    let helper = Rc::new(ItemsChangedHelper::default());

    event_list.connect_items_changed({
        let helper = helper.clone();
        move |_, position, removed, added| {
            helper.n_items_changed.set(helper.n_items_changed.get() + 1);
            helper.position.set(position);
            helper.removed.set(removed);
            helper.added.set(added);
        }
    });

    helper
}

fn create_events() -> Vec<GcalEvent> {
    EVENT_STRINGS
        .iter()
        .map(|string| create_event_for_string(string).unwrap())
        .collect()
}

fn assert_items(event_list: &GcalEventList, events: &[GcalEvent]) {
    for i in 0..event_list.n_items() {
        let event = event_list.item(i).and_downcast::<GcalEvent>().unwrap();

        assert!(event == events[i as usize]);
    }
}

/*********************************************************************************************************************/

#[test]
fn event_list_new() {
    init();

    let event_list = GcalEventList::new();
    assert!(event_list.is::<GcalEventList>());
}

/*********************************************************************************************************************/

#[test]
fn event_list_add_events() {
    init();

    let event_list = GcalEventList::new();
    assert!(event_list.is::<GcalEventList>());

    let events = create_events();

    let helper = connect_items_changed(&event_list);
    event_list.add_events(&events);

    helper.assert(1, 0, 0, 3);
    assert_eq!(event_list.n_items(), 3);

    assert_items(&event_list, &events);
}

/*********************************************************************************************************************/

#[test]
fn event_list_remove_events() {
    init();

    let event_list = GcalEventList::new();
    assert!(event_list.is::<GcalEventList>());

    let events = create_events();

    let helper = connect_items_changed(&event_list);

    event_list.add_events(&events);

    helper.assert(1, 0, 0, 3);
    assert_eq!(event_list.n_items(), 3);

    assert_items(&event_list, &events);

    helper.reset();

    event_list.remove_events(&events);
    helper.assert(1, 0, 3, 0);
    assert_eq!(event_list.n_items(), 0);

    // Remove again. These events are not in the list anymore. Nothing should happen
    helper.reset();

    event_list.remove_events(&events);
    helper.assert(0, 0, 0, 0);
    assert_eq!(event_list.n_items(), 0);
}

// gcal-event-list.c
//
// Copyright 2025 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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
use std::collections::HashSet;

use gio::prelude::*;
use gio::subclass::prelude::*;

use crate::core::event::GcalEvent;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalEventList {
        pub(super) event_array: RefCell<Vec<GcalEvent>>,
        /// UIDs of the events in `event_array`.
        pub(super) events: RefCell<HashSet<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalEventList {
        const NAME: &'static str = "GcalEventList";
        type Type = super::GcalEventList;
        type ParentType = glib::Object;
        type Interfaces = (gio::ListModel,);
    }

    impl ObjectImpl for GcalEventList {}

    /*
     * GListModel interface
     */

    impl ListModelImpl for GcalEventList {
        fn item_type(&self) -> glib::Type {
            GcalEvent::static_type()
        }

        fn n_items(&self) -> u32 {
            self.event_array.borrow().len() as u32
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            self.event_array.borrow().get(position as usize).map(|event| event.clone().upcast())
        }
    }
}

glib::wrapper! {
    /// `GListModel` of `GcalEvent`s.
    pub struct GcalEventList(ObjectSubclass<imp::GcalEventList>)
        @implements gio::ListModel;
}

impl GcalEventList {
    pub fn new() -> GcalEventList {
        glib::Object::new()
    }

    /// Adds `event` to the list. If `event` is already part of the list, nothing happens.
    pub fn add_event(&self, event: &GcalEvent) {
        self.add_events(std::slice::from_ref(event));
    }

    /// Adds `events` to the list. Events that are already part of the list are ignored.
    pub fn add_events(&self, events: &[GcalEvent]) {
        let imp = self.imp();
        let position;
        let mut n_added = 0;

        {
            let mut event_array = imp.event_array.borrow_mut();
            let mut uids = imp.events.borrow_mut();

            position = event_array.len() as u32;

            for event in events {
                let uid = event.uid();

                if uids.contains(uid.as_str()) {
                    continue;
                }

                event_array.push(event.clone());
                uids.insert(uid.into());
                n_added += 1;
            }
        }

        if n_added > 0 {
            self.items_changed(position, 0, n_added);
        }
    }

    /// Removes `event` from the list. If the event is not part of the list, nothing happens.
    pub fn remove_event(&self, event: &GcalEvent) {
        self.remove_events(std::slice::from_ref(event));
    }

    /// Removes `events` from the list. Events that are not part of the list are ignored.
    pub fn remove_events(&self, events: &[GcalEvent]) {
        let imp = self.imp();
        // Ascending positions of the removed events
        let mut removed = Vec::new();

        {
            let mut event_array = imp.event_array.borrow_mut();
            let mut uids = imp.events.borrow_mut();
            let mut contained_events = HashSet::new();

            for event in events {
                let uid = event.uid();

                if uids.contains(uid.as_str()) {
                    contained_events.insert(String::from(uid));
                }
            }

            for (i, event) in event_array.iter().enumerate() {
                let uid = event.uid();

                if contained_events.remove(uid.as_str()) {
                    uids.remove(uid.as_str());
                    removed.push(i as u32);
                }

                if contained_events.is_empty() {
                    break;
                }
            }

            for &i in removed.iter().rev() {
                event_array.remove(i as usize);
            }
        }

        if let (Some(&first), Some(&last)) = (removed.first(), removed.last()) {
            let range_size = last - first + 1;
            let n_removed = removed.len() as u32;

            self.items_changed(first, range_size, range_size - n_removed);
        }
    }

    /// Removes all events from the list.
    pub fn remove_all_events(&self) {
        let imp = self.imp();

        let n_removed = imp.event_array.borrow().len() as u32;

        imp.events.borrow_mut().clear();
        imp.event_array.borrow_mut().clear();

        if n_removed > 0 {
            self.items_changed(0, n_removed, 0);
        }
    }
}

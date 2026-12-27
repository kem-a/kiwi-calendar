// gcal-agenda-view-item.c
//
// Copyright 2026 Zelda Ahmed <zoeyahmed10@proton.me>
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

use glib::prelude::*;
use glib::subclass::prelude::*;

use crate::core::event::GcalEvent;

mod imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::GcalAgendaViewItem)]
    pub struct GcalAgendaViewItem {
        // The event the item presents in the agenda view
        #[property(get, set = Self::set_event, explicit_notify, nullable)]
        pub(super) event: RefCell<Option<GcalEvent>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalAgendaViewItem {
        const NAME: &'static str = "GcalAgendaViewItem";
        type Type = super::GcalAgendaViewItem;
        type ParentType = glib::Object;
    }

    impl GcalAgendaViewItem {
        fn set_event(&self, event: Option<GcalEvent>) {
            if *self.event.borrow() != event {
                self.event.replace(event);
                self.obj().notify_event();
            }
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalAgendaViewItem {
        fn dispose(&self) {
            self.event.replace(None);
        }
    }
}

glib::wrapper! {
    pub struct GcalAgendaViewItem(ObjectSubclass<imp::GcalAgendaViewItem>);
}

impl GcalAgendaViewItem {
    pub fn new() -> GcalAgendaViewItem {
        glib::Object::new()
    }
}

impl Default for GcalAgendaViewItem {
    fn default() -> Self {
        Self::new()
    }
}

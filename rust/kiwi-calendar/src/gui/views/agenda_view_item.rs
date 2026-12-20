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
use std::sync::OnceLock;

use glib::prelude::*;
use glib::subclass::prelude::*;

use crate::core::event::GcalEvent;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalAgendaViewItem {
        pub(super) event: RefCell<Option<GcalEvent>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalAgendaViewItem {
        const NAME: &'static str = "GcalAgendaViewItem";
        type Type = super::GcalAgendaViewItem;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for GcalAgendaViewItem {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                // The event that will be presented by the item's row.
                vec![glib::ParamSpecObject::builder::<GcalEvent>("event").explicit_notify().build()]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "event" => self.obj().event().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "event" => self.obj().set_event(value.get::<Option<GcalEvent>>().unwrap().as_ref()),
                _ => unreachable!(),
            }
        }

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

    /// Gets the event the item presents in the agenda view.
    pub fn event(&self) -> Option<GcalEvent> {
        self.imp().event.borrow().clone()
    }

    /// Sets the event the item will present in the agenda view.
    pub fn set_event(&self, event: Option<&GcalEvent>) {
        let imp = self.imp();

        if imp.event.borrow().as_ref() == event {
            return;
        }

        imp.event.replace(event.cloned());
        self.notify("event");
    }
}

impl Default for GcalAgendaViewItem {
    fn default() -> Self {
        Self::new()
    }
}

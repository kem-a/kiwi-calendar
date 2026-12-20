// gcal-stub-calendar.c
//
// Copyright 2019 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use gio::prelude::*;
use gio::subclass::prelude::*;

use kiwi_calendar::core::calendar::{GcalCalendar, GcalCalendarImpl};

mod imp {
    use super::*;

    /// A `GcalCalendar` that never connects to Evolution Data Server.
    #[derive(Default)]
    pub struct GcalStubCalendar;

    #[glib::object_subclass]
    impl ObjectSubclass for GcalStubCalendar {
        const NAME: &'static str = "GcalStubCalendar";
        type Type = super::GcalStubCalendar;
        type ParentType = GcalCalendar;
        // Overrides the parent's GInitable implementation
        type Interfaces = (gio::Initable,);
    }

    impl ObjectImpl for GcalStubCalendar {}

    impl GcalCalendarImpl for GcalStubCalendar {}

    /*
     * GInitable iface
     */

    impl InitableImpl for GcalStubCalendar {
        fn init(&self, _cancellable: Option<&gio::Cancellable>) -> Result<(), glib::Error> {
            Ok(())
        }
    }
}

glib::wrapper! {
    pub struct GcalStubCalendar(ObjectSubclass<imp::GcalStubCalendar>)
        @extends GcalCalendar,
        @implements gio::Initable, gio::AsyncInitable;
}

impl GcalStubCalendar {
    /// `gcal_stub_calendar_new (NULL, error)`: a calendar for the "stub" source.
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> Result<GcalCalendar, glib::Error> {
        let source = eds::ESource::new_with_uid("stub")?;

        gio::Initable::builder::<GcalStubCalendar>()
            .property("source", source)
            .build(None::<&gio::Cancellable>)
            .map(|calendar| calendar.upcast())
    }
}

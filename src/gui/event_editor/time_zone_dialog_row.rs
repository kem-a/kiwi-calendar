// gcal-time-zone-dialog-row.c
//
// Copyright (C) 2024 Titouan Real <titouan.real@gmail.com>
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

use std::cell::OnceCell;

use adw::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-time-zone-dialog-row.ui")]
    pub struct GcalTimeZoneDialogRow {
        pub(super) location: OnceCell<gweather::Location>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalTimeZoneDialogRow {
        const NAME: &'static str = "GcalTimeZoneDialogRow";
        type Type = super::GcalTimeZoneDialogRow;
        type ParentType = adw::ActionRow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for GcalTimeZoneDialogRow {}
    impl WidgetImpl for GcalTimeZoneDialogRow {}
    impl ListBoxRowImpl for GcalTimeZoneDialogRow {}
    impl PreferencesRowImpl for GcalTimeZoneDialogRow {}
    impl ActionRowImpl for GcalTimeZoneDialogRow {}
}

glib::wrapper! {
    pub struct GcalTimeZoneDialogRow(ObjectSubclass<imp::GcalTimeZoneDialogRow>)
        @extends adw::ActionRow, adw::PreferencesRow, gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalTimeZoneDialogRow {
    pub fn new(location: &gweather::Location) -> GcalTimeZoneDialogRow {
        let widget = glib::Object::new::<GcalTimeZoneDialogRow>();
        widget.imp().location.set(location.clone()).expect("location is set once");
        widget
    }

    pub fn location(&self) -> gweather::Location {
        self.imp().location.get().expect("created with GcalTimeZoneDialogRow::new()").clone()
    }
}

// gcal-event-organizer.c
//
// Copyright (C) 2025 Alen Galinec <mind.on.warp@gmail.com>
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

use std::cell::OnceCell;
use std::sync::OnceLock;

use glib::prelude::*;
use glib::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalEventOrganizer {
        pub(super) ecal_organizer: OnceCell<eds::ECalComponentOrganizer>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalEventOrganizer {
        const NAME: &'static str = "GcalEventOrganizer";
        type Type = super::GcalEventOrganizer;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for GcalEventOrganizer {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The display (common name) of the organizer.
                    glib::ParamSpecString::builder("name").read_only().build(),
                    // This corresponds with the "value" from the ECalComponentOrganizer.
                    // This is the email address or, more generally, the URI of the organizer.
                    glib::ParamSpecString::builder("uri").read_only().build(),
                    // The mailto of the user acting on behalf of self.
                    glib::ParamSpecString::builder("sent-by").read_only().build(),
                    // The language (used for text) of the organizer.
                    glib::ParamSpecString::builder("language").read_only().build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            let obj = self.obj();
            match pspec.name() {
                "name" => obj.name().to_value(),
                "uri" => obj.uri().to_value(),
                "sent-by" => obj.sent_by().to_value(),
                "language" => obj.language().to_value(),
                _ => unreachable!(),
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalEventOrganizer(ObjectSubclass<imp::GcalEventOrganizer>);
}

impl GcalEventOrganizer {
    /// Takes the ECalComponentOrganizer from its parent event instance and stores a copy
    /// of it internally.
    pub fn new(ecal_organizer: &eds::ECalComponentOrganizer) -> GcalEventOrganizer {
        let obj: GcalEventOrganizer = glib::Object::new();
        let _ = obj.imp().ecal_organizer.set(ecal_organizer.clone());
        obj
    }

    fn ecal_organizer(&self) -> &eds::ECalComponentOrganizer {
        self.imp().ecal_organizer.get().expect("created with GcalEventOrganizer::new")
    }

    /// The common name (CN).
    pub fn name(&self) -> Option<glib::GString> {
        self.ecal_organizer().get_cn()
    }

    /// The URI aka ECalComponentOrganizer.value is normally the "mailto:user@email.org".
    pub fn uri(&self) -> Option<glib::GString> {
        self.ecal_organizer().get_value()
    }

    /// "mailto:" of the sender.
    pub fn sent_by(&self) -> Option<glib::GString> {
        self.ecal_organizer().get_sentby()
    }

    pub fn language(&self) -> Option<glib::GString> {
        self.ecal_organizer().get_language()
    }
}

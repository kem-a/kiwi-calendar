// gcal-attendees-section.c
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

use adw::prelude::*;
use adw::subclass::prelude::*;
use std::cell::RefCell;
use std::sync::OnceLock;

use crate::core::event::GcalEvent;
use crate::core::event_organizer::GcalEventOrganizer;
use crate::gui::event_editor::attendee_summary_row::GcalAttendeeSummaryRow;
use crate::gui::event_editor::event_editor_section::{GcalEventEditorSection, GcalEventEditorSectionImpl};
use crate::gui::event_editor::organizer_row::GcalOrganizerRow;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-attendees-section.ui")]
    pub struct GcalAttendeesSection {
        // Both belong to the event in C (not owned).
        pub(super) organizer: RefCell<Option<GcalEventOrganizer>>,
        pub(super) attendees: RefCell<Option<gio::ListModel>>,

        // Bound as in C, never read.
        #[allow(dead_code)]
        #[template_child]
        pub(super) summary_row: TemplateChild<adw::ActionRow>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalAttendeesSection {
        const NAME: &'static str = "GcalAttendeesSection";
        type Type = super::GcalAttendeesSection;
        type ParentType = GcalEventEditorSection;

        fn class_init(klass: &mut Self::Class) {
            GcalOrganizerRow::ensure_type();
            GcalAttendeeSummaryRow::ensure_type();

            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for GcalAttendeesSection {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // ListStore of #GcalEventAttendee.
                    // Passed to the summary rows #GcalAttendeeSummaryRow.
                    glib::ParamSpecObject::builder::<gio::ListModel>("attendees").read_only().build(),
                    // Organizer of the event.
                    // #GcalOrganizerRow binds to this property.
                    glib::ParamSpecObject::builder::<GcalEventOrganizer>("organizer").build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "attendees" => self.attendees.borrow().to_value(),
                "organizer" => self.organizer.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "organizer" => {
                    self.organizer.replace(value.get().expect("a GcalEventOrganizer"));
                }
                _ => unreachable!(),
            }
        }
    }

    impl WidgetImpl for GcalAttendeesSection {}
    impl PreferencesGroupImpl for GcalAttendeesSection {}

    impl GcalEventEditorSectionImpl for GcalAttendeesSection {
        fn event_set_cb(&self, event: Option<&GcalEvent>) {
            match event {
                Some(event) => {
                    self.organizer.replace(event.organizer());
                    self.attendees.replace(event.attendees());
                }
                None => {
                    self.organizer.replace(None);
                    self.attendees.replace(None);
                }
            }

            let obj = self.obj();
            obj.notify("attendees");
            obj.notify("organizer");
        }
    }
}

glib::wrapper! {
    pub struct GcalAttendeesSection(ObjectSubclass<imp::GcalAttendeesSection>)
        @extends GcalEventEditorSection, adw::PreferencesGroup, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

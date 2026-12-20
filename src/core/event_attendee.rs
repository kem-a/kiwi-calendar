// gcal-event-attendee.c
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

use crate::enums::{GcalEventAttendeePartStat, GcalEventAttendeeRole, GcalEventAttendeeType};

/*
 * Auxiliary methods
 */

fn to_gcal_attendee_type(ical_type: eds::ffi::ICalParameterCutype) -> GcalEventAttendeeType {
    match ical_type {
        eds::ffi::I_CAL_CUTYPE_INDIVIDUAL => GcalEventAttendeeType::Individual,
        eds::ffi::I_CAL_CUTYPE_GROUP => GcalEventAttendeeType::Group,
        eds::ffi::I_CAL_CUTYPE_RESOURCE => GcalEventAttendeeType::Resource,
        eds::ffi::I_CAL_CUTYPE_ROOM => GcalEventAttendeeType::Room,
        eds::ffi::I_CAL_CUTYPE_UNKNOWN => GcalEventAttendeeType::Unknown,
        _ => GcalEventAttendeeType::None,
    }
}

fn to_gcal_attendee_participation_status(ical_rsvp: eds::ffi::ICalParameterPartstat) -> GcalEventAttendeePartStat {
    match ical_rsvp {
        eds::ffi::I_CAL_PARTSTAT_NEEDSACTION => GcalEventAttendeePartStat::NeedsAction,
        eds::ffi::I_CAL_PARTSTAT_ACCEPTED => GcalEventAttendeePartStat::Accepted,
        eds::ffi::I_CAL_PARTSTAT_DECLINED => GcalEventAttendeePartStat::Declined,
        eds::ffi::I_CAL_PARTSTAT_TENTATIVE => GcalEventAttendeePartStat::Tentative,
        eds::ffi::I_CAL_PARTSTAT_DELEGATED => GcalEventAttendeePartStat::Delegated,
        eds::ffi::I_CAL_PARTSTAT_COMPLETED => GcalEventAttendeePartStat::Completed,
        eds::ffi::I_CAL_PARTSTAT_INPROCESS => GcalEventAttendeePartStat::InProcess,
        eds::ffi::I_CAL_PARTSTAT_FAILED => GcalEventAttendeePartStat::Failed,
        _ => GcalEventAttendeePartStat::None,
    }
}

fn to_gcal_attendee_role(ical_role: eds::ffi::ICalParameterRole) -> GcalEventAttendeeRole {
    match ical_role {
        eds::ffi::I_CAL_ROLE_CHAIR => GcalEventAttendeeRole::Chair,
        eds::ffi::I_CAL_ROLE_REQPARTICIPANT => GcalEventAttendeeRole::Required,
        eds::ffi::I_CAL_ROLE_OPTPARTICIPANT => GcalEventAttendeeRole::Optional,
        eds::ffi::I_CAL_ROLE_NONPARTICIPANT => GcalEventAttendeeRole::NonParticipant,
        _ => GcalEventAttendeeRole::None,
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalEventAttendee {
        pub(super) ecal_attendee: OnceCell<eds::ECalComponentAttendee>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalEventAttendee {
        const NAME: &'static str = "GcalEventAttendee";
        type Type = super::GcalEventAttendee;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for GcalEventAttendee {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The display name (common name) of the attendee.
                    glib::ParamSpecString::builder("name").read_only().build(),
                    // The calendar user type of the attendee.
                    glib::ParamSpecEnum::builder_with_default("type", GcalEventAttendeeType::None)
                        .read_only()
                        .build(),
                    // The mailto of the attendee that self is delegated from.
                    glib::ParamSpecString::builder("delegated-from").read_only().build(),
                    // The mailto of the attendee that self is delegating to.
                    glib::ParamSpecString::builder("delegated-to").read_only().build(),
                    // The language (for text) of the attendee.
                    glib::ParamSpecString::builder("language").read_only().build(),
                    // Group or list membership.
                    glib::ParamSpecString::builder("member").read_only().build(),
                    // The participation status response of the attendee.
                    glib::ParamSpecEnum::builder_with_default("participation-status", GcalEventAttendeePartStat::None)
                        .read_only()
                        .build(),
                    // Participation role of the attendee (e.g. "required", "optional").
                    glib::ParamSpecEnum::builder_with_default("role", GcalEventAttendeeRole::None)
                        .read_only()
                        .build(),
                    // Whether this attendee requires RSVP or not.
                    glib::ParamSpecBoolean::builder("requires-rsvp").read_only().build(),
                    // The mailto of the user that is acting on behalf of this attendee.
                    glib::ParamSpecString::builder("sent-by").read_only().build(),
                    // The "value" of the ECalComponentAttendee: the email address or, more
                    // generally, the URI of the attendee, which can also be a resource/room.
                    glib::ParamSpecString::builder("uri").read_only().build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            let obj = self.obj();
            match pspec.name() {
                "name" => obj.name().to_value(),
                "type" => obj.attendee_type().to_value(),
                "delegated-from" => obj.delegated_from().to_value(),
                "delegated-to" => obj.delegated_to().to_value(),
                "language" => obj.language().to_value(),
                "member" => obj.member().to_value(),
                "participation-status" => obj.part_status().to_value(),
                "role" => obj.role().to_value(),
                "requires-rsvp" => obj.requires_rsvp().to_value(),
                "sent-by" => obj.sent_by().to_value(),
                "uri" => obj.uri().to_value(),
                _ => unreachable!(),
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalEventAttendee(ObjectSubclass<imp::GcalEventAttendee>);
}

impl GcalEventAttendee {
    /// Stores a copy of `ecal_attendee`.
    pub fn new(ecal_attendee: &eds::ECalComponentAttendee) -> GcalEventAttendee {
        let obj: GcalEventAttendee = glib::Object::new();
        let _ = obj.imp().ecal_attendee.set(ecal_attendee.clone());
        obj
    }

    fn ecal_attendee(&self) -> &eds::ECalComponentAttendee {
        self.imp().ecal_attendee.get().expect("created with GcalEventAttendee::new")
    }

    /// The common name (CN).
    pub fn name(&self) -> Option<glib::GString> {
        self.ecal_attendee().get_cn()
    }

    pub fn attendee_type(&self) -> GcalEventAttendeeType {
        to_gcal_attendee_type(self.ecal_attendee().get_cutype())
    }

    /// The mailto of the attendee that `self` is delegated from.
    pub fn delegated_from(&self) -> Option<glib::GString> {
        self.ecal_attendee().get_delegatedfrom()
    }

    /// The mailto of the attendee that `self` is delegating to.
    pub fn delegated_to(&self) -> Option<glib::GString> {
        self.ecal_attendee().get_delegatedto()
    }

    pub fn language(&self) -> Option<glib::GString> {
        self.ecal_attendee().get_language()
    }

    /// Group or list membership.
    pub fn member(&self) -> Option<glib::GString> {
        self.ecal_attendee().get_member()
    }

    pub fn part_status(&self) -> GcalEventAttendeePartStat {
        to_gcal_attendee_participation_status(self.ecal_attendee().get_partstat())
    }

    /// Whether the attendee is required, optional, etc.
    pub fn role(&self) -> GcalEventAttendeeRole {
        to_gcal_attendee_role(self.ecal_attendee().get_role())
    }

    pub fn requires_rsvp(&self) -> bool {
        self.ecal_attendee().get_rsvp()
    }

    /// The mailto of "sent-by".
    pub fn sent_by(&self) -> Option<glib::GString> {
        self.ecal_attendee().get_sentby()
    }

    /// The "value" of the ECalComponentAttendee: the URI of the attendee.
    pub fn uri(&self) -> Option<glib::GString> {
        self.ecal_attendee().get_value()
    }
}

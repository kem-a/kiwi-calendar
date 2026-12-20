// test-event-attendee.c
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

use eds::ffi;
use kiwi_calendar::core::event_attendee::GcalEventAttendee;
use kiwi_calendar::enums::{GcalEventAttendeePartStat, GcalEventAttendeeRole, GcalEventAttendeeType};

const STUB_URI: &str = "mailto:mind.on.warp@gmail.com";
const STUB_MEMBER: &str = "mailto:mind.on.warp@gmail.com";
const STUB_CUTYPE: ffi::ICalParameterCutype = ffi::I_CAL_CUTYPE_INDIVIDUAL;
const STUB_ROLE: ffi::ICalParameterRole = ffi::I_CAL_ROLE_REQPARTICIPANT;
const STUB_PARTSTAT: ffi::ICalParameterPartstat = ffi::I_CAL_PARTSTAT_NEEDSACTION;
const STUB_RSVP: bool = true;
const STUB_DELFROM: &str = "mailto:boss@gnome.calendar.org";
const STUB_DELTO: &str = "mailto:other-boss@gnome.calendar.org";
const STUB_SENTBY: &str = "mailto:whoami@web.de";
const STUB_CN: &str = "Bugs Bunny";
const STUB_LANGUAGE: &str = "Denglisch";

fn init() {
    kiwi_calendar::testing::init();
    // SAFETY: tests run with --test-threads=1.
    unsafe { std::env::set_var("TZ", "UTC") };
}

/// Creates a stub ECalComponentAttendee.
fn stub_ecal_attendee() -> eds::ECalComponentAttendee {
    eds::ECalComponentAttendee::new_full(
        Some(STUB_URI),
        Some(STUB_MEMBER),
        STUB_CUTYPE,
        STUB_ROLE,
        STUB_PARTSTAT,
        STUB_RSVP,
        Some(STUB_DELFROM),
        Some(STUB_DELTO),
        Some(STUB_SENTBY),
        Some(STUB_CN),
        Some(STUB_LANGUAGE),
    )
    .unwrap()
}

#[test]
fn event_attendee_new() {
    init();

    let ecal_attendee = stub_ecal_attendee();
    let our_attendee = GcalEventAttendee::new(&ecal_attendee);

    assert_eq!(our_attendee.uri().as_deref(), Some(STUB_URI));
    assert_eq!(our_attendee.member().as_deref(), Some(STUB_MEMBER));
    assert_eq!(our_attendee.attendee_type(), GcalEventAttendeeType::Individual);
    assert_eq!(our_attendee.role(), GcalEventAttendeeRole::Required);
    assert_eq!(our_attendee.part_status(), GcalEventAttendeePartStat::NeedsAction);
    assert_eq!(our_attendee.requires_rsvp(), STUB_RSVP);
    assert_eq!(our_attendee.delegated_from().as_deref(), Some(STUB_DELFROM));
    assert_eq!(our_attendee.delegated_to().as_deref(), Some(STUB_DELTO));
    assert_eq!(our_attendee.sent_by().as_deref(), Some(STUB_SENTBY));
    assert_eq!(our_attendee.name().as_deref(), Some(STUB_CN));
    assert_eq!(our_attendee.language().as_deref(), Some(STUB_LANGUAGE));
}

#[test]
fn event_attendee_cutype_tests() {
    init();

    let ecal_attendee = stub_ecal_attendee();

    let cases = [
        // X -> NONE
        (ffi::I_CAL_CUTYPE_X, GcalEventAttendeeType::None),
        // INDIVIDUAL -> INDIVIDUAL
        (ffi::I_CAL_CUTYPE_INDIVIDUAL, GcalEventAttendeeType::Individual),
        // GROUP -> GROUP
        (ffi::I_CAL_CUTYPE_GROUP, GcalEventAttendeeType::Group),
        // RESOURCE -> RESOURCE
        (ffi::I_CAL_CUTYPE_RESOURCE, GcalEventAttendeeType::Resource),
        // ROOM -> ROOM
        (ffi::I_CAL_CUTYPE_ROOM, GcalEventAttendeeType::Room),
        // UNKNOWN -> UNKNOWN
        (ffi::I_CAL_CUTYPE_UNKNOWN, GcalEventAttendeeType::Unknown),
        // NONE -> NONE
        (ffi::I_CAL_CUTYPE_NONE, GcalEventAttendeeType::None),
    ];

    for (cutype, expected) in cases {
        ecal_attendee.set_cutype(cutype);
        let our_attendee = GcalEventAttendee::new(&ecal_attendee);
        assert_eq!(our_attendee.attendee_type(), expected);
    }
}

#[test]
fn event_attendee_participation_tests() {
    init();

    let ecal_attendee = stub_ecal_attendee();

    let cases = [
        // X -> NONE
        (ffi::I_CAL_PARTSTAT_X, GcalEventAttendeePartStat::None),
        // NEEDSACTION -> NEEDSACTION
        (ffi::I_CAL_PARTSTAT_NEEDSACTION, GcalEventAttendeePartStat::NeedsAction),
        // ACCEPTED -> ACCEPTED
        (ffi::I_CAL_PARTSTAT_ACCEPTED, GcalEventAttendeePartStat::Accepted),
        // DECLINED -> DECLINED
        (ffi::I_CAL_PARTSTAT_DECLINED, GcalEventAttendeePartStat::Declined),
        // TENTATIVE -> TENTATIVE
        (ffi::I_CAL_PARTSTAT_TENTATIVE, GcalEventAttendeePartStat::Tentative),
        // DELEGATED -> DELEGATED
        (ffi::I_CAL_PARTSTAT_DELEGATED, GcalEventAttendeePartStat::Delegated),
        // COMPLETED -> COMPLETED
        (ffi::I_CAL_PARTSTAT_COMPLETED, GcalEventAttendeePartStat::Completed),
        // INPROCESS -> INPROCESS
        (ffi::I_CAL_PARTSTAT_INPROCESS, GcalEventAttendeePartStat::InProcess),
        // FAILED -> FAILED
        (ffi::I_CAL_PARTSTAT_FAILED, GcalEventAttendeePartStat::Failed),
        // NONE -> NONE
        (ffi::I_CAL_PARTSTAT_NONE, GcalEventAttendeePartStat::None),
    ];

    for (partstat, expected) in cases {
        ecal_attendee.set_partstat(partstat);
        let our_attendee = GcalEventAttendee::new(&ecal_attendee);
        assert_eq!(our_attendee.part_status(), expected);
    }
}

#[test]
fn event_attendee_role_tests() {
    init();

    let ecal_attendee = stub_ecal_attendee();

    let cases = [
        // X -> NONE
        (ffi::I_CAL_ROLE_X, GcalEventAttendeeRole::None),
        // CHAIR -> CHAIR
        (ffi::I_CAL_ROLE_CHAIR, GcalEventAttendeeRole::Chair),
        // REQPARTICIPANT -> REQUIRED
        (ffi::I_CAL_ROLE_REQPARTICIPANT, GcalEventAttendeeRole::Required),
        // OPTPARTICIPANT -> OPTIONAL
        (ffi::I_CAL_ROLE_OPTPARTICIPANT, GcalEventAttendeeRole::Optional),
        // NONPARTICIPANT -> NONPARTICIPANT
        (ffi::I_CAL_ROLE_NONPARTICIPANT, GcalEventAttendeeRole::NonParticipant),
        // NONE -> NONE
        (ffi::I_CAL_ROLE_NONE, GcalEventAttendeeRole::None),
    ];

    for (role, expected) in cases {
        ecal_attendee.set_role(role);
        let our_attendee = GcalEventAttendee::new(&ecal_attendee);
        assert_eq!(our_attendee.role(), expected);
    }
}

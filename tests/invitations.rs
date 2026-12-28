// SPDX-License-Identifier: GPL-3.0-or-later

use eds::prelude::*;
use kiwi_calendar::core::invitations::{is_cancellation, response, set_response};
use kiwi_calendar::enums::GcalEventAttendeePartStat as PartStat;

const ME: &str = "me@example.org";

/// An event with `lines` in it.
fn component(lines: &str) -> eds::ICalComponent {
    kiwi_calendar::testing::init();
    eds::ICalComponent::new_from_string(&format!(
        "BEGIN:VEVENT\nUID:invitation@example.org\nDTSTART:20300506T100000Z\nDTEND:20300506T110000Z\nSEQUENCE:3\n\
         SUMMARY:Invitation\n{lines}END:VEVENT\n"
    ))
    .expect("a valid component")
}

#[test]
fn response_reads_the_own_status() {
    let with_status = |parameters: &str| {
        component(&format!(
            "ORGANIZER:mailto:ana@example.org\nATTENDEE;PARTSTAT=ACCEPTED:mailto:ana@example.org\n\
             ATTENDEE{parameters}:MAILTO:Me@Example.org\n"
        ))
    };

    for (parameters, expected) in [
        ("", PartStat::NeedsAction),
        (";PARTSTAT=NEEDS-ACTION;RSVP=TRUE", PartStat::NeedsAction),
        (";PARTSTAT=ACCEPTED", PartStat::Accepted),
        (";PARTSTAT=TENTATIVE", PartStat::Tentative),
        (";PARTSTAT=DECLINED", PartStat::Declined),
        (";PARTSTAT=DELEGATED", PartStat::None),
    ] {
        assert_eq!(response(&with_status(parameters), ME), Some(expected), "{parameters}");
    }
}

#[test]
fn response_finds_the_address_in_the_email_parameter() {
    let component = component(
        "ORGANIZER:mailto:ana@example.org\nATTENDEE;PARTSTAT=TENTATIVE;EMAIL=me@example.org:/principals/users/me/\n",
    );
    assert_eq!(response(&component, ME), Some(PartStat::Tentative));
}

#[test]
fn response_is_none_without_an_invitation() {
    for lines in [
        // No organizer
        "ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@example.org\n",
        // Organized by the user
        "ORGANIZER:mailto:me@example.org\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@example.org\n",
        // Someone else is invited, with an address that contains the user's
        "ORGANIZER:mailto:ana@example.org\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:not-me@example.org\n",
        // Cancelled
        "ORGANIZER:mailto:ana@example.org\nSTATUS:CANCELLED\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@example.org\n",
    ] {
        let component = component(lines);
        let before = component.as_ical_string();
        assert_eq!(response(&component, ME), None, "{lines}");
        assert!(!set_response(&component, ME, PartStat::Accepted), "{lines}");
        assert_eq!(component.as_ical_string(), before);
    }
}

#[test]
fn is_cancellation_ignores_the_own_status() {
    for (lines, expected) in [
        ("ORGANIZER:mailto:ana@example.org\nSTATUS:CANCELLED\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@example.org\n", true),
        ("ORGANIZER:mailto:ana@example.org\nSTATUS:CANCELLED\nATTENDEE;PARTSTAT=TENTATIVE:mailto:me@example.org\n", true),
        ("ORGANIZER:mailto:ana@example.org\nSTATUS:CANCELLED\nATTENDEE;PARTSTAT=DECLINED:mailto:me@example.org\n", true),
        // Not cancelled
        ("ORGANIZER:mailto:ana@example.org\nATTENDEE;PARTSTAT=TENTATIVE:mailto:me@example.org\n", false),
        ("ORGANIZER:mailto:ana@example.org\nSTATUS:CONFIRMED\nATTENDEE;PARTSTAT=TENTATIVE:mailto:me@example.org\n", false),
        // Cancelled by the user
        ("ORGANIZER:mailto:me@example.org\nSTATUS:CANCELLED\nATTENDEE;PARTSTAT=ACCEPTED:mailto:me@example.org\n", false),
        // Someone else is invited
        ("ORGANIZER:mailto:ana@example.org\nSTATUS:CANCELLED\nATTENDEE;PARTSTAT=ACCEPTED:mailto:bo@example.org\n", false),
        // No organizer
        ("STATUS:CANCELLED\nATTENDEE;PARTSTAT=ACCEPTED:mailto:me@example.org\n", false),
    ] {
        assert_eq!(is_cancellation(&component(lines), ME), expected, "{lines}");
    }
}

#[test]
fn set_response_changes_only_the_own_status() {
    let lines = "ORGANIZER;CN=Ana:mailto:ana@example.org\n\
                 ATTENDEE;PARTSTAT=NEEDS-ACTION;CN=Bo:mailto:bo@example.org\n\
                 ATTENDEE;PARTSTAT=NEEDS-ACTION;ROLE=OPT-PARTICIPANT;RSVP=TRUE;CN=Me:mailto:me@example.org\n\
                 X-CUSTOM;X-PARAMETER=1:kept\n";

    for (status, text) in
        [(PartStat::Accepted, "ACCEPTED"), (PartStat::Tentative, "TENTATIVE"), (PartStat::Declined, "DECLINED")]
    {
        let component = component(lines);
        let own = |component: &eds::ICalComponent| -> Vec<String> {
            let text = component.as_ical_string().unwrap().replace("\r\n ", "");
            text.lines().map(str::to_owned).collect()
        };
        let before = own(&component);

        assert!(set_response(&component, ME, status));
        assert_eq!(response(&component, ME), Some(status));

        let changed: Vec<(String, String)> =
            before.into_iter().zip(own(&component)).filter(|(before, after)| before != after).collect();
        assert_eq!(changed.len(), 1, "{changed:?}");
        let (before, after) = &changed[0];
        assert!(before.ends_with(":mailto:me@example.org"));
        // libical moves the changed parameter to the end
        let parameters = |line: &str| {
            let mut parameters: Vec<String> = line.split([';', ':']).map(str::to_owned).collect();
            parameters.sort();
            parameters
        };
        assert_eq!(parameters(after), parameters(&before.replace("NEEDS-ACTION", text)));
    }
}

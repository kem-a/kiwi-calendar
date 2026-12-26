// Checks that generated bindings parse, copy and free libical/EDS objects correctly.
use eds::*;

const ICS: &str = include_str!("../../tests/calendar.ics");

#[test]
fn parse_calendar_and_events() {
    let cal = ICalComponent::new_from_string(ICS).expect("parse");
    let mut n = 0;
    let mut sub = cal.get_first_component(I_CAL_VEVENT_COMPONENT);
    while let Some(vevent) = sub {
        n += 1;
        assert!(vevent.get_summary().is_some());
        let dtstart = vevent.get_dtstart().expect("dtstart");
        assert!(dtstart.get_year() >= 2013);
        // ECalComponent takes ownership of a clone
        let comp = ECalComponent::new_from_icalcomponent(vevent.clone_().unwrap()).expect("component");
        let summary = comp.get_summary().expect("summary");
        assert!(summary.get_value().unwrap().contains("Access-A-Ride"));
        let dt = comp.get_dtstart().expect("ECalComponentDateTime");
        assert_eq!(dt.get_tzid().as_deref(), Some("America/New_York"));
        let copy = dt.clone();
        drop(dt);
        assert!(copy.get_value().is_some());
        sub = cal.get_next_component(I_CAL_VEVENT_COMPONENT);
    }
    assert!(n >= 2);
}

// The by-day and errno wrappers call different functions in libical 3 and 4.
#[test]
fn recurrence_by_day_and_errno() {
    let rrule = ICalRecurrence::new().unwrap();
    assert_eq!(rrule.get_by_day(0), 0x7f7f);
    rrule.set_by_day(0, 2);
    rrule.set_by_day(1, 3);
    assert_eq!([rrule.get_by_day(0), rrule.get_by_day(1), rrule.get_by_day(2)], [2, 3, 0x7f7f]);

    let prop = ICalProperty::new_rrule(&rrule).unwrap();
    let parsed = prop.get_rrule().unwrap();
    assert_eq!([parsed.get_by_day(0), parsed.get_by_day(1), parsed.get_by_day(2)], [2, 3, 0x7f7f]);

    assert!(ICalComponent::new_from_string("BEGIN:VCALENDAR\nEND:VCALENDAR").is_some());
    assert_eq!(i_cal_errno_return(), I_CAL_NO_ERROR);
}

#[test]
fn time_roundtrip() {
    let t = ICalTime::new_null_time().unwrap();
    t.set_date(2024, 2, 29);
    t.set_time(12, 0, 0);
    assert_eq!(t.get_month(), 2);
    assert_eq!(t.get_day(), 29);
    assert_eq!(t.get_hour(), 12);
}

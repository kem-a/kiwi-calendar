// test-daylight-saving.c
//
// Copyright © 2023 Daniel García Moreno <daniel.garcia@suse.com>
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

// Bugs: https://gitlab.gnome.org/GNOME/gnome-calendar/-/issues/

use kiwi_calendar::utils::date_time_utils::gcal_date_time_add_floating_minutes;

fn init() {
    kiwi_calendar::testing::init();
    // SAFETY: tests run with --test-threads=1.
    unsafe { std::env::set_var("TZ", "UTC") };
}

/*********************************************************************************************************************/

// Bug 482
#[test]
fn floating_minutes() {
    init();

    let start_cell = 3 * 2; // three hours (daylight time starts at 3:00 AM)
    let end_cell = start_cell;

    let cest = glib::TimeZone::from_identifier(Some("Europe/Madrid")).unwrap();

    // Without daylight saving change
    let week_start = glib::DateTime::new(&cest, 2023, 11, 5, 0, 0, 0.0).unwrap();
    assert_eq!(week_start.format_iso8601().unwrap(), "2023-11-05T00:00:00+01");
    assert!(!week_start.is_daylight_savings());

    let start = gcal_date_time_add_floating_minutes(&week_start, start_cell * 30);
    let end = gcal_date_time_add_floating_minutes(&week_start, (end_cell + 1) * 30);

    assert!(!start.is_daylight_savings());
    assert!(!end.is_daylight_savings());

    assert_eq!(start.format_iso8601().unwrap(), "2023-11-05T03:00:00+01");
    assert_eq!(end.format_iso8601().unwrap(), "2023-11-05T03:30:00+01");
}

// Bug 482
#[test]
fn floating_minutes_october() {
    init();

    let start_cell = 3 * 2; // three hours (daylight time starts at 3:00 AM)
    let end_cell = start_cell;

    let cest = glib::TimeZone::from_identifier(Some("Europe/Madrid")).unwrap();

    // With daylight saving change
    let week_start = glib::DateTime::new(&cest, 2023, 10, 29, 0, 0, 0.0).unwrap();
    assert_eq!(week_start.format_iso8601().unwrap(), "2023-10-29T00:00:00+02");
    assert!(week_start.is_daylight_savings());

    let start = gcal_date_time_add_floating_minutes(&week_start, start_cell * 30);
    let end = gcal_date_time_add_floating_minutes(&week_start, (end_cell + 1) * 30);

    assert_eq!(start.format_iso8601().unwrap(), "2023-10-29T03:00:00+01");
    assert_eq!(end.format_iso8601().unwrap(), "2023-10-29T03:30:00+01");
}

// Bug 482
#[test]
fn floating_minutes_march() {
    init();

    let start_cell = 3 * 2; // three hours (daylight time starts at 3:00 AM)
    let end_cell = start_cell;

    let cest = glib::TimeZone::from_identifier(Some("Europe/Madrid")).unwrap();

    // With daylight saving change
    let week_start = glib::DateTime::new(&cest, 2023, 3, 26, 0, 0, 0.0).unwrap();
    assert_eq!(week_start.format_iso8601().unwrap(), "2023-03-26T00:00:00+01");
    assert!(!week_start.is_daylight_savings());

    let start = gcal_date_time_add_floating_minutes(&week_start, start_cell * 30);
    let end = gcal_date_time_add_floating_minutes(&week_start, (end_cell + 1) * 30);

    assert_eq!(start.format_iso8601().unwrap(), "2023-03-26T03:00:00+02");
    assert_eq!(end.format_iso8601().unwrap(), "2023-03-26T03:30:00+02");
}

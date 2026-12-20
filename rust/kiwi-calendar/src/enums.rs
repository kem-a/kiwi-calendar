// gcal-enums.h
//
// Copyright © 2018 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

#[derive(Debug, Eq, PartialEq, Clone, Copy, Default, glib::Enum)]
#[enum_type(name = "GcalTimeFormat")]
#[repr(i32)]
pub enum GcalTimeFormat {
    #[default]
    #[enum_value(name = "GCAL_TIME_FORMAT_12H", nick = "12h")]
    Format12h = 0,
    #[enum_value(name = "GCAL_TIME_FORMAT_24H", nick = "24h")]
    Format24h = 1,
}

#[derive(Debug, Eq, PartialEq, Clone, Copy, Default, glib::Enum)]
#[enum_type(name = "GcalWindowView")]
#[repr(i32)]
pub enum GcalWindowView {
    #[default]
    #[enum_value(name = "GCAL_WINDOW_VIEW_MONTH", nick = "month")]
    Month = 0,
    #[enum_value(name = "GCAL_WINDOW_VIEW_WEEK", nick = "week")]
    Week = 1,
    #[enum_value(name = "GCAL_WINDOW_VIEW_AGENDA", nick = "agenda")]
    Agenda = 2,
    #[enum_value(name = "GCAL_WINDOW_VIEW_N_VIEWS", nick = "n-views")]
    NViews = 3,
}

#[glib::flags(name = "GcalWeekDay")]
pub enum GcalWeekDay {
    #[flags_value(name = "GCAL_WEEK_DAY_MONDAY", nick = "monday")]
    MONDAY = 1 << 0,
    #[flags_value(name = "GCAL_WEEK_DAY_TUESDAY", nick = "tuesday")]
    TUESDAY = 1 << 1,
    #[flags_value(name = "GCAL_WEEK_DAY_WEDNESDAY", nick = "wednesday")]
    WEDNESDAY = 1 << 2,
    #[flags_value(name = "GCAL_WEEK_DAY_THURSDAY", nick = "thursday")]
    THURSDAY = 1 << 3,
    #[flags_value(name = "GCAL_WEEK_DAY_FRIDAY", nick = "friday")]
    FRIDAY = 1 << 4,
    #[flags_value(name = "GCAL_WEEK_DAY_SATURDAY", nick = "saturday")]
    SATURDAY = 1 << 5,
    #[flags_value(name = "GCAL_WEEK_DAY_SUNDAY", nick = "sunday")]
    SUNDAY = 1 << 6,
}

#[derive(Debug, Eq, PartialEq, Clone, Copy, Default, glib::Enum)]
#[enum_type(name = "GcalTimestampPolicy")]
#[repr(i32)]
pub enum GcalTimestampPolicy {
    #[default]
    #[enum_value(name = "GCAL_TIMESTAMP_POLICY_NONE", nick = "none")]
    None = 0,
    #[enum_value(name = "GCAL_TIMESTAMP_POLICY_START", nick = "start")]
    Start = 1,
    #[enum_value(name = "GCAL_TIMESTAMP_POLICY_END", nick = "end")]
    End = 2,
}

#[derive(Debug, Eq, PartialEq, Clone, Copy, Default, glib::Enum)]
#[enum_type(name = "GcalEventAttendeeType")]
#[repr(i32)]
pub enum GcalEventAttendeeType {
    #[default]
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_TYPE_INDIVIDUAL", nick = "individual")]
    Individual = 0,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_TYPE_GROUP", nick = "group")]
    Group = 1,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_TYPE_RESOURCE", nick = "resource")]
    Resource = 2,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_TYPE_ROOM", nick = "room")]
    Room = 3,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_TYPE_UNKNOWN", nick = "unknown")]
    Unknown = 4,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_TYPE_NONE", nick = "none")]
    None = 5,
}

#[derive(Debug, Eq, PartialEq, Clone, Copy, Default, glib::Enum)]
#[enum_type(name = "GcalEventAttendeePartStat")]
#[repr(i32)]
pub enum GcalEventAttendeePartStat {
    #[default]
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_PART_NEEDS_ACTION", nick = "needs-action")]
    NeedsAction = 0,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_PART_ACCEPTED", nick = "accepted")]
    Accepted = 1,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_PART_DECLINED", nick = "declined")]
    Declined = 2,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_PART_TENTATIVE", nick = "tentative")]
    Tentative = 3,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_PART_DELEGATED", nick = "delegated")]
    Delegated = 4,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_PART_COMPLETED", nick = "completed")]
    Completed = 5,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_PART_INPROCESS", nick = "inprocess")]
    InProcess = 6,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_PART_FAILED", nick = "failed")]
    Failed = 7,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_PART_NONE", nick = "none")]
    None = 8,
}

#[derive(Debug, Eq, PartialEq, Clone, Copy, Default, glib::Enum)]
#[enum_type(name = "GcalEventAttendeeRole")]
#[repr(i32)]
pub enum GcalEventAttendeeRole {
    #[default]
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_ROLE_CHAIR", nick = "chair")]
    Chair = 0,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_ROLE_REQUIRED", nick = "required")]
    Required = 1,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_ROLE_OPTIONAL", nick = "optional")]
    Optional = 2,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_ROLE_NONPARTICIPANT", nick = "nonparticipant")]
    NonParticipant = 3,
    #[enum_value(name = "GCAL_EVENT_ATTENDEE_ROLE_NONE", nick = "none")]
    None = 4,
}

#[glib::flags(name = "GcalEventAttendeeTypeFilterFlags")]
pub enum GcalEventAttendeeTypeFilterFlags {
    #[flags_value(name = "GCAL_EVENT_ATTENDEE_TYPE_FILTER_PERSON", nick = "person")]
    PERSON = 1 << 0,
    #[flags_value(name = "GCAL_EVENT_ATTENDEE_TYPE_FILTER_RESOURCE", nick = "resource")]
    RESOURCE = 1 << 1,
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The invitations the user has not answered yet, and the ones the organizer cancelled.
//!
//! CalDAV servers with scheduling put an invitation in the calendar as an event whose ATTENDEE
//! for the user has PARTSTAT=NEEDS-ACTION. Answering is changing that parameter: the server sees
//! it and tells the organizer. When the organizer cancels, the event stays with STATUS:CANCELLED.
//!
//! Every calendar gets a live view of its own instead of a `GcalTimeline`, which either leaves out
//! invitations to a single occurrence or repeats a series for each of its occurrences.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;

use eds::prelude::*;
use gio::prelude::*;
use glib::subclass::prelude::*;

use crate::core::calendar::{GcalCalendar, GcalCalendarExt};
use crate::core::clock::GcalClock;
use crate::core::event::GcalEvent;
use crate::core::manager::GcalManager;
use crate::enums::GcalEventAttendeePartStat;

const G_LOG_DOMAIN: &str = "GcalInvitations";

/// How far ahead invitations are listed; the query needs an end.
const RANGE_YEARS: i32 = 5;

fn is_cancelled(component: &eds::ICalComponent) -> bool {
    component.get_status() == eds::ffi::I_CAL_STATUS_CANCELLED
}

/// The ATTENDEE of `address`. `None` when the address is not invited or organizes the event itself.
fn own_attendee(component: &eds::ICalComponent, address: &str) -> Option<eds::ICalProperty> {
    let is_own = |property: &eds::ICalProperty| {
        eds::e_cal_util_get_property_email(property).is_some_and(|email| email.eq_ignore_ascii_case(address))
    };

    let organizer = component.get_first_property(eds::ffi::I_CAL_ORGANIZER_PROPERTY)?;
    if is_own(&organizer) {
        return None;
    }

    std::iter::successors(component.get_first_property(eds::ffi::I_CAL_ATTENDEE_PROPERTY), |_| {
        component.get_next_property(eds::ffi::I_CAL_ATTENDEE_PROPERTY)
    })
    .find(is_own)
}

/// Whether the organizer cancelled `component`, an event `address` is invited to.
pub fn is_cancellation(component: &eds::ICalComponent, address: &str) -> bool {
    is_cancelled(component) && own_attendee(component, address).is_some()
}

/// The answer of `address` to the invitation `component`; `None` when it is not one to answer:
/// the address is not invited, or the event is cancelled.
pub fn response(component: &eds::ICalComponent, address: &str) -> Option<GcalEventAttendeePartStat> {
    if is_cancelled(component) {
        return None;
    }
    let status = own_attendee(component, address)?.get_parameter_as_string("PARTSTAT");

    Some(match status.as_deref() {
        None | Some("NEEDS-ACTION") => GcalEventAttendeePartStat::NeedsAction,
        Some("ACCEPTED") => GcalEventAttendeePartStat::Accepted,
        Some("TENTATIVE") => GcalEventAttendeePartStat::Tentative,
        Some("DECLINED") => GcalEventAttendeePartStat::Declined,
        Some(_) => GcalEventAttendeePartStat::None,
    })
}

/// Sets the answer of `address` in `component` and nothing else: the event, its SEQUENCE and the
/// other attendees belong to the organizer. False when there is nothing to answer.
pub fn set_response(component: &eds::ICalComponent, address: &str, response: GcalEventAttendeePartStat) -> bool {
    let status = match response {
        GcalEventAttendeePartStat::Accepted => "ACCEPTED",
        GcalEventAttendeePartStat::Tentative => "TENTATIVE",
        GcalEventAttendeePartStat::Declined => "DECLINED",
        _ => return false,
    };

    let attendee = own_attendee(component, address).filter(|_| !is_cancelled(component));
    if let Some(attendee) = &attendee {
        attendee.set_parameter_from_string("PARTSTAT", status);
    }
    attendee.is_some()
}

/// The live view of a calendar; dropping it ends the view.
struct Watch {
    cancellable: gio::Cancellable,
    view: OnceCell<eds::ECalClientView>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.cancellable.cancel();
    }
}

mod imp {
    use super::*;

    pub struct GcalInvitations {
        pub(super) model: gio::ListStore,
        pub(super) watches: RefCell<HashMap<GcalCalendar, Watch>>,
    }

    impl Default for GcalInvitations {
        fn default() -> Self {
            Self {
                model: gio::ListStore::new::<GcalEvent>(),
                watches: RefCell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalInvitations {
        const NAME: &'static str = "GcalInvitations";
        type Type = super::GcalInvitations;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for GcalInvitations {}

    impl GcalInvitations {
        /// Lists the invitations of `calendar` from today on, replacing those listed before.
        pub(super) fn watch(&self, calendar: &GcalCalendar) {
            self.unwatch(calendar);

            // An invitation in a read-only calendar cannot be answered
            let Some(client) = calendar.client().filter(|_| !calendar.is_read_only()) else {
                return;
            };

            // From midnight: an event cancelled earlier today is still news
            let now = glib::DateTime::now_local().expect("the current time");
            let start = glib::DateTime::from_local(now.year(), now.month(), now.day_of_month(), 0, 0, 0.0).unwrap_or(now);
            let end = start.add_years(RANGE_YEARS).expect("a valid date");
            let format = |date: &glib::DateTime| {
                date.to_utc().and_then(|date| date.format("%Y%m%dT%H%M%SZ")).expect("a valid format")
            };
            let query = format!(
                "(and (contains? \"attendee\" \"\") (occur-in-time-range? (make-time \"{}\") (make-time \"{}\")))",
                format(&start),
                format(&end)
            );

            let cancellable = gio::Cancellable::new();
            let watch = Watch { cancellable: cancellable.clone(), view: OnceCell::new() };
            self.watches.borrow_mut().insert(calendar.clone(), watch);

            let invitations = self.obj().downgrade();
            let calendar = calendar.clone();
            client.get_view(&query, Some(&cancellable.clone()), move |result| {
                let Some(invitations) = invitations.upgrade().filter(|_| !cancellable.is_cancelled()) else {
                    return;
                };

                match result {
                    Ok(view) => invitations.imp().start_view(&calendar, view, &cancellable),
                    Err(error) => glib::g_warning!(G_LOG_DOMAIN, "Error creating view: {}", error.message()),
                }
            });
        }

        pub(super) fn unwatch(&self, calendar: &GcalCalendar) {
            self.watches.borrow_mut().remove(calendar);
            self.model.retain(|event| {
                event.downcast_ref::<GcalEvent>().is_some_and(|event| event.calendar().as_ref() != Some(calendar))
            });
        }

        fn start_view(&self, calendar: &GcalCalendar, view: eds::ECalClientView, cancellable: &gio::Cancellable) {
            // Emissions already queued still arrive after the watch ended
            let on_objects = glib::clone!(
                #[weak(rename_to = obj)]
                self.obj(),
                #[weak]
                calendar,
                #[strong]
                cancellable,
                move |_: &eds::ECalClientView, objects: &[eds::ICalComponent]| {
                    if !cancellable.is_cancelled() {
                        for object in objects {
                            obj.imp().update(&calendar, object);
                        }
                    }
                }
            );
            view.connect_objects_added(on_objects.clone());
            view.connect_objects_modified(on_objects);
            view.connect_objects_removed(glib::clone!(
                #[weak(rename_to = obj)]
                self.obj(),
                #[weak]
                calendar,
                #[strong]
                cancellable,
                move |_, ids| {
                    if !cancellable.is_cancelled() {
                        for id in ids {
                            obj.imp().remove(&calendar, id);
                        }
                    }
                }
            ));

            if let Err(error) = view.start() {
                glib::g_warning!(G_LOG_DOMAIN, "Error starting up view: {}", error.message());
                return;
            }

            if let Some(watch) = self.watches.borrow().get(calendar) {
                let _ = watch.view.set(view);
            }
        }

        /// Lists `object` if it is an unanswered or a cancelled invitation, replacing its older version.
        fn update(&self, calendar: &GcalCalendar, object: &eds::ICalComponent) {
            let Some(component) = object.clone_().and_then(eds::ECalComponent::new_from_icalcomponent) else {
                return;
            };

            if let Some(id) = component.get_id() {
                self.remove(calendar, &id);
            }

            let listed = calendar.user_address().is_some_and(|address| {
                response(object, &address) == Some(GcalEventAttendeePartStat::NeedsAction) || is_cancellation(object, &address)
            });
            if !listed {
                return;
            }

            match GcalEvent::new(Some(calendar), &component) {
                Ok(event) => {
                    self.model.insert_sorted(&event, |a, b| {
                        let date = |event: &glib::Object| event.downcast_ref::<GcalEvent>().map(GcalEvent::date_start);
                        date(a).cmp(&date(b))
                    });
                }
                Err(error) => glib::g_warning!(G_LOG_DOMAIN, "Error creating event: {}", error.message()),
            }
        }

        fn remove(&self, calendar: &GcalCalendar, id: &eds::ECalComponentId) {
            let position = self.model.iter::<GcalEvent>().flatten().position(|event| {
                let event_id = event.component().get_id();
                event.calendar().as_ref() == Some(calendar)
                    && event_id.is_some_and(|event_id| event_id.get_uid() == id.get_uid() && event_id.get_rid() == id.get_rid())
            });

            if let Some(position) = position {
                self.model.remove(position as u32);
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalInvitations(ObjectSubclass<imp::GcalInvitations>);
}

impl GcalInvitations {
    /// Follows the calendars of `manager`. Past invitations go when `clock` reaches a new day.
    pub fn new(manager: &GcalManager, clock: &GcalClock) -> GcalInvitations {
        let invitations: GcalInvitations = glib::Object::new();

        manager.connect_calendar_added(glib::clone!(
            #[weak]
            invitations,
            move |_, calendar| {
                invitations.imp().watch(calendar);

                // Online calendars are read-only until they connect
                calendar.connect_notify_local(
                    Some("read-only"),
                    glib::clone!(
                        #[weak]
                        invitations,
                        move |calendar, _| invitations.imp().watch(calendar)
                    ),
                );
            }
        ));
        manager.connect_calendar_removed(glib::clone!(
            #[weak]
            invitations,
            move |_, calendar| invitations.imp().unwatch(calendar)
        ));
        clock.connect_day_changed(glib::clone!(
            #[weak]
            invitations,
            move |_| {
                let calendars: Vec<GcalCalendar> = invitations.imp().watches.borrow().keys().cloned().collect();
                for calendar in &calendars {
                    invitations.imp().watch(calendar);
                }
            }
        ));

        invitations
    }

    /// `GListModel` of the unanswered and the cancelled invitations, as `GcalEvent`s sorted by date.
    pub fn model(&self) -> gio::ListModel {
        self.imp().model.clone().upcast()
    }
}

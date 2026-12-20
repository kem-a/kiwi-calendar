// gcal-attendee-summary-row.c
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
use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

use crate::core::event_attendee::GcalEventAttendee;
use crate::enums::{GcalEventAttendeePartStat, GcalEventAttendeeType, GcalEventAttendeeTypeFilterFlags};
use crate::i18n::{c_format, ngettext};

/*
 * Auxiliary methods
 */

fn custom_filter_func(attendee: &GcalEventAttendee, filter_flags: GcalEventAttendeeTypeFilterFlags) -> bool {
    let attendee_type = attendee.attendee_type();

    // C switches on the exact value: a combination of flags shows everything.
    if filter_flags == GcalEventAttendeeTypeFilterFlags::PERSON {
        attendee_type == GcalEventAttendeeType::Individual || attendee_type == GcalEventAttendeeType::Group
    } else if filter_flags == GcalEventAttendeeTypeFilterFlags::RESOURCE {
        attendee_type == GcalEventAttendeeType::Room || attendee_type == GcalEventAttendeeType::Resource
    } else {
        true
    }
}

fn concat_subtitle_part(builder: &mut Vec<String>, value: u32, format: &str) {
    if value == 0 {
        return;
    }

    builder.push(c_format(format, &[&value]));
}

mod imp {
    use super::*;

    #[derive(gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-attendee-summary-row.ui")]
    pub struct GcalAttendeeSummaryRow {
        pub(super) attendees: gio::ListStore,
        pub(super) filtered_attendees: gtk::FilterListModel,
        pub(super) attendee_filter: gtk::CustomFilter,

        // participation summary
        pub(super) num_accepted: Cell<u32>,
        pub(super) num_declined: Cell<u32>,
        pub(super) num_tentative: Cell<u32>,
        pub(super) num_not_responded: Cell<u32>,
        pub(super) num_delegated: Cell<u32>,

        // Shared with the filter function.
        pub(super) filter_flags: Rc<Cell<GcalEventAttendeeTypeFilterFlags>>,
    }

    impl Default for GcalAttendeeSummaryRow {
        // C builds the models in init, before the template binds to "filtered-list".
        fn default() -> Self {
            let filter_flags = Rc::new(Cell::new(GcalEventAttendeeTypeFilterFlags::empty()));

            let attendees = gio::ListStore::new::<GcalEventAttendee>();
            let attendee_filter = gtk::CustomFilter::new(glib::clone!(
                #[strong]
                filter_flags,
                move |item| {
                    let attendee = item.downcast_ref::<GcalEventAttendee>().expect("a GcalEventAttendee");
                    custom_filter_func(attendee, filter_flags.get())
                }
            ));
            let filtered_attendees = gtk::FilterListModel::new(Some(attendees.clone()), Some(attendee_filter.clone()));

            Self {
                attendees,
                filtered_attendees,
                attendee_filter,
                num_accepted: Cell::new(0),
                num_declined: Cell::new(0),
                num_tentative: Cell::new(0),
                num_not_responded: Cell::new(0),
                num_delegated: Cell::new(0),
                filter_flags,
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalAttendeeSummaryRow {
        const NAME: &'static str = "GcalAttendeeSummaryRow";
        type Type = super::GcalAttendeeSummaryRow;
        type ParentType = adw::ActionRow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl GcalAttendeeSummaryRow {
        /*
         * Auxiliary methods
         */

        fn notify_summary_changed(&self) {
            let obj = self.obj();

            for pspec in Self::properties() {
                obj.notify_by_pspec(pspec);
            }
        }

        fn build_summary_subtitle(&self) -> String {
            let mut builder = Vec::new();
            let num_accepted = self.num_accepted.get();
            let num_tentative = self.num_tentative.get();
            let num_declined = self.num_declined.get();
            let num_delegated = self.num_delegated.get();
            let num_not_responded = self.num_not_responded.get();

            concat_subtitle_part(&mut builder, num_accepted, &ngettext("%1$u accepted", "%1$u accepted", num_accepted));
            concat_subtitle_part(&mut builder, num_tentative, &ngettext("%1$u maybe", "%1$u maybe", num_tentative));
            concat_subtitle_part(&mut builder, num_declined, &ngettext("%1$u declined", "%1$u declined", num_declined));
            concat_subtitle_part(
                &mut builder,
                num_delegated,
                &ngettext("%1$u delegated", "%1$u delegated", num_delegated),
            );
            concat_subtitle_part(
                &mut builder,
                num_not_responded,
                &ngettext("%1$u not responded", "%1$u not responded", num_not_responded),
            );

            builder.join(", ")
        }

        fn set_up_filtered_attendees(&self, attendees: Option<&gio::ListModel>) {
            self.attendees.remove_all();
            self.num_accepted.set(0);
            self.num_declined.set(0);
            self.num_delegated.set(0);
            self.num_tentative.set(0);
            self.num_not_responded.set(0);

            let Some(attendees) = attendees else {
                return;
            };

            let filter_flags = self.filter_flags.get();

            for attendee in attendees.iter::<GcalEventAttendee>().map_while(Result::ok) {
                self.attendees.append(&attendee);

                // this should be faster than going through self->filtered_attendees afterwards
                if !custom_filter_func(&attendee, filter_flags) {
                    continue;
                }

                let counter = match attendee.part_status() {
                    GcalEventAttendeePartStat::Accepted => &self.num_accepted,
                    GcalEventAttendeePartStat::Declined => &self.num_declined,
                    GcalEventAttendeePartStat::Delegated => &self.num_delegated,
                    GcalEventAttendeePartStat::Tentative => &self.num_tentative,
                    _ => &self.num_not_responded,
                };
                counter.set(counter.get() + 1);
            }

            let subtitle = self.build_summary_subtitle();
            self.obj().set_subtitle(&subtitle);

            self.notify_summary_changed();
        }

        fn change_attendee_filter_type(&self, value: GcalEventAttendeeTypeFilterFlags) {
            self.filter_flags.set(value);
            self.attendee_filter.changed(gtk::FilterChange::Different);
            self.obj().set_action_target_value(Some(&value.bits().to_variant()));
        }
    }

    impl ObjectImpl for GcalAttendeeSummaryRow {
        // In the order of the C enum, which notify_summary_changed() follows.
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The unfiltered list of attendees.
                    glib::ParamSpecObject::builder::<gio::ListModel>("attendees").write_only().build(),
                    // The GCAL_TYPE_EVENT_ATTENDEE_TYPE_FILTER_FLAGS used to filter the attendees.
                    glib::ParamSpecFlags::builder::<GcalEventAttendeeTypeFilterFlags>("filter-flags").build(),
                    // The filtered list of attendees.
                    glib::ParamSpecObject::builder::<gtk::FilterListModel>("filtered-list").read_only().build(),
                    // Gets the number of attendees who accepted.
                    glib::ParamSpecUInt::builder("num-accepted").read_only().explicit_notify().build(),
                    // Gets the number of attendees who declined.
                    glib::ParamSpecUInt::builder("num-declined").read_only().explicit_notify().build(),
                    // Gets the number of attendees who "maybe" will attend.
                    glib::ParamSpecUInt::builder("num-tentative").read_only().explicit_notify().build(),
                    // Gets the number of attendees who delegated their attendance to someone else.
                    glib::ParamSpecUInt::builder("num-delegated").read_only().explicit_notify().build(),
                    // Gets the number of attendees with an unknown response.
                    glib::ParamSpecUInt::builder("num-unknown").read_only().explicit_notify().build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "filter-flags" => self.filter_flags.get().to_value(),
                "filtered-list" => self.filtered_attendees.to_value(),
                "num-accepted" => self.num_accepted.get().to_value(),
                "num-declined" => self.num_declined.get().to_value(),
                "num-delegated" => self.num_delegated.get().to_value(),
                "num-tentative" => self.num_tentative.get().to_value(),
                "num-unknown" => self.num_not_responded.get().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "attendees" => {
                    let attendees = value.get::<Option<gio::ListModel>>().expect("a GListModel");
                    self.set_up_filtered_attendees(attendees.as_ref());
                }
                "filter-flags" => {
                    self.change_attendee_filter_type(value.get().expect("GcalEventAttendeeTypeFilterFlags"));
                }
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            // C does this at the end of init.
            self.obj().set_action_name(Some("event-editor.show-attendees-detail-page"));
        }
    }

    impl WidgetImpl for GcalAttendeeSummaryRow {}
    impl ListBoxRowImpl for GcalAttendeeSummaryRow {}
    impl PreferencesRowImpl for GcalAttendeeSummaryRow {}
    impl ActionRowImpl for GcalAttendeeSummaryRow {}
}

glib::wrapper! {
    pub struct GcalAttendeeSummaryRow(ObjectSubclass<imp::GcalAttendeeSummaryRow>)
        @extends adw::ActionRow, adw::PreferencesRow, gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

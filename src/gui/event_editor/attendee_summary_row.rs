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

    #[derive(gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-attendee-summary-row.ui")]
    #[properties(wrapper_type = super::GcalAttendeeSummaryRow)]
    pub struct GcalAttendeeSummaryRow {
        #[property(
            type = Option<gio::ListModel>,
            set = |imp: &Self, attendees: Option<gio::ListModel>| imp.set_up_filtered_attendees(attendees.as_ref()),
            nullable,
        )]
        pub(super) attendees: gio::ListStore,
        #[property(name = "filtered-list", get)]
        pub(super) filtered_attendees: gtk::FilterListModel,
        pub(super) attendee_filter: gtk::CustomFilter,

        // Shared with the filter function.
        #[property(
            type = GcalEventAttendeeTypeFilterFlags,
            get = |imp: &Self| imp.filter_flags.get(),
            set = Self::change_attendee_filter_type,
        )]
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

        fn set_up_filtered_attendees(&self, attendees: Option<&gio::ListModel>) {
            self.attendees.remove_all();

            let Some(attendees) = attendees else {
                return;
            };

            let filter_flags = self.filter_flags.get();
            let [mut accepted, mut tentative, mut declined, mut delegated, mut not_responded] = [0u32; 5];

            for attendee in attendees.iter::<GcalEventAttendee>().map_while(Result::ok) {
                self.attendees.append(&attendee);

                // this should be faster than going through self->filtered_attendees afterwards
                if !custom_filter_func(&attendee, filter_flags) {
                    continue;
                }

                match attendee.part_status() {
                    GcalEventAttendeePartStat::Accepted => accepted += 1,
                    GcalEventAttendeePartStat::Declined => declined += 1,
                    GcalEventAttendeePartStat::Delegated => delegated += 1,
                    GcalEventAttendeePartStat::Tentative => tentative += 1,
                    _ => not_responded += 1,
                }
            }

            let mut subtitle = Vec::new();
            concat_subtitle_part(&mut subtitle, accepted, &ngettext("%1$u accepted", "%1$u accepted", accepted));
            concat_subtitle_part(&mut subtitle, tentative, &ngettext("%1$u maybe", "%1$u maybe", tentative));
            concat_subtitle_part(&mut subtitle, declined, &ngettext("%1$u declined", "%1$u declined", declined));
            concat_subtitle_part(&mut subtitle, delegated, &ngettext("%1$u delegated", "%1$u delegated", delegated));
            concat_subtitle_part(
                &mut subtitle,
                not_responded,
                &ngettext("%1$u not responded", "%1$u not responded", not_responded),
            );
            self.obj().set_subtitle(&subtitle.join(", "));
        }

        fn change_attendee_filter_type(&self, value: GcalEventAttendeeTypeFilterFlags) {
            self.filter_flags.set(value);
            self.attendee_filter.changed(gtk::FilterChange::Different);
            self.obj().set_action_target_value(Some(&value.bits().to_variant()));
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalAttendeeSummaryRow {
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

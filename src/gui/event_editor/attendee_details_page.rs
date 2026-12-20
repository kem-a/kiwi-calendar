// gcal-attendee-details-page.c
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
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;

use crate::core::event_attendee::GcalEventAttendee;
use crate::enums::{GcalEventAttendeePartStat, GcalEventAttendeeType, GcalEventAttendeeTypeFilterFlags};
use crate::gui::event_editor::attendee_row::GcalAttendeeRow;

fn base_filter_cb(attendee: &GcalEventAttendee, flags: GcalEventAttendeeTypeFilterFlags) -> bool {
    let type_ = attendee.attendee_type();

    // C switches on the exact value: a combination of flags shows everything.
    if flags == GcalEventAttendeeTypeFilterFlags::PERSON {
        type_ == GcalEventAttendeeType::Individual || type_ == GcalEventAttendeeType::Group
    } else if flags == GcalEventAttendeeTypeFilterFlags::RESOURCE {
        type_ == GcalEventAttendeeType::Resource || type_ == GcalEventAttendeeType::Room
    } else {
        true
    }
}

fn custom_not_responded_filter_cb(attendee: &GcalEventAttendee) -> bool {
    matches!(attendee.part_status(), GcalEventAttendeePartStat::None | GcalEventAttendeePartStat::NeedsAction)
}

fn attendee_filter(f: impl Fn(&GcalEventAttendee) -> bool + 'static) -> gtk::CustomFilter {
    gtk::CustomFilter::new(move |item| f(item.downcast_ref::<GcalEventAttendee>().expect("a GcalEventAttendee")))
}

fn part_status_filter(part_status: GcalEventAttendeePartStat) -> gtk::CustomFilter {
    attendee_filter(move |attendee| attendee.part_status() == part_status)
}

fn create_attendee_row_widget(attendee: &glib::Object) -> gtk::Widget {
    GcalAttendeeRow::new(attendee.downcast_ref().expect("a GcalEventAttendee")).upcast()
}

mod imp {
    use super::*;

    #[derive(gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-attendee-details-page.ui")]
    pub struct GcalAttendeeDetailsPage {
        // Borrowed from the event in C.
        pub(super) attendees: RefCell<Option<gio::ListModel>>,

        pub(super) base_filtered_list: gtk::FilterListModel,
        pub(super) filter_list_accepted: gtk::FilterListModel,
        pub(super) filter_list_tentative: gtk::FilterListModel,
        pub(super) filter_list_declined: gtk::FilterListModel,
        pub(super) filter_list_delegated: gtk::FilterListModel,
        pub(super) filter_list_not_responded: gtk::FilterListModel,

        pub(super) base_filter: gtk::CustomFilter,

        #[template_child]
        pub(super) group_accepted: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub(super) group_tentative: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub(super) group_declined: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub(super) group_delegated: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub(super) group_not_responded: TemplateChild<adw::PreferencesGroup>,

        // Shared with the base filter.
        pub(super) attendee_type_filter_flags: Rc<Cell<GcalEventAttendeeTypeFilterFlags>>,
    }

    impl Default for GcalAttendeeDetailsPage {
        // gcal_attendee_details_page_init_filters() and gcal_attendee_details_page_init_filter_models():
        // C builds them in init, before the template binds to the models.
        fn default() -> Self {
            let attendee_type_filter_flags = Rc::new(Cell::new(GcalEventAttendeeTypeFilterFlags::empty()));

            let base_filter = attendee_filter(glib::clone!(
                #[strong]
                attendee_type_filter_flags,
                move |attendee| base_filter_cb(attendee, attendee_type_filter_flags.get())
            ));
            let accepted_filter = part_status_filter(GcalEventAttendeePartStat::Accepted);
            let tentative_filter = part_status_filter(GcalEventAttendeePartStat::Tentative);
            let declined_filter = part_status_filter(GcalEventAttendeePartStat::Declined);
            let delegated_filter = part_status_filter(GcalEventAttendeePartStat::Delegated);
            let not_responded_filter = attendee_filter(custom_not_responded_filter_cb);

            let base_filtered_list = gtk::FilterListModel::new(None::<gio::ListModel>, Some(base_filter.clone()));
            let filtered = |filter| gtk::FilterListModel::new(Some(base_filtered_list.clone()), Some(filter));

            Self {
                attendees: RefCell::new(None),
                filter_list_accepted: filtered(accepted_filter),
                filter_list_tentative: filtered(tentative_filter),
                filter_list_declined: filtered(declined_filter),
                filter_list_delegated: filtered(delegated_filter),
                filter_list_not_responded: filtered(not_responded_filter),
                base_filtered_list,
                base_filter,
                group_accepted: TemplateChild::default(),
                group_tentative: TemplateChild::default(),
                group_declined: TemplateChild::default(),
                group_delegated: TemplateChild::default(),
                group_not_responded: TemplateChild::default(),
                attendee_type_filter_flags,
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalAttendeeDetailsPage {
        const NAME: &'static str = "GcalAttendeeDetailsPage";
        type Type = super::GcalAttendeeDetailsPage;
        type ParentType = adw::NavigationPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl GcalAttendeeDetailsPage {
        pub(super) fn set_type_filter_flags(&self, flags: GcalEventAttendeeTypeFilterFlags) {
            self.attendee_type_filter_flags.set(flags);
            self.base_filter.changed(gtk::FilterChange::Different);
        }
    }

    impl ObjectImpl for GcalAttendeeDetailsPage {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // Binding model for the list of attendees with "accepted" response.
                    glib::ParamSpecObject::builder::<gtk::FilterListModel>("model-accepted").read_only().build(),
                    // Binding model for the list of attendees with "tentative" (aka maybe) response.
                    glib::ParamSpecObject::builder::<gtk::FilterListModel>("model-tentative").read_only().build(),
                    // Binding model for the list of attendees with "declined" response.
                    glib::ParamSpecObject::builder::<gtk::FilterListModel>("model-declined").read_only().build(),
                    // Binding model for the list of attendees with "delegated" response.
                    // Lists the attendees who delegated their attendance to someone else.
                    glib::ParamSpecObject::builder::<gtk::FilterListModel>("model-delegated").read_only().build(),
                    // Binding model for the list of attendees who haven't responded yet
                    // or thei response type is unknown.
                    glib::ParamSpecObject::builder::<gtk::FilterListModel>("model-not-responded").read_only().build(),
                    // Used for the base filter to filter the attendees based on
                    // attendee type (aka CUTYPE).
                    // GCAL_EVENT_ATTENDEE_TYPE_NONE is used to clear the filter.
                    glib::ParamSpecFlags::builder::<GcalEventAttendeeTypeFilterFlags>("attendee-type-filter-flags")
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "model-accepted" => self.filter_list_accepted.to_value(),
                "model-tentative" => self.filter_list_tentative.to_value(),
                "model-declined" => self.filter_list_declined.to_value(),
                "model-delegated" => self.filter_list_delegated.to_value(),
                "model-not-responded" => self.filter_list_not_responded.to_value(),
                "attendee-type-filter-flags" => self.attendee_type_filter_flags.get().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "attendee-type-filter-flags" => {
                    self.set_type_filter_flags(value.get().expect("GcalEventAttendeeTypeFilterFlags"));
                }
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            // C binds the models at the end of init.
            for (group, model) in [
                (&self.group_accepted, &self.filter_list_accepted),
                (&self.group_tentative, &self.filter_list_tentative),
                (&self.group_declined, &self.filter_list_declined),
                (&self.group_delegated, &self.filter_list_delegated),
                (&self.group_not_responded, &self.filter_list_not_responded),
            ] {
                group.bind_model(Some(model), create_attendee_row_widget);
            }
        }
    }

    impl WidgetImpl for GcalAttendeeDetailsPage {}
    impl NavigationPageImpl for GcalAttendeeDetailsPage {}
}

glib::wrapper! {
    pub struct GcalAttendeeDetailsPage(ObjectSubclass<imp::GcalAttendeeDetailsPage>)
        @extends adw::NavigationPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalAttendeeDetailsPage {
    /// Sets the attendees (`GcalEventAttendee` items) for display; `None` when the event has none.
    /// The list is owned by the event editor dialog.
    pub fn set_attendees(&self, attendees: Option<&gio::ListModel>) {
        let imp = self.imp();

        if imp.attendees.borrow().as_ref() == attendees {
            return;
        }

        imp.attendees.replace(attendees.cloned());
        imp.base_filtered_list.set_model(attendees);
    }

    /// Sets the type of attendees to use as the base filter on the list of attendees. E.g. only
    /// people or only resources, or both are filtered before grouping by response is performed.
    pub fn set_type_filter(&self, flags: GcalEventAttendeeTypeFilterFlags) {
        self.imp().set_type_filter_flags(flags);
    }
}

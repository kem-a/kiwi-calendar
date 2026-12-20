// gcal-attendee-row.c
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
use gtk::gdk;
use std::cell::RefCell;
use std::sync::OnceLock;

use crate::core::event_attendee::GcalEventAttendee;
use crate::enums::{GcalEventAttendeePartStat, GcalEventAttendeeRole};
use crate::i18n::gettext;
use crate::utils::utils::gcal_util_get_email_from_mailto_uri;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-attendee-row.ui")]
    pub struct GcalAttendeeRow {
        // C keeps the attendee without a reference; Rust holds one.
        pub(super) attendee: RefCell<Option<GcalEventAttendee>>,

        #[template_child]
        pub(super) role: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) context_menu: TemplateChild<gtk::PopoverMenu>,
        #[template_child]
        pub(super) gesture_click: TemplateChild<gtk::GestureClick>,

        pub(super) action_group: RefCell<Option<gio::SimpleActionGroup>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalAttendeeRow {
        const NAME: &'static str = "GcalAttendeeRow";
        type Type = super::GcalAttendeeRow;
        type ParentType = adw::ActionRow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl GcalAttendeeRow {
        /*
         * Aux functions
         */

        fn on_copy_email_cb(&self) {
            let obj = self.obj();

            let display = obj.display();
            let clipboard = display.clipboard();

            let uri = self.attendee.borrow().as_ref().and_then(|attendee| attendee.uri());
            let email = gcal_util_get_email_from_mailto_uri(uri.as_deref());

            clipboard.set_text(email.as_deref().unwrap_or(""));
        }

        fn show_context_menu(&self, _npress: i32, x: f64, y: f64) {
            let position = gdk::Rectangle::new(x as i32, y as i32, 0, 0);
            self.context_menu.set_pointing_to(Some(&position));
            self.context_menu.popup();
        }

        fn set_up_row_title_and_subtitle(&self, attendee: &GcalEventAttendee) {
            let obj = self.obj();

            // this is the initial line for both cases
            let name = attendee.name();
            let mut title = name.as_deref().unwrap_or("").to_owned();
            let delegator_email = gcal_util_get_email_from_mailto_uri(attendee.uri().as_deref());
            let subtitle;

            if attendee.part_status() != GcalEventAttendeePartStat::Delegated {
                // show subtitle only when the name != email
                if name != delegator_email {
                    subtitle = Some(delegator_email.as_deref().unwrap_or("").to_owned());
                } else {
                    subtitle = None;
                }
            } else {
                // append the delegator email to the title
                if let Some(delegator_email) = &delegator_email {
                    title.push_str(&format!(" ({delegator_email})"));
                }

                let delegated_to = gcal_util_get_email_from_mailto_uri(attendee.delegated_to().as_deref());
                let mut s = gettext("Delegated to: ");
                // C appends NULL with a critical, which appends nothing.
                s.push_str(delegated_to.as_deref().unwrap_or(""));
                subtitle = Some(s);
            }

            obj.set_title(&title);
            obj.set_property("subtitle", subtitle.as_deref());
        }

        fn set_up_row_content(&self, attendee: &GcalEventAttendee) {
            self.set_up_row_title_and_subtitle(attendee);

            // set role
            if attendee.role() == GcalEventAttendeeRole::Optional {
                self.role.set_label(&gettext("optional"));
            } else {
                // other types don't need extra visual hints
                self.role.set_label("");
            }
        }
    }

    impl ObjectImpl for GcalAttendeeRow {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                // GcalAttendeeRow:attendee:
                //
                // A reference to a #GcalEventAttendee for which this row is displayed.
                vec![glib::ParamSpecObject::builder::<GcalEventAttendee>("attendee").construct_only().build()]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "attendee" => self.attendee.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "attendee" => {
                    assert!(self.attendee.borrow().is_none());

                    let attendee = value.get::<Option<GcalEventAttendee>>().expect("a GcalEventAttendee");

                    // GObject sets construct-only properties to NULL when they are not given.
                    if let Some(attendee) = &attendee {
                        self.set_up_row_content(attendee);
                    }

                    self.attendee.replace(attendee);
                }
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            // C does this in init.
            let obj = self.obj();

            self.context_menu.set_parent(&*obj);

            let action_group = gio::SimpleActionGroup::new();
            let copy_email = gio::ActionEntry::builder("copy-email")
                .activate(glib::clone!(
                    #[weak]
                    obj,
                    move |_: &gio::SimpleActionGroup, _, _| obj.imp().on_copy_email_cb()
                ))
                .build();
            action_group.add_action_entries([copy_email]);

            self.context_menu.insert_action_group("attendee-row", Some(&action_group));
            self.action_group.replace(Some(action_group));

            self.gesture_click.connect_pressed(glib::clone!(
                #[weak]
                obj,
                move |_, npress, x, y| obj.imp().show_context_menu(npress, x, y)
            ));
        }

        fn dispose(&self) {
            self.context_menu.unparent();
        }
    }

    impl WidgetImpl for GcalAttendeeRow {}
    impl ListBoxRowImpl for GcalAttendeeRow {}
    impl PreferencesRowImpl for GcalAttendeeRow {}
    impl ActionRowImpl for GcalAttendeeRow {}
}

glib::wrapper! {
    pub struct GcalAttendeeRow(ObjectSubclass<imp::GcalAttendeeRow>)
        @extends adw::ActionRow, adw::PreferencesRow, gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalAttendeeRow {
    /// Creates a new #GcalAttendeeRow widget displaying `attendee`.
    pub fn new(attendee: &GcalEventAttendee) -> GcalAttendeeRow {
        glib::Object::builder().property("attendee", attendee).build()
    }

    /// The displayed #GcalEventAttendee.
    pub fn attendee(&self) -> GcalEventAttendee {
        self.imp().attendee.borrow().clone().expect("GcalAttendeeRow is created with an attendee")
    }
}

// gcal-organizer-row.c
//
// Copyright (C) 2026 Alen Galinec <mind.on.warp@gmail.com>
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

use crate::core::event_organizer::GcalEventOrganizer;
use crate::utils::utils::gcal_util_get_email_from_mailto_uri;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-organizer-row.ui")]
    pub struct GcalOrganizerRow {
        // C keeps the organizer without a reference; Rust holds one.
        pub(super) organizer: RefCell<Option<GcalEventOrganizer>>,

        #[template_child]
        pub(super) context_menu: TemplateChild<gtk::PopoverMenu>,
        #[template_child]
        pub(super) gesture_click: TemplateChild<gtk::GestureClick>,

        pub(super) action_group: RefCell<Option<gio::SimpleActionGroup>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalOrganizerRow {
        const NAME: &'static str = "GcalOrganizerRow";
        type Type = super::GcalOrganizerRow;
        type ParentType = adw::ActionRow;

        fn class_init(klass: &mut Self::Class) {
            GcalEventOrganizer::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalOrganizerRow {
        #[template_callback(function)]
        fn generate_subtitle(organizer: Option<&GcalEventOrganizer>) -> Option<String> {
            let organizer = organizer?;

            let email = gcal_util_get_email_from_mailto_uri(organizer.uri().as_deref());

            // g_strdup_printf ("%s (%s)") prints NULL strings as "(null)".
            Some(format!(
                "{} ({})",
                organizer.name().as_deref().unwrap_or("(null)"),
                email.as_deref().unwrap_or("(null)")
            ))
        }
    }

    impl GcalOrganizerRow {
        fn on_copy_email_cb(&self) {
            let obj = self.obj();

            let display = obj.display();
            let clipboard = display.clipboard();

            let uri = self.organizer.borrow().as_ref().and_then(|organizer| organizer.uri());
            let email = gcal_util_get_email_from_mailto_uri(uri.as_deref());

            clipboard.set_text(email.as_deref().unwrap_or(""));
        }

        fn show_context_menu(&self, _npress: i32, x: f64, y: f64) {
            let position = gdk::Rectangle::new(x as i32, y as i32, 0, 0);
            self.context_menu.set_pointing_to(Some(&position));
            self.context_menu.popup();
        }
    }

    impl ObjectImpl for GcalOrganizerRow {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                // GcalOrganizerRow:organizer
                //
                // The #GcalEventOrganizer of the event for which the row is displayed.
                vec![glib::ParamSpecObject::builder::<GcalEventOrganizer>("organizer").build()]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "organizer" => self.organizer.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "organizer" => {
                    self.organizer.replace(value.get().expect("a GcalEventOrganizer"));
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

            self.context_menu.insert_action_group("organizer-row", Some(&action_group));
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

    impl WidgetImpl for GcalOrganizerRow {}
    impl ListBoxRowImpl for GcalOrganizerRow {}
    impl PreferencesRowImpl for GcalOrganizerRow {}
    impl ActionRowImpl for GcalOrganizerRow {}
}

glib::wrapper! {
    pub struct GcalOrganizerRow(ObjectSubclass<imp::GcalOrganizerRow>)
        @extends adw::ActionRow, adw::PreferencesRow, gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

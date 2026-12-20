// gcal-meeting-row.c
//
// Copyright 2021 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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
//
// SPDX-License-Identifier: GPL-3.0-or-later

// The C header declares an AdwActionRow parent; gcal-meeting-row.c and the template use
// GtkListBoxRow, which is what is registered here.

use std::cell::RefCell;
use std::sync::OnceLock;

use glib::subclass::Signal;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::i18n::gettext;
use crate::utils::utils::gcal_util_get_service_name_from_url;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-meeting-row.ui")]
    pub struct GcalMeetingRow {
        #[template_child]
        pub(super) join_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) title: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) subtitle: TemplateChild<gtk::Label>,

        pub(super) url: RefCell<Option<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalMeetingRow {
        const NAME: &'static str = "GcalMeetingRow";
        type Type = super::GcalMeetingRow;
        type ParentType = gtk::ListBoxRow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();

            klass.set_css_name("meetingrow");
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalMeetingRow {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_join_button_clicked_cb(_button: &gtk::Button, row: &super::GcalMeetingRow) {
            let url = row.imp().url.borrow().clone();
            row.emit_by_name::<()>("join-meeting", &[&url]);
        }
    }

    impl ObjectImpl for GcalMeetingRow {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![Signal::builder("join-meeting")
                    .param_types([String::static_type()])
                    .run_last()
                    .build()]
            })
        }

        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![glib::ParamSpecString::builder("url")
                    .nick("URL of the meeting")
                    .blurb("URL of the meeting")
                    .construct_only()
                    .build()]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "url" => self.url.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "url" => {
                    assert!(self.url.borrow().is_none());
                    self.url.replace(value.get::<Option<String>>().unwrap());
                    self.set_up_meeting();
                }
                _ => unreachable!(),
            }
        }
    }

    impl WidgetImpl for GcalMeetingRow {
        fn grab_focus(&self) -> bool {
            self.join_button.grab_focus();

            true
        }
    }

    impl ListBoxRowImpl for GcalMeetingRow {}

    impl GcalMeetingRow {
        /*
         * Auxiliary methods
         */

        fn set_up_meeting(&self) {
            let url = self.url.borrow().clone().unwrap_or_default();

            match gcal_util_get_service_name_from_url(&url) {
                Some(service_name) => self.title.set_label(&service_name),
                None => self.title.set_label(&gettext("Unknown Service")),
            }

            // As in C, the URL goes into the markup unescaped.
            let markup_url = format!("<a title=\"{url}\" href=\"{url}\">{url}</a>");
            self.subtitle.set_markup(&markup_url);
        }
    }
}

glib::wrapper! {
    pub struct GcalMeetingRow(ObjectSubclass<imp::GcalMeetingRow>)
        @extends gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalMeetingRow {
    pub fn new(url: &str) -> GcalMeetingRow {
        glib::Object::builder().property("url", url).build()
    }

    /// "join-meeting" with the meeting URL.
    pub fn connect_join_meeting<F: Fn(&Self, &str) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("join-meeting", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            let url = args[1].get::<Option<String>>().unwrap();
            f(&obj, url.as_deref().unwrap_or(""));
            None
        })
    }
}

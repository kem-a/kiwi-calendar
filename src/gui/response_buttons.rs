// SPDX-License-Identifier: GPL-3.0-or-later

//! The answers to an invitation: Accept, Tentative and Decline. The current one is pressed.

use std::cell::RefCell;

use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::core::event::GcalEvent;
use crate::enums::GcalEventAttendeePartStat;
use crate::gui::window::GcalWindow;
use crate::i18n::gettext;
use crate::utils::utils::gcal_default_application;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-response-buttons.ui")]
    pub struct GcalResponseButtons {
        #[template_child]
        pub(super) accept_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub(super) tentative_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub(super) decline_button: TemplateChild<gtk::ToggleButton>,

        pub(super) event: RefCell<Option<GcalEvent>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalResponseButtons {
        const NAME: &'static str = "GcalResponseButtons";
        type Type = super::GcalResponseButtons;
        type ParentType = gtk::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalResponseButtons {
        #[template_callback]
        fn on_accept_clicked_cb(&self) {
            self.respond(GcalEventAttendeePartStat::Accepted);
        }

        #[template_callback]
        fn on_tentative_clicked_cb(&self) {
            self.respond(GcalEventAttendeePartStat::Tentative);
        }

        #[template_callback]
        fn on_decline_clicked_cb(&self) {
            self.respond(GcalEventAttendeePartStat::Declined);
        }

        pub(super) fn show_response(&self, response: Option<GcalEventAttendeePartStat>) {
            self.accept_button.set_active(response == Some(GcalEventAttendeePartStat::Accepted));
            self.tentative_button.set_active(response == Some(GcalEventAttendeePartStat::Tentative));
            self.decline_button.set_active(response == Some(GcalEventAttendeePartStat::Declined));
        }

        fn respond(&self, response: GcalEventAttendeePartStat) {
            let obj = self.obj();
            let event = self.event.borrow().clone().expect("set_event() was called");
            let old_response = event.response();

            // A click toggles the button
            self.show_response(Some(response));
            if old_response == Some(response) {
                return;
            }
            obj.set_sensitive(false);

            let buttons = obj.downgrade();
            let window = obj.root().and_downcast::<GcalWindow>().map(|window| window.downgrade());
            let manager = gcal_default_application().context().manager();
            manager.respond_to_event(&event, response, move |result| {
                if let Some(buttons) = buttons.upgrade() {
                    buttons.set_sensitive(true);
                    if result.is_err() {
                        buttons.imp().show_response(old_response);
                    }
                }
                if let (Err(_), Some(window)) = (result, window.and_then(|window| window.upgrade())) {
                    window.add_toast(&gettext("Could not save the answer. Try again after the calendar has synchronized."));
                }
            });
        }
    }

    impl ObjectImpl for GcalResponseButtons {}
    impl WidgetImpl for GcalResponseButtons {}
    impl BoxImpl for GcalResponseButtons {}
}

glib::wrapper! {
    pub struct GcalResponseButtons(ObjectSubclass<imp::GcalResponseButtons>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl GcalResponseButtons {
    /// The invitation to answer.
    pub fn set_event(&self, event: &GcalEvent) {
        self.imp().event.replace(Some(event.clone()));
        self.imp().show_response(event.response());
    }
}

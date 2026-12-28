// SPDX-License-Identifier: GPL-3.0-or-later

//! An unanswered or a cancelled invitation in the inbox.

use std::cell::OnceCell;

use eds::prelude::*;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::core::event::GcalEvent;
use crate::core::recurrence::GcalRecurrenceModType;
use crate::gui::event_popover::format_event_date_time;
use crate::gui::response_buttons::GcalResponseButtons;
use crate::gui::window::GcalWindow;
use crate::i18n::{c_format, gettext};
use crate::utils::utils::gcal_util_get_email_from_mailto_uri;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-invitation-row.ui")]
    pub struct GcalInvitationRow {
        #[template_child]
        pub(super) summary_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) date_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) organizer_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) response_buttons: TemplateChild<GcalResponseButtons>,
        #[template_child]
        pub(super) delete_button: TemplateChild<gtk::Button>,

        pub(super) event: OnceCell<GcalEvent>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalInvitationRow {
        const NAME: &'static str = "GcalInvitationRow";
        type Type = super::GcalInvitationRow;
        type ParentType = gtk::ListBoxRow;

        fn class_init(klass: &mut Self::Class) {
            GcalResponseButtons::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalInvitationRow {
        #[template_callback]
        fn on_delete_clicked_cb(&self) {
            let obj = self.obj();

            if let Some(window) = obj.root().and_downcast::<GcalWindow>() {
                window.remove_event(&obj.event(), GcalRecurrenceModType::All);
            }
            // The event is listed until the undo toast goes away
            if let Some(popover) = obj.ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() {
                popover.popdown();
            }
        }
    }

    impl ObjectImpl for GcalInvitationRow {}
    impl WidgetImpl for GcalInvitationRow {}
    impl ListBoxRowImpl for GcalInvitationRow {}
}

glib::wrapper! {
    pub struct GcalInvitationRow(ObjectSubclass<imp::GcalInvitationRow>)
        @extends gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalInvitationRow {
    pub fn new(event: &GcalEvent) -> GcalInvitationRow {
        let row: GcalInvitationRow = glib::Object::new();
        let imp = row.imp();

        imp.summary_label.set_label(&event.summary());

        let mut date = format_event_date_time(event);
        if event.has_recurrence() {
            // Translators: %s is a date/time string
            date = c_format(&gettext("%s • Recurring"), &[&date]);
        }
        imp.date_label.set_label(&date);

        let organizer = event
            .organizer()
            .and_then(|organizer| organizer.name().or_else(|| gcal_util_get_email_from_mailto_uri(organizer.uri().as_deref())));
        imp.organizer_label.set_visible(organizer.is_some());
        let cancelled = event.is_cancellation();
        let from = if cancelled {
            // Translators: %s is the name or email address of the person who cancelled an event
            gettext("Cancelled by %s")
        } else {
            // Translators: %s is the name or email address of the person who sent an invitation
            gettext("From %s")
        };
        imp.organizer_label.set_label(&c_format(&from, &[&organizer.unwrap_or_default()]));

        imp.response_buttons.set_event(event);
        imp.response_buttons.set_visible(!cancelled);
        // Deleting one cancelled occurrence of a series would change the series
        let is_occurrence = event.component().get_id().is_some_and(|id| id.get_rid().is_some());
        imp.delete_button.set_visible(cancelled && !is_occurrence);
        let _ = imp.event.set(event.clone());

        row
    }

    pub fn event(&self) -> GcalEvent {
        self.imp().event.get().expect("created with GcalInvitationRow::new").clone()
    }
}

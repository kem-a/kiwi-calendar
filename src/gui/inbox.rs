// SPDX-License-Identifier: GPL-3.0-or-later

//! The sidebar page that lists the unanswered and the cancelled invitations as cards.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::core::event::GcalEvent;
use crate::gui::invitation_row::GcalInvitationRow;
use crate::gui::window::GcalWindow;
use crate::utils::utils::gcal_default_application;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-inbox.ui")]
    pub struct GcalInbox {
        #[template_child]
        pub(super) listbox: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub(super) stack: TemplateChild<gtk::Stack>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalInbox {
        const NAME: &'static str = "GcalInbox";
        type Type = super::GcalInbox;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalInbox {
        /// Shows the day of the invitation in the calendar.
        #[template_callback]
        fn on_row_activated_cb(&self, row: &gtk::ListBoxRow) {
            let event = row.downcast_ref::<GcalInvitationRow>().expect("an invitation row").event();

            if let Some(window) = self.obj().root().and_downcast::<GcalWindow>() {
                window.set_active_date(event.date_start().to_local().ok());
            }
        }

        fn update_page(&self, count: u32) {
            self.stack.set_visible_child_name(if count > 0 { "invitations" } else { "empty" });
        }
    }

    impl ObjectImpl for GcalInbox {
        fn constructed(&self) {
            self.parent_constructed();

            let model = gcal_default_application().context().invitations().model();

            self.listbox.bind_model(Some(&model), |event| {
                GcalInvitationRow::new(event.downcast_ref::<GcalEvent>().expect("a GcalEvent")).upcast()
            });

            self.update_page(model.n_items());
            model.connect_items_changed(glib::clone!(
                #[weak(rename_to = obj)]
                self.obj(),
                move |model, _, _, _| obj.imp().update_page(model.n_items())
            ));
        }
    }

    impl WidgetImpl for GcalInbox {}
    impl BinImpl for GcalInbox {}
}

glib::wrapper! {
    pub struct GcalInbox(ObjectSubclass<imp::GcalInbox>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalInbox {
    /// Shows or hides the card of `event`: it is hidden while its removal can be undone.
    pub fn set_event_visible(&self, event: &GcalEvent, visible: bool) {
        let rows = std::iter::successors(self.imp().listbox.first_child(), |row| row.next_sibling());

        for row in rows.filter_map(|row| row.downcast::<GcalInvitationRow>().ok()) {
            if row.event().uid() == event.uid() {
                row.set_visible(visible);
            }
        }
    }
}

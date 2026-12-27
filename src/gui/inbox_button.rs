// SPDX-License-Identifier: GPL-3.0-or-later

//! The header bar button that counts the unanswered invitations and lists them in a popover.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::core::event::GcalEvent;
use crate::gui::invitation_row::GcalInvitationRow;
use crate::gui::window::GcalWindow;
use crate::utils::utils::gcal_default_application;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-inbox-button.ui")]
    pub struct GcalInboxButton {
        #[template_child]
        pub(super) count_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) listbox: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub(super) popover: TemplateChild<gtk::Popover>,
        #[template_child]
        pub(super) stack: TemplateChild<gtk::Stack>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalInboxButton {
        const NAME: &'static str = "GcalInboxButton";
        type Type = super::GcalInboxButton;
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
    impl GcalInboxButton {
        /// Shows the day of the invitation in the calendar.
        #[template_callback]
        fn on_row_activated_cb(&self, row: &gtk::ListBoxRow) {
            let event = row.downcast_ref::<GcalInvitationRow>().expect("an invitation row").event();

            if let Some(window) = self.obj().root().and_downcast::<GcalWindow>() {
                window.set_active_date(event.date_start().to_local().ok());
            }
            self.popover.popdown();
        }

        fn update_count(&self, count: u32) {
            self.count_label.set_label(&count.to_string());
            self.count_label.set_visible(count > 0);
            self.stack.set_visible_child_name(if count > 0 { "invitations" } else { "empty" });
        }
    }

    impl ObjectImpl for GcalInboxButton {
        fn constructed(&self) {
            self.parent_constructed();

            let model = gcal_default_application().context().invitations().model();

            self.listbox.bind_model(Some(&model), |event| {
                GcalInvitationRow::new(event.downcast_ref::<GcalEvent>().expect("a GcalEvent")).upcast()
            });

            self.update_count(model.n_items());
            model.connect_items_changed(glib::clone!(
                #[weak(rename_to = obj)]
                self.obj(),
                move |model, _, _, _| obj.imp().update_count(model.n_items())
            ));
        }
    }

    impl WidgetImpl for GcalInboxButton {}
    impl BinImpl for GcalInboxButton {}
}

glib::wrapper! {
    pub struct GcalInboxButton(ObjectSubclass<imp::GcalInboxButton>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

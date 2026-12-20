// gcal-sync-indicator.c
//
// Copyright 2023 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use std::cell::RefCell;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::core::manager::GcalManager;
use crate::utils::utils::gcal_default_application;

const G_LOG_DOMAIN: &str = "GcalSyncIndicator";

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-sync-indicator.ui")]
    pub struct GcalSyncIndicator {
        #[template_child]
        pub(super) refreshing_spinner: TemplateChild<adw::Spinner>,
        #[template_child]
        pub(super) stack: TemplateChild<gtk::Stack>,

        pub(super) icon_changed_source_id: RefCell<Option<glib::SourceId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalSyncIndicator {
        const NAME: &'static str = "GcalSyncIndicator";
        type Type = super::GcalSyncIndicator;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();

            klass.set_css_name("syncindicator");
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for GcalSyncIndicator {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let context = gcal_default_application().context();

            context.manager().connect_notify_local(
                Some("synchronizing"),
                glib::clone!(
                    #[weak]
                    obj,
                    move |manager, _| obj.imp().on_manager_synchronizing_changed_cb(manager)
                ),
            );
        }

        // C removes the source in finalize.
        fn dispose(&self) {
            if let Some(id) = self.icon_changed_source_id.take() {
                id.remove();
            }
        }
    }

    impl WidgetImpl for GcalSyncIndicator {}
    impl BinImpl for GcalSyncIndicator {}

    impl GcalSyncIndicator {
        /*
         * Auxiliary methods
         */

        fn schedule_switch_to_spinner(&self) {
            if self.icon_changed_source_id.borrow().is_some() {
                return;
            }

            glib::g_debug!(G_LOG_DOMAIN, "Scheduling synchronization icon update");

            self.schedule_icon_change(500);
        }

        fn schedule_switch_to_success(&self) {
            if let Some(id) = self.icon_changed_source_id.take() {
                id.remove();
            }

            glib::g_debug!(G_LOG_DOMAIN, "Switching to success icon");

            self.stack.set_visible_child_name("success");

            self.schedule_icon_change(2000);
        }

        fn schedule_icon_change(&self, interval_ms: u64) {
            let obj = self.obj();
            let id = glib::timeout_add_local(
                Duration::from_millis(interval_ms),
                glib::clone!(
                    #[weak]
                    obj,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || obj.imp().icon_change_timeout_cb()
                ),
            );
            self.icon_changed_source_id.replace(Some(id));
        }

        /*
         * Callbacks
         */

        fn icon_change_timeout_cb(&self) -> glib::ControlFlow {
            let context = gcal_default_application().context();
            let manager = context.manager();
            let synchronizing = manager.synchronizing();

            glib::g_debug!(G_LOG_DOMAIN, "Updating calendar icon to spinner");

            self.stack.set_visible_child_name(if synchronizing { "spinner" } else { "empty" });

            self.icon_changed_source_id.replace(None);
            glib::ControlFlow::Break
        }

        fn on_manager_synchronizing_changed_cb(&self, manager: &GcalManager) {
            if manager.synchronizing() {
                self.schedule_switch_to_spinner();
            } else {
                self.schedule_switch_to_success();
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalSyncIndicator(ObjectSubclass<imp::GcalSyncIndicator>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

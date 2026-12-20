// gcal-summary-section.c
//
// Copyright 2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use std::cell::OnceCell;

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::core::event::GcalEvent;
use crate::gui::event_editor::date_time_chooser::gcal_template_handler_id;
use crate::gui::event_editor::event_editor_dialog::GcalEventEditorDialog;
use crate::gui::event_editor::event_editor_section::{
    GcalEventEditorSection, GcalEventEditorSectionExt, GcalEventEditorSectionImpl,
};
use crate::utils::utils::gcal_util_is_valid_event_name;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-summary-section.ui")]
    pub struct GcalSummarySection {
        #[template_child]
        pub(super) summary_entry: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub(super) location_entry: TemplateChild<adw::EntryRow>,

        // The template handlers C blocks with g_signal_handlers_block_by_func()
        pub(super) summary_changed_handler: OnceCell<glib::SignalHandlerId>,
        pub(super) location_changed_handler: OnceCell<glib::SignalHandlerId>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalSummarySection {
        const NAME: &'static str = "GcalSummarySection";
        type Type = super::GcalSummarySection;
        type ParentType = GcalEventEditorSection;

        fn class_init(klass: &mut Self::Class) {
            // GtkBuilder cannot resolve Rust types by name; register what the template names.
            GcalEventEditorDialog::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalSummarySection {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_summary_entry_text_changed_cb(&self) {
            let obj = self.obj();

            let Some(event) = obj.event() else {
                return;
            };

            let summary = event.summary();
            let text = self.summary_entry.text();

            let should_request_validation = gcal_util_is_valid_event_name(&text) != gcal_util_is_valid_event_name(&summary);

            if gcal_util_is_valid_event_name(&text) {
                self.summary_entry.remove_css_class("error");
            } else {
                self.summary_entry.add_css_class("error");
            }

            event.set_summary(Some(&text));

            let dialog = obj.dialog();

            if should_request_validation
                && let Some(dialog) = dialog.and_downcast::<GcalEventEditorDialog>()
            {
                dialog.emit_validation_requested();
            }
        }

        #[template_callback]
        fn on_location_entry_changed_cb(&self) {
            let text = self.location_entry.text();

            let Some(event) = self.obj().event() else {
                return;
            };

            event.set_location(Some(&text));
        }
    }

    impl ObjectImpl for GcalSummarySection {
        fn constructed(&self) {
            self.parent_constructed();

            let summary_changed_handler = gcal_template_handler_id(&*self.summary_entry, "notify::text");
            let location_changed_handler = gcal_template_handler_id(&*self.location_entry, "notify::text");
            self.summary_changed_handler.set(summary_changed_handler).expect("constructed once");
            self.location_changed_handler.set(location_changed_handler).expect("constructed once");
        }
    }

    impl WidgetImpl for GcalSummarySection {
        fn grab_focus(&self) -> bool {
            self.summary_entry.grab_focus()
        }

        fn unmap(&self) {
            self.summary_entry.remove_css_class("error");

            self.parent_unmap();
        }
    }

    impl PreferencesGroupImpl for GcalSummarySection {}

    impl GcalEventEditorSectionImpl for GcalSummarySection {
        fn event_set_cb(&self, event: Option<&GcalEvent>) {
            let summary_changed_handler = self.summary_changed_handler.get().expect("found in constructed()");
            let location_changed_handler = self.location_changed_handler.get().expect("found in constructed()");

            self.summary_entry.block_signal(summary_changed_handler);
            self.location_entry.block_signal(location_changed_handler);

            match event {
                Some(event) => {
                    self.summary_entry.set_text(&event.summary());
                    self.location_entry.set_text(&event.location());
                }
                None => {
                    self.summary_entry.delete_text(0, -1);
                    self.location_entry.delete_text(0, -1);
                }
            }

            self.summary_entry.unblock_signal(summary_changed_handler);
            self.location_entry.unblock_signal(location_changed_handler);

            self.summary_entry.remove_css_class("error");
        }
    }
}

glib::wrapper! {
    pub struct GcalSummarySection(ObjectSubclass<imp::GcalSummarySection>)
        @extends GcalEventEditorSection, adw::PreferencesGroup, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

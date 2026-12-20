// gcal-notes-section.c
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
use crate::gui::event_editor::notes_row::GcalNotesRow;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-notes-section.ui")]
    pub struct GcalNotesSection {
        #[template_child]
        pub(super) notes_row: TemplateChild<GcalNotesRow>,

        // The template handler C blocks with g_signal_handlers_block_by_func()
        pub(super) text_changed_handler: OnceCell<glib::SignalHandlerId>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalNotesSection {
        const NAME: &'static str = "GcalNotesSection";
        type Type = super::GcalNotesSection;
        type ParentType = GcalEventEditorSection;

        fn class_init(klass: &mut Self::Class) {
            // GtkBuilder cannot resolve Rust types by name; register what the template names.
            GcalNotesRow::ensure_type();
            GcalEventEditorDialog::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalNotesSection {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_notes_row_text_changed_cb(&self) {
            let Some(event) = self.obj().event() else {
                return;
            };

            let text = self.notes_row.text();
            event.set_description(Some(&text));
        }
    }

    impl ObjectImpl for GcalNotesSection {
        fn constructed(&self) {
            self.parent_constructed();

            let handler = gcal_template_handler_id(&*self.notes_row, "notify::text");
            self.text_changed_handler.set(handler).expect("constructed once");
        }
    }
    impl WidgetImpl for GcalNotesSection {}
    impl PreferencesGroupImpl for GcalNotesSection {}

    impl GcalEventEditorSectionImpl for GcalNotesSection {
        fn event_set_cb(&self, event: Option<&GcalEvent>) {
            let text_changed_handler = self.text_changed_handler.get().expect("found in constructed()");

            self.notes_row.block_signal(text_changed_handler);

            match event {
                Some(event) => self.notes_row.set_text(&event.description()),
                // C passes NULL, which gtk_text_buffer_set_text() refuses with a critical.
                None => self.notes_row.set_text(""),
            }

            self.notes_row.unblock_signal(text_changed_handler);
        }
    }
}

glib::wrapper! {
    pub struct GcalNotesSection(ObjectSubclass<imp::GcalNotesSection>)
        @extends GcalEventEditorSection, adw::PreferencesGroup, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

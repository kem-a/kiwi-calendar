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


use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::core::event::GcalEvent;
use crate::utils::gui_utils::BlockableHandlers;
use crate::gui::event_editor::event_editor_dialog::GcalEventEditorDialog;
use crate::gui::event_editor::event_editor_section::{
    GcalEventEditorSection, GcalEventEditorSectionExt, GcalEventEditorSectionImpl,
};

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-notes-section.ui")]
    pub struct GcalNotesSection {
        #[template_child]
        pub(super) notes_text: TemplateChild<gtk::TextView>,

        // The template handler C blocks with g_signal_handlers_block_by_func()
        handlers: BlockableHandlers,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalNotesSection {
        const NAME: &'static str = "GcalNotesSection";
        type Type = super::GcalNotesSection;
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
    impl GcalNotesSection {
        /*
         * Callbacks
         */

        fn on_notes_text_changed_cb(&self) {
            let Some(event) = self.obj().event() else {
                return;
            };

            let buffer = self.notes_text.buffer();
            let (start, end) = buffer.bounds();
            event.set_description(Some(&buffer.text(&start, &end, false)));
        }
    }

    impl ObjectImpl for GcalNotesSection {
        fn constructed(&self) {
            self.parent_constructed();

            let buffer = self.notes_text.buffer();
            let handler = buffer.connect_changed(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.on_notes_text_changed_cb()
            ));
            self.handlers.add(&buffer, handler);
        }
    }
    impl WidgetImpl for GcalNotesSection {}
    impl PreferencesGroupImpl for GcalNotesSection {}

    impl GcalEventEditorSectionImpl for GcalNotesSection {
        fn event_set_cb(&self, event: Option<&GcalEvent>) {
            let text = event.map(|event| event.description()).unwrap_or_default();

            self.handlers.while_blocked(|| self.notes_text.buffer().set_text(text.as_str()));
        }
    }
}

glib::wrapper! {
    pub struct GcalNotesSection(ObjectSubclass<imp::GcalNotesSection>)
        @extends GcalEventEditorSection, adw::PreferencesGroup, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

// gcal-search-button.c
//
// Copyright 2019 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::i18n::{c_format, gettext, ngettext};
use crate::search::search_hit::{GcalSearchHit, GcalSearchHitExt};
use crate::utils::utils::gcal_default_application;

const G_LOG_DOMAIN: &str = "GcalSearchButton";

/// `g_strstrip`: removes leading and trailing ASCII whitespace.
fn g_strstrip(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'))
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-search-button.ui")]
    pub struct GcalSearchButton {
        #[template_child]
        pub(super) entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub(super) popover: TemplateChild<gtk::Popover>,
        #[template_child]
        pub(super) results_listview: TemplateChild<gtk::ListView>,
        #[template_child]
        pub(super) results_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub(super) results_selection_model: TemplateChild<gtk::SingleSelection>,
        #[template_child]
        pub(super) stack: TemplateChild<gtk::Stack>,

        // The running search, cancelled when a newer one starts
        pub(super) cancellable: RefCell<Option<gio::Cancellable>>,
        pub(super) max_width_chars: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalSearchButton {
        const NAME: &'static str = "GcalSearchButton";
        type Type = super::GcalSearchButton;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            // For the template lookups
            GcalSearchHit::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();

            klass.set_css_name("searchbutton");
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalSearchButton {
        /*
         * Callbacks
         */

        #[template_callback(function)]
        fn escape_markup_cb(string: Option<&str>) -> Option<String> {
            let string = string?;

            let escaped_string = glib::markup_escape_text(string);

            Some(g_strstrip(&escaped_string).to_owned())
        }

        #[template_callback]
        fn on_button_clicked_cb(_button: &gtk::Button, button: &super::GcalSearchButton) {
            let imp = button.imp();

            let max_width_chars = imp.entry.max_width_chars();

            if max_width_chars != 0 {
                imp.max_width_chars.set(max_width_chars);
            }

            imp.entry.set_width_chars(1);
            imp.entry.set_max_width_chars(if imp.max_width_chars.get() != 0 { imp.max_width_chars.get() } else { 20 });
            imp.stack.set_visible_child_name("entry");
            imp.entry.grab_focus();
        }

        #[template_callback]
        fn on_focus_controller_leave_cb(_focus_controller: &gtk::EventControllerFocus, button: &super::GcalSearchButton) {
            button.imp().quit_search_entry();
        }

        #[template_callback]
        fn on_entry_activate_cb(_entry: &gtk::SearchEntry, button: &super::GcalSearchButton) {
            let imp = button.imp();

            let hit = imp.results_selection_model.selected_item().and_downcast::<GcalSearchHit>();

            if let Some(hit) = hit {
                hit.activate(button);
                imp.quit_search_entry();
            }
        }

        #[template_callback]
        fn on_entry_next_match_cb(_entry: &gtk::SearchEntry, button: &super::GcalSearchButton) {
            let imp = button.imp();

            let selected = imp.results_selection_model.selected();

            if selected != gtk::INVALID_LIST_POSITION && selected + 1 < imp.results_selection_model.n_items() {
                imp.results_selection_model.set_selected(selected + 1);
                imp.scroll_to_result(selected + 1);
            }
        }

        #[template_callback]
        fn on_entry_previous_match_cb(_entry: &gtk::SearchEntry, button: &super::GcalSearchButton) {
            let imp = button.imp();

            let selected = imp.results_selection_model.selected();

            if selected > 0 && selected != gtk::INVALID_LIST_POSITION {
                imp.results_selection_model.set_selected(selected - 1);
                imp.scroll_to_result(selected - 1);
            }
        }

        #[template_callback]
        fn on_entry_search_changed_cb(_entry: &gtk::SearchEntry, button: &super::GcalSearchButton) {
            let imp = button.imp();

            let text = imp.entry.text();

            if let Some(cancellable) = imp.cancellable.take() {
                cancellable.cancel();
            }

            if text.is_empty() {
                glib::g_debug!(G_LOG_DOMAIN, "Search query contents have been cleared");
                imp.set_model(None);
                return;
            }

            glib::g_debug!(G_LOG_DOMAIN, "Search query changed to \"{}\"", text);

            let sexp_query = format!("(contains? \"summary\" \"{text}\")");
            let context = gcal_default_application().context();
            let search_engine = context.search_engine();

            let cancellable = gio::Cancellable::new();
            imp.cancellable.replace(Some(cancellable.clone()));
            let future =
                gio::CancellableFuture::new(async move { search_engine.search(&sexp_query).await }, cancellable);

            let button = button.clone();
            glib::spawn_future_local(async move {
                // A cancelled search was replaced by a newer one, or cleared
                let Ok(result) = future.await else {
                    return;
                };
                button.imp().on_search_finished_cb(result.ok());
            });
        }

        #[template_callback]
        fn on_entry_stop_search_cb(_search_entry: &gtk::SearchEntry, button: &super::GcalSearchButton) {
            glib::g_debug!(G_LOG_DOMAIN, "Exiting search mode");
            button.imp().quit_search_entry();
        }

        #[template_callback]
        fn on_results_listview_activated_cb(_listview: &gtk::ListView, position: u32, button: &super::GcalSearchButton) {
            let imp = button.imp();

            let search_hit = imp.results_selection_model.item(position).and_downcast::<GcalSearchHit>();
            debug_assert!(search_hit.is_some());

            if let Some(search_hit) = search_hit {
                search_hit.activate(button);
            }

            imp.quit_search_entry();
        }

        #[template_callback]
        fn on_results_revealer_child_reveal_state_changed_cb(
            revealer: &gtk::Revealer,
            _pspec: &glib::ParamSpec,
            button: &super::GcalSearchButton,
        ) {
            if !revealer.is_child_revealed() && !revealer.reveals_child() {
                button.imp().popover.popdown();
            }
        }

        #[template_callback(function)]
        fn string_is_not_empty_cb(string: Option<&str>) -> bool {
            string.is_some_and(|string| !string.is_empty())
        }
    }

    impl GcalSearchButton {
        /*
         * Auxiliary methods
         */

        fn show_suggestions(&self) {
            self.popover.popup();
            self.results_revealer.set_reveal_child(true);
        }

        fn hide_suggestions(&self) {
            self.results_revealer.set_reveal_child(false);
        }

        fn quit_search_entry(&self) {
            self.entry.set_width_chars(0);
            self.entry.set_max_width_chars(0);
            self.stack.set_visible_child_name("button");

            self.hide_suggestions();

            self.entry.set_text("");
        }

        fn scroll_to_result(&self, position: u32) {
            let _ = self.results_listview.activate_action("list.scroll-to-item", Some(&position.to_variant()));
        }

        fn set_model(&self, model: Option<&gio::ListModel>) {
            self.results_selection_model.set_model(model);

            if model.is_some() {
                self.show_suggestions();
            } else {
                self.hide_suggestions();
            }
        }

        fn on_search_finished_cb(&self, model: Option<gio::ListModel>) {
            self.set_model(model.as_ref());

            let n_results = model.as_ref().map_or(0, |model| model.n_items());
            let message = if n_results == 0 {
                gettext("No results found")
            } else {
                c_format(&ngettext("One result found", "%u results found", n_results), &[&n_results])
            };

            self.obj().announce(&message, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    impl ObjectImpl for GcalSearchButton {
        fn constructed(&self) {
            self.parent_constructed();

            self.popover.set_parent(&*self.obj());
        }

        fn dispose(&self) {
            if let Some(popover) = self.popover.try_get() {
                popover.unparent();
            }

            // C finalize
            if let Some(cancellable) = self.cancellable.take() {
                cancellable.cancel();
            }
        }
    }

    impl WidgetImpl for GcalSearchButton {}
    impl BinImpl for GcalSearchButton {}
}

glib::wrapper! {
    pub struct GcalSearchButton(ObjectSubclass<imp::GcalSearchButton>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalSearchButton {
    /// Focuses the button and puts `search_text` in its entry, which starts the search.
    pub fn search(&self, search_text: &str) {
        self.grab_focus();
        self.imp().entry.set_text(search_text);
    }
}

// gcal-import-dialog.c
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

use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use eds::prelude::*;

use crate::core::calendar::GcalCalendarExt;
use crate::gui::common::calendar_combo_row::GcalCalendarComboRow;
use crate::gui::importer::import_file_row::GcalImportFileRow;
use crate::i18n::{c_format, ngettext};
use crate::utils::utils::{gcal_default_application, gcal_util_create_writable_calendars_model};

const G_LOG_DOMAIN: &str = "GcalImportDialog";

/// Moved to the import thread, its only user from then on (the C `ImportData`).
struct ImportData {
    client: eds::ECalClient,
    components: Vec<eds::ICalComponent>,
    zones: Vec<eds::ICalTimezone>,
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/importer/gcal-import-dialog.ui")]
    pub struct GcalImportDialog {
        #[template_child]
        pub(super) calendar_combo_row: TemplateChild<GcalCalendarComboRow>,
        #[template_child]
        pub(super) calendars_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) cancel_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) files_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub(super) headerbar: TemplateChild<adw::HeaderBar>,
        #[template_child]
        pub(super) import_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) placeholder_spinner: TemplateChild<adw::Spinner>,
        #[template_child]
        pub(super) title_sizegroup: TemplateChild<gtk::SizeGroup>,
        #[template_child]
        pub(super) toast_overlay: TemplateChild<adw::ToastOverlay>,

        // Prepended, as the C GList
        pub(super) rows: RefCell<Vec<GcalImportFileRow>>,

        pub(super) cancellable: RefCell<Option<gio::Cancellable>>,
        pub(super) n_events: Cell<i32>,
        pub(super) n_files: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalImportDialog {
        const NAME: &'static str = "GcalImportDialog";
        type Type = super::GcalImportDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            GcalCalendarComboRow::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl GcalImportDialog {
        /*
         * Auxiliary methods
         */

        fn update_default_calendar(&self) {
            let context = gcal_default_application().context();
            let manager = context.manager();

            if let Some(default_calendar) = manager.default_calendar() {
                self.calendar_combo_row.set_calendar(Some(&default_calendar));
            }
        }

        fn set_up_calendars(&self) {
            let context = gcal_default_application().context();
            let manager = context.manager();
            let calendars = gcal_util_create_writable_calendars_model(&manager);

            // TODO: sort model

            self.calendar_combo_row.set_model(Some(&calendars));
            self.update_default_calendar();

            // Nothing can be imported without a writable calendar
            let import_button = self.import_button.downgrade();
            self.calendar_combo_row.connect_selected_item_notify(move |row| {
                if let Some(import_button) = import_button.upgrade() {
                    import_button.set_sensitive(row.selected_item().is_some());
                }
            });
            self.import_button.set_sensitive(self.calendar_combo_row.selected_item().is_some());

            let dialog = self.obj().downgrade();
            manager.connect_notify_local(Some("default-calendar"), move |_, _| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.imp().update_default_calendar();
                }
            });
        }

        fn add_file(&self, file: &gio::File, multiple_files: bool) {
            let row = GcalImportFileRow::new(file, &self.title_sizegroup);

            let dialog = self.obj().downgrade();
            row.connect_file_loaded(move |row, events| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.imp().on_import_row_file_loaded_cb(row, events);
                }
            });

            let group = adw::PreferencesGroup::new();
            group.add(&row);

            if multiple_files {
                let basename = file.basename().map(|basename| basename.to_string_lossy().into_owned());
                group.set_title(&basename.unwrap_or_default());
            }

            self.calendars_box.append(&group);
            self.rows.borrow_mut().insert(0, row);

            self.placeholder_spinner.set_visible(false);
        }

        pub(super) fn set_up_files(&self, files: &[gio::File]) {
            self.n_files.set(files.len() as i32);
            for file in files {
                self.add_file(file, files.len() > 1);
            }
        }

        pub(super) fn set_up_files_list(&self, list: &[gio::File]) {
            // C reads list->next first, crashing on an empty list
            let has_multiple = list.len() > 1;
            let mut n_files = 0;

            for file in list {
                n_files += 1;
                self.add_file(file, has_multiple);
            }

            self.n_files.set(n_files);
        }

        /*
         * Callbacks
         */

        fn on_events_created_cb(&self, result: Result<(), glib::Error>) {
            if let Err(error) = result {
                glib::g_warning!(G_LOG_DOMAIN, "Error creating events: {}", error.message());
            }

            self.obj().close();
        }

        fn on_import_row_file_loaded_cb(&self, row: &GcalImportFileRow, events: &[eds::ICalComponent]) {
            self.n_events.set(self.n_events.get() + events.len() as i32);

            let n_events = self.n_events.get();
            let title = c_format(&ngettext("Import %d event", "Import %d events", n_events as u32), &[&n_events]);
            self.obj().set_title(&title);

            row.set_visible(true);
        }
    }

    fn import_data_thread(import_data: ImportData, cancellable: &gio::Cancellable) -> Result<(), glib::Error> {
        for zone in &import_data.zones {
            if cancellable.is_cancelled() {
                break;
            }

            if let Err(local_error) = import_data.client.add_timezone_sync(zone, Some(cancellable)) {
                glib::g_warning!(G_LOG_DOMAIN, "Import: Failed to add timezone: {}", local_error.message());
            }
        }

        import_data
            .client
            .create_objects_sync(&import_data.components, eds::ffi::E_CAL_OPERATION_FLAG_NONE, Some(cancellable))
            .map(|_uids| ())
    }

    #[gtk::template_callbacks]
    impl GcalImportDialog {
        #[template_callback]
        fn on_import_button_clicked_cb(_button: &gtk::Button, this: &super::GcalImportDialog) {
            let imp = this.imp();

            let calendar = imp.calendar_combo_row.calendar();
            assert!(calendar.is_some());

            let mut slist = Vec::new();
            let mut zones = Vec::new();
            for row in imp.rows.borrow().iter() {
                let ical_components = row.ical_components();
                if ical_components.is_empty() {
                    continue;
                }

                slist.extend(ical_components);

                let ical_timezones = row.timezones();
                if ical_timezones.is_empty() {
                    continue;
                }

                zones.extend(ical_timezones);
            }

            if slist.is_empty() {
                return;
            }

            // Calendars from the manager always have a client; C refs a NULL one (critical)
            let Some(client) = calendar.and_then(|calendar| calendar.client()) else {
                return;
            };

            let cancellable = gio::Cancellable::new();
            imp.cancellable.replace(Some(cancellable.clone()));

            this.set_sensitive(false);

            // As in C, the calendar and the rows keep their references: EClient calls are
            // thread-safe, and nothing touches the components until the import finishes.
            let import_data = eds::Handoff::new(ImportData { client, components: slist, zones });

            let handle = gio::spawn_blocking(move || import_data_thread(import_data.into_inner(), &cancellable));

            let dialog = this.downgrade();
            glib::spawn_future_local(async move {
                let result = match handle.await {
                    Ok(result) => result,
                    Err(panic) => std::panic::resume_unwind(panic),
                };

                if let Some(dialog) = dialog.upgrade() {
                    dialog.imp().on_events_created_cb(result);
                }
            });
        }
    }

    impl ObjectImpl for GcalImportDialog {
        fn constructed(&self) {
            self.parent_constructed();

            self.set_up_calendars();
        }

        fn dispose(&self) {
            // C finalize
            if let Some(cancellable) = self.cancellable.take() {
                cancellable.cancel();
            }
        }
    }

    impl WidgetImpl for GcalImportDialog {}
    impl AdwDialogImpl for GcalImportDialog {}
}

glib::wrapper! {
    pub struct GcalImportDialog(ObjectSubclass<imp::GcalImportDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl GcalImportDialog {
    /// `gcal_import_dialog_new_for_files` (C array plus length).
    pub fn new_for_files(files: &[gio::File]) -> GcalImportDialog {
        let dialog = glib::Object::new::<GcalImportDialog>();

        dialog.imp().set_up_files(files);

        dialog
    }

    /// `gcal_import_dialog_new_for_file_list` (C `GList`); same as `new_for_files`.
    pub fn new_for_file_list(file_list: &[gio::File]) -> GcalImportDialog {
        let dialog = glib::Object::new::<GcalImportDialog>();

        dialog.imp().set_up_files_list(file_list);

        dialog
    }

    pub fn add_toast(&self, toast: &adw::Toast) {
        self.imp().toast_overlay.add_toast(toast.clone());
    }
}

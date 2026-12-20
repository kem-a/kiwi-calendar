// gcal-import-file-row.c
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

use std::cell::RefCell;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use eds::prelude::*;
use glib::subclass::Signal;
use gtk::pango;

use crate::enums::GcalTimeFormat;
use crate::gui::importer::importer::gcal_importer_import_file;
use crate::i18n::gettext;
use crate::utils::date_time_utils::gcal_date_time_from_icaltime;
use crate::utils::utils::{gcal_default_application, gcal_util_extract_meeting_url};

/// The "file-loaded" argument (a `GPtrArray` of `ICalComponent`s in C).
#[derive(Clone, Default, glib::Boxed)]
#[boxed_type(name = "GcalImportFileRowComponents")]
struct ICalComponents(Vec<eds::ICalComponent>);

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/importer/gcal-import-file-row.ui")]
    pub struct GcalImportFileRow {
        #[template_child]
        pub(super) events_listbox: TemplateChild<gtk::ListBox>,
        pub(super) title_sizegroup: RefCell<Option<gtk::SizeGroup>>,

        pub(super) cancellable: gio::Cancellable,
        pub(super) file: RefCell<Option<gio::File>>,
        // NULL in C until loaded
        pub(super) ical_components: RefCell<Vec<eds::ICalComponent>>,
        pub(super) ical_timezones: RefCell<Vec<eds::ICalTimezone>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalImportFileRow {
        const NAME: &'static str = "GcalImportFileRow";
        type Type = super::GcalImportFileRow;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl GcalImportFileRow {
        /*
         * Auxiliary methods
         */

        fn add_grid_row(&self, grid: &gtk::Grid, row: i32, title: &str, value: Option<&str>) {
            let Some(value) = value.filter(|value| !value.is_empty()) else {
                return;
            };

            let title_label = glib::Object::builder::<gtk::Label>()
                .property("visible", true)
                .property("label", title)
                .property("xalign", 1.0f32)
                .property("yalign", 0.0f32)
                .property("ellipsize", pango::EllipsizeMode::End)
                .property("max-width-chars", 40)
                .build();
            title_label.add_css_class("dimmed");
            grid.attach(&title_label, 0, row, 1, 1);

            // C dereferences a NULL size group (critical) for rows built without one
            if let Some(title_sizegroup) = self.title_sizegroup.borrow().as_ref() {
                title_sizegroup.add_widget(&title_label);
            }

            let value_label = glib::Object::builder::<gtk::Label>()
                .property("visible", true)
                .property("label", value)
                .property("xalign", 0.0f32)
                .property("selectable", true)
                .property("ellipsize", pango::EllipsizeMode::End)
                .property("max-width-chars", 40)
                .build();
            grid.attach(&value_label, 1, row, 1, 1);
        }

        fn fill_grid_with_event_data(&self, grid: &gtk::Grid, ical_component: &eds::ICalComponent) {
            let context = gcal_default_application().context();
            let mut row = 0;

            // `None` where C formats a NULL date (critical)
            let format_local = |date: &glib::DateTime| {
                let date_local = date.to_local().ok()?;

                match context.time_format() {
                    GcalTimeFormat::Format24h => date_local.format("%x %R").ok(),
                    GcalTimeFormat::Format12h => date_local.format("%x %I:%M %P").ok(),
                }
            };

            let ical_start = ical_component.get_dtstart();
            let start = ical_start.as_ref().and_then(gcal_date_time_from_icaltime);
            let start_string = match (&ical_start, &start) {
                (Some(ical_start), Some(start)) if ical_start.is_date() => start.format("%x").ok(),
                (_, Some(start)) => format_local(start),
                _ => None,
            };

            let ical_end = ical_component.get_dtend();
            let end = ical_end.as_ref().and_then(gcal_date_time_from_icaltime);
            let end_string = match (&ical_end, &end) {
                (Some(ical_end), Some(end)) if ical_end.is_date() => {
                    end.add_days(-1).ok().and_then(|inclusive_end| inclusive_end.format("%x").ok())
                }
                (_, Some(end)) => format_local(end),
                _ => None,
            };

            let (description, _) = gcal_util_extract_meeting_url(ical_component.get_description().as_deref());

            let summary = ical_component.get_summary();
            let location = ical_component.get_location();

            for (title, value) in [
                (gettext("Title"), summary.as_deref()),
                (gettext("Location"), location.as_deref()),
                (gettext("Starts"), start_string.as_deref()),
                (gettext("Ends"), end_string.as_deref()),
                (gettext("Description"), description.as_deref()),
            ] {
                self.add_grid_row(grid, row, &title, value);
                row += 1;
            }
        }

        fn add_events_to_listbox(&self, events: &[eds::ICalComponent]) {
            for ical_component in events {
                let row = glib::Object::builder::<gtk::ListBoxRow>()
                    .property("visible", true)
                    .property("activatable", false)
                    .build();

                let grid = glib::Object::builder::<gtk::Grid>()
                    .property("visible", true)
                    .property("row-spacing", 6)
                    .property("column-spacing", 12)
                    .property("margin-top", 18)
                    .property("margin-bottom", 18)
                    .property("margin-start", 24)
                    .property("margin-end", 24)
                    .build();
                self.fill_grid_with_event_data(&grid, ical_component);
                row.set_child(Some(&grid));

                self.events_listbox.insert(&row, -1);
            }
        }

        pub(super) fn set_up_file(&self) {
            let Some(file) = self.file.borrow().clone() else {
                return;
            };

            let row = self.obj().downgrade();
            let future = gio::CancellableFuture::new(
                async move { gcal_importer_import_file(&file).await },
                self.cancellable.clone(),
            );

            glib::spawn_future_local(async move {
                let result = future.await;

                if let Some(row) = row.upgrade() {
                    row.imp().read_calendar_finished_cb(result.unwrap_or_else(|_| {
                        Err(glib::Error::new(gio::IOErrorEnum::Cancelled, "Operation was cancelled"))
                    }));
                }
            });
        }

        /*
         * Callbacks
         */

        fn read_calendar_finished_cb(&self, result: Result<eds::ICalComponent, glib::Error>) {
            let component = result.as_ref().ok();
            let event_components = filter_event_components(component);
            let timezones = filter_timezones(component);

            self.obj().set_sensitive(result.is_ok() && event_components.as_ref().is_some_and(|events| !events.is_empty()));

            let Some(event_components) = event_components.filter(|events| result.is_ok() && !events.is_empty()) else {
                return;
            };

            self.add_events_to_listbox(&event_components);

            self.ical_components.replace(event_components.clone());
            self.ical_timezones.replace(timezones.unwrap_or_default());

            self.obj().emit_by_name::<()>("file-loaded", &[&ICalComponents(event_components)]);
        }
    }

    fn filter_event_components(component: Option<&eds::ICalComponent>) -> Option<Vec<eds::ICalComponent>> {
        let component = component?;

        let mut event_components = Vec::with_capacity(20);
        let mut aux = component.get_first_real_component();
        while let Some(event) = aux {
            event_components.push(event);
            aux = component.get_next_component(eds::ffi::I_CAL_VEVENT_COMPONENT);
        }

        Some(event_components)
    }

    fn filter_timezones(component: Option<&eds::ICalComponent>) -> Option<Vec<eds::ICalTimezone>> {
        let component = component.filter(|component| component.isa() == eds::ffi::I_CAL_VCALENDAR_COMPONENT)?;

        let mut timezones = Vec::with_capacity(2);
        let mut aux = component.get_first_component(eds::ffi::I_CAL_VTIMEZONE_COMPONENT);
        while let Some(vtimezone) = aux {
            if let (Some(zone), Some(clone)) = (eds::ICalTimezone::new(), vtimezone.clone_()) {
                if zone.set_component(&clone) != 0 {
                    timezones.push(zone);
                }
            }

            aux = component.get_next_component(eds::ffi::I_CAL_VTIMEZONE_COMPONENT);
        }

        if timezones.is_empty() {
            return None;
        }

        Some(timezones)
    }

    impl ObjectImpl for GcalImportFileRow {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecObject::builder::<gio::File>("file")
                        .nick("An ICS file")
                        .blurb("An ICS file")
                        .construct_only()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "file" => self.file.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "file" => {
                    assert!(self.file.borrow().is_none());
                    self.file.replace(value.get().unwrap());
                    // Without a file C starts importing NULL (criticals); nothing is imported here
                    self.set_up_file();
                }
                _ => unreachable!(),
            }
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![Signal::builder("file-loaded").run_last().param_types([ICalComponents::static_type()]).build()]
            })
        }

        fn dispose(&self) {
            // C finalize
            self.cancellable.cancel();
        }
    }

    impl WidgetImpl for GcalImportFileRow {}
    impl BinImpl for GcalImportFileRow {}
}

glib::wrapper! {
    pub struct GcalImportFileRow(ObjectSubclass<imp::GcalImportFileRow>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalImportFileRow {
    pub fn new(file: &gio::File, title_sizegroup: &gtk::SizeGroup) -> GcalImportFileRow {
        let row = glib::Object::builder::<GcalImportFileRow>().property("file", file).build();
        row.imp().title_sizegroup.replace(Some(title_sizegroup.clone()));
        row
    }

    /// The VEVENT components of the file; empty until loaded or when loading failed
    /// (NULL in C).
    pub fn ical_components(&self) -> Vec<eds::ICalComponent> {
        self.imp().ical_components.borrow().clone()
    }

    /// The VTIMEZONEs of the file; empty until loaded (NULL in C).
    pub fn timezones(&self) -> Vec<eds::ICalTimezone> {
        self.imp().ical_timezones.borrow().clone()
    }

    /// "file-loaded" with the VEVENT components. As in C, it is only emitted when the file
    /// has at least one event.
    pub fn connect_file_loaded<F: Fn(&Self, &[eds::ICalComponent]) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("file-loaded", false, move |args| {
            let row = args[0].get::<GcalImportFileRow>().unwrap();
            let components = args[1].get::<ICalComponents>().unwrap();
            f(&row, &components.0);
            None
        })
    }
}

// gcal-time-zone-dialog.c
//
// Copyright (C) 2024 Titouan Real <titouan.real@gmail.com>
//
// gnome-calendar is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// gnome-calendar is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
// See the GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License along
// with this program.  If not, see <http://www.gnu.org/licenses/>.

// The C struct declares `search_results` as a GtkScrolledWindow; the template makes it an
// AdwPreferencesPage, which is what is bound here.

use std::cell::{OnceCell, RefCell};
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use glib::subclass::Signal;

use crate::gui::event_editor::time_zone_dialog_row::GcalTimeZoneDialogRow;
use crate::i18n::{c_format, gettext};
use crate::utils::date_time_utils::gcal_date_time_format_utc_offset;

const RESULT_COUNT_LIMIT: u32 = 12;

fn normalize_casefold(str: &str) -> glib::GString {
    glib::casefold(glib::normalize(str, glib::NormalizeMode::All))
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-time-zone-dialog.ui")]
    pub struct GcalTimeZoneDialog {
        #[template_child]
        pub(super) stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub(super) empty_search: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub(super) search_results: TemplateChild<adw::PreferencesPage>,
        #[template_child]
        pub(super) location_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub(super) listbox: TemplateChild<gtk::ListBox>,

        pub(super) locations: OnceCell<gio::ListStore>,
        pub(super) time_zone: RefCell<Option<glib::TimeZone>>,
        pub(super) date_time: RefCell<Option<glib::DateTime>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalTimeZoneDialog {
        const NAME: &'static str = "GcalTimeZoneDialog";
        type Type = super::GcalTimeZoneDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalTimeZoneDialog {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_search_changed(_entry: &gtk::SearchEntry, this: &super::GcalTimeZoneDialog) {
            let imp = this.imp();
            let locations = imp.locations();

            locations.remove_all();

            if imp.location_entry.text() == "" {
                imp.stack.set_visible_child(&*imp.empty_search);
                return;
            }

            let search = normalize_casefold(&imp.location_entry.text());

            let Some(world_location) = gweather::Location::world() else {
                return;
            };

            imp.query_locations(&world_location, &search);

            if locations.n_items() == 0 {
                imp.stack.set_visible_child(&*imp.empty_search);
                return;
            }

            imp.stack.set_visible_child(&*imp.search_results);
        }

        #[template_callback]
        fn on_stop_search_cb(_entry: &gtk::SearchEntry, this: &super::GcalTimeZoneDialog) {
            this.close();
        }

        #[template_callback]
        fn on_row_activated_cb(_list_box: &gtk::ListBox, list_box_row: &gtk::ListBoxRow, this: &super::GcalTimeZoneDialog) {
            let imp = this.imp();

            let row = list_box_row.downcast_ref::<GcalTimeZoneDialogRow>().expect("a GcalTimeZoneDialogRow");
            let location = row.location();

            // The dialog only shows locations that have a timezone.
            let time_zone = location.timezone().expect("the location has a timezone");

            imp.time_zone.replace(glib::TimeZone::from_identifier(Some(&time_zone.identifier())));

            this.emit_by_name::<()>("timezone-selected", &[]);
            this.close();
        }
    }

    impl GcalTimeZoneDialog {
        pub(super) fn locations(&self) -> &gio::ListStore {
            self.locations.get().expect("created in constructed()")
        }

        /*
         * Auxiliary methods
         */

        fn create_row(&self, item: &glib::Object) -> gtk::Widget {
            let location = item.downcast_ref::<gweather::Location>().expect("a GWeatherLocation");

            let name = location.name().unwrap_or_default();
            let label = match location.country_name() {
                // Translators: "%1$s" is the city / region name, and
                // "%2$s" is the country name (already localized).
                Some(country_name) => c_format(&gettext("%1$s, %2$s"), &[&name, &country_name]),
                None => name.to_string(),
            };

            let date_time = self.date_time.borrow().clone().expect("created with GcalTimeZoneDialog::new()");
            let time_zone = location.timezone().expect("the location has a timezone");
            let date_time = glib::DateTime::new(
                &time_zone,
                date_time.year(),
                date_time.month(),
                date_time.day_of_month(),
                date_time.hour(),
                date_time.minute(),
                0.0,
            )
            .expect("valid date");

            let utc_str = gcal_date_time_format_utc_offset(&date_time);

            let row = GcalTimeZoneDialogRow::new(location);
            row.set_title(&utc_str);
            row.set_subtitle(&label);

            row.upcast()
        }

        fn query_locations(&self, location: &gweather::Location, search: &str) {
            let locations = self.locations();

            if location.timezone().is_some() {
                let name = location.name();
                let country_name = location.country_name();

                let mut contains_name = name.is_some_and(|name| normalize_casefold(&name).contains(search));
                contains_name |= country_name.is_some_and(|country_name| normalize_casefold(&country_name).contains(search));

                if locations.n_items() >= RESULT_COUNT_LIMIT {
                    return;
                }

                match location.level() {
                    gweather::LocationLevel::City | gweather::LocationLevel::NamedTimezone => {
                        if contains_name {
                            locations.append(location);
                        }
                        return;
                    }
                    _ => {}
                }
            }

            let mut loc = location.next_child(None);
            while let Some(child) = loc {
                self.query_locations(&child, search);

                if locations.n_items() >= RESULT_COUNT_LIMIT {
                    return;
                }

                loc = location.next_child(Some(child));
            }
        }
    }

    impl ObjectImpl for GcalTimeZoneDialog {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("timezone-selected").run_last().build()])
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            self.location_entry.set_key_capture_widget(Some(&*obj));

            let locations = gio::ListStore::new::<gweather::Location>();
            self.listbox.bind_model(
                Some(&locations),
                glib::clone!(
                    #[weak]
                    obj,
                    #[upgrade_or_panic]
                    move |item| obj.imp().create_row(item)
                ),
            );
            self.locations.set(locations).expect("constructed once");
        }
    }

    impl WidgetImpl for GcalTimeZoneDialog {}
    impl AdwDialogImpl for GcalTimeZoneDialog {}
}

glib::wrapper! {
    pub struct GcalTimeZoneDialog(ObjectSubclass<imp::GcalTimeZoneDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl GcalTimeZoneDialog {
    /// `date_time` gives the date used to show each zone's UTC offset.
    pub fn new(date_time: &glib::DateTime) -> GcalTimeZoneDialog {
        let dialog = glib::Object::new::<GcalTimeZoneDialog>();
        dialog.imp().date_time.replace(Some(date_time.clone()));
        dialog
    }

    /// The selected zone, `None` until one is chosen.
    pub fn time_zone(&self) -> Option<glib::TimeZone> {
        self.imp().time_zone.borrow().clone()
    }

    /// "timezone-selected": a zone was chosen; read it with `time_zone()`.
    pub fn connect_timezone_selected<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("timezone-selected", false, move |values| {
            let dialog = values[0].get::<GcalTimeZoneDialog>().unwrap();
            f(&dialog);
            None
        })
    }
}

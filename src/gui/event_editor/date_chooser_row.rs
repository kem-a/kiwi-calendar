// gcal-date-chooser-row.c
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

use adw::prelude::*;
use adw::subclass::prelude::*;
use glib::translate::IntoGlib;
use std::cell::RefCell;
use std::sync::OnceLock;

use crate::gui::common::date_chooser::GcalDateChooser;
use crate::gui::views::view::GcalViewExt;

const G_LOG_DOMAIN: &str = "GcalDateChooserRow";

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-date-chooser-row.ui")]
    pub struct GcalDateChooserRow {
        /* widgets */
        #[template_child]
        pub(super) date_chooser: TemplateChild<GcalDateChooser>,

        pub(super) settings_portal: RefCell<Option<gio::DBusProxy>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalDateChooserRow {
        const NAME: &'static str = "GcalDateChooserRow";
        type Type = super::GcalDateChooserRow;
        type ParentType = adw::EntryRow;

        fn class_init(klass: &mut Self::Class) {
            GcalDateChooser::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    /*
     * Callbacks
     */

    #[gtk::template_callbacks]
    impl GcalDateChooserRow {
        #[template_callback]
        fn on_contains_focus_changed_cb(
            _focus_controller: &gtk::EventControllerFocus,
            _pspec: &glib::Value,
            row: &super::GcalDateChooserRow,
        ) {
            row.imp().parse_date();
        }

        #[template_callback]
        fn active_date_changed_cb(&self) {
            self.update_entry();

            self.obj().notify("date");
        }

        #[template_callback]
        fn on_date_popover_shown_cb(_popover: &gtk::Popover, row: &super::GcalDateChooserRow) {
            row.imp().parse_date();
        }
    }

    impl GcalDateChooserRow {
        pub(super) fn update_entry(&self) {
            let obj = self.obj();

            let date = obj.date();
            if let Ok(formatted_date) = date.format("%x") {
                obj.set_text(&formatted_date);
            }
        }

        fn parse_date(&self) {
            let obj = self.obj();

            let mut parsed_date = glib::Date::from_julian(1).expect("a valid julian day");

            if parsed_date.set_parse(&obj.text()).is_err() {
                self.update_entry();
                return;
            }

            let new_date = glib::DateTime::from_local(
                parsed_date.year() as i32,
                parsed_date.month().into_glib(),
                parsed_date.day() as i32,
                0,
                0,
                0.0,
            )
            .expect("a valid local date");

            obj.set_date(&new_date);
        }

        fn set_show_weekdate_from_variant(&self, variant: &glib::Variant) {
            assert!(variant.type_() == glib::VariantTy::BOOLEAN);

            self.date_chooser.set_show_week_numbers(variant.get::<bool>().unwrap());
        }

        fn read_show_weekdate(&self) -> bool {
            let settings_portal = self.settings_portal.borrow().clone().expect("created in constructed()");

            let ret = settings_portal.call_sync(
                "Read",
                Some(&("org.gnome.desktop.calendar", "show-weekdate").to_variant()),
                gio::DBusCallFlags::NONE,
                i32::MAX,
                gio::Cancellable::NONE,
            );

            let Ok(ret) = ret else {
                return false;
            };

            let child = ret.child_value(0).as_variant().expect("a (v) reply");
            let other_child = child.as_variant().expect("a v value");

            self.set_show_weekdate_from_variant(&other_child);

            true
        }

        fn on_portal_proxy_signal_cb(&self, signal_name: &str, parameters: &glib::Variant) {
            if signal_name != "SettingChanged" {
                return;
            }

            let Some((namespace, name, value)) = parameters.get::<(String, String, glib::Variant)>() else {
                return;
            };

            if namespace == "org.gnome.desktop.calendar" && name == "show-weekdate" {
                self.set_show_weekdate_from_variant(&value);
            }
        }
    }

    /*
     * GObject overrides
     */

    impl ObjectImpl for GcalDateChooserRow {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The current date of the selector.
                    glib::ParamSpecBoxed::builder::<glib::DateTime>("date")
                        .nick("Date of the chooser row")
                        .blurb("The current date of the chooser row")
                        .explicit_notify()
                        .build(),
                ]
            })
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "date" => {
                    if let Some(date) = value.get::<Option<glib::DateTime>>().unwrap() {
                        self.obj().set_date(&date);
                    }
                }
                _ => unreachable!(),
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "date" => self.obj().date().to_value(),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let settings_portal = gio::DBusProxy::for_bus_sync(
                gio::BusType::Session,
                gio::DBusProxyFlags::NONE,
                None,
                "org.freedesktop.portal.Desktop",
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Settings",
                gio::Cancellable::NONE,
            );

            let settings_portal = match settings_portal {
                Ok(settings_portal) => settings_portal,
                Err(error) => {
                    glib::g_error!(G_LOG_DOMAIN, "Failed to load portals: {}. Aborting...", error.message());
                    unreachable!();
                }
            };

            self.settings_portal.replace(Some(settings_portal.clone()));

            if self.read_show_weekdate() {
                let weak = self.obj().downgrade();
                settings_portal.connect_local("g-signal", false, move |args| {
                    let obj = weak.upgrade()?;
                    let signal_name = args[2].get::<String>().ok()?;
                    let parameters = args[3].get::<glib::Variant>().ok()?;
                    obj.imp().on_portal_proxy_signal_cb(&signal_name, &parameters);
                    None
                });
            }
        }

        fn dispose(&self) {
            self.settings_portal.replace(None);
        }
    }

    impl WidgetImpl for GcalDateChooserRow {}
    impl ListBoxRowImpl for GcalDateChooserRow {}
    impl PreferencesRowImpl for GcalDateChooserRow {}
    impl EntryRowImpl for GcalDateChooserRow {}
}

glib::wrapper! {
    pub struct GcalDateChooserRow(ObjectSubclass<imp::GcalDateChooserRow>)
        @extends adw::EntryRow, adw::PreferencesRow, gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget, gtk::Editable;
}

impl GcalDateChooserRow {
    /// The date of the inner `GcalDateChooser`.
    pub fn date(&self) -> glib::DateTime {
        GcalViewExt::date(&*self.imp().date_chooser)
    }

    /// Only the date part is used (as UTC midnight).
    pub fn set_date(&self, date: &glib::DateTime) {
        let imp = self.imp();

        let date_utc = glib::DateTime::from_utc(date.year(), date.month(), date.day_of_month(), 0, 0, 0.0)
            .expect("a valid UTC date");

        GcalViewExt::set_date(&*imp.date_chooser, &date_utc);

        imp.update_entry();

        self.notify("date");
    }
}

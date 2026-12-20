// gcal-date-selector.c
//
// Copyright (C) 2014 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use glib::translate::IntoGlib;
use std::cell::RefCell;
use std::sync::OnceLock;

use crate::gui::common::date_chooser::GcalDateChooser;
use crate::gui::views::view::GcalViewExt;

const G_LOG_DOMAIN: &str = "GcalDateSelector";

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-date-selector.ui")]
    pub struct GcalDateSelector {
        /* widgets */
        #[template_child]
        pub(super) date_chooser: TemplateChild<GcalDateChooser>,
        #[template_child]
        pub(super) date_selector_popover: TemplateChild<gtk::Popover>,

        pub(super) settings_portal: RefCell<Option<gio::DBusProxy>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalDateSelector {
        const NAME: &'static str = "GcalDateSelector";
        type Type = super::GcalDateSelector;
        type ParentType = gtk::Entry;

        fn class_init(klass: &mut Self::Class) {
            GcalDateChooser::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalDateSelector {
        #[template_callback]
        fn active_date_changed_cb(&self) {
            self.update_text();

            self.obj().notify("date");
        }

        #[template_callback]
        fn icon_pressed_cb(&self, position: gtk::EntryIconPosition) {
            let icon_bounds = self.obj().icon_area(position);

            self.date_selector_popover.set_pointing_to(Some(&icon_bounds));

            self.date_selector_popover.popup();
        }

        #[template_callback]
        fn on_contains_focus_changed_cb(
            _focus_controller: &gtk::EventControllerFocus,
            _pspec: &glib::Value,
            selector: &super::GcalDateSelector,
        ) {
            selector.imp().parse_date();
        }
    }

    impl GcalDateSelector {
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

        pub(super) fn update_text(&self) {
            let date = GcalViewExt::date(&*self.date_chooser);

            /* rebuild the date label */
            if let Ok(label) = date.format("%x") {
                self.obj().set_text(&label);
            }
        }

        fn parse_date(&self) {
            let obj = self.obj();

            let mut parsed_date = glib::Date::from_julian(1).expect("a valid julian day");

            if parsed_date.set_parse(&obj.text()).is_err() {
                self.update_text();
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

    impl ObjectImpl for GcalDateSelector {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The current date of the selector.
                    glib::ParamSpecBoxed::builder::<glib::DateTime>("date")
                        .nick("Date of the selector")
                        .blurb("The current date of the selector")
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
                "date" => GcalViewExt::date(&*self.date_chooser).to_value(),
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
            self.date_selector_popover.unparent();
            self.settings_portal.replace(None);
        }
    }

    /*
     * GtkWidget overrides
     */

    impl WidgetImpl for GcalDateSelector {
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            if self.date_selector_popover.is_visible() {
                self.date_selector_popover.child_focus(direction)
            } else {
                self.parent_focus(direction)
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);

            self.date_selector_popover.present();
        }
    }

    impl EntryImpl for GcalDateSelector {
        fn activate(&self) {
            self.parse_date();
        }
    }
}

glib::wrapper! {
    pub struct GcalDateSelector(ObjectSubclass<imp::GcalDateSelector>)
        @extends gtk::Entry, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::CellEditable, gtk::ConstraintTarget, gtk::Editable;
}

/* Public API */
impl GcalDateSelector {
    pub fn new() -> GcalDateSelector {
        glib::Object::new()
    }

    pub fn date(&self) -> glib::DateTime {
        GcalViewExt::date(&*self.imp().date_chooser)
    }

    /// Set the value of the shown date.
    pub fn set_date(&self, date: &glib::DateTime) {
        let imp = self.imp();

        /* set calendar's date */
        GcalViewExt::set_date(&*imp.date_chooser, date);
        imp.update_text();

        /* emit the MODIFIED signal */
        self.notify("date");
    }
}

impl Default for GcalDateSelector {
    fn default() -> Self {
        Self::new()
    }
}

// gcal-edit-calendar-page.c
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

use std::cell::RefCell;
use std::collections::HashMap;

use adw::prelude::*;
use adw::subclass::prelude::*;
use eds::prelude::*;

use crate::core::calendar::{GcalCalendar, GcalCalendarExt};
use crate::gui::calendar_management::calendar_management_page::{
    GcalCalendarManagementPage, GcalCalendarManagementPageExt, GcalCalendarManagementPageImpl,
};
use crate::i18n::gettext;
use crate::utils::utils::{gcal_default_application, gcal_util_launch_gnome_settings};

const G_LOG_DOMAIN: &str = "GcalEditCalendarPage";

/*
 * Auxiliary methods
 */

/// The parent source of `source` from the registry. C passes a NULL parent uid on
/// (critical); there is no parent then.
fn parent_from_registry(source: &eds::ESource) -> Option<eds::ESource> {
    let context = gcal_default_application().context();
    let manager = context.manager();

    source.get_parent().and_then(|parent| manager.source(&parent))
}

fn is_goa_calendar(calendar: &GcalCalendar) -> bool {
    let source = calendar.source();
    let parent = parent_from_registry(&source);

    parent.is_some_and(|parent| parent.has_extension(eds::E_SOURCE_EXTENSION_GOA))
}

fn is_remote_source(source: &eds::ESource) -> bool {
    let has_webdav = source.has_extension(eds::E_SOURCE_EXTENSION_WEBDAV_BACKEND);
    let has_auth = source.has_extension(eds::E_SOURCE_EXTENSION_AUTHENTICATION);

    if !has_webdav || !has_auth {
        return false;
    }

    if has_auth {
        let auth = source.get_extension::<eds::ESourceAuthentication>(eds::E_SOURCE_EXTENSION_AUTHENTICATION);

        // No host is set, it's not a remote source
        if auth.get_host().is_none() {
            return false;
        }
    }

    if has_webdav {
        let webdav = source.get_extension::<eds::ESourceWebdav>(eds::E_SOURCE_EXTENSION_WEBDAV_BACKEND);

        // No resource path specified, not a remote source
        if webdav.get_resource_path().is_none() {
            return false;
        }
    }

    true
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/calendar-management/gcal-edit-calendar-page.ui")]
    pub struct GcalEditCalendarPage {
        #[template_child]
        pub(super) account_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub(super) calendar_color_button: TemplateChild<gtk::ColorDialogButton>,
        #[template_child]
        pub(super) calendar_visible_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub(super) calendar_url_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub(super) name_entry: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub(super) refresh_interval_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub(super) remove_button_row: TemplateChild<adw::ButtonRow>,

        pub(super) calendar: RefCell<Option<GcalCalendar>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalEditCalendarPage {
        const NAME: &'static str = "GcalEditCalendarPage";
        type Type = super::GcalEditCalendarPage;
        type ParentType = adw::NavigationPage;
        type Interfaces = (GcalCalendarManagementPage,);

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl GcalEditCalendarPage {
        fn calendar(&self) -> Option<GcalCalendar> {
            self.calendar.borrow().clone()
        }

        fn set_up_calendar(&self, calendar: &GcalCalendar) {
            self.calendar.replace(Some(calendar.clone()));

            let is_goa = is_goa_calendar(calendar);
            let source = calendar.source();
            let is_file = source.has_extension(eds::E_SOURCE_EXTENSION_LOCAL_BACKEND);
            let is_remote = is_remote_source(&source);

            self.account_row.set_visible(is_goa);
            self.calendar_url_row.set_visible(!is_goa);

            // If it's a file, set the file path
            if is_file {
                self.calendar_url_row.set_title(&gettext("Location"));

                let local = source.get_extension::<eds::ESourceLocal>(eds::E_SOURCE_EXTENSION_LOCAL_BACKEND);

                // C formats NULL (criticals) when no custom file is set
                if let Some(file) = local.get_custom_file() {
                    let basename = file.basename().map(|basename| basename.to_string_lossy().into_owned()).unwrap_or_default();
                    let uri = file.uri();

                    let (title, href) = (glib::markup_escape_text(&basename), glib::markup_escape_text(&uri));
                    let text = format!("<a title=\"{title}\" href=\"{href}\">{title}</a>");
                    self.calendar_url_row.set_subtitle(&text);

                    self.calendar_url_row.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Label(&basename)]);
                }
            }

            // If it's remote, build the uri
            if is_remote {
                let webdav = source.get_extension::<eds::ESourceWebdav>(eds::E_SOURCE_EXTENSION_WEBDAV_BACKEND);
                let guri = webdav.dup_uri();
                let uri = guri.map(|guri| guri.to_string_partial(glib::UriHideFlags::PASSWORD)).unwrap_or_default();
                let href = glib::markup_escape_text(&uri);
                let text = format!("<a title=\"{href}\" href=\"{href}\">{href}</a>");

                self.calendar_url_row.set_title(&gettext("Calendar URL"));
                self.calendar_url_row.set_subtitle(&text);

                self.calendar_url_row.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Label(&uri)]);
            }

            if is_goa {
                let parent_name = calendar.parent_source().and_then(|parent| parent.get_display_name());

                self.account_row.set_subtitle(parent_name.as_deref().unwrap_or_default());
            }

            if !is_goa && !is_remote && !is_file {
                self.calendar_url_row.set_title(&gettext("Location"));
                self.calendar_url_row.set_subtitle(&gettext("On This Computer"));
            }

            self.calendar_color_button.set_rgba(&calendar.color());
            self.name_entry.set_text(&calendar.name().unwrap_or_default());
            self.calendar_visible_row.set_active(calendar.visible());

            let is_synced = calendar.client().is_some_and(|client| client.check_refresh_supported());
            self.refresh_interval_row.set_visible(is_synced);
            if is_synced {
                let refresh = source.get_extension::<eds::ESourceRefresh>(eds::E_SOURCE_EXTENSION_REFRESH);
                self.refresh_interval_row.set_value(refresh.get_interval_minutes().into());
            }

            self.remove_button_row.set_visible(source.get_removable());
        }

        fn on_file_dialog_save_cb(&self, result: Result<gio::File, glib::Error>) {
            let file = match result {
                Ok(file) => file,
                Err(error) => {
                    if !error.matches(gtk::DialogError::Dismissed) {
                        glib::g_warning!(G_LOG_DOMAIN, "Error saving file: {}", error.message());
                    }
                    return;
                }
            };

            // The calendar is gone after deactivation, and calendars from the manager always
            // have a client; C dereferences NULL in both cases
            let Some(client) = self.calendar().and_then(|calendar| calendar.client()) else {
                return;
            };

            let events = match client.get_object_list_sync("#t", gio::Cancellable::NONE) {
                Ok(events) => events,
                Err(error) => {
                    glib::g_warning!(G_LOG_DOMAIN, "Error reading the calendar to export: {}", error.message());
                    return;
                }
            };

            // Avoid exporting empty calendars
            if events.is_empty() {
                return;
            }

            let Some(toplevel_component) = eds::e_cal_util_new_top_level() else {
                return;
            };
            let mut zones: HashMap<String, eds::ICalComponent> = HashMap::new();

            for event in &events {
                let Some(component) = event.clone_() else {
                    continue;
                };

                component.foreach_tzid(|param| insert_tz_comps(param, &mut zones, &client));
                toplevel_component.take_component(component);
            }

            for tzcomp in zones.values() {
                toplevel_component.add_component(tzcomp);
            }

            toplevel_component.strip_errors();
            let ics_str = toplevel_component.as_ical_string().unwrap_or_default();

            if let Err(error) = file.replace_contents(
                ics_str.as_bytes(),
                None,
                false,
                gio::FileCreateFlags::REPLACE_DESTINATION,
                gio::Cancellable::NONE,
            ) {
                glib::g_warning!(G_LOG_DOMAIN, "Error writing file: {}", error.message());
            }
        }
    }

    fn insert_tz_comps(param: &eds::ICalParameter, zones: &mut HashMap<String, eds::ICalComponent>, client: &eds::ECalClient) {
        let Some(tzid) = param.get_tzid() else {
            return;
        };

        if zones.contains_key(tzid.as_str()) {
            return;
        }

        let zone = match client.get_timezone_sync(&tzid, gio::Cancellable::NONE) {
            Ok(zone) => zone,
            Err(error) => {
                glib::g_warning!(G_LOG_DOMAIN, "Could not get the timezone information for {}: {}", tzid, error.message());
                return;
            }
        };

        if let Some(tzcomp) = zone.get_component().and_then(|component| component.clone_()) {
            zones.insert(tzid.into(), tzcomp);
        }
    }

    #[gtk::template_callbacks]
    impl GcalEditCalendarPage {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_calendar_color_changed_cb(
            button: &gtk::ColorDialogButton,
            _pspec: &glib::ParamSpec,
            this: &super::GcalEditCalendarPage,
        ) {
            if let Some(calendar) = this.imp().calendar() {
                calendar.set_color(&button.rgba());
            }
        }

        #[template_callback]
        fn on_calendar_visibility_changed_cb(
            row: &adw::SwitchRow,
            _pspec: &glib::ParamSpec,
            this: &super::GcalEditCalendarPage,
        ) {
            if let Some(calendar) = this.imp().calendar() {
                calendar.set_visible(row.is_active());
            }
        }

        // Saved with the name when the page closes
        #[template_callback]
        fn on_refresh_interval_changed_cb(row: &adw::SpinRow, _pspec: &glib::ParamSpec, this: &super::GcalEditCalendarPage) {
            if let Some(calendar) = this.imp().calendar() {
                let source = calendar.source();
                let refresh = source.get_extension::<eds::ESourceRefresh>(eds::E_SOURCE_EXTENSION_REFRESH);
                refresh.set_interval_minutes(row.value() as u32);
            }
        }

        #[template_callback]
        fn on_export_button_row_activated_cb(_button: &adw::ButtonRow, this: &super::GcalEditCalendarPage) {
            let window = this.root().and_downcast::<gtk::Window>();
            let file_dialog = gtk::FileDialog::new();
            let filename = this.imp().calendar().and_then(|calendar| calendar.name()).map(|name| format!("{name}.ics"));

            file_dialog.set_title(&gettext("Export Calendar"));
            file_dialog.set_initial_name(filename.as_deref());

            let page = this.downgrade();
            file_dialog.save(window.as_ref(), gio::Cancellable::NONE, move |result| {
                if let Some(page) = page.upgrade() {
                    page.imp().on_file_dialog_save_cb(result);
                }
            });
        }

        #[template_callback]
        fn on_remove_button_row_activated_cb(_button: &adw::ButtonRow, this: &super::GcalEditCalendarPage) {
            let calendar = this.imp().calendar();

            this.switch_page("calendars", calendar.as_ref());
        }

        #[template_callback]
        fn on_settings_button_clicked_cb(_button: &gtk::Button, this: &super::GcalEditCalendarPage) {
            let Some(calendar) = this.imp().calendar() else {
                return;
            };

            let source = calendar.source();
            let parent = parent_from_registry(&source);

            assert!(parent.as_ref().is_some_and(|parent| parent.has_extension(eds::E_SOURCE_EXTENSION_GOA)));
            let goa = parent.unwrap().get_extension::<eds::ESourceGoa>(eds::E_SOURCE_EXTENSION_GOA);

            // NULL on an unregistered application, which C passes on (critical)
            if let Some(connection) = gio::Application::default().and_then(|app| app.dbus_connection()) {
                gcal_util_launch_gnome_settings(&connection, "online-accounts", goa.get_account_id().as_deref());
            }
        }
    }

    /*
     * GcalCalendarManagementPage iface
     */

    impl GcalCalendarManagementPageImpl for GcalEditCalendarPage {
        fn activate(&self, calendar: Option<&GcalCalendar>) {
            // C asserts a calendar in is_goa_calendar()
            let calendar = calendar.expect("GcalEditCalendarPage needs a calendar");

            self.set_up_calendar(calendar);
        }

        fn deactivate(&self) {
            let Some(calendar) = self.calendar() else {
                return;
            };

            calendar.set_name(&self.name_entry.text());

            let context = gcal_default_application().context();
            let manager = context.manager();
            manager.save_source(&calendar.source());

            self.calendar.replace(None);
        }
    }

    /*
     * GObject overrides
     */

    impl ObjectImpl for GcalEditCalendarPage {
        fn dispose(&self) {
            if let Some(calendar) = self.calendar() {
                calendar.set_name(&self.name_entry.text());
            }
        }
    }

    impl WidgetImpl for GcalEditCalendarPage {}
    impl NavigationPageImpl for GcalEditCalendarPage {}
}

glib::wrapper! {
    pub struct GcalEditCalendarPage(ObjectSubclass<imp::GcalEditCalendarPage>)
        @extends adw::NavigationPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, GcalCalendarManagementPage;
}

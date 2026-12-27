// gcal-new-online-calendar-page.c
//
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2019 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
// SPDX-FileCopyrightText: 2026 The GNOME Calendar authors

use std::cell::{Cell, RefCell};
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use eds::prelude::*;

use crate::gui::calendar_management::calendar_management_page::{
    GcalCalendarManagementPage, GcalCalendarManagementPageExt, GcalCalendarManagementPageImpl,
};
use crate::i18n::{c_format, gettext, ngettext, pgettext};
use crate::utils::source_discoverer::{GcalSourceDiscovererError, gcal_discover_sources_from_uri};
use crate::utils::utils::{gcal_default_application, gcal_util_launch_gnome_settings};

const G_LOG_DOMAIN: &str = "GcalNewOnlineCalendarPage";

const ENTRY_PROGRESS_TIMEOUT: Duration = Duration::from_millis(100);

/// Minutes between two syncs of a new calendar (evolution-data-server's own default is 60).
const REFRESH_INTERVAL: u32 = 15;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum EntryState {
    #[default]
    Empty,
    Validating,
    Valid,
    Invalid,
}

/// `SOUP_HTTP_URI_FLAGS | G_URI_FLAGS_PARSE_RELAXED`
fn http_uri_flags() -> glib::UriFlags {
    glib::UriFlags::HAS_PASSWORD
        | glib::UriFlags::ENCODED_PATH
        | glib::UriFlags::ENCODED_QUERY
        | glib::UriFlags::ENCODED_FRAGMENT
        | glib::UriFlags::SCHEME_NORMALIZE
        | glib::UriFlags::PARSE_RELAXED
}

/// Google does not accept the account password: at most an app password, or an iCal address without one.
fn is_google_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();

    ["google.com", "googleusercontent.com"]
        .iter()
        .any(|domain| host.strip_suffix(domain).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')))
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/calendar-management/gcal-new-online-calendar-page.ui")]
    pub struct GcalNewOnlineCalendarPage {
        #[template_child]
        pub(super) add_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) calendar_address_entry: TemplateChild<gtk::Entry>,
        pub(super) calendar_address_entry_state: Cell<EntryState>,
        #[template_child]
        pub(super) credentials_dialog: TemplateChild<adw::AlertDialog>,
        #[template_child]
        pub(super) credentials_password_entry: TemplateChild<adw::PasswordEntryRow>,
        #[template_child]
        pub(super) credentials_user_entry: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub(super) google_label: TemplateChild<gtk::Label>,

        pub(super) calendar_address_id: RefCell<Option<glib::SourceId>>,
        // NULL in C until sources are found; an empty array is valid
        pub(super) remote_sources: RefCell<Option<Vec<eds::ESource>>>,
        pub(super) validate_url_resource_id: RefCell<Option<glib::SourceId>>,

        pub(super) cancellable: RefCell<gio::Cancellable>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalNewOnlineCalendarPage {
        const NAME: &'static str = "GcalNewOnlineCalendarPage";
        type Type = super::GcalNewOnlineCalendarPage;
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

    impl GcalNewOnlineCalendarPage {
        /*
         * Auxiliary methods
         */

        fn update_add_button(&self) {
            let state = self.calendar_address_entry_state.get();
            let valid = self.remote_sources.borrow().is_some() && state != EntryState::Validating && state != EntryState::Invalid;

            self.add_button.set_sensitive(valid);

            let mut n_calendars: u32 = 0;
            if let Some(remote_sources) = self.remote_sources.borrow().as_ref() {
                n_calendars += remote_sources.len() as u32;
            }

            let add_button_label = if n_calendars > 0 {
                c_format(&ngettext("Add Calendar", "Add %1$u Calendars", n_calendars), &[&n_calendars])
            } else {
                pgettext("button", "Add Calendar")
            };

            self.add_button.set_label(&add_button_label);
        }

        fn toggle_url_entry_pulsing(&self, pulsing: bool) {
            let running = self.calendar_address_id.borrow().is_some();

            if pulsing && !running {
                self.calendar_address_entry.set_progress_fraction(0.1);

                let page = self.obj().downgrade();
                let id = glib::timeout_add_local(ENTRY_PROGRESS_TIMEOUT, move || {
                    let Some(page) = page.upgrade() else {
                        return glib::ControlFlow::Break;
                    };
                    page.imp().pulse_web_entry()
                });
                self.calendar_address_id.replace(Some(id));
            } else if !pulsing && running {
                self.calendar_address_entry.set_progress_fraction(0.0);
                if let Some(id) = self.calendar_address_id.take() {
                    id.remove();
                }
            }
        }

        fn is_google_address(&self) -> bool {
            glib::Uri::parse(&self.calendar_address_entry.text(), http_uri_flags())
                .ok()
                .and_then(|guri| guri.host())
                .is_some_and(|host| is_google_host(&host))
        }

        fn update_url_entry_state(&self, state: EntryState, error_message: Option<&str>) {
            self.calendar_address_entry_state.set(state);

            let is_google = self.is_google_address();
            self.google_label.set_visible(state == EntryState::Invalid && is_google);
            self.credentials_dialog.set_body(&if is_google {
                gettext("Google does not accept your account password here. Try an app password, or cancel to see other ways.")
            } else {
                String::new()
            });

            if state == EntryState::Invalid {
                self.calendar_address_entry.add_css_class("error");
                if let Some(error_message) = error_message {
                    let multiline_message = error_message.split(": ").collect::<Vec<_>>().join(":\n");

                    self.calendar_address_entry
                        .set_icon_from_icon_name(gtk::EntryIconPosition::Secondary, Some("dialog-error"));
                    self.calendar_address_entry
                        .set_icon_tooltip_text(gtk::EntryIconPosition::Secondary, Some(&multiline_message));
                }
            } else {
                self.calendar_address_entry.remove_css_class("error");
                self.calendar_address_entry.set_icon_from_icon_name(gtk::EntryIconPosition::Secondary, None);
                self.calendar_address_entry.set_icon_tooltip_text(gtk::EntryIconPosition::Secondary, None);
            }

            self.update_add_button();
            self.toggle_url_entry_pulsing(state == EntryState::Validating);
        }

        fn discover_sources(&self) {
            // The source already finished or was removed
            drop(self.validate_url_resource_id.take());

            let url = self.calendar_address_entry.text();
            let username = self.credentials_user_entry.text();
            let password = self.credentials_password_entry.text();

            let cancellable = self.cancellable.borrow().clone();
            let future = gio::CancellableFuture::new(
                async move { gcal_discover_sources_from_uri(&url, Some(&username), Some(&password)).await },
                cancellable,
            );

            // C passes the page without a reference; the callback finds it gone instead
            let page = self.obj().downgrade();
            glib::spawn_future_local(async move {
                let result = future.await.unwrap_or_else(|_| {
                    Err(glib::Error::new(gio::IOErrorEnum::Cancelled, "Operation was cancelled"))
                });

                if let Some(page) = page.upgrade() {
                    page.imp().sources_discovered_cb(result);
                }
            });
            self.update_url_entry_state(EntryState::Validating, None);
        }

        /*
         * Callbacks
         */

        fn pulse_web_entry(&self) -> glib::ControlFlow {
            self.calendar_address_entry.progress_pulse();
            glib::ControlFlow::Continue
        }

        fn sources_discovered_cb(&self, result: Result<Vec<eds::ESource>, glib::Error>) {
            let sources = match result {
                Ok(sources) => sources,
                Err(error) => {
                    if error.matches(GcalSourceDiscovererError::Unauthorized) {
                        glib::g_debug!(G_LOG_DOMAIN, "Unauthorized, asking for credentials...");

                        self.credentials_dialog.present(Some(&*self.obj()));
                    }
                    // If the operation was cancelled by the user, no error message
                    // or error style class will be applied
                    else if !error.matches(gio::IOErrorEnum::Cancelled) {
                        glib::g_warning!(G_LOG_DOMAIN, "Error finding sources: {}", error.message());
                        self.update_url_entry_state(EntryState::Invalid, Some(error.message()));
                    }
                    return;
                }
            };

            glib::g_debug!(G_LOG_DOMAIN, "Found {} sources", sources.len());

            self.remote_sources.replace(Some(sources));
            self.update_url_entry_state(EntryState::Valid, None);
        }

        fn validate_url_cb(&self) -> glib::ControlFlow {
            self.update_url_entry_state(EntryState::Validating, None);
            // The source finishes after this call, or was removed by the caller
            drop(self.validate_url_resource_id.take());

            let guri = glib::Uri::parse(&self.calendar_address_entry.text(), http_uri_flags()).ok();

            // An empty host ("file:///...") is not NULL, as in C
            if guri.is_some_and(|guri| guri.host().is_some()) {
                self.discover_sources();
            } else {
                self.update_url_entry_state(
                    EntryState::Invalid,
                    Some(&gettext("The URL you have entered appears to be invalid.")),
                );
                glib::g_debug!(G_LOG_DOMAIN, "Invalid URL passed");
            }

            glib::ControlFlow::Break
        }

        fn cancel_validation_discover(&self) {
            if let Some(id) = self.calendar_address_id.take() {
                self.calendar_address_entry.set_progress_fraction(0.0);
                id.remove();
            }

            // Cleanup previous remote sources
            self.remote_sources.replace(None);

            if let Some(id) = self.validate_url_resource_id.take() {
                id.remove();
            }

            // Cancel a validation in case it is on-going
            if self.calendar_address_entry_state.get() == EntryState::Validating {
                let cancellable = self.cancellable.replace(gio::Cancellable::new());
                cancellable.cancel();
            }
        }
    }

    #[gtk::template_callbacks]
    impl GcalNewOnlineCalendarPage {
        #[template_callback]
        fn on_add_button_clicked_cb(_button: &gtk::Button, this: &super::GcalNewOnlineCalendarPage) {
            let context = gcal_default_application().context();
            let manager = context.manager();

            // Commit each new remote source
            let remote_sources = this.imp().remote_sources.take();
            if let Some(remote_sources) = remote_sources {
                for source in &remote_sources {
                    let refresh = source.get_extension::<eds::ESourceRefresh>(eds::E_SOURCE_EXTENSION_REFRESH);
                    refresh.set_interval_minutes(REFRESH_INTERVAL);

                    manager.save_source(source);
                }
            }

            // Nothing is left to add
            this.imp().update_add_button();

            this.switch_page("calendars", None);
        }

        #[template_callback]
        fn on_calendar_address_activated_cb(_entry: &gtk::Entry, this: &super::GcalNewOnlineCalendarPage) {
            let imp = this.imp();

            imp.cancel_validation_discover();
            imp.validate_url_cb();
        }

        #[template_callback]
        fn on_credentials_dialog_response_cb(
            _dialog: &adw::AlertDialog,
            response: &str,
            this: &super::GcalNewOnlineCalendarPage,
        ) {
            let imp = this.imp();

            if response == "connect" {
                imp.discover_sources();
            } else if response == "cancel" {
                imp.update_url_entry_state(
                    EntryState::Invalid,
                    Some(&gettext("A valid user and password are required to connect to this calendar.")),
                );
            }

            imp.credentials_user_entry.set_text("");
            imp.credentials_password_entry.set_text("");
        }

        #[template_callback]
        fn on_url_entry_text_changed_cb(entry: &gtk::Entry, _pspec: &glib::ParamSpec, this: &super::GcalNewOnlineCalendarPage) {
            let imp = this.imp();

            let text = entry.text();

            imp.cancel_validation_discover();

            if !text.is_empty() {
                // Only validate the text after the timeout, as we don't want to bother them
                // as soon as they type into the entry.
                let page = this.downgrade();
                let id = glib::timeout_add_local(Duration::from_millis(750), move || {
                    let Some(page) = page.upgrade() else {
                        return glib::ControlFlow::Break;
                    };
                    page.imp().validate_url_cb()
                });
                imp.validate_url_resource_id.replace(Some(id));
            } else {
                imp.calendar_address_entry.set_progress_fraction(0.0);
                imp.update_url_entry_state(EntryState::Empty, None);
            }
        }

        // C returns void from this "activate-link" handler (an undefined return value); the
        // link is handled here, as it has no URI to open.
        #[template_callback]
        fn on_web_description_label_link_activated_cb(
            _label: &gtk::Label,
            _uri: &str,
            _this: &super::GcalNewOnlineCalendarPage,
        ) -> glib::Propagation {
            // NULL on an unregistered application, which C passes on (critical)
            if let Some(connection) = gio::Application::default().and_then(|app| app.dbus_connection()) {
                gcal_util_launch_gnome_settings(&connection, "online-accounts", None);
            }

            glib::Propagation::Stop
        }
    }

    /*
     * GcalCalendarManagementPage iface
     */

    impl GcalCalendarManagementPageImpl for GcalNewOnlineCalendarPage {
        fn deactivate(&self) {
            self.remote_sources.replace(None);
            self.update_add_button();

            self.calendar_address_entry.set_text("");

            self.toggle_url_entry_pulsing(false);
        }
    }

    /*
     * GObject overrides
     */

    impl ObjectImpl for GcalNewOnlineCalendarPage {
        fn dispose(&self) {
            self.dispose_template();

            // C finalize
            if let Some(id) = self.calendar_address_id.take() {
                id.remove();
            }
            if let Some(id) = self.validate_url_resource_id.take() {
                id.remove();
            }

            self.cancellable.borrow().cancel();
        }
    }

    impl WidgetImpl for GcalNewOnlineCalendarPage {}
    impl NavigationPageImpl for GcalNewOnlineCalendarPage {}
}

glib::wrapper! {
    pub struct GcalNewOnlineCalendarPage(ObjectSubclass<imp::GcalNewOnlineCalendarPage>)
        @extends adw::NavigationPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, GcalCalendarManagementPage;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_hosts() {
        for host in ["google.com", "calendar.google.com", "WWW.Google.com", "apidata.googleusercontent.com"] {
            assert!(is_google_host(host), "{host}");
        }
        for host in ["notgoogle.com", "google.com.example.org", "calendar.google.example", "example.com", ""] {
            assert!(!is_google_host(host), "{host}");
        }
    }
}

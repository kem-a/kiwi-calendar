// gcal-manager.c
//
// Copyright (C) 2015 Erick Pérez Castellanos <erickpc@gnome.org>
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

//! The backend of Kiwi Calendar. It sets everything up, connects to the Online
//! Accounts daemon, and manages the events and calendars.

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::OnceLock;

use eds::prelude::*;
use gio::prelude::*;
use glib::subclass::Signal;
use glib::subclass::prelude::*;

use crate::core::calendar::{GcalCalendar, GcalCalendarError, GcalCalendarExt};
use crate::core::event::GcalEvent;
use crate::core::invitations::set_response;
use crate::core::recurrence::GcalRecurrenceModType;
use crate::core::timeline::GcalTimeline;
use crate::enums::GcalEventAttendeePartStat;

const G_LOG_DOMAIN: &str = "GcalManager";

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::GcalManager)]
    pub struct GcalManager {
        /// The calendars we are managing, keyed by source uid (C hashes the ESource with
        /// e_source_hash/e_source_equal, which use the uid).
        pub(super) clients: RefCell<HashMap<glib::GString, GcalCalendar>>,
        pub(super) calendars_model: gio::ListStore,

        #[property(
            name = "default-calendar",
            type = Option<GcalCalendar>,
            get = Self::default_calendar,
            set = |imp: &Self, calendar: Option<GcalCalendar>| change_default_calendar(&imp.obj(), calendar.as_ref()),
            nullable,
        )]
        pub(super) source_registry: RefCell<Option<eds::ESourceRegistry>>,
        pub(super) credentials_prompter: RefCell<Option<eds::ECredentialsPrompter>>,

        // Whether any calendars are being synchronized
        #[property(name = "synchronizing", type = bool, get = |imp: &Self| imp.clients_synchronizing.get() != 0)]
        pub(super) clients_synchronizing: Cell<i32>,

        pub(super) timeline: RefCell<Option<GcalTimeline>>,
    }

    impl Default for GcalManager {
        fn default() -> Self {
            Self {
                clients: Default::default(),
                calendars_model: gio::ListStore::new::<GcalCalendar>(),
                source_registry: Default::default(),
                credentials_prompter: Default::default(),
                clients_synchronizing: Default::default(),
                timeline: Default::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalManager {
        const NAME: &'static str = "GcalManager";
        type Type = super::GcalManager;
        type ParentType = glib::Object;
    }

    impl GcalManager {
        fn default_calendar(&self) -> Option<GcalCalendar> {
            let obj = self.obj();
            let default_source = registry(&obj)?.ref_default_calendar()?;
            lookup_calendar(&obj, &default_source)
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalManager {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("calendar-added")
                        .run_last()
                        .param_types([GcalCalendar::static_type()])
                        .build(),
                    Signal::builder("calendar-changed")
                        .run_last()
                        .param_types([GcalCalendar::static_type()])
                        .build(),
                    Signal::builder("calendar-removed")
                        .run_last()
                        .param_types([GcalCalendar::static_type()])
                        .build(),
                ]
            })
        }
    }
}

glib::wrapper! {
    pub struct GcalManager(ObjectSubclass<imp::GcalManager>);
}

/*
 * Auxiliary methods
 */

fn registry(manager: &GcalManager) -> Option<eds::ESourceRegistry> {
    manager.imp().source_registry.borrow().clone()
}

fn lookup_calendar(manager: &GcalManager, source: &eds::ESource) -> Option<GcalCalendar> {
    let uid = source.get_uid()?;
    manager.imp().clients.borrow().get(&uid).cloned()
}

fn add_synchronizing(manager: &GcalManager, delta: i32) {
    let imp = manager.imp();
    imp.clients_synchronizing.set(imp.clients_synchronizing.get() + delta);
}

fn finish_synchronizing(manager: &GcalManager) {
    add_synchronizing(manager, -1);

    if manager.imp().clients_synchronizing.get() == 0 {
        manager.notify("synchronizing");
    }
}

/// `g_utf8_collate`, which returns 0 when a string is NULL.
fn utf8_collate(a: Option<glib::GString>, b: Option<glib::GString>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => a.as_gstr().collate(b.as_str()),
        _ => Ordering::Equal,
    }
}

fn change_default_calendar(manager: &GcalManager, calendar: Option<&GcalCalendar>) {
    if calendar.cloned() == manager.default_calendar() {
        return;
    }

    if let Some(registry) = registry(manager) {
        registry.set_default_calendar(calendar.map(|calendar| calendar.source()).as_ref());
    }
}

fn remove_source(manager: &GcalManager, source: &eds::ESource) {
    let Some(calendar) = lookup_calendar(manager, source) else {
        return;
    };

    let imp = manager.imp();

    manager.timeline().remove_calendar(&calendar);
    if let Some(uid) = source.get_uid() {
        imp.clients.borrow_mut().remove(&uid);
    }

    if let Some(position) = imp.calendars_model.find(&calendar) {
        imp.calendars_model.remove(position);
    }

    manager.emit_by_name::<()>("calendar-removed", &[&calendar]);
}

fn source_changed(manager: &GcalManager, source: &eds::ESource) {
    let Some(calendar) = lookup_calendar(manager, source) else {
        return;
    };

    manager.emit_by_name::<()>("calendar-changed", &[&calendar]);
}

fn on_collection_source_refreshed(manager: &GcalManager, result: Result<(), glib::Error>) {
    if let Err(error) = result {
        // FIXME: do something when there was some error
        if !error.matches(gio::IOErrorEnum::Cancelled) {
            glib::g_warning!(G_LOG_DOMAIN, "Error refreshing collection source backend: {}", error.message());
        }
    }

    finish_synchronizing(manager);
}

fn on_client_refreshed(manager: &GcalManager, client: &eds::ECalClient, result: Result<(), glib::Error>) {
    match result {
        Ok(()) => {
            let uid = client.get_source().and_then(|source| source.get_uid()).unwrap_or_default();
            // FIXME: add notification to UI
            glib::g_debug!(G_LOG_DOMAIN, "Client of source: {} refreshed successfully", uid);
        }
        Err(_) => {
            // FIXME: do something when there was some error
            glib::g_warning!(G_LOG_DOMAIN, "Error synchronizing client");
        }
    }

    finish_synchronizing(manager);
}

fn refresh_client(manager: &GcalManager, client: &eds::ECalClient) {
    let weak = manager.downgrade();
    let refreshed_client = client.clone();

    client.refresh(None, move |result| {
        if let Some(manager) = weak.upgrade() {
            on_client_refreshed(&manager, &refreshed_client, result);
        }
    });
}

fn sort_calendar_by_name_cb(a: &glib::Object, b: &glib::Object) -> Ordering {
    let calendar_a = a.downcast_ref::<GcalCalendar>().expect("a GcalCalendar");
    let calendar_b = b.downcast_ref::<GcalCalendar>().expect("a GcalCalendar");

    let retval = utf8_collate(calendar_a.name(), calendar_b.name());
    if retval != Ordering::Equal {
        return retval;
    }

    let parent_name_a = calendar_a.parent_source().and_then(|source| source.dup_display_name());
    let parent_name_b = calendar_b.parent_source().and_then(|source| source.dup_display_name());

    utf8_collate(parent_name_a, parent_name_b)
}

fn on_calendar_name_changed_cb(manager: &GcalManager) {
    manager.imp().calendars_model.sort(sort_calendar_by_name_cb);
}

fn on_calendar_created_cb(manager: &GcalManager, result: Result<GcalCalendar, glib::Error>) {
    let calendar = match result {
        Ok(calendar) => calendar,
        Err(error) => {
            if !error.matches(gio::IOErrorEnum::Cancelled) && !error.matches(GcalCalendarError::NotCalendar) {
                glib::g_warning!(G_LOG_DOMAIN, "Failed to open/connect to calendar: {}", error.message());
            }
            return;
        }
    };

    // Calendars are only loaded once the registry exists
    let Some(registry) = registry(manager) else {
        return;
    };

    glib::g_debug!(
        G_LOG_DOMAIN,
        "Source {} ({}) connected",
        calendar.name().unwrap_or_default(),
        calendar.id()
    );

    let imp = manager.imp();
    let visible = calendar.visible();
    let client = calendar.client().expect("calendar client");
    let source = calendar.source();

    if let Some(uid) = source.get_uid() {
        imp.clients.borrow_mut().insert(uid, calendar.clone());
    }
    imp.calendars_model.insert_sorted(&calendar, sort_calendar_by_name_cb);

    let weak = manager.downgrade();
    calendar.connect_notify_local(Some("name"), move |_, _| {
        if let Some(manager) = weak.upgrade() {
            on_calendar_name_changed_cb(&manager);
        }
    });

    manager.timeline().add_calendar(&calendar);

    // refresh client when it's added
    if visible && client.check_refresh_supported() {
        refresh_client(manager, &client);

        add_synchronizing(manager, 1);
        manager.notify("synchronizing");
    }

    // Cache all the online calendars, so the user can see them offline
    let offline_extension = source.get_extension::<eds::ESourceOffline>(eds::E_SOURCE_EXTENSION_OFFLINE);
    offline_extension.set_stay_synchronized(true);

    registry.commit_source(&source, None, |_| {});

    manager.emit_by_name::<()>("calendar-added", &[&calendar]);

    let default_source = registry.ref_default_calendar();
    if default_source.as_ref() == Some(&source) {
        registry.notify("default-calendar");
    }
}

fn load_source(manager: &GcalManager, source: &eds::ESource) {
    if lookup_calendar(manager, source).is_some() {
        glib::g_warning!(
            G_LOG_DOMAIN,
            "{}: Skipping already loaded source: {}",
            "load_source",
            source.get_uid().unwrap_or_default()
        );
        return;
    }

    let Some(registry) = registry(manager) else {
        return;
    };

    let parent = source.get_parent().and_then(|parent_uid| registry.ref_source(&parent_uid));

    let source = source.clone();
    let weak = manager.downgrade();
    glib::spawn_future_local(async move {
        let result = GcalCalendar::new(&source, parent.as_ref()).await;

        if let Some(manager) = weak.upgrade() {
            on_calendar_created_cb(&manager, result);
        }
    });
}

fn on_event_created(manager: &GcalManager, event: &GcalEvent, result: Result<Option<glib::GString>, glib::Error>) {
    match result {
        Err(error) => {
            // Some error
            glib::g_warning!(G_LOG_DOMAIN, "Error creating object: {}", error.message());
        }
        Ok(new_uid) => {
            change_default_calendar(manager, event.calendar().as_ref());
            glib::g_debug!(G_LOG_DOMAIN, "Event: {} created successfully", new_uid.unwrap_or_default());
        }
    }
}

/// The stored component of `event` with the answer set, and how to save it.
fn prepare_response(
    event: &GcalEvent,
    response: GcalEventAttendeePartStat,
) -> Result<(eds::ICalComponent, eds::ECalClient, eds::ffi::ECalObjModType), glib::Error> {
    let not_found = || glib::Error::new(gio::IOErrorEnum::NotFound, "Not an invitation");

    let calendar = event.calendar().ok_or_else(not_found)?;
    let client = calendar.client().ok_or_else(not_found)?;
    let address = calendar.user_address().ok_or_else(not_found)?;
    let component = event.component();
    let id = component.get_id().ok_or_else(not_found)?;

    // Occurrences expanded from a series have its rule, changed ones do not
    let rid = if component.has_recurrences() { None } else { id.get_rid() };
    let icalcomp = client.get_object_sync(&id.get_uid().ok_or_else(not_found)?, rid.as_deref(), None)?;

    if !set_response(&icalcomp, &address, response) {
        return Err(not_found());
    }

    let mod_ = if rid.is_some() { eds::ffi::E_CAL_OBJ_MOD_THIS } else { eds::ffi::E_CAL_OBJ_MOD_ALL };
    Ok((icalcomp, client, mod_))
}

fn show_source_error(where_: &str, what: &str, source: &eds::ESource, error: &glib::Error) {
    if error.matches(gio::IOErrorEnum::Cancelled) {
        return;
    }

    // TODO Show the error in UI, somehow
    glib::g_warning!(
        G_LOG_DOMAIN,
        "{}: {} '{}': {}",
        where_,
        what,
        source.get_display_name().unwrap_or_default(),
        error.message()
    );
}

fn source_invoke_authenticate_cb(source: &eds::ESource, result: Result<(), glib::Error>) {
    if let Err(error) = result {
        show_source_error("source_invoke_authenticate_cb", "Failed to invoke authenticate", source, &error);
    }
}

fn source_trust_prompt_done_cb(source: &eds::ESource, result: Result<eds::ffi::ETrustPromptResponse, glib::Error>) {
    match result {
        Err(error) => {
            show_source_error("source_trust_prompt_done_cb", "Failed to prompt for trust for", source, &error);
        }
        Ok(response)
            if response == eds::ffi::E_TRUST_PROMPT_RESPONSE_ACCEPT
                || response == eds::ffi::E_TRUST_PROMPT_RESPONSE_ACCEPT_TEMPORARILY =>
        {
            // Use NULL credentials to reuse those from the last time.
            let authenticated_source = source.clone();
            source.invoke_authenticate(None, None, move |result| {
                source_invoke_authenticate_cb(&authenticated_source, result);
            });
        }
        Ok(_) => {}
    }
}

fn source_credentials_required_cb(
    manager: &GcalManager,
    source: &eds::ESource,
    reason: eds::ffi::ESourceCredentialsReason,
    certificate_pem: Option<&str>,
    certificate_errors: gio::TlsCertificateFlags,
    op_error: Option<&glib::Error>,
) {
    let Some(credentials_prompter) = manager.imp().credentials_prompter.borrow().clone() else {
        return;
    };

    if credentials_prompter.get_auto_prompt_disabled_for(source) {
        return;
    }

    if reason == eds::ffi::E_SOURCE_CREDENTIALS_REASON_SSL_FAILED {
        let prompted_source = source.clone();
        eds::e_trust_prompt_run_for_source(
            credentials_prompter.get_dialog_parent().as_ref(),
            source,
            certificate_pem,
            certificate_errors,
            op_error.map(|error| error.message()),
            true, // allow_source_save
            None,
            move |result| source_trust_prompt_done_cb(&prompted_source, result),
        );
    } else if reason == eds::ffi::E_SOURCE_CREDENTIALS_REASON_ERROR {
        if let Some(op_error) = op_error {
            show_source_error("source_credentials_required_cb", "Failed to authenticate", source, op_error);
        }
    }
}

fn source_get_last_credentials_required_arguments_cb(
    manager: &glib::WeakRef<GcalManager>,
    source: &eds::ESource,
    result: Result<eds::CredentialsRequiredArguments, glib::Error>,
) {
    let arguments = match result {
        Ok(arguments) => arguments,
        Err(error) => {
            // Can be cancelled only if the manager is disposing/disposed
            show_source_error(
                "source_get_last_credentials_required_arguments_cb",
                "Failed to get last credentials required arguments for",
                source,
                &error,
            );
            return;
        }
    };

    let Some(manager) = manager.upgrade() else {
        return;
    };

    if arguments.reason != eds::ffi::E_SOURCE_CREDENTIALS_REASON_UNKNOWN {
        source_credentials_required_cb(
            &manager,
            source,
            arguments.reason,
            arguments.certificate_pem.as_deref(),
            arguments.certificate_errors,
            arguments.op_error.as_ref(),
        );
    }
}

fn get_last_credentials_required_arguments(manager: &GcalManager, source: &eds::ESource) {
    let weak = manager.downgrade();
    let queried_source = source.clone();

    source.get_last_credentials_required_arguments(None, move |result| {
        source_get_last_credentials_required_arguments_cb(&weak, &queried_source, result);
    });
}

/*
 * Public API
 */

impl GcalManager {
    pub fn new() -> GcalManager {
        glib::Object::new()
    }

    /// Whether `startup()` reached evolution-data-server. Without it there are no calendars.
    pub fn is_connected(&self) -> bool {
        self.imp().source_registry.borrow().is_some()
    }

    /// The source with `uid`, or `None`.
    pub fn source(&self, uid: &str) -> Option<eds::ESource> {
        registry(self)?.ref_source(uid)
    }

    pub fn calendars(&self) -> Vec<GcalCalendar> {
        self.imp().clients.borrow().values().cloned().collect()
    }

    /// `GListModel` of all `GcalCalendar`s.
    pub fn calendars_model(&self) -> gio::ListModel {
        self.imp().calendars_model.clone().upcast()
    }

    /// The default timeline of Kiwi Calendar, created by `startup()`.
    pub fn timeline(&self) -> GcalTimeline {
        self.imp().timeline.borrow().clone().expect("GcalManager::startup() not called")
    }

    /// Forces a full refresh and synchronization of all available calendars.
    pub fn refresh(&self) {
        let Some(registry) = registry(self) else {
            return;
        };

        // First, refresh collection sources to get latest calendar list
        for source in registry.list_sources(Some(eds::E_SOURCE_EXTENSION_COLLECTION)) {
            if !registry.check_enabled(&source) {
                continue;
            }

            add_synchronizing(self, 1);

            let weak = self.downgrade();
            registry.refresh_backend(&source.get_uid().unwrap_or_default(), None, move |result| {
                if let Some(manager) = weak.upgrade() {
                    on_collection_source_refreshed(&manager, result);
                }
            });
        }

        // refresh clients
        for calendar in self.calendars() {
            let client = calendar.client().expect("calendar client");

            if !client.check_refresh_supported() {
                continue;
            }

            add_synchronizing(self, 1);

            refresh_client(self, &client);
        }

        self.notify("synchronizing");
    }

    pub fn create_event(&self, event: &GcalEvent) {
        let component = event.component();
        let Some(calendar) = event.calendar() else {
            return;
        };

        let new_event_icalcomp = component.get_icalcomponent().expect("an iCalendar component");

        let weak = self.downgrade();
        let event = event.clone();
        calendar.client().expect("calendar client").create_object(
            &new_event_icalcomp,
            eds::ffi::E_CAL_OPERATION_FLAG_NONE,
            None,
            move |result| {
                if let Some(manager) = weak.upgrade() {
                    on_event_created(&manager, &event, result);
                }
            },
        );
    }

    /// Saves all changes made to `event` persistently.
    pub fn update_event(&self, event: &GcalEvent, mod_: GcalRecurrenceModType) {
        let Some(calendar) = event.calendar() else {
            return;
        };
        let component = event.component();

        let icalcomp = component.get_icalcomponent().expect("an iCalendar component");

        calendar.client().expect("calendar client").modify_object(
            &icalcomp,
            mod_ as i32 as eds::ffi::ECalObjModType,
            eds::ffi::E_CAL_OPERATION_FLAG_NONE,
            None,
            move |result| {
                // The component stays alive until the operation finishes, as in C
                let _component = component;

                if let Err(error) = result {
                    glib::g_warning!(G_LOG_DOMAIN, "Error updating component: {}", error.message());
                }
            },
        );
    }

    /// Saves the user's answer to the invitation `event`; the calendar's server tells the organizer.
    /// For an occurrence of a series this answers the series, unless the organizer changed that
    /// occurrence, which then has an answer of its own.
    pub fn respond_to_event<F: FnOnce(Result<(), glib::Error>) + 'static>(
        &self,
        event: &GcalEvent,
        response: GcalEventAttendeePartStat,
        callback: F,
    ) {
        let (icalcomp, client, mod_) = match prepare_response(event, response) {
            Ok(prepared) => prepared,
            Err(error) => return callback(Err(error)),
        };

        let failed_client = client.clone();
        client.modify_object(
            &icalcomp,
            mod_,
            // The default overwrites the server's event, and with it changes by the organizer
            // that are not here yet
            eds::ffi::E_CAL_OPERATION_FLAG_CONFLICT_FAIL,
            None,
            move |result| {
                if let Err(error) = &result {
                    glib::g_warning!(G_LOG_DOMAIN, "Error answering invitation: {}", error.message());

                    // Get the newer version, so that the next try can work
                    failed_client.refresh(None, |_| {});
                }
                callback(result);
            },
        );
    }

    /// Deletes `event`.
    pub fn remove_event(&self, event: &GcalEvent, mod_: GcalRecurrenceModType) {
        let component = event.component();
        let Some(calendar) = event.calendar() else {
            return;
        };

        let Some(uid) = component.get_uid() else {
            return;
        };

        let rid = if event.has_recurrence() {
            component.get_recurid_as_string()
        } else {
            None
        };

        let event = event.clone();
        calendar.client().expect("calendar client").remove_object(
            &uid,
            if mod_ == GcalRecurrenceModType::All { None } else { rid.as_deref() },
            mod_ as i32 as eds::ffi::ECalObjModType,
            eds::ffi::E_CAL_OPERATION_FLAG_NONE,
            None,
            move |result| {
                // The event stays alive until the operation finishes, as in C
                let _event = event;

                if let Err(error) = result {
                    // FIXME: Notify the user somehow
                    glib::g_warning!(G_LOG_DOMAIN, "Error removing event: {}", error.message());
                }
            },
        );
    }

    /// Moves `event` to the `dest` calendar. This is a fail-safe operation:
    /// worst case, the user will have two duplicated events, and we
    /// guarantee to never loose any data.
    pub fn move_event_to_source(&self, event: &GcalEvent, dest: &eds::ESource) {
        // First, try to create the component on the destination source
        let Some(calendar) = lookup_calendar(self, dest) else {
            // C goes on with a NULL client, whose creation fails without an error, and
            // then removes the event: stop here instead.
            glib::g_critical!(
                G_LOG_DOMAIN,
                "move_event_to_source: destination source {} is not loaded",
                dest.get_uid().unwrap_or_default()
            );
            return;
        };

        let ecomponent = event.component();
        let clone = ecomponent.clone_().expect("e_cal_component_clone");
        let comp = clone.get_icalcomponent().expect("an iCalendar component");

        if let Err(error) = calendar.client().expect("calendar client").create_object_sync(&comp, eds::ffi::E_CAL_OPERATION_FLAG_NONE, None) {
            glib::g_warning!(G_LOG_DOMAIN, "Error moving source: {}", error.message());
            return;
        }

        // After we carefully confirm that a clone of the component was
        // created, try to remove the old component. Data loss it the last
        // thing we want to happen here.
        let Some(calendar) = event.calendar() else {
            return;
        };

        let Some(id) = ecomponent.get_id() else {
            return;
        };

        if let Err(error) = calendar.client().expect("calendar client").remove_object_sync(
            &id.get_uid().unwrap_or_default(),
            id.get_rid().as_deref(),
            eds::ffi::E_CAL_OBJ_MOD_THIS,
            eds::ffi::E_CAL_OPERATION_FLAG_NONE,
            None,
        ) {
            glib::g_warning!(G_LOG_DOMAIN, "Error moving source: {}", error.message());
        }
    }

    /// Commits `source`.
    pub fn save_source(&self, source: &eds::ESource) {
        let Some(registry) = registry(self) else {
            return;
        };

        if let Err(error) = registry.commit_source_sync(source, None) {
            // FIXME: Notify the user somehow
            glib::g_warning!(G_LOG_DOMAIN, "Error saving source: {}", error.message());
        }
    }

    pub fn startup(&self) {
        let imp = self.imp();

        imp.timeline.replace(Some(GcalTimeline::new_augmented(2.0)));
        imp.clients.replace(HashMap::new());

        // reading sources and schedule its connecting
        let registry = match eds::ESourceRegistry::new_sync(None) {
            Ok(Some(registry)) => registry,
            Ok(None) => return,
            Err(error) => {
                glib::g_warning!(G_LOG_DOMAIN, "Failed to access calendar configuration: {}", error.message());
                return;
            }
        };

        imp.source_registry.replace(Some(registry.clone()));

        registry
            .bind_property("default-calendar", self, "default-calendar")
            .transform_to(|binding, source: Option<eds::ESource>| {
                let manager = binding.target()?.downcast::<GcalManager>().ok()?;
                Some(source.and_then(|source| lookup_calendar(&manager, &source)))
            })
            .build();

        let credentials_prompter = eds::ECredentialsPrompter::new(&registry).expect("e_credentials_prompter_new");
        imp.credentials_prompter.replace(Some(credentials_prompter.clone()));

        // First disable credentials prompt for all but calendar sources...
        for source in registry.list_sources(None) {
            // Mark for skip also currently disabled sources
            if !source.has_extension(eds::E_SOURCE_EXTENSION_CALENDAR)
                && !source.has_extension(eds::E_SOURCE_EXTENSION_COLLECTION)
            {
                credentials_prompter.set_auto_prompt_disabled_for(&source, true);
            } else {
                get_last_credentials_required_arguments(self, &source);
            }
        }

        let credentials_provider = credentials_prompter.get_provider().expect("a credentials provider");

        // ...then enable credentials prompt for credential source of the calendar sources,
        // which can be a collection source.
        for source in registry.list_sources(Some(eds::E_SOURCE_EXTENSION_CALENDAR)) {
            let cred_source = credentials_provider.ref_credentials_source(&source);

            let Some(cred_source) = cred_source.filter(|cred_source| !source.equal(cred_source)) else {
                continue;
            };

            credentials_prompter.set_auto_prompt_disabled_for(&cred_source, false);

            // Only consider SSL errors
            if cred_source.get_connection_status() != eds::ffi::E_SOURCE_CONNECTION_STATUS_SSL_FAILED {
                continue;
            }

            get_last_credentials_required_arguments(self, &cred_source);
        }

        // The eds_credentials_prompter responses to REQUIRED and REJECTED reasons,
        // the SSL_FAILED should be handled elsewhere.
        let weak = self.downgrade();
        registry.connect_credentials_required(move |_, source, reason, certificate_pem, certificate_errors, op_error| {
            if let Some(manager) = weak.upgrade() {
                source_credentials_required_cb(&manager, source, reason, certificate_pem, certificate_errors, op_error);
            }
        });

        credentials_prompter.process_awaiting_credentials();

        let weak = self.downgrade();
        registry.connect_source_added(move |_, source| {
            if let Some(manager) = weak.upgrade() {
                load_source(&manager, source);
            }
        });

        let weak = self.downgrade();
        registry.connect_source_removed(move |_, source| {
            if let Some(manager) = weak.upgrade() {
                remove_source(&manager, source);
            }
        });

        let weak = self.downgrade();
        registry.connect_source_changed(move |_, source| {
            if let Some(manager) = weak.upgrade() {
                source_changed(&manager, source);
            }
        });

        for source in registry.list_enabled(Some(eds::E_SOURCE_EXTENSION_CALENDAR)) {
            load_source(self, &source);
        }
    }

    pub fn connect_calendar_added<F: Fn(&Self, &GcalCalendar) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("calendar-added", false, move |args| {
            f(&args[0].get::<GcalManager>().unwrap(), &args[1].get::<GcalCalendar>().unwrap());
            None
        })
    }

    pub fn connect_calendar_changed<F: Fn(&Self, &GcalCalendar) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("calendar-changed", false, move |args| {
            f(&args[0].get::<GcalManager>().unwrap(), &args[1].get::<GcalCalendar>().unwrap());
            None
        })
    }

    pub fn connect_calendar_removed<F: Fn(&Self, &GcalCalendar) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("calendar-removed", false, move |args| {
            f(&args[0].get::<GcalManager>().unwrap(), &args[1].get::<GcalCalendar>().unwrap());
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manager_new() {
        crate::testing::init();

        let manager = GcalManager::new();

        assert_eq!(manager.calendars_model().n_items(), 0);
        assert!(manager.calendars().is_empty());
        assert!(manager.default_calendar().is_none());
        assert!(!manager.synchronizing());
        assert!(!manager.property::<bool>("synchronizing"));
    }
}

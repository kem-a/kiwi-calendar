// gcal-source-discoverer.c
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

use eds::prelude::*;
use gio::prelude::*;
use glib::translate::*;
use soup::prelude::*;

use crate::utils::utils::{gcal_util_create_soup_session, gcal_util_format_filename_for_display};

const G_LOG_DOMAIN: &str = "GcalSourceDiscoverer";

const ICAL_HEADER_STRING: &str = "BEGIN:VCALENDAR";

/// Not in the eds crate: `E_WEBDAV_DISCOVER_SUPPORTS_EVENTS` (e-webdav-discover.h).
const E_WEBDAV_DISCOVER_SUPPORTS_EVENTS: u32 = 1 << 1;

/// Not in the eds crate: `E_SOUP_SESSION_ERROR`.
fn e_soup_session_error() -> glib::Quark {
    unsafe extern "C" {
        fn e_soup_session_error_quark() -> glib::ffi::GQuark;
    }
    unsafe { from_glib(e_soup_session_error_quark()) }
}

/// The raw `GError` code, for domains without a Rust error enum.
fn error_code(error: &glib::Error) -> i32 {
    let ptr: *const glib::ffi::GError = error.to_glib_none().0;
    unsafe { (*ptr).code }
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

/// Errors of `gcal_discover_sources_from_uri`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, glib::ErrorDomain)]
#[error_domain(name = "GcalSourceDiscoverer")]
pub enum GcalSourceDiscovererError {
    /// The server rejected the credentials.
    Unauthorized,
}

struct DiscovererData {
    uri: String,
    username: Option<String>,
    password: Option<String>,
}

/*
 * Auxiliary methods
 */

fn create_source_for_uri(data: &DiscovererData) -> Option<eds::ESource> {
    let guri = glib::Uri::parse(&data.uri, http_uri_flags()).ok()?;

    let host = guri.host();

    // Create the new source and add the needed extensions
    let source = eds::ESource::new_scratch().ok()?;
    source.set_parent(Some("webcal-stub"));

    // Display name
    let path = guri.path();
    let basename: glib::GString = unsafe { from_glib_full(glib::ffi::g_path_get_basename(path.to_glib_none().0)) };
    let display_name = gcal_util_format_filename_for_display(&basename);
    source.set_display_name(&display_name);

    let ext = source.get_extension::<eds::ESourceCalendar>(eds::E_SOURCE_EXTENSION_CALENDAR);
    ext.set_backend_name(Some("webcal"));

    // Authentication
    let auth = source.get_extension::<eds::ESourceAuthentication>(eds::E_SOURCE_EXTENSION_AUTHENTICATION);
    auth.set_host(host.as_deref());

    // Webdav
    let webdav = source.get_extension::<eds::ESourceWebdav>(eds::E_SOURCE_EXTENSION_WEBDAV_BACKEND);
    webdav.set_uri(Some(&guri));

    // Security
    if guri.scheme() == "https" {
        let security = source.get_extension::<eds::ESourceSecurity>(eds::E_SOURCE_EXTENSION_SECURITY);
        security.set_secure(true);
    }

    Some(source)
}

fn create_discovered_source(
    source: &eds::ESource,
    user_addresses: &[String],
    discovered_source: &eds::DiscoveredSource,
) -> Option<eds::ESource> {
    let resource_path = discovered_source
        .href
        .as_deref()
        .and_then(|href| glib::Uri::parse(href, http_uri_flags()).ok())
        .map(|guri| guri.path());

    let new_source = eds::ESource::new_scratch().ok()?;
    new_source.set_parent(Some("local"));

    let ext = new_source.get_extension::<eds::ESourceCalendar>(eds::E_SOURCE_EXTENSION_CALENDAR);
    ext.set_backend_name(Some("local"));

    // Copy Authentication data
    if source.has_extension(eds::E_SOURCE_EXTENSION_AUTHENTICATION) {
        let parent_auth = source.get_extension::<eds::ESourceAuthentication>(eds::E_SOURCE_EXTENSION_AUTHENTICATION);
        let new_auth = new_source.get_extension::<eds::ESourceAuthentication>(eds::E_SOURCE_EXTENSION_AUTHENTICATION);

        new_auth.set_host(parent_auth.get_host().as_deref());
        new_auth.set_method(parent_auth.get_method().as_deref());
        new_auth.set_port(parent_auth.get_port());
        new_auth.set_user(parent_auth.get_user().as_deref());
        if let Some(proxy_uid) = parent_auth.get_proxy_uid() {
            new_auth.set_proxy_uid(&proxy_uid);
        }
    }

    // Copy Webdav data
    if source.has_extension(eds::E_SOURCE_EXTENSION_WEBDAV_BACKEND) {
        let parent_webdav = source.get_extension::<eds::ESourceWebdav>(eds::E_SOURCE_EXTENSION_WEBDAV_BACKEND);
        let new_webdav = new_source.get_extension::<eds::ESourceWebdav>(eds::E_SOURCE_EXTENSION_WEBDAV_BACKEND);

        new_webdav.set_display_name(parent_webdav.get_display_name().as_deref());
        new_webdav.set_resource_path(parent_webdav.get_resource_path().as_deref());
        new_webdav.set_resource_query(parent_webdav.get_resource_query().as_deref());
        new_webdav.set_email_address(parent_webdav.get_email_address().as_deref());
        new_webdav.set_ssl_trust(parent_webdav.get_ssl_trust().as_deref());

        new_source.set_parent(Some("caldav-stub"));
        ext.set_backend_name(Some("caldav"));
    }

    // Security
    if source.has_extension(eds::E_SOURCE_EXTENSION_SECURITY) {
        let parent_security = source.get_extension::<eds::ESourceSecurity>(eds::E_SOURCE_EXTENSION_SECURITY);
        let new_security = new_source.get_extension::<eds::ESourceSecurity>(eds::E_SOURCE_EXTENSION_SECURITY);

        new_security.set_method(parent_security.get_method().as_deref());
    }

    // build up the new source
    if let Some(display_name) = discovered_source.display_name.as_deref() {
        new_source.set_display_name(display_name);
    }

    let webdav = new_source.get_extension::<eds::ESourceWebdav>(eds::E_SOURCE_EXTENSION_WEBDAV_BACKEND);
    webdav.set_resource_path(resource_path.as_deref());
    webdav.set_display_name(discovered_source.display_name.as_deref());

    if let Some(address) = user_addresses.first() {
        webdav.set_email_address(Some(address));
    }

    // Set up the color
    let selectable = new_source.get_extension::<eds::ESourceCalendar>(eds::E_SOURCE_EXTENSION_CALENDAR);
    selectable.set_color(discovered_source.color.as_deref());

    Some(new_source)
}

fn is_authentication_error(code: u32) -> bool {
    // Only HTTP 401 and 407 errors are actual prompts for credentials. 403, 405, etc. are not.
    code == soup::ffi::SOUP_STATUS_UNAUTHORIZED as u32 || code == soup::ffi::SOUP_STATUS_PROXY_UNAUTHORIZED as u32
}

fn create_and_validate_uri(uri: &str) -> Result<glib::Uri, glib::Error> {
    let guri = glib::Uri::parse(uri, http_uri_flags())?;

    if guri.host().is_none_or(|host| host.is_empty()) {
        return Err(glib::Error::new(glib::UriError::Failed, "Invalid URI"));
    }

    Ok(guri)
}

/*
 * Discoverers. `Ok(None)` is the C NULL return without an error.
 */

type DiscoverResult = Result<Option<Vec<eds::ESource>>, glib::Error>;

fn discover_file_in_thread(data: &DiscovererData, cancellable: &gio::Cancellable) -> DiscoverResult {
    let mut guri = create_and_validate_uri(&data.uri)?;

    if guri.scheme() == "webcal" {
        eds::e_util_change_uri_component(&mut guri, eds::SOUP_URI_SCHEME, Some("https"));
    }

    let session = gcal_util_create_soup_session();

    let message = soup::Message::from_uri("GET", &guri);
    let username = data.username.clone();
    let password = data.password.clone();
    message.connect_authenticate(move |_, auth, _| {
        if let (Some(username), Some(password)) = (&username, &password) {
            auth.authenticate(username, password);
        }
        true
    });

    let input_stream = session.send(&message, Some(cancellable))?;

    // 2 to cover CRLF or LF, only the former is RFC compliant
    let mut header = [0u8; ICAL_HEADER_STRING.len() + 2];
    let header_read_len = match input_stream.read_all(&mut header[..], Some(cancellable)) {
        Ok((read, _)) => read,
        Err(_) => 0,
    };

    // "^BEGIN:VCALENDAR\r?\n"
    let is_calendar_header = header_read_len == header.len()
        && header.starts_with(ICAL_HEADER_STRING.as_bytes())
        && (header[ICAL_HEADER_STRING.len()..].starts_with(b"\r\n") || header[ICAL_HEADER_STRING.len()] == b'\n');

    let close_error = input_stream.close(Some(cancellable)).err();

    let content_type = message.response_headers().and_then(|headers| headers.content_type()).map(|(content_type, _)| content_type);
    let is_calendar_content_type = content_type.as_deref().is_some_and(|c| c.contains("text/calendar"));

    if is_authentication_error(message.status().into_glib() as u32) {
        // In C a close error already set wins over this one.
        return Err(close_error.unwrap_or_else(|| {
            glib::Error::new(GcalSourceDiscovererError::Unauthorized, &message.reason_phrase().unwrap_or_default())
        }));
    }

    if is_calendar_header || is_calendar_content_type {
        return Ok(Some(create_source_for_uri(data).into_iter().collect()));
    }

    match close_error {
        Some(error) => Err(error),
        None => Ok(None),
    }
}

fn discover_webdav_in_thread(data: &DiscovererData, cancellable: &gio::Cancellable) -> DiscoverResult {
    create_and_validate_uri(&data.uri)?;

    let credentials = eds::ENamedParameters::new();
    credentials.set(eds::E_SOURCE_CREDENTIAL_USERNAME, data.username.as_deref());
    credentials.set(eds::E_SOURCE_CREDENTIAL_PASSWORD, data.password.as_deref());

    let Some(source) = create_source_for_uri(data) else {
        return Ok(None);
    };

    let result = eds::e_webdav_discover_sources_sync(
        &source,
        Some(&data.uri),
        E_WEBDAV_DISCOVER_SUPPORTS_EVENTS,
        Some(&credentials),
        Some(cancellable),
    );

    let discovered = match result {
        Ok(discovered) => discovered,
        Err(eds::DiscoverError { error, .. }) => {
            let code = error_code(&error);

            glib::g_debug!(
                G_LOG_DOMAIN,
                "Encountered an error in {} (from {}), code {}: '{}'\n",
                "discover_webdav_in_thread",
                error.domain().as_str(),
                code,
                error.message()
            );

            if error.domain() == e_soup_session_error() && is_authentication_error(code as u32) {
                let phrase = soup::Status::phrase(code as u32).unwrap_or_default();
                return Err(glib::Error::new(GcalSourceDiscovererError::Unauthorized, &phrase));
            }

            return Err(error);
        }
    };

    let sources = discovered
        .sources
        .iter()
        .filter_map(|discovered_source| create_discovered_source(&source, &discovered.calendar_user_addresses, discovered_source))
        .collect();

    Ok(Some(sources))
}

type DiscoverFunc = fn(&DiscovererData, &gio::Cancellable) -> DiscoverResult;

fn discover_sources_in_thread(
    data: &DiscovererData,
    cancellable: &gio::Cancellable,
    discover_funcs: &[DiscoverFunc],
) -> Result<Vec<eds::ESource>, glib::Error> {
    let mut error = None;

    for discover in discover_funcs {
        match discover(data, cancellable) {
            Ok(Some(sources)) => return Ok(sources),
            Ok(None) => {}
            Err(local_error) => error = Some(local_error),
        }
    }

    Err(error.unwrap_or_else(|| glib::Error::new(gio::IOErrorEnum::Failed, "Unknown error")))
}

/// Cancels the worker thread's operations when the future is dropped.
struct CancelOnDrop(gio::Cancellable);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// `gcal_discover_sources_from_uri` + `_finish`: the calendar sources found at `uri`.
/// Runs in a worker thread; cancel by dropping the future.
pub async fn gcal_discover_sources_from_uri(
    uri: &str,
    username: Option<&str>,
    password: Option<&str>,
) -> Result<Vec<eds::ESource>, glib::Error> {
    let data = DiscovererData {
        uri: uri.to_owned(),
        username: username.map(str::to_owned),
        password: password.map(str::to_owned),
    };

    let cancellable = gio::Cancellable::new();
    let _cancel_on_drop = CancelOnDrop(cancellable.clone());

    let handle = gio::spawn_blocking(move || {
        discover_sources_in_thread(&data, &cancellable, &[discover_file_in_thread, discover_webdav_in_thread])
            .map(eds::Handoff::new)
    });

    match handle.await {
        Ok(result) => result.map(eds::Handoff::into_inner),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_sources_and_no_error_is_a_failure() {
        let data = DiscovererData { uri: "https://example.com/calendar".to_owned(), username: None, password: None };
        let nothing: DiscoverFunc = |_, _| Ok(None);

        let error = discover_sources_in_thread(&data, &gio::Cancellable::new(), &[nothing, nothing]).expect_err("no sources");
        assert!(error.matches(gio::IOErrorEnum::Failed), "{error:?}");
        assert_eq!(error.message(), "Unknown error");
    }
}

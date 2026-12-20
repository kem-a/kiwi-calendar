// test-discoverer.c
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

mod common;

use common::simple_server::GcalSimpleServer;
use kiwi_calendar::utils::source_discoverer::{GcalSourceDiscovererError, gcal_discover_sources_from_uri};

fn init() {
    static TZ: std::sync::Once = std::sync::Once::new();
    TZ.call_once(|| {
        // SAFETY: runs once, before any other thread of this test binary is started.
        unsafe { std::env::set_var("TZ", "UTC") };
    });

    kiwi_calendar::testing::init();
}

fn init_server() -> GcalSimpleServer {
    let mut server = GcalSimpleServer::new();
    server.start();
    server
}

fn discover(uri: &str, username: Option<&str>, password: Option<&str>) -> Result<Vec<eds::ESource>, glib::Error> {
    glib::MainContext::default().block_on(gcal_discover_sources_from_uri(uri, username, password))
}

fn server_uri_string(server: &GcalSimpleServer, path: &str) -> String {
    let mut uri = server.uri();
    eds::e_util_change_uri_component(&mut uri, eds::SOUP_URI_PATH, Some(path));
    uri.to_string_partial(glib::UriHideFlags::PASSWORD).into()
}

/*********************************************************************************************************************/

/// https://gitlab.gnome.org/GNOME/gnome-calendar/-/issues/1274
#[test]
fn discoverer_file() {
    init();

    let paths = [
        // content-type: text-calendar - CRLF line break - ICS header check result ignored
        "/public/crlf-calendar",
        // content-type: text-calendar - LF line break - ICS header check result ignored
        "/public/lf-calendar",
        // content-type: application/octet-stream - CRLF line break - ICS header check result used
        "/public/crlf-calendar-stream",
        // content-type: application/octet-stream - LF line break - ICS header check result used
        "/public/lf-calendar-stream",
    ];

    let server = init_server();

    for path in paths {
        let uri_str = server_uri_string(&server, path);

        let sources = discover(&uri_str, None, None);
        let sources = sources.unwrap_or_else(|error| panic!("{path}: {error}"));
        assert_eq!(sources.len(), 1, "{path}");
    }
}

/*********************************************************************************************************************/

/// https://gitlab.gnome.org/GNOME/gnome-calendar/-/issues/794
#[test]
fn discoverer_invalid_https_only() {
    init();

    let error = discover("https://", None, None).expect_err("no sources");
    assert!(error.matches(glib::UriError::Failed), "{error:?}");
}

/*********************************************************************************************************************/

#[test]
#[ignore = "disabled in C (#if 0)"]
fn discoverer_webdav_unauthorized() {
    init();

    let server = init_server();
    let uri_str = server_uri_string(&server, "/secret-area/lf-calendar");

    let error = discover(&uri_str, None, None).expect_err("unauthorized");
    assert!(error.matches(GcalSourceDiscovererError::Unauthorized), "{error:?}");
}

/*********************************************************************************************************************/

#[test]
#[ignore = "disabled in C (#if 0): needs a CalDAV server in GcalSimpleServer"]
fn discoverer_webdav_auth() {
    init();

    let server = init_server();
    let uri_str = server_uri_string(&server, "/secret-area/dav");

    let sources = discover(&uri_str, Some("feaneron"), Some("idonotmaintainanything"));
    assert!(sources.is_ok(), "{:?}", sources.err());
}

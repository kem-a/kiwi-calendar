// test-server.c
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
use kiwi_calendar::utils::utils::gcal_util_create_soup_session;
use soup::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

fn init_server() -> GcalSimpleServer {
    let mut server = GcalSimpleServer::new();
    server.start();
    server
}

fn server_uri(server: &GcalSimpleServer, path: Option<&str>) -> glib::Uri {
    let mut uri = server.uri();
    if let Some(path) = path {
        eds::e_util_change_uri_component(&mut uri, eds::SOUP_URI_PATH, Some(path));
    }
    uri
}

/// C `fail_authenticate_cb` stops the server and asserts; a panic inside a signal handler
/// aborts the test binary, so the handler records the call and the test asserts afterwards.
fn connect_fail_authenticate(message: &soup::Message) -> Rc<Cell<bool>> {
    let called = Rc::new(Cell::new(false));
    let flag = called.clone();
    message.connect_authenticate(move |_, _, _| {
        flag.set(true);
        false
    });
    called
}

fn authenticate_cb(_message: &soup::Message, auth: &soup::Auth, _retrying: bool) -> bool {
    glib::g_debug!("test-server", "Authenticating...");

    auth.authenticate("unicorn", "iamnotahorse");

    true
}

fn wrong_authenticate_cb(_message: &soup::Message, auth: &soup::Auth, retrying: bool) -> bool {
    glib::g_debug!("test-server", "Authenticating with wrong username...");

    if retrying {
        return false;
    }

    auth.authenticate("thyartismurder", "popmusic");

    true
}

fn request_no_auth(path: Option<&str>) {
    kiwi_calendar::testing::init();

    let server = init_server();
    let uri = server_uri(&server, path);

    let session = gcal_util_create_soup_session();

    let message = soup::Message::from_uri("GET", &uri);
    let authenticate_called = connect_fail_authenticate(&message);
    let input_stream = session.send(&message, gio::Cancellable::NONE);
    assert!(input_stream.is_ok(), "{:?}", input_stream.err());
    assert!(!authenticate_called.get(), "authenticate must not be requested");
}

fn request_auth(path: &str) {
    kiwi_calendar::testing::init();

    let server = init_server();
    let uri = server_uri(&server, Some(path));

    let session = gcal_util_create_soup_session();

    let message = soup::Message::from_uri("GET", &uri);
    message.connect_authenticate(authenticate_cb);
    let input_stream = session.send(&message, gio::Cancellable::NONE);
    assert!(input_stream.is_ok(), "{:?}", input_stream.err());
}

/*********************************************************************************************************************/

#[test]
fn server_init() {
    kiwi_calendar::testing::init();

    let mut server = GcalSimpleServer::new();
    server.start();
}

/*********************************************************************************************************************/

#[test]
fn server_request_no_auth_empty() {
    request_no_auth(None);
}

/*********************************************************************************************************************/

#[test]
fn server_request_no_auth_ics() {
    request_no_auth(Some("/public/calendar.ics"));
}

/*********************************************************************************************************************/

#[test]
fn server_request_no_auth_calendar() {
    request_no_auth(Some("/public/lf-calendar"));
}

/*********************************************************************************************************************/

#[test]
fn server_request_auth_empty() {
    request_auth("/secret-area");
}

/*********************************************************************************************************************/

#[test]
fn server_request_auth_calendar() {
    request_auth("/secret-area/lf-calendar");
}

/*********************************************************************************************************************/

#[test]
fn server_request_auth_ics() {
    request_auth("/secret-area/calendar.ics");
}

/*********************************************************************************************************************/

#[test]
fn server_request_auth_wrong() {
    kiwi_calendar::testing::init();

    let server = init_server();
    let uri = server_uri(&server, Some("/secret-area"));

    let session = gcal_util_create_soup_session();

    let message = soup::Message::from_uri("GET", &uri);
    message.connect_authenticate(wrong_authenticate_cb);

    let input_stream = session.send(&message, gio::Cancellable::NONE);
    assert!(input_stream.is_ok(), "{:?}", input_stream.err());
    assert_eq!(message.status(), soup::Status::Unauthorized);
}

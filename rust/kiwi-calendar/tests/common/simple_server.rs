// gcal-simple-server.c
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

//! HTTP server on localhost for tests, running in its own thread and main context.
//! Stopped when dropped (C finalize).

#![allow(dead_code)]

use soup::prelude::*;
use std::sync::mpsc;
use std::thread::JoinHandle;

const G_LOG_DOMAIN: &str = "GcalSimpleServer";

pub const GCAL_TEST_SERVER_EMPTY_CRLF_CALENDAR: &str = "BEGIN:VCALENDAR\r\nEND:VCALENDAR";
pub const GCAL_TEST_SERVER_EMPTY_LF_CALENDAR: &str = "BEGIN:VCALENDAR\nEND:VCALENDAR";

#[derive(Default)]
pub struct GcalSimpleServer {
    // Only valid while running
    thread: Option<JoinHandle<()>>,
    thread_mainloop: Option<glib::MainLoop>,
    uri: Option<glib::Uri>,
}

/*
 * Auxiliary methods
 */

fn process_get(message: &soup::ServerMessage, prefix: &str, path: &str) {
    let crlf_calendar_path = format!("{prefix}/crlf-calendar");
    let crlf_calendar_stream_path = format!("{prefix}/crlf-calendar-stream");
    let lf_calendar_path = format!("{prefix}/lf-calendar");
    let lf_calendar_stream_path = format!("{prefix}/lf-calendar-stream");
    let calendar_file = format!("{prefix}/calendar.ics");

    if path == crlf_calendar_path {
        glib::g_debug!(G_LOG_DOMAIN, "Serving empty CRLF calendar as text/calendar");
        message.set_response(Some("text/calendar"), soup::MemoryUse::Copy, GCAL_TEST_SERVER_EMPTY_CRLF_CALENDAR.as_bytes());
    }

    if path == crlf_calendar_stream_path {
        glib::g_debug!(G_LOG_DOMAIN, "Serving empty CRLF calendar as application/octet-stream");
        message.set_response(
            Some("application/octet-stream"),
            soup::MemoryUse::Copy,
            GCAL_TEST_SERVER_EMPTY_CRLF_CALENDAR.as_bytes(),
        );
    }

    if path == lf_calendar_path {
        glib::g_debug!(G_LOG_DOMAIN, "Serving empty LF calendar as text/calendar");
        message.set_response(Some("text/calendar"), soup::MemoryUse::Copy, GCAL_TEST_SERVER_EMPTY_LF_CALENDAR.as_bytes());
    }

    if path == lf_calendar_stream_path {
        glib::g_debug!(G_LOG_DOMAIN, "Serving empty LF calendar as application/octet-stream");
        message.set_response(
            Some("application/octet-stream"),
            soup::MemoryUse::Copy,
            GCAL_TEST_SERVER_EMPTY_LF_CALENDAR.as_bytes(),
        );
    }

    if path == calendar_file {
        glib::g_debug!(G_LOG_DOMAIN, "Serving calendar.ics");

        // As in C, the request path is mapped as a file path.
        let Ok(contents) = std::fs::read(path) else {
            message.set_status(soup::ffi::SOUP_STATUS_INTERNAL_SERVER_ERROR as u32, None);
            return;
        };

        if let Some(body) = message.response_body() {
            body.append_bytes(&glib::Bytes::from_owned(contents));
        }
    }
}

fn process_caldav(_message: &soup::ServerMessage, _path: &str) {
    glib::g_debug!(G_LOG_DOMAIN, "Processing CalDAV request");
}

/*
 * Callbacks
 */

fn no_auth_handler_cb(message: &soup::ServerMessage, path: &str) {
    glib::g_debug!(G_LOG_DOMAIN, "No authentication needed");

    match message.method().as_deref() {
        Some("GET") => process_get(message, "/public", path),
        Some("PROPFIND") => process_caldav(message, path),
        _ => message.set_status(soup::ffi::SOUP_STATUS_NOT_IMPLEMENTED as u32, None),
    }
}

fn auth_handler_cb(message: &soup::ServerMessage, path: &str) {
    glib::g_debug!(G_LOG_DOMAIN, "Needs authentication");

    match message.method().as_deref() {
        Some("GET") => process_get(message, "/secret-area", path),
        Some("PROPFIND") => process_caldav(message, path),
        _ => message.set_status(soup::ffi::SOUP_STATUS_NOT_IMPLEMENTED as u32, None),
    }
}

fn authorize_cb(username: &str, password: &str) -> bool {
    const VALID_CREDENTIALS: [(&str, &str); 3] =
        [("unicorn", "iamnotahorse"), ("feaneron", "idonotmaintainanything"), ("purism", "FINISHTHEPHONE!")];

    glib::g_debug!(G_LOG_DOMAIN, "Authorizing username: '{}', password: '{}'", username, password);

    VALID_CREDENTIALS.iter().any(|&(valid_username, valid_password)| valid_username == username && valid_password == password)
}

fn run_server_in_thread(started: mpsc::Sender<Option<(glib::Uri, glib::MainLoop)>>) {
    let context = glib::MainContext::new();

    context
        .with_thread_default(|| {
            let mainloop = glib::MainLoop::new(Some(&context), false);

            let server = soup::Server::builder().server_header("gcal-simple-server").build();

            // Anything under /secret-area and /private requires authentication
            let domain = soup::AuthDomainBasic::builder().realm("GcalSimpleServer").build();
            domain.set_auth_callback(|_, _, username, password| authorize_cb(username, password));
            domain.add_path("/secret-area");
            server.add_auth_domain(&domain);

            if let Err(error) = server.listen_local(0, soup::ServerListenOptions::IPV4_ONLY) {
                glib::g_critical!(G_LOG_DOMAIN, "Error starting up server: {}", error.message());
                let _ = started.send(None);
                return;
            }

            server.add_handler(None, |_, message, path, _| no_auth_handler_cb(message, path));
            server.add_handler(Some("/public"), |_, message, path, _| no_auth_handler_cb(message, path));
            server.add_handler(Some("/secret-area"), |_, message, path, _| auth_handler_cb(message, path));

            let uris = server.uris();
            assert_eq!(uris.len(), 1);

            let uri = uris[0].clone();

            glib::g_debug!(G_LOG_DOMAIN, "Listening on {}", uri.to_string_partial(glib::UriHideFlags::PASSWORD));

            let _ = started.send(Some((uri, mainloop.clone())));

            mainloop.run();

            glib::g_debug!(G_LOG_DOMAIN, "Stopping");

            ServerExt::disconnect(&server);
        })
        .expect("server thread owns its main context");
}

impl GcalSimpleServer {
    pub fn new() -> GcalSimpleServer {
        GcalSimpleServer::default()
    }

    pub fn start(&mut self) {
        if self.thread.is_some() {
            glib::g_warning!(G_LOG_DOMAIN, "Server already started");
            return;
        }

        let (started, running) = mpsc::channel();

        let thread = std::thread::Builder::new()
            .name("gcal_simple_server_thread".into())
            .spawn(move || run_server_in_thread(started))
            .expect("spawn server thread");

        let (uri, mainloop) = running.recv().ok().flatten().expect("server started");

        self.thread = Some(thread);
        self.thread_mainloop = Some(mainloop);
        self.uri = Some(uri);
    }

    pub fn stop(&mut self) {
        let Some(thread) = self.thread.take() else {
            glib::g_warning!(G_LOG_DOMAIN, "Server not running");
            return;
        };

        let mainloop = self.thread_mainloop.take().expect("main loop of the running server");
        let context = mainloop.context();

        let source = glib::idle_source_new(None, glib::Priority::DEFAULT, move || {
            mainloop.quit();
            glib::ControlFlow::Break
        });
        source.attach(Some(&context));

        thread.join().expect("server thread");
    }

    pub fn uri(&self) -> glib::Uri {
        assert!(self.thread.is_some(), "server not running");

        self.uri.clone().expect("uri of the running server")
    }
}

impl Drop for GcalSimpleServer {
    fn drop(&mut self) {
        if self.thread.is_some() {
            self.stop();
        }
    }
}

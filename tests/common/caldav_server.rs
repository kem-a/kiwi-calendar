// SPDX-License-Identifier: GPL-3.0-or-later

//! A CalDAV server on localhost with one calendar, running in its own thread. It keeps the saved
//! events and records every PUT and DELETE.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

use soup::prelude::*;

#[derive(Clone, Debug)]
pub struct Put {
    pub name: String,
    pub if_match: Option<String>,
    pub body: String,
    pub status: u32,
}

#[derive(Default)]
struct State {
    /// The version and iCalendar text of each event, by name.
    events: BTreeMap<String, (u32, String)>,
    /// Counts the changes, as the calendar's ctag and the events' versions.
    changes: u32,
    puts: Vec<Put>,
    deletes: Vec<String>,
    log: Vec<String>,
}

pub struct CaldavServer {
    state: Arc<Mutex<State>>,
    uri: glib::Uri,
    mainloop: glib::MainLoop,
    thread: Option<JoinHandle<()>>,
}

fn wrap(events: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Kiwi Calendar//Test//EN\r\n{events}END:VCALENDAR\r\n")
}

fn multistatus(responses: &[(String, String)]) -> String {
    let responses: String = responses
        .iter()
        .map(|(href, properties)| {
            format!(
                "<D:response><D:href>{href}</D:href><D:propstat><D:prop>{properties}</D:prop>\
                 <D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
            )
        })
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><D:multistatus xmlns:D=\"DAV:\" \
         xmlns:C=\"urn:ietf:params:xml:ns:caldav\" xmlns:CS=\"http://calendarserver.org/ns/\">{responses}</D:multistatus>"
    )
}

fn handle(state: &mut State, message: &soup::ServerMessage, path: &str) {
    let method = message.method().unwrap_or_default();
    let body = message.request_body().and_then(|body| body.flatten()).unwrap_or_else(|| glib::Bytes::from_static(b""));
    let body = String::from_utf8_lossy(&body).into_owned();
    let response_headers = message.response_headers().expect("response headers");
    let name = path.strip_prefix("/calendar/").unwrap_or_default().trim_end_matches(".ics").to_owned();
    state.log.push(format!("{method} {path}"));

    let href = |name: &str| format!("/calendar/{name}.ics");
    let xml = |responses: &[(String, String)]| {
        message.set_status(207, None);
        message.set_response(Some("application/xml; charset=utf-8"), soup::MemoryUse::Copy, multistatus(responses).as_bytes());
    };

    match method.as_str() {
        "OPTIONS" => {
            response_headers.append("DAV", "1, 3, access-control, calendar-access, calendar-schedule, calendar-auto-schedule");
            response_headers.append("Allow", "OPTIONS, GET, PUT, DELETE, PROPFIND, REPORT");
            message.set_status(200, None);
        }
        "PROPFIND" => xml(&[(
            "/calendar/".into(),
            format!(
                "<D:current-user-privilege-set><D:privilege><D:write/></D:privilege></D:current-user-privilege-set>\
                 <CS:getctag>{}</CS:getctag>",
                state.changes
            ),
        )]),
        "REPORT" => {
            let with_data = body.contains("calendar-multiget");
            let responses: Vec<(String, String)> = state
                .events
                .iter()
                .filter(|(name, _)| !with_data || body.contains(&href(name)))
                .map(|(name, (version, text))| {
                    let data = if with_data { format!("<C:calendar-data>{text}</C:calendar-data>") } else { String::new() };
                    (href(name), format!("<D:getetag>\"{version}\"</D:getetag>{data}"))
                })
                .collect();
            xml(&responses);
        }
        "GET" => match state.events.get(&name) {
            Some((version, text)) => {
                response_headers.append("ETag", &format!("\"{version}\""));
                message.set_status(200, None);
                message.set_response(Some("text/calendar"), soup::MemoryUse::Copy, text.as_bytes());
            }
            None => message.set_status(404, None),
        },
        "PUT" => {
            let if_match = message.request_headers().and_then(|headers| headers.one("If-Match")).map(String::from);
            let current = state.events.get(&name).map(|(version, _)| format!("\"{version}\""));
            let status = if if_match.is_some() && if_match != current { 412 } else { 204 };

            // As a scheduling server, no ETag: it may store something else than it was sent
            if status == 204 {
                state.changes += 1;
                state.events.insert(name.clone(), (state.changes, body.clone()));
            }
            message.set_status(status, None);
            state.puts.push(Put { name, if_match, body, status });
        }
        "DELETE" => {
            let found = state.events.remove(&name).is_some();
            if found {
                state.changes += 1;
                state.deletes.push(name);
            }
            message.set_status(if found { 204 } else { 404 }, None);
        }
        _ => message.set_status(501, None),
    }
}

impl CaldavServer {
    /// Serves a calendar with `events`: names and VEVENTs, all of version 1.
    pub fn start(events: &[(&str, String)]) -> CaldavServer {
        let events = events.iter().map(|(name, text)| ((*name).to_owned(), (1, wrap(text)))).collect();
        let state = Arc::new(Mutex::new(State { events, changes: 1, ..Default::default() }));

        let (started, running) = mpsc::channel();
        let thread_state = state.clone();
        let thread = std::thread::spawn(move || {
            let context = glib::MainContext::new();
            context
                .with_thread_default(|| {
                    let mainloop = glib::MainLoop::new(Some(&context), false);
                    let server = soup::Server::builder().build();
                    server.add_handler(None, move |_, message, path, _| {
                        handle(&mut thread_state.lock().unwrap(), message, path);
                    });
                    server.listen_local(0, soup::ServerListenOptions::IPV4_ONLY).expect("a free port");
                    let port = server.uris()[0].port();
                    started.send((port, mainloop.clone())).unwrap();
                    mainloop.run();
                    ServerExt::disconnect(&server);
                })
                .expect("the thread owns its main context");
        });

        let (port, mainloop) = running.recv().expect("the server started");
        let uri = glib::Uri::parse(&format!("http://127.0.0.1:{port}/calendar/"), glib::UriFlags::NONE).unwrap();
        CaldavServer { state, uri, mainloop, thread: Some(thread) }
    }

    /// The address of the calendar.
    pub fn uri(&self) -> glib::Uri {
        self.uri.clone()
    }

    /// Saves `events` (VEVENTs) as `name`, as another client or the organizer's server would.
    pub fn set(&self, name: &str, events: &str) {
        let mut state = self.state.lock().unwrap();
        state.changes += 1;
        let version = state.changes;
        state.events.insert(name.to_owned(), (version, wrap(events)));
    }

    /// The current iCalendar text of `name`.
    pub fn get(&self, name: &str) -> String {
        self.state.lock().unwrap().events[name].1.clone()
    }

    pub fn puts(&self) -> Vec<Put> {
        self.state.lock().unwrap().puts.clone()
    }

    /// The names of the deleted events.
    pub fn deletes(&self) -> Vec<String> {
        self.state.lock().unwrap().deletes.clone()
    }

    /// The requests so far, for messages.
    pub fn log(&self) -> String {
        self.state.lock().unwrap().log.join(", ")
    }
}

impl Drop for CaldavServer {
    fn drop(&mut self) {
        self.mainloop.quit();
        let _ = self.thread.take().expect("running").join();
    }
}

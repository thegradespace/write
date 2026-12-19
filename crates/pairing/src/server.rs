//! The listening loop and the answer to each request.

use std::collections::HashSet;
use std::io::{self, Read};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::http::{self, Head, Method, Response};
use crate::token::Secret;
use crate::{End, Event, Notify, Options, PadSetup, body, page};

/// How often the loop looks at the stop flag and the idle clock between connections.
const POLL: Duration = Duration::from_millis(40);
/// How long a connection may take to send its request.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// Connections served at once; more are closed unanswered.
const MAX_CONNECTIONS: usize = 8;
/// The session cookie's name.
const COOKIE: &str = "gsw";

/// What every connection of one pairing shares.
pub(crate) struct Shared {
    token: Secret,
    /// `http://address:port`, what the page's own requests send as their origin.
    origin: String,
    page: page::Page,
    allowed: HashSet<char>,
    refused: String,
    /// The session of the device that claimed the pairing.
    claim: Mutex<Option<Secret>>,
    last: Mutex<Instant>,
    active: AtomicUsize,
}

impl Shared {
    pub(crate) fn new(token: Secret, setup: &PadSetup, origin: String) -> Shared {
        Shared {
            token,
            origin,
            page: page::Page::new(setup),
            allowed: setup.groups.iter().flat_map(|(_, chars)| chars.iter().copied()).collect(),
            refused: setup.words.refused.clone(),
            claim: Mutex::new(None),
            last: Mutex::new(Instant::now()),
            active: AtomicUsize::new(0),
        }
    }

    /// The rest of `path` after `/<token>/`, if it starts with exactly the token.
    fn after_token<'a>(&self, path: &'a str) -> Option<&'a str> {
        let (given, rest) = path.strip_prefix('/')?.split_once('/')?;
        self.token.matches(given).then_some(rest)
    }

    fn touch(&self) {
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    fn idle_for(&self) -> Duration {
        self.last.lock().unwrap_or_else(PoisonError::into_inner).elapsed()
    }

    /// Whether `head` comes from the device that claimed the pairing.
    fn is_claimant(&self, head: &Head) -> bool {
        let claim = self.claim.lock().unwrap_or_else(PoisonError::into_inner);
        match (claim.as_ref(), head.cookie(COOKIE)) {
            (Some(session), Some(given)) => session.matches(given),
            _ => false,
        }
    }
}

/// What a connection's thread needs.
#[derive(Clone)]
struct Conn {
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    events: Sender<Event>,
    notify: Notify,
    deadline: Duration,
}

impl Conn {
    fn tell(&self, event: Event) -> bool {
        let sent = self.events.send(event).is_ok();
        (self.notify)();
        sent
    }
}

/// Starts the loop on its own thread. The listener is closed when the thread ends.
pub(crate) fn spawn(
    listener: TcpListener,
    shared: Shared,
    options: Options,
    stop: Arc<AtomicBool>,
    events: Sender<Event>,
    notify: Notify,
) -> io::Result<JoinHandle<()>> {
    let conn = Conn { shared: Arc::new(shared), stop, events, notify, deadline: options.request_deadline };
    thread::Builder::new().name("write-on-ipad".into()).spawn(move || {
        let end = serve(&listener, &conn, options);
        drop(listener);
        conn.tell(Event::Ended(end));
    })
}

fn serve(listener: &TcpListener, conn: &Conn, options: Options) -> End {
    loop {
        if conn.stop.load(Ordering::SeqCst) {
            return End::Stopped;
        }
        if conn.shared.idle_for() >= options.idle {
            return End::Idle;
        }
        match listener.accept() {
            Ok((stream, _)) => take(stream, conn),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
            Err(e) if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted) => {}
            Err(e) => return End::Failed(e.to_string()),
        }
    }
}

/// Serves a connection on a thread of its own, unless too many are open already.
fn take(stream: TcpStream, conn: &Conn) {
    if conn.shared.active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
        conn.shared.active.fetch_sub(1, Ordering::SeqCst);
        return;
    }
    let spawned = thread::Builder::new().name("write-on-ipad-request".into()).spawn({
        let conn = conn.clone();
        move || {
            let _ = answer(stream, &conn);
            conn.shared.active.fetch_sub(1, Ordering::SeqCst);
        }
    });
    if spawned.is_err() {
        conn.shared.active.fetch_sub(1, Ordering::SeqCst);
    }
}

fn answer(mut stream: TcpStream, conn: &Conn) -> io::Result<()> {
    // A connection accepted from a non-blocking listener may inherit non-blocking mode.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    stream.set_write_timeout(Some(READ_TIMEOUT))?;
    let mut reader = Deadline { stream: &stream, until: Instant::now() + conn.deadline };
    let response = match http::read_head(&mut reader) {
        Ok(Some((head, rest))) => route(&mut reader, &head, rest, conn),
        // Without a head there is no token: the same answer as a wrong one.
        _ => Response::not_found(),
    };
    response.write_to(&mut stream)?;
    close(stream);
    Ok(())
}

/// Closes after the response has gone: reads what the client is still sending first, briefly, so
/// an early refusal reaches it instead of a reset connection.
fn close(mut stream: TcpStream) {
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
    let mut sink = [0u8; 8192];
    let mut left = body::MAX_BODY_BYTES + http::MAX_HEAD;
    while left > 0 {
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => left = left.saturating_sub(n),
        }
    }
}

/// Reads from a connection until a fixed time, whatever the pace of its bytes.
struct Deadline<'a> {
    stream: &'a TcpStream,
    until: Instant,
}

impl Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the request took too long"));
        }
        self.stream.set_read_timeout(Some(left.min(READ_TIMEOUT)))?;
        let mut stream = self.stream;
        stream.read(buf)
    }
}

fn route(stream: &mut Deadline<'_>, head: &Head, rest: Vec<u8>, conn: &Conn) -> Response {
    let Some(after) = conn.shared.after_token(&head.path) else { return Response::not_found() };
    if conn.stop.load(Ordering::SeqCst) {
        return Response::not_found();
    }
    conn.shared.touch();
    match (head.method, after) {
        (Some(Method::Get), "") => page(head, conn),
        (Some(Method::Post), "char") => character(stream, head, rest, conn),
        _ => Response::not_found(),
    }
}

/// The page: to the first device, with the cookie that makes it the only one.
fn page(head: &Head, conn: &Conn) -> Response {
    let Ok(nonce) = Secret::new() else { return Response::text(503, "") };
    let page = |r: Response| {
        r.header("Content-Security-Policy", page::policy(nonce.as_str()))
            .header("Permissions-Policy", "camera=(), microphone=(), geolocation=()".into())
    };
    let html = || Response {
        status: 200,
        content_type: "text/html; charset=utf-8",
        body: conn.shared.page.render(nonce.as_str()).into_bytes(),
        headers: Vec::new(),
    };
    let mut claim = conn.shared.claim.lock().unwrap_or_else(PoisonError::into_inner);
    match claim.as_ref() {
        None => {
            let Ok(session) = Secret::new() else { return Response::text(503, "") };
            let cookie = format!("{COOKIE}={}; Path=/; HttpOnly; SameSite=Strict", session.as_str());
            *claim = Some(session);
            drop(claim);
            conn.tell(Event::Connected);
            page(html().header("Set-Cookie", cookie))
        }
        Some(session) if head.cookie(COOKIE).is_some_and(|given| session.matches(given)) => page(html()),
        Some(_) => Response::text(403, &conn.shared.refused),
    }
}

/// A character from the device that claimed the pairing.
fn character(stream: &mut Deadline<'_>, head: &Head, rest: Vec<u8>, conn: &Conn) -> Response {
    if !conn.shared.is_claimant(head) || head.origin.as_deref().is_some_and(|o| o != conn.shared.origin) {
        return Response::text(403, &conn.shared.refused);
    }
    if head.unsupported {
        return Response::json(400, r#"{"ok":false}"#);
    }
    if !head.content_type.as_deref().is_some_and(|t| t.starts_with("application/json")) {
        return Response::json(415, r#"{"ok":false}"#);
    }
    let Some(length) = head.content_length else { return Response::json(411, r#"{"ok":false}"#) };
    if length > body::MAX_BODY_BYTES {
        return Response::json(413, r#"{"ok":false}"#);
    }
    let Ok(bytes) = http::read_body(stream, rest, length) else { return Response::json(400, r#"{"ok":false}"#) };
    match body::parse(&bytes, &conn.shared.allowed) {
        Ok((ch, strokes)) => {
            // A character still being read when Stop was pressed must not reach the app after it.
            if conn.stop.load(Ordering::SeqCst) {
                return Response::not_found();
            }
            if conn.tell(Event::Character { ch, strokes }) { Response::json(200, r#"{"ok":true}"#) } else { Response::json(503, r#"{"ok":false}"#) }
        }
        Err(why) => Response::json(400, &serde_json::json!({"ok": false, "error": why}).to_string()),
    }
}

//! The server, driven by a scripted client over real loopback sockets.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::*;

fn setup() -> PadSetup {
    PadSetup {
        groups: vec![("Capitals".into(), ('A'..='Z').collect()), ("Lowercase".into(), ('a'..='z').collect())],
        guides: [0.22, 0.42, 0.71, 0.88],
        pen: 0.04,
        words: Words::default(),
    }
}

fn start_with(options: Options) -> (Pairing, Arc<AtomicUsize>) {
    let woken = Arc::new(AtomicUsize::new(0));
    let count = woken.clone();
    let notify: Notify = Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let pairing = Pairing::start_at(IpAddr::V4(Ipv4Addr::LOCALHOST), setup(), options, notify).expect("the pairing starts");
    (pairing, woken)
}

fn start() -> Pairing {
    start_with(Options::default()).0
}

/// The path part of the pairing's link: `/<token>/`.
fn base(p: &Pairing) -> String {
    let url = p.url();
    url[url.find("://").unwrap() + 3..].split_once('/').map(|(_, path)| format!("/{path}")).unwrap()
}

struct Reply {
    status: u16,
    head: String,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().filter_map(|l| l.split_once(": ")).find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_string())
    }

    /// The session cookie the server set, as a `Cookie` header value.
    fn cookie(&self) -> String {
        self.header("Set-Cookie").expect("a cookie is set").split(';').next().unwrap().to_string()
    }
}

/// Sends `raw` as it is and reads the whole answer.
fn send(addr: SocketAddr, raw: &[u8]) -> Reply {
    let mut s = TcpStream::connect(addr).expect("the port is open");
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(raw).unwrap();
    let _ = s.shutdown(Shutdown::Write);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    let text = String::from_utf8_lossy(&out).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    Reply { status, head: head.to_string(), body: body.to_string() }
}

fn get(p: &Pairing, path: &str, cookie: Option<&str>) -> Reply {
    let cookie = cookie.map(|c| format!("Cookie: {c}\r\n")).unwrap_or_default();
    send(p.address(), format!("GET {path} HTTP/1.1\r\nHost: {}\r\n{cookie}\r\n", p.address()).as_bytes())
}

fn post(p: &Pairing, path: &str, cookie: &str, body: &str) -> Reply {
    let raw = format!(
        "POST {path} HTTP/1.1\r\nHost: {}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        p.address(),
        body.len()
    );
    send(p.address(), raw.as_bytes())
}

/// Opens the page as the first device does and returns its cookie.
fn claim(p: &Pairing) -> String {
    let page = get(p, &base(p), None);
    assert_eq!(page.status, 200, "{}", page.head);
    page.cookie()
}

/// The events that arrive within a second.
fn events_until(p: &Pairing, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        seen.extend(p.events());
        if done(&seen) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    seen
}

fn characters(events: &[Event]) -> Vec<char> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Character { ch, .. } => Some(*ch),
            _ => None,
        })
        .collect()
}

fn port_closed(addr: SocketAddr) -> bool {
    TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_err()
}

#[test]
fn the_link_carries_a_long_token_and_the_debug_output_does_not() {
    let p = start();
    let token = base(&p).trim_matches('/').to_string();
    assert_eq!(token.len(), 32, "128 bits as hexadecimal");
    assert!(p.url().starts_with("http://127.0.0.1:"));
    assert!(!format!("{p:?}").contains(&token), "the token never shows in debug output");
    let other = start();
    assert_ne!(base(&other), base(&p), "each pairing has a fresh token");
    let qr = p.qr().expect("the link fits a QR code");
    assert!(qr.width >= 21 && qr.dark.len() == qr.width * qr.width);
    assert!(qr.is_dark(0, 0), "a finder pattern sits in the corner");
}

#[test]
fn without_the_exact_token_everything_is_not_found() {
    let p = start();
    let token = base(&p).trim_matches('/').to_string();
    let mut wrong = token.clone().into_bytes();
    wrong[31] = if wrong[31] == b'0' { b'1' } else { b'0' };
    let wrong = String::from_utf8(wrong).unwrap();
    for path in
        ["/".to_string(), "/favicon.ico".into(), format!("/{wrong}/"), format!("/{}/", &token[..31]), format!("/{token}x/"), format!("/{token}")]
    {
        let r = get(&p, &path, None);
        assert_eq!(r.status, 404, "{path}");
        assert_eq!(r.body, "Not found", "{path}: nothing else");
        assert!(r.header("Set-Cookie").is_none(), "{path}");
    }
    let r = post(&p, &format!("/{wrong}/char"), "gsw=x", r#"{"ch":"A","strokes":[[[0.5,0.5]]]}"#);
    assert_eq!(r.status, 404);
    assert_eq!(send(p.address(), b"garbage\r\n\r\n").status, 404, "a malformed request");
    assert_eq!(send(p.address(), format!("HEAD /{token}/ HTTP/1.1\r\n\r\n").as_bytes()).status, 404, "another method");
    assert_eq!(get(&p, &format!("/{token}/other"), None).status, 404, "another path under the token");
    assert!(p.events().is_empty(), "nobody connected");
}

#[test]
fn the_first_device_claims_the_pairing_and_a_second_is_refused() {
    let (p, woken) = start_with(Options::default());
    let first = get(&p, &base(&p), None);
    assert_eq!(first.status, 200);
    assert!(first.header("Content-Type").unwrap().starts_with("text/html"));
    let policy = first.header("Content-Security-Policy").unwrap();
    assert!(policy.contains("default-src 'none'") && policy.contains("connect-src 'self'"), "{policy}");
    assert_eq!(first.header("Referrer-Policy").as_deref(), Some("no-referrer"));
    assert!(!first.body.contains("http://") && !first.body.contains("https://"), "the page loads nothing from elsewhere");
    let cookie = first.cookie();
    assert!(first.header("Set-Cookie").unwrap().contains("HttpOnly"));
    assert_eq!(events_until(&p, |e| !e.is_empty()), vec![Event::Connected]);
    assert!(woken.load(Ordering::SeqCst) >= 1, "the window is told");

    let second = get(&p, &base(&p), None);
    assert_eq!(second.status, 403);
    assert!(second.body.contains("already in use"), "a plain message: {}", second.body);
    assert!(second.header("Set-Cookie").is_none());
    assert_eq!(get(&p, &base(&p), Some("gsw=0123456789abcdef0123456789abcdef")).status, 403, "a made-up cookie");
    assert_eq!(get(&p, &base(&p), Some(&cookie)).status, 200, "the first device may load the page again");

    let r = post(&p, &format!("{}char", base(&p)), "gsw=0123456789abcdef0123456789abcdef", r#"{"ch":"A","strokes":[[[0.5,0.5]]]}"#);
    assert_eq!(r.status, 403, "another device cannot send characters");
    assert!(characters(&p.events()).is_empty());
}

#[test]
fn a_valid_character_is_delivered() {
    let p = start();
    let cookie = claim(&p);
    let r = post(&p, &format!("{}char", base(&p)), &cookie, r#"{"ch":"A","strokes":[[[0.5,0.22,0.6],[0.3,0.71,0.7]],[[0.36,0.55],[0.64,0.55]]]}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body, r#"{"ok":true}"#);
    let events = events_until(&p, |e| !characters(e).is_empty());
    let Some(Event::Character { ch, strokes }) = events.iter().find(|e| matches!(e, Event::Character { .. })) else { panic!("{events:?}") };
    assert_eq!(*ch, 'A');
    assert_eq!(strokes.len(), 2);
    assert_eq!(strokes[0][0], PenPoint { x: 0.5, y: 0.22, pressure: Some(0.6) });
    assert_eq!(strokes[1][1], PenPoint { x: 0.64, y: 0.55, pressure: None });
}

#[test]
fn bad_bodies_are_refused_and_nothing_is_delivered() {
    let p = start();
    let cookie = claim(&p);
    let path = format!("{}char", base(&p));
    let points = vec!["[0.5,0.5]"; MAX_POINTS_PER_STROKE + 1].join(",");
    let cases = [
        (r#"{"ch":"A","strokes":[[[NaN,0.5]]]}"#.to_string(), "NaN"),
        (r#"{"ch":"A","strokes":[[[1e30,0.5]]]}"#.to_string(), "a huge coordinate"),
        (r#"{"ch":"A","strokes":[[[0.5,-3]]]}"#.to_string(), "off the pad"),
        (r#"{"ch":"é","strokes":[[[0.5,0.5]]]}"#.to_string(), "a character outside the setup"),
        (r#"{"ch":"1","strokes":[[[0.5,0.5]]]}"#.to_string(), "a character not in this setup"),
        (format!(r#"{{"ch":"A","strokes":[[{points}]]}}"#), "too many points"),
        ("{".to_string(), "broken JSON"),
    ];
    for (body, why) in &cases {
        let r = post(&p, &path, &cookie, body);
        assert_eq!(r.status, 400, "{why}: {}", r.body);
    }

    // Too large: refused from the length alone, before the body is read.
    let big = format!(
        "POST {path} HTTP/1.1\r\nHost: x\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        MAX_BODY_BYTES + 1
    );
    assert_eq!(send(p.address(), big.as_bytes()).status, 413);
    let chunked =
        format!("POST {path} HTTP/1.1\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n");
    assert_eq!(send(p.address(), chunked.as_bytes()).status, 400, "no chunked bodies");
    let no_length = format!("POST {path} HTTP/1.1\r\nCookie: {cookie}\r\nContent-Type: application/json\r\n\r\n");
    assert_eq!(send(p.address(), no_length.as_bytes()).status, 411);
    let form = format!("POST {path} HTTP/1.1\r\nCookie: {cookie}\r\nContent-Type: text/plain\r\nContent-Length: 2\r\n\r\n{{}}");
    assert_eq!(send(p.address(), form.as_bytes()).status, 415, "only JSON, so a form on another site cannot post");
    let elsewhere = format!(
        "POST {path} HTTP/1.1\r\nCookie: {cookie}\r\nOrigin: http://evil.example\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
    );
    assert_eq!(send(p.address(), elsewhere.as_bytes()).status, 403, "another site's page");
    let long_head = format!("GET {} HTTP/1.1\r\nX: {}\r\n\r\n", base(&p), "a".repeat(10_000));
    assert_eq!(send(p.address(), long_head.as_bytes()).status, 404, "an endless head");

    std::thread::sleep(Duration::from_millis(100));
    assert!(characters(&p.events()).is_empty(), "nothing was delivered");
}

#[test]
fn stopping_closes_the_port() {
    let p = start();
    let addr = p.address();
    assert!(!port_closed(addr));
    p.stop();
    assert!(port_closed(addr), "nothing listens after Stop");
    assert!(p.is_closed());
    assert_eq!(events_until(&p, |e| !e.is_empty()), vec![Event::Ended(End::Stopped)]);
    p.stop();

    let dropped = start();
    let addr = dropped.address();
    drop(dropped);
    assert!(port_closed(addr), "dropping the pairing stops it too");
}

#[test]
fn an_idle_pairing_closes_by_itself() {
    let (p, _) = start_with(Options { idle: Duration::from_millis(400), ..Options::default() });
    let addr = p.address();
    // A request with the token keeps it open…
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(get(&p, &base(&p), None).status, 200);
    std::thread::sleep(Duration::from_millis(250));
    assert!(!p.is_closed(), "a request resets the clock");
    // …and one without it does not.
    assert_eq!(get(&p, "/nope/", None).status, 404);
    let events = events_until(&p, |e| e.contains(&Event::Ended(End::Idle)));
    assert!(events.contains(&Event::Ended(End::Idle)), "{events:?}");
    assert!(port_closed(addr));
}

#[test]
fn a_request_that_trickles_in_is_cut_off_at_the_deadline() {
    let (p, _) = start_with(Options { request_deadline: Duration::from_millis(600), ..Options::default() });
    let url = p.url().to_string();
    let addr: SocketAddr = url["http://".len()..].split('/').next().unwrap().parse().unwrap();
    let mut slow = TcpStream::connect(addr).unwrap();
    slow.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let began = std::time::Instant::now();
    // One byte every 100 ms never finishes a head, though each read on its own is quick. The
    // server answers and closes once the deadline passes.
    let mut answer = Vec::new();
    while began.elapsed() < Duration::from_secs(4) {
        let _ = slow.write_all(b"G");
        let mut buf = [0u8; 256];
        match slow.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => answer.extend_from_slice(&buf[..n]),
            Err(_) => {}
        }
        if !answer.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(began.elapsed() < Duration::from_secs(3), "the server let a trickling request run on");
    assert!(String::from_utf8_lossy(&answer).starts_with("HTTP/1.1 404") || answer.is_empty());
    // A normal request is still answered.
    assert_eq!(get(&p, "/nothing", None).status, 404);
}

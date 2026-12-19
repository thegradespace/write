//! Just enough HTTP/1.1 for one page and one kind of POST, read strictly: a request head of at
//! most [`MAX_HEAD`] bytes, one `Content-Length`, no chunked bodies, one request per connection.

use std::io::{self, Read, Write};

/// The largest request head read.
pub(crate) const MAX_HEAD: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    Get,
    Post,
    Other,
}

/// A request head.
#[derive(Debug, Default)]
pub(crate) struct Head {
    pub method: Option<Method>,
    pub path: String,
    pub content_length: Option<usize>,
    pub content_type: Option<String>,
    pub origin: Option<String>,
    pub cookie: Option<String>,
    /// A header the server will not handle (`Transfer-Encoding`, a second `Content-Length`).
    pub unsupported: bool,
}

/// Reads a request head. Returns it with the bytes already read past it (the start of the body),
/// or `None` when the head is too long, malformed or never finishes.
pub(crate) fn read_head(stream: &mut impl Read) -> io::Result<Option<(Head, Vec<u8>)>> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(end) = find(&buf, b"\r\n\r\n") {
            let rest = buf.split_off(end + 4);
            return Ok(parse_head(&buf[..end]).map(|head| (head, rest)));
        }
        if buf.len() >= MAX_HEAD {
            return Ok(None);
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_head(bytes: &[u8]) -> Option<Head> {
    if bytes.len() > MAX_HEAD {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.split("\r\n");
    let mut parts = lines.next()?.split(' ');
    let (method, path, version) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || !version.starts_with("HTTP/1.") || !path.starts_with('/') {
        return None;
    }
    let method = match method {
        "GET" => Method::Get,
        "POST" => Method::Post,
        _ => Method::Other,
    };
    let mut head = Head { method: Some(method), path: path.to_string(), ..Head::default() };
    for line in lines {
        let (name, value) = line.split_once(':')?;
        header(&mut head, &name.to_ascii_lowercase(), value.trim());
    }
    Some(head)
}

fn header(head: &mut Head, name: &str, value: &str) {
    match name {
        "content-length" => {
            if head.content_length.is_some() {
                head.unsupported = true;
            }
            match value.parse::<usize>() {
                Ok(n) if value.bytes().all(|b| b.is_ascii_digit()) => head.content_length = Some(n),
                _ => head.unsupported = true,
            }
        }
        "transfer-encoding" => head.unsupported = true,
        "content-type" => head.content_type = Some(value.to_ascii_lowercase()),
        "origin" => head.origin = Some(value.to_string()),
        "cookie" => head.cookie = Some(value.to_string()),
        _ => {}
    }
}

impl Head {
    /// The value of cookie `name`, if the request sent one.
    pub(crate) fn cookie(&self, name: &str) -> Option<&str> {
        self.cookie.as_deref()?.split(';').filter_map(|pair| pair.trim().split_once('=')).find(|(n, _)| *n == name).map(|(_, v)| v)
    }
}

/// Reads the rest of a body of `length` bytes, `start` being what came with the head.
pub(crate) fn read_body(stream: &mut impl Read, mut start: Vec<u8>, length: usize) -> io::Result<Vec<u8>> {
    if start.len() > length {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "more bytes than the length given"));
    }
    let mut rest = vec![0u8; length - start.len()];
    stream.read_exact(&mut rest)?;
    start.extend_from_slice(&rest);
    Ok(start)
}

/// A response.
pub(crate) struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    pub headers: Vec<(&'static str, String)>,
}

impl Response {
    pub(crate) fn text(status: u16, body: &str) -> Response {
        Response { status, content_type: "text/plain; charset=utf-8", body: body.as_bytes().to_vec(), headers: Vec::new() }
    }

    /// The answer to every request that does not carry the token.
    pub(crate) fn not_found() -> Response {
        Response::text(404, "Not found")
    }

    pub(crate) fn json(status: u16, body: &str) -> Response {
        Response { status, content_type: "application/json", body: body.as_bytes().to_vec(), headers: Vec::new() }
    }

    pub(crate) fn header(mut self, name: &'static str, value: String) -> Response {
        self.headers.push((name, value));
        self
    }

    pub(crate) fn write_to(&self, stream: &mut impl Write) -> io::Result<()> {
        let reason = match self.status {
            200 => "OK",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            411 => "Length Required",
            413 => "Content Too Large",
            415 => "Unsupported Media Type",
            _ => "Service Unavailable",
        };
        let mut head = format!(
            "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\
             Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\n",
            self.status,
            self.content_type,
            self.body.len()
        );
        for (name, value) in &self.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        stream.write_all(head.as_bytes())?;
        stream.write_all(&self.body)?;
        stream.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(raw: &str) -> Option<Head> {
        read_head(&mut raw.as_bytes()).unwrap().map(|(h, _)| h)
    }

    #[test]
    fn heads_are_read_strictly() {
        let h = head("POST /abc/char HTTP/1.1\r\nHost: x\r\nContent-Length: 12\r\nCookie: a=1; gsw=xyz\r\n\r\n{}").unwrap();
        assert_eq!(h.method, Some(Method::Post));
        assert_eq!(h.path, "/abc/char");
        assert_eq!(h.content_length, Some(12));
        assert_eq!(h.cookie("gsw"), Some("xyz"));
        assert_eq!(h.cookie("b"), None);
        assert!(!h.unsupported);
        assert!(head("GET / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap().unsupported);
        assert!(head("GET / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n").unwrap().unsupported);
        assert!(head("GET / HTTP/1.1\r\nContent-Length: +1\r\n\r\n").unwrap().unsupported);
        assert!(head("GET  / HTTP/1.1\r\n\r\n").is_none(), "two spaces");
        assert!(head("GET http://x/ HTTP/1.1\r\n\r\n").is_none(), "an absolute form");
        assert!(head("GET / SPDY\r\n\r\n").is_none());
        assert!(head("GET / HTTP/1.1\r\nno colon\r\n\r\n").is_none());
        assert!(head("GET / HTTP/1.1\r\n").is_none(), "never finishes");
        let long = format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(MAX_HEAD));
        assert!(head(&long).is_none(), "too long");
    }
}

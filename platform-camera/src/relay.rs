//! A small go-between on this PC: ffmpeg sends to 127.0.0.1 without any password, and this logs in to the server.
//! So the key is on no command line and in no ffmpeg message, and we can count bytes and notice a dead line quickly.
use md5::{Digest, Md5};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Line { Connecting, Up, Down(String), Refused }

pub struct Relay { pub url: String, pub bytes: Arc<AtomicU64>, line: Arc<Mutex<Line>>, stop: Arc<AtomicBool>, cut: Arc<AtomicBool>, /** ffmpeg's, then the server's. */ socks: Arc<Mutex<Vec<TcpStream>>> }

/// Takes `rtsp://host[:port]/path` apart. Refuses anything odd.
pub fn split(url: &str) -> Option<(String, u16, String)> {
    let r = url.strip_prefix("rtsp://")?;
    if !r.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:/".contains(c)) { return None; }
    let (host, path) = r.split_once('/')?;
    let (h, p) = match host.split_once(':') { Some((h, p)) => (h, p.parse().ok()?), None => (host, 554) };
    (!h.is_empty() && !path.is_empty()).then(|| (h.to_string(), p, path.to_string()))
}

impl Relay {
    pub fn start(url: &str, user: &str, key: &str) -> io::Result<Relay> {
        let bad = || io::Error::new(io::ErrorKind::InvalidInput, "the server gave an odd video address");
        let (host, port, path) = split(url).ok_or_else(bad)?;
        let l = TcpListener::bind("127.0.0.1:0")?;
        let local = l.local_addr()?.port();
        let r = Relay { url: format!("rtsp://127.0.0.1:{local}/{path}"), bytes: Default::default(), line: Arc::new(Mutex::new(Line::Connecting)), stop: Default::default(), cut: Default::default(), socks: Default::default() };
        let (line, stop, cut, socks, bytes) = (r.line.clone(), r.stop.clone(), r.cut.clone(), r.socks.clone(), r.bytes.clone());
        let (user, key) = (user.to_string(), key.to_string());
        std::thread::Builder::new().name("relay".into()).spawn(move || {
            let e = go(l, &host, port, local, &user, &key, &line, &stop, &cut, &socks, &bytes);
            for s in socks.lock().unwrap().iter() { let _ = s.shutdown(Shutdown::Both); }
            let mut g = line.lock().unwrap();
            if *g != Line::Refused { *g = Line::Down(e.err().map(|e| plain(&e)).unwrap_or("the connection ended".into())); }
        })?;
        Ok(r)
    }
    /// Ends the line to the server in this very moment. What ffmpeg still brings is taken and thrown away, so that it can finish in peace.
    pub fn cut(&self) {
        self.cut.store(true, Ordering::SeqCst);
        if let Some(s) = self.socks.lock().unwrap().get(1) { let _ = s.shutdown(Shutdown::Both); }
    }
    pub fn line(&self) -> Line { self.line.lock().unwrap().clone() }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for s in self.socks.lock().unwrap().iter() { let _ = s.shutdown(Shutdown::Both); }
    }
}

struct Msg { head: String, body: Vec<u8> }

fn read_msg(s: &mut TcpStream, buf: &mut Vec<u8>) -> io::Result<Msg> {
    let odd = |m| io::Error::new(io::ErrorKind::InvalidData, m);
    let mut fill = |buf: &mut Vec<u8>| {
        let mut b = [0u8; 4096];
        match s.read(&mut b)? { 0 => Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the server closed the connection")), n => { buf.extend(&b[..n]); Ok(()) } }
    };
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") { break i + 4; }
        if buf.len() > 65536 { return Err(odd("odd answer")); }
        fill(buf)?;
    };
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    let len: usize = header(&head, "content-length").next().and_then(|v| v.parse().ok()).unwrap_or(0);
    if len > 65536 { return Err(odd("odd answer")); }
    while buf.len() < end + len { fill(buf)?; }
    let body = buf[end..end + len].to_vec();
    buf.drain(..end + len);
    Ok(Msg { head, body })
}

fn header<'a>(head: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    head.lines().filter_map(move |l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
}

fn md5(s: &str) -> String { Md5::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect() }

pub fn base64(b: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    b.chunks(3).flat_map(|c| {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..4).map(move |i| if i <= c.len() { T[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' })
    }).collect()
}

#[derive(Clone)]
enum Auth { Basic, Digest { realm: String, nonce: String } }

/// Picks a way to log in: Digest (the key itself never crosses the net) before Basic.
fn offers(head: &str) -> Option<Auth> {
    let mut basic = None;
    for h in header(head, "www-authenticate") {
        let low = h.to_ascii_lowercase();
        if low.starts_with("digest") && (!low.contains("algorithm") || low.contains("algorithm=md5") || low.contains("algorithm=\"md5\"")) {
            let get = |k: &str| h.find(&format!("{k}=\"")).and_then(|i| h[i + k.len() + 2..].split('"').next()).map(str::to_string);
            if let (Some(realm), Some(nonce)) = (get("realm"), get("nonce")) { return Some(Auth::Digest { realm, nonce }); }
        }
        if low.starts_with("basic") { basic = Some(Auth::Basic); }
    }
    basic
}

fn authorize(a: &Auth, method: &str, uri: &str, user: &str, key: &str) -> String {
    match a {
        Auth::Basic => format!("Authorization: Basic {}\r\n", base64(format!("{user}:{key}").as_bytes())),
        Auth::Digest { realm, nonce } => {
            let r = md5(&format!("{}:{nonce}:{}", md5(&format!("{user}:{realm}:{key}")), md5(&format!("{method}:{uri}"))));
            format!("Authorization: Digest username=\"{user}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{uri}\", response=\"{r}\"\r\n")
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn go(l: TcpListener, host: &str, port: u16, local: u16, user: &str, key: &str, line: &Mutex<Line>, stop: &AtomicBool, cut: &Arc<AtomicBool>, socks: &Mutex<Vec<TcpStream>>, bytes: &AtomicU64) -> io::Result<()> {
    l.set_nonblocking(true)?;
    let t0 = std::time::Instant::now();
    let mut c = loop {
        match l.accept() {
            Ok((c, _)) => break c,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if stop.load(Ordering::Relaxed) || cut.load(Ordering::SeqCst) || t0.elapsed().as_secs() > 25 { return Err(io::Error::new(io::ErrorKind::TimedOut, "the video encoder did not start")); }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(e),
        }
    };
    drop(l);
    c.set_nonblocking(false)?;
    let mut last = io::Error::new(io::ErrorKind::NotFound, "the server's address was not found");
    let mut s = None;
    for a in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&a, Duration::from_secs(6)) { Ok(x) => { s = Some(x); break; } Err(e) => last = e }
    }
    let mut s = s.ok_or(last)?;
    socks.lock().unwrap().extend([c.try_clone()?, s.try_clone()?]);
    if stop.load(Ordering::Relaxed) || cut.load(Ordering::SeqCst) { return Ok(()); }
    let _ = s.set_nodelay(true);
    s.set_read_timeout(Some(Duration::from_secs(12)))?;
    s.set_write_timeout(Some(Duration::from_secs(6)))?;
    c.set_read_timeout(Some(Duration::from_secs(20)))?;

    let (mut cb, mut sb) = (Vec::new(), Vec::new());
    let (from, to) = (format!("rtsp://127.0.0.1:{local}"), format!("rtsp://{host}:{port}"));
    let mut auth: Option<Auth> = None;
    loop {
        let q = read_msg(&mut c, &mut cb)?;
        let head = q.head.replace(&from, &to);
        let mut first = head.split_whitespace();
        let (method, uri) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
        let mut retried = false;
        let a = loop {
            let mut m = head.trim_end_matches("\r\n").to_string() + "\r\n";
            if let Some(a) = &auth { m += &authorize(a, &method, &uri, user, key); }
            m += "\r\n";
            s.write_all(&[m.as_bytes(), &q.body].concat())?;
            let a = read_msg(&mut s, &mut sb)?;
            if a.head.split_whitespace().nth(1) != Some("401") { break a; }
            match offers(&a.head) {
                Some(o) if !retried => { auth = Some(o); retried = true; }
                _ => { *line.lock().unwrap() = Line::Refused; return Err(io::Error::new(io::ErrorKind::PermissionDenied, "refused")); }
            }
        };
        let ok = a.head.split_whitespace().nth(1) == Some("200");
        if !ok {
            let what: String = a.head.lines().next().unwrap_or("").chars().take(80).collect();
            return Err(io::Error::other(format!("the server answered \"{what}\"")));
        }
        c.write_all(&[a.head.as_bytes(), &a.body].concat())?;
        if method == "RECORD" { break; }
    }
    *line.lock().unwrap() = Line::Up;

    // From here on only pass bytes along, both ways.
    c.set_read_timeout(None)?;
    s.set_read_timeout(None)?;
    let (mut s2, mut c2) = (s.try_clone()?, c.try_clone()?);
    let gone = cut.clone();
    let back = std::thread::spawn(move || {
        let _ = c2.write_all(&sb);
        let _ = io::copy(&mut s2, &mut c2);
        if !gone.load(Ordering::SeqCst) { let _ = c2.shutdown(Shutdown::Both); }
        let _ = s2.shutdown(Shutdown::Both);
    });
    let mut b = vec![0u8; 65536];
    s.write_all(&cb)?;
    let r = loop {
        match c.read(&mut b) {
            Ok(0) => break Ok(()),
            Ok(_) if cut.load(Ordering::SeqCst) => {}
            Ok(n) => { if let Err(e) = s.write_all(&b[..n]) { if cut.load(Ordering::SeqCst) { continue; } break Err(e); } bytes.fetch_add(n as u64, Ordering::Relaxed); }
            Err(e) => break Err(e),
        }
    };
    let _ = s.shutdown(Shutdown::Both);
    let _ = c.shutdown(Shutdown::Both);
    let _ = back.join();
    r.map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the connection to the server broke"))
}

/// What went wrong with the line, in words a person can use. Our own sentences pass unchanged.
fn plain(e: &io::Error) -> String {
    use io::ErrorKind::*;
    match e.kind() {
        ConnectionRefused => "The video server does not answer".into(),
        TimedOut | WouldBlock | HostUnreachable | NetworkUnreachable => "The video server cannot be reached".into(),
        ConnectionReset | ConnectionAborted | NotConnected => "The video line was cut".into(),
        _ => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses() {
        assert_eq!(split("rtsp://radio.example.org:554/cam/3"), Some(("radio.example.org".into(), 554, "cam/3".into())));
        for bad in ["http://a/b", "rtsp://a", "rtsp://a:x/b", "rtsp://u:p@a/b", "rtsp://a/b c", "rtsp:///b", "rtsp://a/b\" -y"] { assert!(split(bad).is_none(), "{bad}"); }
    }
    /// Nothing reaches the server after `cut`, and ffmpeg can go on writing and end by itself.
    #[test]
    fn cut_is_at_once_and_ffmpeg_does_not_notice() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let r = Relay::start(&format!("rtsp://127.0.0.1:{}/cam/3", server.local_addr().unwrap().port()), "cam3", "KEY").unwrap();
        let (_, port, _) = split(&r.url).unwrap();
        let mut ff = TcpStream::connect(("127.0.0.1", port)).unwrap();
        ff.write_all(b"RECORD rtsp://127.0.0.1/cam/3 RTSP/1.0\r\nCSeq: 1\r\n\r\n").unwrap();
        let (mut s, _) = server.accept().unwrap();
        let mut buf = vec![];
        read_msg(&mut s, &mut buf).unwrap();
        s.write_all(b"RTSP/1.0 200 OK\r\nCSeq: 1\r\n\r\n").unwrap();
        read_msg(&mut ff, &mut vec![]).unwrap();
        ff.write_all(b"before").unwrap();
        let mut b = [0u8; 6];
        s.read_exact(&mut b).unwrap();
        r.cut();
        for _ in 0..200 { ff.write_all(&[b'x'; 65536]).expect("still taken"); }
        let mut rest = vec![];
        let _ = s.read_to_end(&mut rest);
        assert!(&b == b"before" && rest.is_empty(), "{} bytes came after the cut", rest.len());
    }
    #[test]
    fn login_words() {
        assert_eq!(base64(b"cam3:KEY"), "Y2FtMzpLRVk=");
        assert_eq!(base64(b"ab"), "YWI=");
        // Example from RFC 2069 with its published correction
        let a = Auth::Digest { realm: "testrealm@host.com".into(), nonce: "dcd98b7102dd2f0e8b11d0f600bfb0c093".into() };
        assert!(authorize(&a, "GET", "/dir/index.html", "Mufasa", "CircleOfLife").contains("response=\"1949323746fe6a43ef61f9606e7febea\""));
        let both = "RTSP/1.0 401 x\r\nWWW-Authenticate: Basic realm=\"r\"\r\nWWW-Authenticate: Digest realm=\"r\", nonce=\"n\"\r\n\r\n";
        assert!(matches!(offers(both), Some(Auth::Digest { .. })));
    }
}

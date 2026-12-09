// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 파일 꺼내기: USB 네트워크(172.16.42.1)에서 홈 폴더를 읽기 전용으로 보여 주는 작은 HTTP/1.1 서버.
//! 맥·PC 브라우저가 목록을 보고 파일을 받거나 폴더를 통째로(.tar) 받는다.
//!
//! 지키는 것:
//! - GET과 HEAD만 받는다. 루트도 recovery-action이 읽기 전용으로 붙여 준다.
//! - 경로는 조각마다 본다. "..", ".", 빈 조각, NUL은 거절하고 심볼릭 링크는 따라가지 않는다(목록에도 내지 않는다).
//! - Host가 듣는 주소가 아니면 거절한다(DNS 리바인딩: 다른 사이트의 스크립트가 이 주소를 제 출처로 읽지 못하게).
//! - 이름은 HTML 이스케이프, 링크는 퍼센트 인코딩한다. 목록 페이지는 CSP로 nonce를 붙인 스크립트 하나만 돈다.
//! - 동시 연결 수와 요청 머리 크기, 읽기·쓰기 시간을 묶는다.
//! - 인증은 없다. USB 케이블을 꽂은 사람은 다 읽는다. 잠금이 풀린 부트로더와 같은 물리 접근 전제다.

use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

pub const DEFAULT_LISTEN: &str = "172.16.42.1:80";
/// 브라우저는 보통 연결을 여섯 개까지 연다. 넘으면 503
const MAX_CONNECTIONS: usize = 16;
const MAX_HEAD: usize = 8 * 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
/// 받는 쪽이 멈추면 이만큼 뒤 연결을 끊는다
const WRITE_TIMEOUT: Duration = Duration::from_secs(120);

struct Config {
    root: PathBuf,
    /// 페이지 제목("TB375FC의 파일")
    title: String,
    /// 받아 줄 Host 값. None이면 묻지 않는다(모든 주소에서 들을 때)
    hosts: Option<Vec<String>>,
}

/// listen에서 듣고 root 아래를 보여 준다. 돌아오지 않는다
pub fn serve(root: &Path, listen: SocketAddr, model: &str) -> io::Result<()> {
    run(TcpListener::bind(listen)?, root, model)
}

pub fn run(listener: TcpListener, root: &Path, model: &str) -> io::Result<()> {
    let addr = listener.local_addr()?;
    let cfg = Arc::new(Config {
        root: root.to_path_buf(),
        title: format!("{model}의 파일"),
        hosts: allowed_hosts(addr),
    });
    let active = Arc::new(AtomicUsize::new(0));
    for conn in listener.incoming() {
        let stream = match conn {
            Ok(s) => s,
            Err(_) => {
                // 파일 서술자가 모자라는 등. 바쁘게 돌지 않게 잠깐 쉰다
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            active.fetch_sub(1, Ordering::SeqCst);
            let _ = stream.set_write_timeout(Some(HEAD_TIMEOUT));
            let _ = send_error(&stream, Status::Busy, false);
            continue;
        }
        let cfg = Arc::clone(&cfg);
        let guard = Slot(Arc::clone(&active));
        std::thread::spawn(move || {
            let _guard = guard;
            let _ = handle(stream, &cfg);
        });
    }
    Ok(())
}

/// 연결 하나가 끝나면(패닉이어도) 자리를 돌려준다
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn allowed_hosts(addr: SocketAddr) -> Option<Vec<String>> {
    if addr.ip().is_unspecified() {
        return None;
    }
    let mut v = vec![addr.to_string()];
    if addr.port() == 80 {
        v.push(addr.ip().to_string());
    }
    Some(v)
}

// --- 요청 ---------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Ok,
    Moved,
    BadRequest,
    Forbidden,
    NotFound,
    Method,
    TooLarge,
    Internal,
    Busy,
}

impl Status {
    fn line(self) -> &'static str {
        match self {
            Status::Ok => "200 OK",
            Status::Moved => "301 Moved Permanently",
            Status::BadRequest => "400 Bad Request",
            Status::Forbidden => "403 Forbidden",
            Status::NotFound => "404 Not Found",
            Status::Method => "405 Method Not Allowed",
            Status::TooLarge => "431 Request Header Fields Too Large",
            Status::Internal => "500 Internal Server Error",
            Status::Busy => "503 Service Unavailable",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Request {
    head_only: bool,
    /// 퍼센트 디코딩한 경로(바이트). 늘 '/'로 시작한다
    path: Vec<u8>,
    tar: bool,
    host: Option<String>,
}

/// 빈 줄까지 읽는다. 연결이 그냥 닫혔으면 Ok(None)
fn read_head(r: &mut impl Read) -> Result<Option<Vec<u8>>, Status> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        let n = match r.read(&mut chunk) {
            Ok(0) if buf.is_empty() => return Ok(None),
            Ok(0) => return Err(Status::BadRequest),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Ok(None),
        };
        // 앞서 받은 끝 세 바이트와 이어서 찾는다
        let from = buf.len().saturating_sub(3);
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end) = find(&buf[from..], b"\r\n\r\n") {
            if from + end > MAX_HEAD {
                return Err(Status::TooLarge);
            }
            buf.truncate(from + end);
            return Ok(Some(buf));
        }
        if buf.len() > MAX_HEAD {
            return Err(Status::TooLarge);
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn parse(head: &[u8]) -> Result<Request, Status> {
    let text = std::str::from_utf8(head).map_err(|_| Status::BadRequest)?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (first.next(), first.next(), first.next(), first.next())
    else {
        return Err(Status::BadRequest);
    };
    if !version.starts_with("HTTP/1.") {
        return Err(Status::BadRequest);
    }
    let head_only = match method {
        "GET" => false,
        "HEAD" => true,
        _ => return Err(Status::Method),
    };
    if !target.starts_with('/') {
        return Err(Status::BadRequest);
    }
    let (raw_path, query) = target.split_once('?').unwrap_or((target, ""));
    let path = percent_decode(raw_path).ok_or(Status::BadRequest)?;
    if path.contains(&0) {
        return Err(Status::BadRequest);
    }
    let tar = query
        .split('&')
        .any(|p| p == "tar" || p.starts_with("tar="));
    let mut host = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("host")
        {
            host = Some(v.trim().to_ascii_lowercase());
        }
    }
    Ok(Request {
        head_only,
        path,
        tar,
        host,
    })
}

fn percent_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b.get(i + 1..i + 3)?;
            // from_str_radix는 앞의 '+'를 받아 준다. 두 자리 모두 16진 숫자여야 한다
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            let v = u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Some(out)
}

/// RFC 3986의 unreserved만 남기고 모두 %XX로
fn percent_encode(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len());
    for &c in b {
        if c.is_ascii_alphanumeric() || b"-._~".contains(&c) {
            s.push(c as char);
        } else {
            s.push_str(&format!("%{c:02X}"));
        }
    }
    s
}

fn escape_html(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

// --- 경로 ---------------------------------------------------------------------------------------------------------

#[derive(Debug)]
struct Found {
    fs: PathBuf,
    /// 루트부터의 조각들
    parts: Vec<OsString>,
    meta: Metadata,
    /// 요청이 '/'로 끝났다
    slash: bool,
}

/// 요청 경로를 root 아래 실제 경로로. 심볼릭 링크, "..", ".", 빈 조각은 찾지 못한 것으로 본다
fn resolve(root: &Path, path: &[u8]) -> Result<Found, Status> {
    let rest = path.strip_prefix(b"/").ok_or(Status::BadRequest)?;
    let slash = rest.is_empty() || rest.ends_with(b"/");
    let rest = rest.strip_suffix(b"/").unwrap_or(rest);
    let mut fs = root.to_path_buf();
    let mut parts = Vec::new();
    let mut meta = std::fs::metadata(root).map_err(|_| Status::NotFound)?;
    if !rest.is_empty() {
        for part in rest.split(|&c| c == b'/') {
            if part.is_empty() || part == b"." || part == b".." {
                return Err(Status::NotFound);
            }
            if !meta.is_dir() {
                return Err(Status::NotFound);
            }
            fs.push(OsStr::from_bytes(part));
            meta = std::fs::symlink_metadata(&fs).map_err(|_| Status::NotFound)?;
            if meta.file_type().is_symlink() {
                return Err(Status::NotFound);
            }
            parts.push(OsStr::from_bytes(part).to_os_string());
        }
    }
    if !meta.is_dir() && !meta.is_file() {
        return Err(Status::NotFound);
    }
    if meta.is_file() && slash {
        return Err(Status::NotFound);
    }
    Ok(Found {
        fs,
        parts,
        meta,
        slash,
    })
}

fn href(parts: &[OsString], dir: bool) -> String {
    let mut s = String::from("/");
    for (i, p) in parts.iter().enumerate() {
        s.push_str(&percent_encode(p.as_bytes()));
        if dir || i + 1 < parts.len() {
            s.push('/');
        }
    }
    s
}

// --- 응답 ---------------------------------------------------------------------------------------------------------

fn handle(stream: TcpStream, cfg: &Config) -> io::Result<()> {
    stream.set_read_timeout(Some(HEAD_TIMEOUT))?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let req = match read_head(&mut &stream).and_then(|h| h.map(|h| parse(&h)).transpose()) {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(()),
        Err(st) => return send_error(&stream, st, false),
    };
    if let Some(hosts) = &cfg.hosts
        && !req
            .host
            .as_ref()
            .is_some_and(|h| hosts.iter().any(|a| a == h))
    {
        return send_error(&stream, Status::Forbidden, req.head_only);
    }
    let found = match resolve(&cfg.root, &req.path) {
        Ok(f) => f,
        Err(st) => return send_error(&stream, st, req.head_only),
    };
    let r = if found.meta.is_dir() && !found.slash {
        let loc = href(&found.parts, true);
        let mut w = BufWriter::new(&stream);
        write_head(
            &mut w,
            Status::Moved,
            &[("Location", loc), ("Content-Length", "0".into())],
        )?;
        w.flush()
    } else if found.meta.is_dir() && req.tar {
        send_tar(&stream, &found, req.head_only)
    } else if found.meta.is_dir() {
        send_listing(&stream, cfg, &found, req.head_only)
    } else {
        send_file(&stream, &found, req.head_only)
    };
    let _ = stream.shutdown(Shutdown::Write);
    r
}

fn write_head(w: &mut impl Write, st: Status, headers: &[(&str, String)]) -> io::Result<()> {
    write!(w, "HTTP/1.1 {}\r\n", st.line())?;
    for (k, v) in headers {
        write!(w, "{k}: {v}\r\n")?;
    }
    w.write_all(
        b"Connection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
          Referrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\n\r\n",
    )
}

fn send_error(stream: &TcpStream, st: Status, head_only: bool) -> io::Result<()> {
    let body = format!("{}\n", st.line());
    let mut w = BufWriter::new(stream);
    let mut headers = vec![
        ("Content-Type", "text/plain; charset=utf-8".to_string()),
        ("Content-Length", body.len().to_string()),
    ];
    if st == Status::Method {
        headers.push(("Allow", "GET, HEAD".into()));
    }
    write_head(&mut w, st, &headers)?;
    if !head_only {
        w.write_all(body.as_bytes())?;
    }
    w.flush()?;
    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

/// 내려받기 이름. ASCII만 되는 filename과 UTF-8 filename*을 같이 준다(RFC 6266, 8187)
fn disposition(name: &[u8]) -> String {
    let ascii: String = String::from_utf8_lossy(name)
        .chars()
        .map(|c| {
            if (c.is_ascii_graphic() && c != '"' && c != '\\') || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!(
        "attachment; filename=\"{ascii}\"; filename*=UTF-8''{}",
        percent_encode(name)
    )
}

fn send_file(stream: &TcpStream, found: &Found, head_only: bool) -> io::Result<()> {
    let mut f = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&found.fs)
    {
        Ok(f) => f,
        Err(_) => return send_error(stream, Status::NotFound, head_only),
    };
    let size = f.metadata()?.len();
    let name = found
        .parts
        .last()
        .map(|p| p.as_bytes().to_vec())
        .unwrap_or_default();
    let mut w = BufWriter::new(stream);
    write_head(
        &mut w,
        Status::Ok,
        &[
            ("Content-Type", "application/octet-stream".into()),
            ("Content-Length", size.to_string()),
            ("Content-Disposition", disposition(&name)),
        ],
    )?;
    w.flush()?;
    drop(w);
    if head_only {
        return Ok(());
    }
    // 소켓으로 바로 복사한다(리눅스에서는 sendfile)
    let sent = io::copy(&mut (&mut f).take(size), &mut &*stream)?;
    if sent != size {
        // 머리에 적은 길이보다 짧다. 받는 쪽이 잘린 것을 알도록 끊는다
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "file shrank"));
    }
    Ok(())
}

fn send_tar(stream: &TcpStream, found: &Found, head_only: bool) -> io::Result<()> {
    let base: Vec<u8> = found
        .parts
        .last()
        .map(|p| p.as_bytes().to_vec())
        .unwrap_or_else(|| root_name(&found.fs));
    let mut file_name = base.clone();
    file_name.extend_from_slice(b".tar");
    let mut w = BufWriter::with_capacity(64 * 1024, stream);
    // 길이를 미리 모른다. Connection: close라 연결이 닫히는 곳이 끝이다
    write_head(
        &mut w,
        Status::Ok,
        &[
            ("Content-Type", "application/x-tar".into()),
            ("Content-Disposition", disposition(&file_name)),
        ],
    )?;
    if head_only {
        return w.flush();
    }
    let mut tar = Tar::new(w);
    tar.add_tree(&found.fs, &base)?;
    tar.finish()?.flush()
}

fn root_name(p: &Path) -> Vec<u8> {
    p.file_name()
        .map(|n| n.as_bytes().to_vec())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| b"home".to_vec())
}

// --- 목록 ---------------------------------------------------------------------------------------------------------

struct Row {
    name: OsString,
    dir: bool,
    size: u64,
    mtime: i64,
}

fn list(dir: &Path) -> io::Result<Vec<Row>> {
    let mut rows = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        // 심볼릭 링크와 특수 파일은 보이지 않는다(따라가지 않는다)
        let Ok(m) = e.path().symlink_metadata() else {
            continue;
        };
        if !m.is_dir() && !m.is_file() {
            continue;
        }
        rows.push(Row {
            name: e.file_name(),
            dir: m.is_dir(),
            size: m.len(),
            mtime: m.mtime(),
        });
    }
    rows.sort_by(|a, b| {
        b.dir.cmp(&a.dir).then_with(|| {
            let (x, y) = (
                a.name.to_string_lossy().to_lowercase(),
                b.name.to_string_lossy().to_lowercase(),
            );
            x.cmp(&y).then_with(|| a.name.cmp(&b.name))
        })
    });
    Ok(rows)
}

/// 크기를 맥 Finder처럼 1000 단위로
fn fmt_size(n: u64) -> String {
    if n < 1000 {
        return format!("{n} B");
    }
    let kb = (n as f64 / 1e3).round();
    if kb < 1000.0 {
        return format!("{kb} KB");
    }
    let mut v = n as f64 / 1e6;
    for u in ["MB", "GB", "TB"] {
        if (v * 10.0).round() < 10_000.0 {
            return format!("{v:.1} {u}");
        }
        v /= 1000.0;
    }
    format!("{v:.1} PB")
}

/// 1970-01-01부터의 초를 UTC 날짜와 시각으로(Howard Hinnant의 civil_from_days)
fn utc(t: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400) as u32;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, secs / 3600, secs / 60 % 60, secs % 60)
}

/// 기기에는 시간대 자료가 없다. UTC로 적어 두고, 브라우저가 스크립트로 제 시간대로 바꾼다
fn time_html(t: i64) -> String {
    let (y, mo, d, h, mi, s) = utc(t);
    format!(
        "<time datetime=\"{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z\">{y:04}-{mo:02}-{d:02} {h:02}:{mi:02} UTC</time>"
    )
}

fn nonce() -> Option<String> {
    let mut b = [0u8; 16];
    File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .ok()?;
    Some(b.iter().map(|x| format!("{x:02x}")).collect())
}

const STYLE: &str = "\
body{margin:0;background:#f5f5f7;color:#1d1d1f;font-family:-apple-system,BlinkMacSystemFont,\"Apple SD Gothic Neo\",\
\"Malgun Gothic\",\"Noto Sans KR\",sans-serif}\
main{max-width:920px;margin:0 auto;padding:40px 32px;display:flex;flex-direction:column;gap:20px}\
a{color:#0a64d6;text-decoration:none}a:hover{color:#06458f;text-decoration:underline}\
header{display:flex;align-items:center;justify-content:space-between;gap:16px;flex-wrap:wrap}\
.t{display:flex;align-items:center;gap:12px}h1{margin:0;font-size:24px;font-weight:700;letter-spacing:-.3px}\
.btn{display:inline-flex;align-items:center;gap:8px;padding:9px 16px;border-radius:10px;background:#0a64d6;\
color:#fff;font-size:15px;font-weight:600}.btn:hover{color:#fff;background:#06458f;text-decoration:none}\
nav{display:flex;align-items:center;gap:6px;flex-wrap:wrap;font-size:15px;color:#6e6e73}nav b{color:#1d1d1f}\
.list{background:#fff;border-radius:14px;box-shadow:0 1px 2px rgba(0,0,0,.06),0 0 0 1px rgba(0,0,0,.05);\
overflow-x:auto}\
.row{display:grid;grid-template-columns:minmax(0,1fr) 110px 170px;align-items:center;padding:11px 20px;\
font-size:15px;color:#1d1d1f;border-bottom:1px solid #f0f0f3}\
.row:last-child{border-bottom:0}a.row:hover{background:#f5f8fd;color:#1d1d1f;text-decoration:none}\
.head{padding:10px 20px;font-size:13px;font-weight:600;color:#6e6e73;border-bottom:1px solid #e5e5ea}\
.row>span+span{text-align:right;color:#6e6e73}.head>span+span{color:#6e6e73}\
.n{display:flex;align-items:center;gap:10px;min-width:0}\
.n span{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}svg{flex:none}";

const LOGO: &str = "<svg width=\"26\" height=\"25\" viewBox=\"0 0 16.5 16\" aria-hidden=\"true\" fill=\"#1d1d1f\">\
<rect x=\"2.5\" y=\"1\" width=\"2.5\" height=\"14\" rx=\"1.25\"/><path fill-rule=\"evenodd\" \
d=\"M9 5a5 5 0 1 0 0 10a5 5 0 1 0 0-10zM9 7.5a2.5 2.5 0 1 1 0 5a2.5 2.5 0 1 1 0-5z\"/></svg>";
const DOWNLOAD: &str = "<svg width=\"16\" height=\"16\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"#fff\" \
stroke-width=\"2.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M12 4v12\"/>\
<path d=\"M6 11l6 6 6-6\"/><path d=\"M5 20h14\"/></svg>";
const FOLDER: &str = "<svg width=\"20\" height=\"20\" viewBox=\"0 0 24 24\" fill=\"#5ba4f5\" aria-hidden=\"true\">\
<path d=\"M3 6.5A1.5 1.5 0 0 1 4.5 5h4.6l2 2h8.4A1.5 1.5 0 0 1 21 8.5v9A1.5 1.5 0 0 1 19.5 19h-15A1.5 1.5 0 0 1 3 \
17.5z\"/></svg>";
const FILE: &str = "<svg width=\"20\" height=\"20\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"#8e8e93\" \
stroke-width=\"1.6\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M6 3h8l4 4v14H6z\"/>\
<path d=\"M14 3v4h4\"/></svg>";
/// <time>의 UTC를 브라우저 시간대의 "YYYY-MM-DD HH:MM"으로 바꾼다
const LOCAL_TIME: &str = "const p=n=>String(n).padStart(2,'0');for(const t of document.querySelectorAll('time')){\
const d=new Date(t.dateTime);if(!isNaN(d))t.textContent=`${d.getFullYear()}-${p(d.getMonth()+1)}-${p(d.getDate())} \
${p(d.getHours())}:${p(d.getMinutes())}`}";

fn listing_html(
    title: &str,
    root_label: &str,
    parts: &[OsString],
    rows: &[Row],
    nonce: Option<&str>,
) -> String {
    let mut h = String::with_capacity(4096 + rows.len() * 600);
    let title = escape_html(title);
    let here: Vec<String> = parts
        .iter()
        .map(|p| escape_html(&p.to_string_lossy()))
        .collect();
    h.push_str("<!doctype html><html lang=\"ko\"><head><meta charset=\"utf-8\">");
    h.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    h.push_str(&format!(
        "<title>{title}</title><style>{STYLE}</style></head><body><main>"
    ));
    h.push_str(&format!(
        "<header><div class=\"t\">{LOGO}<h1>{title}</h1></div><a class=\"btn\" href=\"?tar\">{DOWNLOAD}\
         이 폴더 통째로 받기 (.tar)</a></header>"
    ));
    // 경로: 앞 조각은 링크, 마지막은 굵게
    h.push_str("<nav>");
    let root_label = escape_html(root_label);
    if parts.is_empty() {
        h.push_str(&format!("<b>{root_label}</b>"));
    } else {
        h.push_str(&format!("<a href=\"/\">{root_label}</a>"));
        for (i, name) in here.iter().enumerate() {
            h.push_str("<span>›</span>");
            if i + 1 == here.len() {
                h.push_str(&format!("<b>{name}</b>"));
            } else {
                h.push_str(&format!(
                    "<a href=\"{}\">{name}</a>",
                    href(&parts[..=i], true)
                ));
            }
        }
    }
    h.push_str("</nav><div class=\"list\"><div class=\"row head\"><span>이름</span><span>크기</span><span>수정한 날</span></div>");
    if !parts.is_empty() {
        h.push_str(&format!(
            "<a class=\"row\" href=\"../\"><span class=\"n\">{FOLDER}<span>..</span></span><span></span><span></span></a>"
        ));
    }
    for r in rows {
        let name = escape_html(&r.name.to_string_lossy());
        let link = percent_encode(r.name.as_bytes());
        let (icon, link, size) = if r.dir {
            (FOLDER, format!("{link}/"), String::new())
        } else {
            (FILE, link, fmt_size(r.size))
        };
        h.push_str(&format!(
            "<a class=\"row\" href=\"{link}\"><span class=\"n\">{icon}<span>{name}</span></span><span>{size}</span>\
             <span>{}</span></a>",
            time_html(r.mtime)
        ));
    }
    h.push_str("</div></main>");
    if let Some(n) = nonce {
        h.push_str(&format!("<script nonce=\"{n}\">{LOCAL_TIME}</script>"));
    }
    h.push_str("</body></html>\n");
    h
}

fn send_listing(
    stream: &TcpStream,
    cfg: &Config,
    found: &Found,
    head_only: bool,
) -> io::Result<()> {
    let rows = match list(&found.fs) {
        Ok(r) => r,
        Err(_) => return send_error(stream, Status::Internal, head_only),
    };
    let nonce = nonce();
    let label = String::from_utf8_lossy(&root_name(&cfg.root)).into_owned();
    let body = listing_html(&cfg.title, &label, &found.parts, &rows, nonce.as_deref());
    let script = nonce.map_or_else(|| "'none'".to_string(), |n| format!("'nonce-{n}'"));
    let csp = format!(
        "default-src 'none'; style-src 'unsafe-inline'; script-src {script}; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'none'"
    );
    let mut w = BufWriter::new(stream);
    write_head(
        &mut w,
        Status::Ok,
        &[
            ("Content-Type", "text/html; charset=utf-8".into()),
            ("Content-Length", body.len().to_string()),
            ("Content-Security-Policy", csp),
        ],
    )?;
    if !head_only {
        w.write_all(body.as_bytes())?;
    }
    w.flush()
}

// --- tar ----------------------------------------------------------------------------------------------------------

/// POSIX pax(ustar + 확장 머리) 쓰개. 긴 이름, ASCII 밖의 이름, 8 GiB 넘는 크기는 확장 머리로 적는다
pub struct Tar<W: Write> {
    w: W,
}

const BLOCK: usize = 512;
/// ustar 크기 칸(8진 11자리)에 들어가는 가장 큰 값
const USTAR_MAX_SIZE: u64 = 0o77_777_777_777;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Dir,
    Link,
}

impl<W: Write> Tar<W> {
    pub fn new(w: W) -> Self {
        Self { w }
    }

    /// dir과 그 아래를 archive 이름 아래에 넣는다. 심볼릭 링크는 링크로 넣고 따라가지 않는다.
    /// 소켓, FIFO, 장치 파일은 건너뛴다. 읽다 실패하면 거기서 멈춘다(받는 쪽은 잘린 tar를 받는다)
    pub fn add_tree(&mut self, dir: &Path, archive: &[u8]) -> io::Result<()> {
        let mut stack = vec![(dir.to_path_buf(), archive.to_vec())];
        while let Some((fs, name)) = stack.pop() {
            let m = fs.symlink_metadata()?;
            let ft = m.file_type();
            if ft.is_dir() {
                let mut dname = name.clone();
                dname.push(b'/');
                self.header(&dname, Kind::Dir, m.mode(), 0, m.mtime(), b"")?;
                let mut kids: Vec<OsString> = std::fs::read_dir(&fs)?
                    .map(|e| e.map(|e| e.file_name()))
                    .collect::<io::Result<_>>()?;
                // 뒤에서부터 꺼내므로 거꾸로 쌓아 이름 차례로 나오게 한다
                kids.sort_by(|a, b| b.cmp(a));
                for k in kids {
                    let mut kn = dname.clone();
                    kn.extend_from_slice(k.as_bytes());
                    stack.push((fs.join(&k), kn));
                }
            } else if ft.is_symlink() {
                let target = std::fs::read_link(&fs)?.into_os_string().into_vec();
                self.header(&name, Kind::Link, m.mode(), 0, m.mtime(), &target)?;
            } else if ft.is_file() {
                self.file(&fs, &name, &m)?;
            }
        }
        Ok(())
    }

    fn file(&mut self, fs: &Path, name: &[u8], m: &Metadata) -> io::Result<()> {
        let f = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(fs)?;
        let size = f.metadata()?.len();
        self.header(name, Kind::File, m.mode(), size, m.mtime(), b"")?;
        let n = io::copy(&mut f.take(size), &mut self.w)?;
        if n != size {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("{} shrank", fs.display()),
            ));
        }
        self.pad(size)
    }

    fn pad(&mut self, size: u64) -> io::Result<()> {
        let rem = (size % BLOCK as u64) as usize;
        if rem != 0 {
            self.w.write_all(&[0u8; BLOCK][..BLOCK - rem])?;
        }
        Ok(())
    }

    fn header(
        &mut self,
        name: &[u8],
        kind: Kind,
        mode: u32,
        size: u64,
        mtime: i64,
        link: &[u8],
    ) -> io::Result<()> {
        let mtime = mtime.max(0) as u64;
        let mut pax = Vec::new();
        if name.len() > 100 || !name.is_ascii() {
            pax_record(&mut pax, "path", name);
        }
        if link.len() > 100 || !link.is_ascii() {
            pax_record(&mut pax, "linkpath", link);
        }
        if size > USTAR_MAX_SIZE {
            pax_record(&mut pax, "size", size.to_string().as_bytes());
        }
        if !pax.is_empty() {
            let mut pname = b"PaxHeader/".to_vec();
            pname.extend(ascii_prefix(name, 90));
            let h = ustar(&pname, b'x', 0o644, pax.len() as u64, mtime, b"");
            self.w.write_all(&h)?;
            self.w.write_all(&pax)?;
            self.pad(pax.len() as u64)?;
        }
        let flag = match kind {
            Kind::File => b'0',
            Kind::Link => b'2',
            Kind::Dir => b'5',
        };
        let h = ustar(
            &ascii_prefix(name, 100),
            flag,
            mode & 0o777,
            size.min(USTAR_MAX_SIZE),
            mtime,
            &ascii_prefix(link, 100),
        );
        self.w.write_all(&h)
    }

    /// 끝 표시(빈 블록 둘)를 쓰고 안의 쓰개를 돌려준다
    pub fn finish(mut self) -> io::Result<W> {
        self.w.write_all(&[0u8; BLOCK * 2])?;
        Ok(self.w)
    }
}

/// 확장 머리가 진짜 이름을 들고 있을 때 ustar 칸에 넣을 대신 이름: 앞에서부터 ASCII만, max바이트까지
fn ascii_prefix(b: &[u8], max: usize) -> Vec<u8> {
    if b.len() <= max && b.is_ascii() {
        return b.to_vec();
    }
    b.iter()
        .map(|&c| if c.is_ascii() && c != 0 { c } else { b'_' })
        .take(max)
        .collect()
}

/// "길이 열쇠=값\n". 길이는 자기 자릿수까지 센다
fn pax_record(out: &mut Vec<u8>, key: &str, value: &[u8]) {
    let base = key.len() + value.len() + 3;
    let mut len = base + digits(base);
    if digits(len) != digits(base) {
        len = base + digits(len);
    }
    out.extend_from_slice(format!("{len} {key}=").as_bytes());
    out.extend_from_slice(value);
    out.push(b'\n');
}

fn digits(n: usize) -> usize {
    n.to_string().len()
}

fn ustar(name: &[u8], flag: u8, mode: u32, size: u64, mtime: u64, link: &[u8]) -> [u8; BLOCK] {
    let mut h = [0u8; BLOCK];
    h[..name.len()].copy_from_slice(name);
    octal(&mut h[100..108], u64::from(mode));
    octal(&mut h[108..116], 0); // uid
    octal(&mut h[116..124], 0); // gid
    octal(&mut h[124..136], size);
    octal(&mut h[136..148], mtime.min(0o77_777_777_777));
    h[156] = flag;
    h[157..157 + link.len()].copy_from_slice(link);
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    // 검사합: 검사합 칸을 공백으로 보고 더한다. 6자리 8진, NUL, 공백
    h[148..156].fill(b' ');
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    let s = format!("{sum:06o}\0 ");
    h[148..156].copy_from_slice(s.as_bytes());
    h
}

/// 칸 길이-1 자리의 0 채운 8진수와 NUL
fn octal(field: &mut [u8], v: u64) {
    let w = field.len() - 1;
    let s = format!("{v:0w$o}");
    field[..w].copy_from_slice(&s.as_bytes()[s.len() - w..]);
    field[w] = 0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("share-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn percent_round_trip() {
        let name = "견적서 최종 (1)&.pdf".as_bytes();
        let enc = percent_encode(name);
        assert!(enc.is_ascii() && !enc.contains(' ') && !enc.contains('&'));
        assert_eq!(percent_decode(&enc).unwrap(), name);
        assert_eq!(percent_decode("/a%2Fb").unwrap(), b"/a/b");
        assert_eq!(
            percent_decode("a+b").unwrap(),
            b"a+b",
            "+는 공백이 아니다(경로)"
        );
        assert!(percent_decode("%").is_none());
        assert!(percent_decode("%4").is_none());
        assert!(percent_decode("%zz").is_none());
        assert!(percent_decode("%+1").is_none(), "부호는 16진 숫자가 아니다");
        assert_eq!(percent_encode(b"\xff/"), "%FF%2F");
    }

    #[test]
    fn html_escape() {
        assert_eq!(escape_html("<b>\"&'"), "&lt;b&gt;&quot;&amp;&#39;");
        assert_eq!(escape_html("사진"), "사진");
    }

    #[test]
    fn request_parsing() {
        let r =
            parse(b"GET /%EB%AC%B8%EC%84%9C/?tar HTTP/1.1\r\nHost: 172.16.42.1\r\nUser-Agent: x")
                .unwrap();
        assert_eq!(r.path, "/문서/".as_bytes());
        assert!(r.tar && !r.head_only);
        assert_eq!(r.host.as_deref(), Some("172.16.42.1"));
        assert!(parse(b"HEAD / HTTP/1.0").unwrap().head_only);
        assert_eq!(parse(b"POST / HTTP/1.1"), Err(Status::Method));
        assert_eq!(parse(b"GET http://x/ HTTP/1.1"), Err(Status::BadRequest));
        assert_eq!(parse(b"GET / HTTP/2"), Err(Status::BadRequest));
        assert_eq!(parse(b"GET /a b HTTP/1.1"), Err(Status::BadRequest));
        assert_eq!(parse(b"GET /a%00 HTTP/1.1"), Err(Status::BadRequest));
        assert_eq!(parse(b"GET"), Err(Status::BadRequest));
        assert_eq!(parse(b"\xff"), Err(Status::BadRequest));
        assert!(!parse(b"GET /?star HTTP/1.1").unwrap().tar);
    }

    #[test]
    fn head_reading_limits() {
        let mut ok: &[u8] = b"GET / HTTP/1.1\r\nHost: a\r\n\r\nbody";
        assert_eq!(
            read_head(&mut ok).unwrap().unwrap(),
            b"GET / HTTP/1.1\r\nHost: a"
        );
        let mut empty: &[u8] = b"";
        assert_eq!(read_head(&mut empty), Ok(None));
        let mut cut: &[u8] = b"GET / HTTP/1.1\r\n";
        assert_eq!(read_head(&mut cut), Err(Status::BadRequest));
        let big = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(MAX_HEAD));
        assert_eq!(read_head(&mut big.as_bytes()), Err(Status::TooLarge));
        // 빈 줄이 읽기 조각 경계에 걸쳐도 찾는다
        struct Drip<'a>(&'a [u8]);
        impl Read for Drip<'_> {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                let n = self.0.len().min(1).min(b.len());
                b[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        assert_eq!(
            read_head(&mut Drip(b"GET / HTTP/1.1\r\n\r\n"))
                .unwrap()
                .unwrap(),
            b"GET / HTTP/1.1"
        );
    }

    #[test]
    fn host_list() {
        assert_eq!(
            allowed_hosts("172.16.42.1:80".parse().unwrap()),
            Some(vec![
                "172.16.42.1:80".to_string(),
                "172.16.42.1".to_string()
            ])
        );
        assert_eq!(
            allowed_hosts("127.0.0.1:8080".parse().unwrap()),
            Some(vec!["127.0.0.1:8080".to_string()])
        );
        assert_eq!(allowed_hosts("0.0.0.0:80".parse().unwrap()), None);
    }

    #[test]
    fn resolve_stays_inside_and_skips_links() {
        let root = tmp("resolve");
        std::fs::create_dir(root.join("a")).unwrap();
        std::fs::write(root.join("a/b.txt"), b"hi").unwrap();
        symlink("/etc", root.join("etc")).unwrap();
        symlink("b.txt", root.join("a/c.txt")).unwrap();

        let f = resolve(&root, b"/a/b.txt").unwrap();
        assert!(f.meta.is_file() && !f.slash);
        assert_eq!(f.parts, [OsString::from("a"), OsString::from("b.txt")]);
        let d = resolve(&root, b"/a/").unwrap();
        assert!(d.meta.is_dir() && d.slash);
        assert!(resolve(&root, b"/").unwrap().parts.is_empty());
        assert!(!resolve(&root, b"/a").unwrap().slash);
        for bad in [
            &b"/../etc/passwd"[..],
            b"/a/../a/b.txt",
            b"/./a",
            b"//a",
            b"/a//b.txt",
            b"/etc/passwd",
            b"/etc",
            b"/a/c.txt",
            b"/a/b.txt/",
            b"/a/b.txt/x",
            b"/nope",
        ] {
            assert_eq!(
                resolve(&root, bad).unwrap_err(),
                Status::NotFound,
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
        assert_eq!(resolve(&root, b"a").unwrap_err(), Status::BadRequest);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn sizes_like_finder() {
        assert_eq!(fmt_size(0), "0 B");
        assert_eq!(fmt_size(999), "999 B");
        assert_eq!(fmt_size(1000), "1 KB");
        assert_eq!(fmt_size(4096), "4 KB");
        assert_eq!(fmt_size(999_499), "999 KB");
        assert_eq!(fmt_size(999_500), "1.0 MB", "반올림해 1000 KB가 되면 MB로");
        assert_eq!(fmt_size(1_200_000), "1.2 MB");
        assert_eq!(fmt_size(34_600_000), "34.6 MB");
        assert_eq!(fmt_size(999_949_999), "999.9 MB");
        assert_eq!(fmt_size(999_950_000), "1.0 GB");
        assert_eq!(fmt_size(u64::MAX), "18446.7 PB");
    }

    #[test]
    fn civil_dates() {
        assert_eq!(utc(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(utc(1_796_722_800), (2026, 12, 8, 9, 40, 0));
        assert_eq!(utc(951_868_799), (2000, 2, 29, 23, 59, 59));
        assert_eq!(utc(4_107_542_400), (2100, 3, 1, 0, 0, 0));
        assert_eq!(utc(-1), (1969, 12, 31, 23, 59, 59));
        assert!(
            time_html(1_796_722_800)
                .contains("datetime=\"2026-12-08T09:40:00Z\">2026-12-08 09:40 UTC<")
        );
    }

    #[test]
    fn listing_escapes_names_and_links() {
        let rows = vec![
            Row {
                name: "사진".into(),
                dir: true,
                size: 0,
                mtime: 0,
            },
            Row {
                name: "<img src=x onerror=alert(1)>.txt".into(),
                dir: false,
                size: 4096,
                mtime: 0,
            },
            Row {
                name: OsString::from_vec(b"bad\xffname".to_vec()),
                dir: false,
                size: 1,
                mtime: 0,
            },
        ];
        let parts = [OsString::from("wlzerd"), OsString::from("문서 & 메모")];
        let h = listing_html("TB375FC의 파일", "home", &parts, &rows, Some("abc"));
        assert!(!h.contains("<img"));
        assert!(h.contains("&lt;img src=x onerror=alert(1)&gt;.txt"));
        assert!(h.contains("href=\"%3Cimg%20src%3Dx%20onerror%3Dalert%281%29%3E.txt\""));
        assert!(
            h.contains("href=\"%EC%82%AC%EC%A7%84/\""),
            "폴더는 /로 끝난다"
        );
        assert!(
            h.contains("href=\"bad%FFname\""),
            "UTF-8이 아닌 이름도 그대로 가리킨다"
        );
        assert!(h.contains("<a href=\"/\">home</a><span>›</span><a href=\"/wlzerd/\">wlzerd</a>"));
        assert!(h.contains("<b>문서 &amp; 메모</b>"));
        assert!(h.contains("href=\"../\""));
        assert!(h.contains("<script nonce=\"abc\">"));
        assert_eq!(h.matches("<script").count(), 1);
        // 맨 위에서는 ..가 없고 경로는 굵은 home 하나
        let top = listing_html("t", "home", &[], &rows, None);
        assert!(!top.contains("href=\"../\"") && top.contains("<nav><b>home</b></nav>"));
        assert!(!top.contains("<script"));
    }

    #[test]
    fn list_orders_folders_first_and_hides_links() {
        let root = tmp("list");
        std::fs::write(root.join("b.txt"), b"x").unwrap();
        std::fs::write(root.join("A.txt"), b"xy").unwrap();
        std::fs::create_dir(root.join("z")).unwrap();
        symlink("/", root.join("link")).unwrap();
        let rows = list(&root).unwrap();
        let names: Vec<_> = rows
            .iter()
            .map(|r| r.name.to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["z", "A.txt", "b.txt"]);
        assert_eq!(rows[1].size, 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn disposition_has_ascii_and_utf8_names() {
        assert_eq!(
            disposition("발표 \"v2\".key".as_bytes()),
            "attachment; filename=\"__ _v2_.key\"; filename*=UTF-8''%EB%B0%9C%ED%91%9C%20%22v2%22.key"
        );
    }

    #[test]
    fn pax_record_length_counts_itself() {
        let mut v = Vec::new();
        pax_record(&mut v, "path", b"abc");
        assert_eq!(v, b"12 path=abc\n");
        // 자릿수가 바뀌는 경계: 9+1 → 10, 그래서 11이 된다
        for n in 0..200 {
            let mut v = Vec::new();
            pax_record(&mut v, "path", &vec![b'x'; n]);
            let sp = v.iter().position(|&c| c == b' ').unwrap();
            let len: usize = std::str::from_utf8(&v[..sp]).unwrap().parse().unwrap();
            assert_eq!(len, v.len(), "n={n}");
        }
    }

    #[test]
    fn ustar_header_fields_and_checksum() {
        let h = ustar(b"a/b.txt", b'0', 0o644, 5, 1_796_722_800, b"");
        assert_eq!(&h[..7], b"a/b.txt");
        assert_eq!(&h[100..108], b"0000644\0");
        assert_eq!(&h[124..136], b"00000000005\0");
        assert_eq!(&h[257..265], b"ustar\x0000");
        let stored = u32::from_str_radix(std::str::from_utf8(&h[148..154]).unwrap(), 8).unwrap();
        let mut c = h;
        c[148..156].fill(b' ');
        assert_eq!(stored, c.iter().map(|&b| u32::from(b)).sum::<u32>());
        assert_eq!(h[154], 0);
        assert_eq!(h[155], b' ');
    }

    fn have_tar() -> bool {
        std::process::Command::new("tar")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    }

    /// tar -tv 목록. 이름을 8진 이스케이프 없이 받는다
    fn tar_list(archive: &Path) -> String {
        let o = std::process::Command::new("tar")
            .args(["--quoting-style=literal", "-tvf"])
            .arg(archive)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    }

    fn sample_tree(root: &Path) {
        std::fs::create_dir_all(root.join("문서/빈 폴더")).unwrap();
        std::fs::write(root.join("문서/견적서_최종.pdf"), vec![7u8; 1300]).unwrap();
        std::fs::write(root.join("문서/empty"), b"").unwrap();
        std::fs::write(root.join("문서/exact"), vec![1u8; 512]).unwrap();
        let long = "긴이름".repeat(20) + ".txt";
        std::fs::write(root.join("문서").join(&long), b"long").unwrap();
        symlink("견적서_최종.pdf", root.join("문서/link")).unwrap();
        // 따라가면 안 되는 링크(밖을 가리킨다)
        symlink("/etc", root.join("문서/etc")).unwrap();
    }

    #[test]
    fn tar_extracts_with_system_tar() {
        if !have_tar() {
            eprintln!("tar가 없어 건너뛴다");
            return;
        }
        let root = tmp("tar");
        sample_tree(&root);
        let mut tar = Tar::new(Vec::new());
        tar.add_tree(&root.join("문서"), "문서".as_bytes()).unwrap();
        let bytes = tar.finish().unwrap();
        assert_eq!(bytes.len() % BLOCK, 0);
        let archive = root.join("out.tar");
        std::fs::write(&archive, &bytes).unwrap();
        let out = root.join("out");
        std::fs::create_dir(&out).unwrap();
        let st = std::process::Command::new("tar")
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&out)
            .status()
            .unwrap();
        assert!(st.success());
        let got = out.join("문서");
        assert_eq!(
            std::fs::read(got.join("견적서_최종.pdf")).unwrap(),
            vec![7u8; 1300]
        );
        assert_eq!(std::fs::read(got.join("empty")).unwrap(), b"");
        assert_eq!(std::fs::read(got.join("exact")).unwrap(), vec![1u8; 512]);
        assert_eq!(
            std::fs::read(got.join("긴이름".repeat(20) + ".txt")).unwrap(),
            b"long"
        );
        assert!(got.join("빈 폴더").is_dir());
        assert_eq!(
            std::fs::read_link(got.join("link")).unwrap(),
            Path::new("견적서_최종.pdf")
        );
        // 바뀐 곳(2026-12-09): 예전에는 etc/passwd를 lstat했는데, 그러면 중간의 etc 링크를 따라가 호스트의 /etc/passwd를 보고
        // 실패했다(맥 빌드 VM). 풀린 etc 자체가 폴더가 아닌지와, 목록에 etc 아래 항목이 없는지 본다
        assert!(
            !got.join("etc").symlink_metadata().unwrap().is_dir(),
            "밖을 가리키는 링크를 따라가지 않았다"
        );
        // 밖을 가리키는 링크는 tar에 따라 링크나 파일로 풀린다. 목록으로 링크로만 넣었는지 본다
        let list = tar_list(&archive);
        assert!(list.contains("문서/etc -> /etc"), "{list}");
        assert!(!list.contains("문서/etc/"), "{list}");
        assert!(
            list.contains(&format!("문서/{} ", "긴이름".repeat(20) + ".txt"))
                || list.contains(&format!("문서/{}\n", "긴이름".repeat(20) + ".txt")),
            "{list}"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// 서버를 띄우고 요청 하나를 보내 (머리, 몸) 을 받는다
    fn get(addr: SocketAddr, raw: &str) -> (String, Vec<u8>) {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        let end = find(&all, b"\r\n\r\n").expect("응답 머리");
        (
            String::from_utf8(all[..end].to_vec()).unwrap(),
            all[end + 4..].to_vec(),
        )
    }

    #[test]
    fn server_end_to_end() {
        let root = tmp("serve");
        sample_tree(&root);
        std::fs::write(root.join("<b>&\".txt"), b"x").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let r = root.clone();
        std::thread::spawn(move || run(listener, &r, "TB375FC"));
        let host = format!("Host: {addr}");
        let req = |path: &str| format!("GET {path} HTTP/1.1\r\n{host}\r\n\r\n");

        let (h, body) = get(addr, &req("/"));
        assert!(h.starts_with("HTTP/1.1 200 OK"), "{h}");
        assert!(h.contains("Content-Security-Policy: default-src 'none'"));
        assert!(h.contains("Connection: close"));
        let body = String::from_utf8(body).unwrap();
        assert!(body.contains("<h1>TB375FC의 파일</h1>"));
        assert!(body.contains("&lt;b&gt;&amp;&quot;.txt"));
        assert!(body.contains(&format!("<b>{}</b>", root_label(&root))));

        // 폴더는 /로 끝나는 곳으로 옮긴다
        let (h, _) = get(addr, &req("/%EB%AC%B8%EC%84%9C"));
        assert!(h.starts_with("HTTP/1.1 301"), "{h}");
        assert!(h.contains("Location: /%EB%AC%B8%EC%84%9C/"));

        let (h, body) = get(
            addr,
            &req("/%EB%AC%B8%EC%84%9C/%EA%B2%AC%EC%A0%81%EC%84%9C_%EC%B5%9C%EC%A2%85.pdf"),
        );
        assert!(
            h.contains("Content-Length: 1300") && h.contains("filename*=UTF-8''"),
            "{h}"
        );
        assert_eq!(body, vec![7u8; 1300]);

        // HEAD는 머리만
        let (h, body) = get(
            addr,
            &format!("HEAD /%EB%AC%B8%EC%84%9C/exact HTTP/1.1\r\n{host}\r\n\r\n"),
        );
        assert!(h.contains("Content-Length: 512") && body.is_empty());

        for (path, want) in [
            ("/../../etc/passwd", "404"),
            ("/%2e%2e/%2e%2e/etc/passwd", "404"),
            ("/%EB%AC%B8%EC%84%9C/etc/passwd", "404"),
            ("/%EB%AC%B8%EC%84%9C/link", "404"),
            ("/x%00", "400"),
        ] {
            let (h, _) = get(addr, &req(path));
            assert!(h.starts_with(&format!("HTTP/1.1 {want}")), "{path}: {h}");
        }
        let (h, _) = get(addr, &format!("POST / HTTP/1.1\r\n{host}\r\n\r\n"));
        assert!(h.starts_with("HTTP/1.1 405") && h.contains("Allow: GET, HEAD"));
        // 다른 이름으로 온 요청(DNS 리바인딩)과 Host가 없는 요청은 거절
        let (h, _) = get(addr, "GET / HTTP/1.1\r\nHost: evil.example\r\n\r\n");
        assert!(h.starts_with("HTTP/1.1 403"), "{h}");
        let (h, _) = get(addr, "GET / HTTP/1.0\r\n\r\n");
        assert!(h.starts_with("HTTP/1.1 403"), "{h}");

        if have_tar() {
            let (h, body) = get(addr, &req("/%EB%AC%B8%EC%84%9C/?tar"));
            assert!(
                h.contains("application/x-tar")
                    && h.contains("filename*=UTF-8''%EB%AC%B8%EC%84%9C.tar"),
                "{h}"
            );
            let archive = root.join("got.tar");
            std::fs::write(&archive, &body).unwrap();
            let list = tar_list(&archive);
            assert!(
                list.contains("문서/견적서_최종.pdf") && list.contains("문서/빈 폴더/"),
                "{list}"
            );
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn root_label(root: &Path) -> String {
        String::from_utf8(root_name(root)).unwrap()
    }
}

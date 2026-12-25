// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 설치 모드에서 컴퓨터(fastboot.rs의 스레드)와 화면(install.rs)이 함께 보는 상태. 컴퓨터가 청할 수 있는 것은 여기서
//! 정한다. 디스크에 바로 쓰는 것은 화면이 받기를 연 뒤의 이미지 파일 하나뿐이고, 나머지는 청으로 남겨 화면이 다룬다.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::fastboot::{Host, MAX_DOWNLOAD};
use crate::gpt;

/// 이미지로 받아들이는 크기
const IMAGE_SIZE: std::ops::RangeInclusive<u64> = (1 << 20)..=(16 << 30);

/// 설치할 이미지
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub version: String,
    pub size: u64,
    pub sha256: String,
}

impl Request {
    pub fn parse(version: &str, size: &str, sha256: &str) -> Result<Self, String> {
        // 판 이름은 images/<판>의 폴더 이름이 된다(recovery-action의 factory_name_ok와 같은 글자)
        let ok = |c: char| c.is_ascii_alphanumeric() || "._+-".contains(c);
        if !version.starts_with(|c: char| c.is_ascii_alphanumeric())
            || version.len() > 40
            || !version.chars().all(ok)
        {
            return Err("bad version".into());
        }
        let size = match size.parse() {
            Ok(n) if IMAGE_SIZE.contains(&n) => n,
            _ => return Err("bad image size".into()),
        };
        Ok(Self {
            version: version.into(),
            size,
            sha256: hash_arg(sha256)?,
        })
    }
}

fn hash_arg(s: &str) -> Result<String, String> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("bad sha256".into());
    }
    Ok(s.to_ascii_lowercase())
}

pub fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// 컴퓨터에 보이는 지금 상태(`getvar:state`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// 기기를 살펴보는 중
    Starting,
    /// 청을 기다린다
    Ready,
    /// 태블릿에서 확인을 기다린다
    Confirm,
    /// 저장 공간을 나누는 중
    Preparing,
    /// 이미지를 받는 중
    Receiving,
    /// 이미지를 다 받아 태블릿 혼자 마저 하는 중. 선을 빼도 된다
    Installing,
    Done,
    Failed,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            State::Starting => "starting",
            State::Ready => "ready",
            State::Confirm => "confirm",
            State::Preparing => "preparing",
            State::Receiving => "receiving",
            State::Installing => "installing",
            State::Done => "done",
            State::Failed => "failed",
        }
    }
}

struct Inner {
    state: State,
    /// 앞 일이 어떻게 끝났는지 한 낱말이나 까닭 한 줄(`getvar:detail`)
    detail: String,
    board: String,
    disk: Option<PathBuf>,
    /// 컴퓨터가 마지막으로 받아 간 파티션 표의 해시
    tables: Option<String>,
    seen: Option<Instant>,
    pending: u64,
    request: Option<Request>,
    asked: Option<Request>,
    cancelled: bool,
    image: Option<File>,
    offset: u64,
    /// 받은 것을 쓰지 못했다
    broken: Option<String>,
    /// USB를 띄우지 못했다
    usb: Option<String>,
}

/// 화면이 한 번에 보는 것
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// 마지막으로 말을 들은 뒤 지난 시간. 한 번도 없었으면 None
    pub quiet: Option<Duration>,
    pub asked: Option<Request>,
    pub cancelled: bool,
    /// 디스크에 쓴 크기와, 메모리에 받은 것까지 더한 크기
    pub written: u64,
    pub received: u64,
    pub broken: Option<String>,
    pub usb: Option<String>,
}

#[derive(Clone)]
pub struct Link(Arc<Mutex<Inner>>);

impl Link {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Inner {
            state: State::Starting,
            detail: String::new(),
            board: String::new(),
            disk: None,
            tables: None,
            seen: None,
            pending: 0,
            request: None,
            asked: None,
            cancelled: false,
            image: None,
            offset: 0,
            broken: None,
            usb: None,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_board(&self, board: &str, disk: Option<&Path>) {
        let mut l = self.lock();
        l.board = board.into();
        l.disk = disk.map(Path::to_path_buf);
    }

    pub fn usb_failed(&self, why: &str) {
        self.lock().usb = Some(why.into());
    }

    /// 상태를 바꾼다. 받던 파일은 닫는다
    pub fn set(&self, state: State, detail: &str) {
        let mut l = self.lock();
        l.state = state;
        l.detail = detail.into();
        l.image = None;
        l.pending = 0;
    }

    /// 이미지 받기를 연다. offset까지는 앞서 받아 둔 것이다
    pub fn receive(&self, path: &Path, request: Request, offset: u64) -> std::io::Result<()> {
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        file.set_len(offset)?;
        let mut l = self.lock();
        l.state = State::Receiving;
        l.detail.clear();
        l.request = Some(request);
        l.image = Some(file);
        l.offset = offset;
        l.pending = 0;
        Ok(())
    }

    /// 지금 모습. 청, 취소, 오류는 한 번만 준다
    pub fn look(&self) -> Seen {
        let mut l = self.lock();
        Seen {
            quiet: l.seen.map(|t| t.elapsed()),
            asked: l.asked.take(),
            cancelled: std::mem::take(&mut l.cancelled),
            written: l.offset,
            received: l.offset + l.pending,
            broken: l.broken.take(),
            usb: l.usb.take(),
        }
    }
}

impl Host for Link {
    fn seen(&mut self, pending: usize) {
        let mut l = self.lock();
        l.seen = Some(Instant::now());
        if l.image.is_some() {
            l.pending = pending as u64;
        }
    }

    fn var(&mut self, name: &str) -> Option<String> {
        let l = self.lock();
        let r = l.request.as_ref();
        Some(match name {
            "version" => "0.4".into(),
            "product" => "buntos-install".into(),
            "board" => l.board.clone(),
            "max-download-size" => format!("{MAX_DOWNLOAD:#x}"),
            // fastboot 명령이 쓰기 전에 묻는다. 슬롯도 논리 파티션도 없다
            n if n.starts_with("has-slot:") || n.starts_with("is-logical:") => "no".into(),
            "state" => l.state.word().into(),
            "detail" => l.detail.clone(),
            "image-version" => r?.version.clone(),
            "image-size" => r?.size.to_string(),
            "image-sha256" => r?.sha256.clone(),
            "image-offset" => l.offset.to_string(),
            _ => return None,
        })
    }

    fn tables(&mut self) -> Result<Vec<u8>, String> {
        let disk = self.lock().disk.clone().ok_or("no disk yet")?;
        let d = gpt::FileDisk::open(&disk, 512, false).map_err(|e| e.to_string())?;
        let (mut front, back) = gpt::save(&d)?;
        front.extend(back);
        self.lock().tables = Some(hex(&Sha256::digest(&front)));
        Ok(front)
    }

    fn begin(&mut self, args: &[&str]) -> Result<(), String> {
        let [version, size, sha, tables] = args else {
            return Err("usage: oem begin VERSION SIZE SHA256 TABLES-SHA256".into());
        };
        let r = Request::parse(version, size, sha)?;
        let mut l = self.lock();
        match l.state {
            State::Ready => {
                // 원래 파티션 표가 컴퓨터에 온전히 남은 뒤에만 지우기로 넘어간다
                if l.tables.as_deref() != Some(hash_arg(tables)?.as_str()) {
                    return Err("save the partition tables first".into());
                }
                l.state = State::Confirm;
                l.detail.clear();
            }
            State::Receiving if l.request.as_ref() == Some(&r) => return Ok(()),
            // 받던 것과 다른 이미지: 이미 확인을 받아 지운 뒤이므로 다시 묻지 않는다
            State::Receiving => {
                l.state = State::Preparing;
                l.image = None;
                l.pending = 0;
            }
            s => return Err(format!("not now: {}", s.word())),
        }
        l.asked = Some(r);
        Ok(())
    }

    fn cancel(&mut self) -> Result<(), String> {
        let mut l = self.lock();
        if l.state != State::Confirm {
            return Err("nothing to cancel".into());
        }
        l.cancelled = true;
        Ok(())
    }

    fn wants_data(&mut self) -> Result<(), String> {
        let l = self.lock();
        match l.image {
            Some(_) => Ok(()),
            None => Err(format!("not receiving: {}", l.state.word())),
        }
    }

    fn write(&mut self, offset: u64, data: &[u8]) -> Result<(), String> {
        let mut l = self.lock();
        let (Some(f), Some(r)) = (&l.image, &l.request) else {
            return Err(format!("not receiving: {}", l.state.word()));
        };
        if offset != l.offset {
            return Err(format!("expected offset {}", l.offset));
        }
        let end = offset + data.len() as u64;
        if end > r.size {
            return Err("past the end of the image".into());
        }
        // 크기가 곧 어디까지 받았는지이므로, 매체에 내려간 뒤에만 늘었다고 본다
        let f = f.try_clone().map_err(|e| e.to_string())?;
        drop(l);
        let done = f.write_all_at(data, offset).and_then(|()| f.sync_all());
        l = self.lock();
        l.pending = 0;
        match done {
            Ok(()) => {
                l.offset = end;
                // 다 받은 파일은 셸이 풀고 지운다. 쥐고 있으면 그 자리가 비지 않는다
                if l.request.as_ref().is_some_and(|r| r.size == end) {
                    l.image = None;
                }
                Ok(())
            }
            Err(e) => {
                l.image = None;
                l.broken = Some(format!("write image: {e}"));
                Err(e.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "aa11bb22cc33dd44ee55ff6600112233445566778899aabbccddeeff00112233";

    fn request(size: u64) -> Request {
        Request::parse("1.0.6", &size.to_string(), SHA).unwrap()
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("link-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn request_rejects_anything_that_is_not_a_plain_name() {
        let ok = |v: &str| Request::parse(v, "1048576", SHA).is_ok();
        for v in ["1.0.6", "1.0.6+r1002", "2027.1+rc1", "a"] {
            assert!(ok(v), "{v}");
        }
        for v in [
            "",
            ".",
            "..",
            "-x",
            "a/b",
            "a b",
            "1.0\n",
            "가",
            &"1".repeat(41),
        ] {
            assert!(!ok(v), "{v:?}");
        }
        for n in ["0", "-1", "1048575", "17179869185", "1e9", ""] {
            assert!(Request::parse("1", n, SHA).is_err(), "{n}");
        }
        assert!(Request::parse("1", "1048576", &SHA[1..]).is_err());
        assert!(Request::parse("1", "1048576", &"g".repeat(64)).is_err());
        let up = Request::parse("1", "1048576", &SHA.to_uppercase()).unwrap();
        assert_eq!(up.sha256, SHA);
    }

    #[test]
    fn nothing_is_erased_before_the_tables_are_saved() {
        let d = dir("tables");
        let disk = d.join("disk");
        // 표가 없는 디스크: 받아 갈 것이 없다
        std::fs::write(&disk, vec![0; 1 << 20]).unwrap();
        let mut l = Link::new();
        let args = ["1.0.6", "1048576", SHA, SHA];
        assert_eq!(l.begin(&args).unwrap_err(), "not now: starting");
        assert!(l.tables().is_err());
        l.set_board("lenovo-tb375fc", Some(&disk));
        l.set(State::Ready, "");
        assert!(l.tables().unwrap_err().contains("no signature"));
        assert_eq!(
            l.begin(&args).unwrap_err(),
            "save the partition tables first"
        );
        assert_eq!(l.look().asked, None);
        // 받아 간 것의 해시를 대면 화면에 청이 간다. 두 번째 청은 받지 않는다
        l.lock().tables = Some(SHA.into());
        l.begin(&args).unwrap();
        assert_eq!(l.var("state").unwrap(), "confirm");
        assert_eq!(l.begin(&args).unwrap_err(), "not now: confirm");
        assert_eq!(l.look().asked, Some(request(1 << 20)));
        assert_eq!(l.look().asked, None);
        assert!(l.wants_data().is_err());
        l.cancel().unwrap();
        assert!(l.look().cancelled);
        l.set(State::Ready, "cancelled");
        assert_eq!(l.var("detail").unwrap(), "cancelled");
        assert!(l.cancel().is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn pieces_go_in_order_and_resume() {
        let d = dir("pieces");
        let f = d.join("image");
        let mut l = Link::new();
        l.receive(&f, request(3 << 20), 0).unwrap();
        let mib = vec![7u8; 1 << 20];
        l.wants_data().unwrap();
        l.seen(1000);
        assert_eq!((l.look().written, l.look().received), (0, 1000));
        l.write(0, &mib).unwrap();
        assert_eq!(l.write(0, &mib).unwrap_err(), "expected offset 1048576");
        assert_eq!(
            l.write(2 << 20, &mib).unwrap_err(),
            "expected offset 1048576"
        );
        l.write(1 << 20, &mib).unwrap();
        assert_eq!(l.var("image-offset").unwrap(), "2097152");
        // 다시 켠 뒤: 파일 크기에서 잇는다. 그 뒤에 남은 쓰레기는 자른다
        std::fs::OpenOptions::new()
            .write(true)
            .open(&f)
            .unwrap()
            .set_len(5 << 20)
            .unwrap();
        let mut l = Link::new();
        l.receive(&f, request(3 << 20), 2 << 20).unwrap();
        assert_eq!(f.metadata().unwrap().len(), 2 << 20);
        let long = vec![7u8; (1 << 20) + 1];
        assert_eq!(
            l.write(2 << 20, &long).unwrap_err(),
            "past the end of the image"
        );
        l.write(2 << 20, &mib).unwrap();
        assert_eq!(l.look().written, 3 << 20);
        assert_eq!(std::fs::read(&f).unwrap(), vec![7u8; 3 << 20]);
        l.set(State::Installing, "");
        assert_eq!(
            l.write(3 << 20, &mib).unwrap_err(),
            "not receiving: installing"
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn another_image_replaces_a_partial_one_without_asking_again() {
        let d = dir("replace");
        let mut l = Link::new();
        l.receive(&d.join("image"), request(3 << 20), 0).unwrap();
        l.begin(&["1.0.6", "3145728", SHA, SHA]).unwrap();
        assert_eq!(l.look().asked, None, "같은 이미지면 그대로 이어 받는다");
        l.begin(&["1.0.7", "3145728", SHA, SHA]).unwrap();
        assert_eq!(l.look().asked.unwrap().version, "1.0.7");
        assert_eq!(l.var("state").unwrap(), "preparing");
        assert!(l.wants_data().is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }
}

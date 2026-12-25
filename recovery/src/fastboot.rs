// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 설치 모드가 컴퓨터와 말하는 규약. 부트로더와 같은 fastboot라서 설치 페이지(WebUSB)와 `fastboot` 명령이 그대로 말을
//! 건다. 여기는 말만 풀고, 무엇을 받아들일지는 `Host`(link.rs)가 정한다. USB는 ffs.rs다.
//!
//! | 말 | 뜻 |
//! |---|---|
//! | `getvar:<이름>` | 값 하나. 모르는 이름이면 FAIL |
//! | `getvar:echo:<글>` | 글을 그대로 돌려준다. 앞 연결이 남긴 답을 걸러 내고 말을 맞출 때 쓴다 |
//! | `oem tables` 다음 `upload` | 지금 파티션 표의 앞뒤 구역을 컴퓨터로 보낸다 |
//! | `oem begin <판> <크기> <이미지 sha256> <표 sha256>` | 설치를 청한다. 지우는 확인은 태블릿 화면에서 받는다 |
//! | `download:<크기>` 다음 `flash:image@<자리>` | 이미지 한 조각을 그 자리에 쓴다 |
//! | `oem cancel` | 아직 확인하지 않은 청을 거둔다 |

use std::io;

/// 한 번에 받는 크기. 부트로더의 128MiB보다 작게 잡아 메모리를 아끼고 끊겼을 때 다시 보낼 것을 줄인다
pub const MAX_DOWNLOAD: usize = 64 << 20;
/// 명령 한 줄의 한도(AOSP fastboot 규약)
pub const MAX_COMMAND: usize = 4096;
/// 답 한 줄의 한도. 예전 도구는 64바이트까지만 읽는다
const MAX_REPLY: usize = 256;

/// 컴퓨터와 이어진 길. 오류 종류로 뜻을 가른다
/// - `InvalidData`: 자료를 받는 중에 컴퓨터가 처음부터 다시 말을 걸었다
/// - 그 밖: 선이 빠졌다. 다음 `command`는 다시 이어질 때까지 기다린다
pub trait Pipe {
    fn command(&mut self) -> io::Result<Vec<u8>>;
    /// 정확히 len바이트를 buf에 받는다. 받는 대로 지금까지의 크기를 알린다
    fn receive(
        &mut self,
        buf: &mut Vec<u8>,
        len: usize,
        got: &mut dyn FnMut(usize),
    ) -> io::Result<()>;
    fn send(&mut self, data: &[u8]) -> io::Result<()>;
}

/// 말에 답하는 쪽
pub trait Host {
    /// 컴퓨터에서 무엇이 왔다(연결이 살아 있다). pending은 받았지만 아직 쓰지 않은 크기
    fn seen(&mut self, pending: usize);
    fn var(&mut self, name: &str) -> Option<String>;
    fn tables(&mut self) -> Result<Vec<u8>, String>;
    fn begin(&mut self, args: &[&str]) -> Result<(), String>;
    fn cancel(&mut self) -> Result<(), String>;
    /// 조각을 받기 전에 묻는다
    fn wants_data(&mut self) -> Result<(), String>;
    fn write(&mut self, offset: u64, data: &[u8]) -> Result<(), String>;
}

/// 말 하나를 받아 답한다. Err은 길의 오류이고, 부르는 쪽은 다시 부르기만 하면 된다
pub struct Session {
    /// download로 받아 아직 쓰지 않은 조각
    staged: Option<Vec<u8>>,
    /// oem tables로 준비해 아직 보내지 않은 것
    upload: Option<Vec<u8>>,
    buf: Vec<u8>,
}

impl Session {
    pub fn new() -> Self {
        Self {
            staged: None,
            upload: None,
            buf: Vec::new(),
        }
    }

    pub fn step(&mut self, p: &mut dyn Pipe, h: &mut dyn Host) -> io::Result<()> {
        let raw = p.command()?;
        h.seen(self.staged.as_ref().map_or(0, Vec::len));
        let Ok(cmd) = std::str::from_utf8(&raw) else {
            return fail(p, "unknown command");
        };
        let cmd = cmd.trim_end_matches('\0');
        if let Some(name) = cmd.strip_prefix("getvar:") {
            return match (name.strip_prefix("echo:"), h.var(name)) {
                (Some(text), _) => reply(p, "OKAY", text),
                (None, Some(v)) => reply(p, "OKAY", &v),
                (None, None) => fail(p, "unknown variable"),
            };
        }
        if let Some(hex) = cmd.strip_prefix("download:") {
            return self.download(p, h, hex);
        }
        if let Some(at) = cmd.strip_prefix("flash:") {
            let staged = self.staged.take();
            let r = match (at.strip_prefix("image@").map(str::parse), staged) {
                (Some(Ok(offset)), Some(data)) => {
                    let r = h.write(offset, &data);
                    self.buf = data;
                    r
                }
                (Some(Ok(_)), None) => Err("no data was downloaded".into()),
                _ => Err("only image@<offset> can be written".into()),
            };
            return done(p, r);
        }
        if cmd == "upload" {
            let Some(data) = self.upload.take() else {
                return fail(p, "nothing to upload");
            };
            reply(p, "DATA", &format!("{:08x}", data.len()))?;
            p.send(&data)?;
            return reply(p, "OKAY", "");
        }
        if let Some(oem) = cmd.strip_prefix("oem ") {
            let words: Vec<&str> = oem.split_ascii_whitespace().collect();
            let r = match words.as_slice() {
                ["tables"] => h.tables().map(|t| self.upload = Some(t)),
                ["begin", args @ ..] => h.begin(args),
                ["cancel"] => h.cancel(),
                _ => Err("unknown command".into()),
            };
            return done(p, r);
        }
        fail(p, "unknown command")
    }

    fn download(&mut self, p: &mut dyn Pipe, h: &mut dyn Host, hex: &str) -> io::Result<()> {
        self.staged = None;
        let len = match usize::from_str_radix(hex, 16) {
            Ok(n) if hex.len() <= 8 && (1..=MAX_DOWNLOAD).contains(&n) => n,
            _ => return fail(p, "bad download size"),
        };
        if let Err(e) = h.wants_data() {
            return fail(p, &e);
        }
        reply(p, "DATA", &format!("{len:08x}"))?;
        let mut buf = std::mem::take(&mut self.buf);
        buf.clear();
        match p.receive(&mut buf, len, &mut |n| h.seen(n)) {
            Ok(()) => {
                self.staged = Some(buf);
                reply(p, "OKAY", "")
            }
            Err(e) => {
                self.buf = buf;
                if e.kind() == io::ErrorKind::InvalidData {
                    return fail(p, "download interrupted");
                }
                Err(e)
            }
        }
    }
}

fn reply(p: &mut dyn Pipe, word: &str, text: &str) -> io::Result<()> {
    let mut s = format!("{word}{text}");
    while s.len() > MAX_REPLY {
        s.pop();
    }
    p.send(s.as_bytes())
}

fn fail(p: &mut dyn Pipe, text: &str) -> io::Result<()> {
    reply(p, "FAIL", text)
}

fn done(p: &mut dyn Pipe, r: Result<(), String>) -> io::Result<()> {
    match r {
        Ok(()) => reply(p, "OKAY", ""),
        Err(e) => fail(p, &e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// 컴퓨터가 보낼 것과 받은 것. None은 선이 빠짐이다
    #[derive(Default)]
    struct Wire {
        from_host: VecDeque<Option<Vec<u8>>>,
        to_host: Vec<Vec<u8>>,
    }

    impl Pipe for Wire {
        fn command(&mut self) -> io::Result<Vec<u8>> {
            self.from_host
                .pop_front()
                .flatten()
                .ok_or_else(|| io::ErrorKind::NotConnected.into())
        }
        fn receive(
            &mut self,
            buf: &mut Vec<u8>,
            len: usize,
            got: &mut dyn FnMut(usize),
        ) -> io::Result<()> {
            while buf.len() < len {
                let d = self.command()?;
                if d.len() > len - buf.len() || d.starts_with(b"getvar:") {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                buf.extend(d);
                got(buf.len());
            }
            Ok(())
        }
        fn send(&mut self, data: &[u8]) -> io::Result<()> {
            self.to_host.push(data.to_vec());
            Ok(())
        }
    }

    #[derive(Default)]
    struct Fake {
        seen: usize,
        most: usize,
        log: Vec<String>,
        refuse: bool,
    }

    impl Host for Fake {
        fn seen(&mut self, pending: usize) {
            self.seen += 1;
            self.most = self.most.max(pending);
        }
        fn var(&mut self, name: &str) -> Option<String> {
            match name {
                "state" => Some("ready".into()),
                "detail" => Some("가".repeat(200)),
                _ => None,
            }
        }
        fn tables(&mut self) -> Result<Vec<u8>, String> {
            Ok(vec![5; 300])
        }
        fn begin(&mut self, args: &[&str]) -> Result<(), String> {
            self.log.push(format!("begin {}", args.join(",")));
            Ok(())
        }
        fn cancel(&mut self) -> Result<(), String> {
            Err("nothing to cancel".into())
        }
        fn wants_data(&mut self) -> Result<(), String> {
            if self.refuse {
                return Err("not receiving".into());
            }
            Ok(())
        }
        fn write(&mut self, offset: u64, data: &[u8]) -> Result<(), String> {
            self.log.push(format!("write {offset}+{}", data.len()));
            Ok(())
        }
    }

    /// 컴퓨터의 말을 차례로 넣고 답을 글로 모은다
    fn talk(h: &mut Fake, says: &[Option<&[u8]>]) -> Vec<String> {
        let mut w = Wire {
            from_host: says.iter().map(|s| s.map(<[u8]>::to_vec)).collect(),
            ..Wire::default()
        };
        let mut s = Session::new();
        while !w.from_host.is_empty() {
            let _ = s.step(&mut w, h);
        }
        w.to_host
            .iter()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .collect()
    }

    #[test]
    fn variables_and_echo() {
        let mut h = Fake::default();
        let r = talk(
            &mut h,
            &[
                Some(b"getvar:state"),
                Some(b"getvar:nope"),
                Some(b"getvar:echo:a1b2"),
                Some(b"getvar:detail"),
                Some(b"\xff\xfe"),
                Some(b"boot"),
                Some(b"reboot-bootloader"),
            ],
        );
        assert_eq!(r[0], "OKAYready");
        assert_eq!(r[1], "FAILunknown variable");
        assert_eq!(r[2], "OKAYa1b2");
        assert!(r[3].len() <= MAX_REPLY && r[3].ends_with('가'));
        assert_eq!(r[4..], ["FAILunknown command"; 3]);
        assert_eq!(h.seen, 7);
    }

    #[test]
    fn a_piece_is_downloaded_then_written_once() {
        let mut h = Fake::default();
        let r = talk(
            &mut h,
            &[
                Some(b"flash:image@0"),
                Some(b"download:00000006"),
                Some(b"abc"),
                Some(b"def"),
                Some(b"flash:image@4096"),
                Some(b"flash:image@4096"),
            ],
        );
        assert_eq!(
            r,
            [
                "FAILno data was downloaded",
                "DATA00000006",
                "OKAY",
                "OKAY",
                "FAILno data was downloaded"
            ]
        );
        assert_eq!(h.log, ["write 4096+6"]);
        assert_eq!(h.most, 6);
    }

    #[test]
    fn only_the_image_can_be_written() {
        let mut h = Fake::default();
        for to in [
            "boot_b", "image", "image@", "image@-1", "image@1x", "userdata", "",
        ] {
            let flash = format!("flash:{to}");
            let r = talk(
                &mut h,
                &[
                    Some(b"download:00000001"),
                    Some(b"x"),
                    Some(flash.as_bytes()),
                ],
            );
            assert_eq!(r[2], "FAILonly image@<offset> can be written", "{to}");
        }
        assert!(h.log.is_empty());
    }

    #[test]
    fn download_limits() {
        let mut h = Fake::default();
        for n in ["0", "04000001", "ffffffff", "1000000000", "-1", "zz", ""] {
            let c = format!("download:{n}");
            assert_eq!(
                talk(&mut h, &[Some(c.as_bytes())]),
                ["FAILbad download size"],
                "{n}"
            );
        }
        h.refuse = true;
        assert_eq!(
            talk(&mut h, &[Some(b"download:00000004")]),
            ["FAILnot receiving"]
        );
    }

    #[test]
    fn a_new_page_can_take_over_a_broken_download() {
        let mut h = Fake::default();
        // 창을 닫았다 다시 열면 자료 자리에 새 말이 온다. 첫 말은 FAIL로 답하고 그다음부터 맞는다
        let r = talk(
            &mut h,
            &[
                Some(b"download:00000010"),
                Some(b"abcd"),
                Some(b"getvar:echo:77"),
                Some(b"getvar:echo:77"),
                Some(b"flash:image@0"),
            ],
        );
        assert_eq!(
            r,
            [
                "DATA00000010",
                "FAILdownload interrupted",
                "OKAY77",
                "FAILno data was downloaded"
            ]
        );
        // 선이 빠지면 답하지 않고 다음 연결을 기다린다
        let r = talk(
            &mut h,
            &[
                Some(b"download:00000010"),
                Some(b"abcd"),
                None,
                Some(b"getvar:state"),
            ],
        );
        assert_eq!(r, ["DATA00000010", "OKAYready"]);
    }

    #[test]
    fn tables_and_oem() {
        let mut h = Fake::default();
        let r = talk(
            &mut h,
            &[
                Some(b"upload"),
                Some(b"oem tables"),
                Some(b"upload"),
                Some(b"upload"),
                Some(b"oem begin 1.0.6  10 aa bb"),
                Some(b"oem cancel"),
                Some(b"oem unlock"),
            ],
        );
        assert_eq!(r[..3], ["FAILnothing to upload", "OKAY", "DATA0000012c"]);
        assert_eq!(r[3].len(), 300);
        assert_eq!(
            r[4..],
            [
                "OKAY",
                "FAILnothing to upload",
                "OKAY",
                "FAILnothing to cancel",
                "FAILunknown command"
            ]
        );
        assert_eq!(h.log, ["begin 1.0.6,10,aa,bb"]);
    }
}

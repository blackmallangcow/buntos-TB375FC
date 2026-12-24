// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 설치 모드의 USB. fastboot와 같은 인터페이스(0xff/0x42/0x03)와 벌크 끝점 둘을 가진 가젯을 configfs와 FunctionFS로
//! 만든다. Windows가 드라이버 설치 없이 WinUSB로 잡도록 Microsoft OS 설명자를 함께 낸다(호환 ID `WINUSB`, `fastboot`가
//! 쓰는 장치 인터페이스 GUID).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::fastboot::{MAX_COMMAND, Pipe};

const GADGETS: &str = "/sys/kernel/config/usb_gadget";
const MOUNT: &str = "/dev/usb-ffs/buntos";
/// 한 번에 읽는 크기. 가장 큰 패킷(1024)의 배수여야 한다
const CHUNK: usize = 128 * 1024;
const MAX_PACKET: usize = 1024;
const UDC_WAIT: Duration = Duration::from_secs(30);
const UDC_POLL: Duration = Duration::from_millis(200);

// --- 설명자 -----------------------------------------------------------------------------------------------------------
// include/uapi/linux/usb/functionfs.h

const DESCRIPTORS_MAGIC_V2: u32 = 3;
const STRINGS_MAGIC: u32 = 2;
const HAS_FS_DESC: u32 = 1;
const HAS_HS_DESC: u32 = 2;
const HAS_SS_DESC: u32 = 4;
const HAS_MS_OS_DESC: u32 = 8;

/// 속도 하나의 설명자: 인터페이스, 벌크 OUT(1), 벌크 IN(2). SuperSpeed는 끝점마다 짝 설명자가 붙는다
fn speed(max_packet: u16, companion: bool) -> Vec<u8> {
    let mut d = vec![9, 4, 0, 0, 2, 0xff, 0x42, 0x03, 1];
    for addr in [0x01, 0x82] {
        d.extend([7, 5, addr, 2]);
        d.extend(max_packet.to_le_bytes());
        d.push(0);
        if companion {
            d.extend([6, 0x30, 0, 0, 0, 0]);
        }
    }
    d
}

/// struct usb_os_desc_header와 그 내용
fn os_desc(index: u16, body: &[u8]) -> Vec<u8> {
    let mut d = vec![0];
    d.extend((11 + body.len() as u32).to_le_bytes());
    d.extend(0x0100u16.to_le_bytes());
    d.extend(index.to_le_bytes());
    d.extend(1u16.to_le_bytes());
    d.extend(body);
    d
}

fn descriptors() -> Vec<u8> {
    let mut compat = vec![0, 1];
    compat.extend(b"WINUSB\0\0");
    compat.extend([0; 8 + 6]);
    let (name, guid) = (
        b"DeviceInterfaceGUID\0",
        b"{F72FE0D4-CBCB-407D-8814-9ED673D0DD6B}\0",
    );
    let mut prop = (14 + name.len() as u32 + guid.len() as u32)
        .to_le_bytes()
        .to_vec();
    prop.extend(1u32.to_le_bytes());
    prop.extend((name.len() as u16).to_le_bytes());
    prop.extend(name);
    prop.extend((guid.len() as u32).to_le_bytes());
    prop.extend(guid);

    let mut b = Vec::new();
    for n in [3u32, 3, 5, 2] {
        b.extend(n.to_le_bytes());
    }
    b.extend(speed(64, false));
    b.extend(speed(512, false));
    b.extend(speed(1024, true));
    b.extend(os_desc(4, &compat));
    b.extend(os_desc(5, &prop));
    let mut d = Vec::new();
    d.extend(DESCRIPTORS_MAGIC_V2.to_le_bytes());
    d.extend((12 + b.len() as u32).to_le_bytes());
    d.extend((HAS_FS_DESC | HAS_HS_DESC | HAS_SS_DESC | HAS_MS_OS_DESC).to_le_bytes());
    d.extend(b);
    d
}

fn strings() -> Vec<u8> {
    let text = b"buntOS installer\0";
    let mut d = Vec::new();
    for n in [STRINGS_MAGIC, 16 + 2 + text.len() as u32, 1, 1] {
        d.extend(n.to_le_bytes());
    }
    d.extend(0x0409u16.to_le_bytes());
    d.extend(text);
    d
}

// --- 가젯 -------------------------------------------------------------------------------------------------------------

fn put(p: PathBuf, v: &str) -> Result<(), String> {
    fs::write(&p, v).map_err(|e| format!("usb: {}: {e}", p.display()))
}

fn dir(p: &Path) -> Result<(), String> {
    match fs::create_dir_all(p) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {
            Err(format!("usb: {}: {e}", p.display()))
        }
        _ => Ok(()),
    }
}

fn mount_ffs() -> Result<(), String> {
    dir(Path::new(MOUNT))?;
    let c = |s: &str| std::ffi::CString::new(s).expect("NUL 없음");
    let (src, dst, fs) = (c("buntos"), c(MOUNT), c("functionfs"));
    // SAFETY: 셋 다 호출 동안 살아 있는 NUL로 끝나는 글이다
    let r = unsafe { libc::mount(src.as_ptr(), dst.as_ptr(), fs.as_ptr(), 0, std::ptr::null()) };
    if r < 0 {
        return Err(format!("usb: functionfs: {}", io::Error::last_os_error()));
    }
    Ok(())
}

/// UDC가 나올 때까지 기다린다. 오래 걸리면 한 번 알리고 계속 기다린다
fn first_udc(slow: impl Fn(&str)) -> String {
    let mut waited = Duration::ZERO;
    loop {
        let found = fs::read_dir("/sys/class/udc")
            .ok()
            .and_then(|mut d| d.next())
            .and_then(Result::ok);
        if let Some(e) = found {
            return e.file_name().to_string_lossy().into_owned();
        }
        if waited == UDC_WAIT {
            slow("usb: no device controller");
        }
        std::thread::sleep(UDC_POLL);
        waited += UDC_POLL;
    }
}

pub struct Usb {
    out: File,
    into: File,
    buf: Vec<u8>,
}

impl Usb {
    /// 가젯을 만들어 컴퓨터에 보인다. product는 컴퓨터에 보이는 이름
    pub fn start(product: &str, slow: impl Fn(&str)) -> Result<Self, String> {
        let g = Path::new(GADGETS).join("buntos-install");
        dir(&g)?;
        for (k, v) in [
            ("idVendor", "0x1d6b"),
            ("idProduct", "0x0104"),
            // 평소 가젯(ACM + NCM)과 판 번호를 달리해 Windows가 앞서 본 드라이버를 되쓰지 않게 한다
            ("bcdDevice", "0x0200"),
            ("bcdUSB", "0x0200"),
        ] {
            put(g.join(k), v)?;
        }
        let s = g.join("strings/0x409");
        dir(&s)?;
        put(s.join("manufacturer"), "buntOS")?;
        put(s.join("product"), product)?;
        put(s.join("serialnumber"), "buntos-install")?;
        let c = g.join("configs/c.1");
        dir(&c.join("strings/0x409"))?;
        put(c.join("strings/0x409/configuration"), "install")?;
        put(c.join("MaxPower"), "500")?;
        let f = g.join("functions/ffs.buntos");
        dir(&f)?;
        put(g.join("os_desc/use"), "1")?;
        put(g.join("os_desc/b_vendor_code"), "0x01")?;
        put(g.join("os_desc/qw_sign"), "MSFT100")?;
        for (from, to) in [(&f, c.join("ffs.buntos")), (&c, g.join("os_desc/c.1"))] {
            std::os::unix::fs::symlink(from, &to)
                .or_else(|e| match e.kind() {
                    io::ErrorKind::AlreadyExists => Ok(()),
                    _ => Err(e),
                })
                .map_err(|e| format!("usb: {}: {e}", to.display()))?;
        }
        mount_ffs()?;

        let m = Path::new(MOUNT);
        let err = |e: io::Error| format!("usb: descriptors: {e}");
        let mut ep0 = OpenOptions::new()
            .read(true)
            .write(true)
            .open(m.join("ep0"))
            .map_err(err)?;
        ep0.write_all(&descriptors()).map_err(err)?;
        ep0.write_all(&strings()).map_err(err)?;
        let ep = |n: &str, w: bool| {
            OpenOptions::new()
                .read(!w)
                .write(w)
                .open(m.join(n))
                .map_err(err)
        };
        let (out, into) = (ep("ep1", false)?, ep("ep2", true)?);
        std::thread::spawn(move || control(ep0));
        put(g.join("UDC"), &first_udc(slow))?;
        Ok(Self {
            out,
            into,
            buf: vec![0; CHUNK],
        })
    }
}

/// ep0의 사건을 비운다. 우리에게 온 제어 전송은 아는 것이 없으므로 반대 방향으로 열어 거절(stall)한다
fn control(mut ep0: File) {
    let mut e = [0u8; 12 * 4];
    loop {
        match ep0.read(&mut e) {
            Ok(n) => {
                for ev in e[..n].as_chunks::<12>().0 {
                    // struct usb_functionfs_event: 앞 8바이트가 제어 요청, 다음이 종류(4 = SETUP)
                    if ev[8] == 4 {
                        let _ = match ev[0] & 0x80 {
                            0 => ep0.write(&[]),
                            _ => ep0.read(&mut []),
                        };
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

impl Pipe for Usb {
    fn command(&mut self) -> io::Result<Vec<u8>> {
        // 이어지지 않았으면 커널이 이어질 때까지 재운다. 빠지는 순간의 오류로 바쁘게 돌지 않게 잠깐 쉰다
        let n = self
            .out
            .read(&mut self.buf[..MAX_COMMAND])
            .inspect_err(|_| std::thread::sleep(Duration::from_millis(100)))?;
        Ok(self.buf[..n].to_vec())
    }

    fn receive(
        &mut self,
        buf: &mut Vec<u8>,
        len: usize,
        got: &mut dyn FnMut(usize),
    ) -> io::Result<()> {
        buf.reserve(len);
        while buf.len() < len {
            let left = len - buf.len();
            let want = left.next_multiple_of(MAX_PACKET).min(CHUNK);
            let n = self.out.read(&mut self.buf[..want])?;
            // 짧은 패킷은 자료의 끝에만 온다. 도중에 왔으면 컴퓨터가 새로 말을 건 것이다
            if n > left || (n < want && n < left) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            buf.extend_from_slice(&self.buf[..n]);
            got(buf.len());
        }
        Ok(())
    }

    fn send(&mut self, data: &[u8]) -> io::Result<()> {
        for c in data.chunks(CHUNK) {
            if self.into.write(c)? != c.len() {
                return Err(io::ErrorKind::WriteZero.into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le32(b: &[u8], o: usize) -> usize {
        u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as usize
    }

    /// 커널(f_fs.c)이 읽는 차례로 따라가며 길이와 수가 맞는지 본다
    #[test]
    fn descriptors_add_up() {
        let d = descriptors();
        assert_eq!(le32(&d, 0), 3);
        assert_eq!(le32(&d, 4), d.len());
        assert_eq!(le32(&d, 8), 0b1111);
        let counts: Vec<usize> = (0..4).map(|i| le32(&d, 12 + 4 * i)).collect();
        let mut at = 28;
        for (n, packet) in counts[..3].iter().zip([64u16, 512, 1024]) {
            for _ in 0..*n {
                let len = d[at] as usize;
                if d[at + 1] == 5 {
                    assert_eq!(d[at + 4..at + 6], packet.to_le_bytes());
                }
                if d[at + 1] == 4 {
                    assert_eq!(d[at + 5..at + 8], [0xff, 0x42, 0x03]);
                }
                at += len;
            }
        }
        // OS 설명자: 머리의 길이에 머리 11바이트가 든다
        for want in [4u8, 5] {
            let len = le32(&d, at + 1);
            assert_eq!((d[at], d[at + 7], d[at + 9]), (0, want, 1));
            if want == 5 {
                // 속성 하나: 길이 = 14 + 이름 + 값
                let p = &d[at + 11..at + len];
                let name = u16::from_le_bytes([p[8], p[9]]) as usize;
                assert_eq!(le32(p, 0), p.len());
                assert_eq!(le32(p, 10 + name) + name + 14, p.len());
            } else {
                assert_eq!(len, 11 + 24);
                assert_eq!(&d[at + 13..at + 21], b"WINUSB\0\0");
            }
            at += len;
        }
        assert_eq!(at, d.len());
    }

    #[test]
    fn strings_add_up() {
        let s = strings();
        assert_eq!((le32(&s, 0), le32(&s, 4)), (2, s.len()));
        assert_eq!(s[s.len() - 1], 0);
    }
}

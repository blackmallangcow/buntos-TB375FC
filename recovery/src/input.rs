// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 키: 음량 위(115)·아래(114)와 전원(116)을 내는 evdev 장치를 모두 잡는다(EVIOCGRAB). 터치는 쓰지 않는다.
//! 이 기기의 전원 키(mtk-pmic-keys)는 기본으로 뗄 때 "짧게 누름"만 알린다. 3초 누르기를 재려면 누름과 뗌을 그때그때
//! 받아야 해서 power_key_report를 press로 바꾸고, 끝날 때 원래 값으로 되돌린다(커널 패치 0257, charging-screen과 같다).
//! 커널은 어느 쪽이든 10초 누르면 끈다.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::Duration;

use crate::app::{Input, Key};

pub const KEY_VOLUMEDOWN: u16 = 114;
pub const KEY_VOLUMEUP: u16 = 115;
pub const KEY_POWER: u16 = 116;
const EV_KEY: u16 = 1;
const KEY_MAX: usize = 0x2ff;
const KEY_BYTES: usize = KEY_MAX / 8 + 1;

const fn ioc(dir: u64, nr: u64, size: u64) -> u64 {
    (dir << 30) | (size << 16) | ((b'E' as u64) << 8) | nr
}
const EVIOCGRAB: u64 = ioc(1, 0x90, 4);
const fn eviocgbit(ev: u64, len: u64) -> u64 {
    ioc(2, 0x20 + ev, len)
}
const EVIOCGKEY: u64 = ioc(2, 0x18, KEY_BYTES as u64);

fn bit(bits: &[u8], n: u16) -> bool {
    bits.get(n as usize / 8)
        .is_some_and(|b| b >> (n % 8) & 1 == 1)
}

/// 이벤트 하나를 입력으로. 모르는 키와 다른 이벤트는 None
pub fn translate(kind: u16, code: u16, value: i32) -> Option<Input> {
    if kind != EV_KEY {
        return None;
    }
    let key = match code {
        KEY_VOLUMEUP => Key::Up,
        KEY_VOLUMEDOWN => Key::Down,
        KEY_POWER => Key::Power,
        _ => return None,
    };
    match (key, value) {
        (_, 1) => Some(Input::Press(key)),
        // 자동 반복(2)은 음량 키만 누름으로 받는다. 전원 키를 오래 누르는 것은 반복이 아니다
        (Key::Up | Key::Down, 2) => Some(Input::Press(key)),
        (_, 0) => Some(Input::Release(key)),
        _ => None,
    }
}

fn event_devices() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir("/dev/input")
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    v.retain(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("event"))
    });
    v.sort();
    v
}

fn key_bits(f: &File) -> Option<[u8; KEY_BYTES]> {
    let mut bits = [0u8; KEY_BYTES];
    // SAFETY: 커널이 bits에 KEY_BYTES 바이트까지만 쓴다(길이를 ioctl 번호에 넣었다)
    let r = unsafe {
        libc::ioctl(
            f.as_raw_fd(),
            eviocgbit(EV_KEY as u64, KEY_BYTES as u64) as _,
            bits.as_mut_ptr(),
        )
    };
    (r >= 0).then_some(bits)
}

/// 지금 눌려 있는 키 가운데 code가 있나(켤 때 음량 아래 키를 누르고 있는지 본다)
pub fn held(code: u16) -> bool {
    for path in event_devices() {
        let Ok(f) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(&path)
        else {
            continue;
        };
        let mut state = [0u8; KEY_BYTES];
        // SAFETY: 위와 같다
        let r = unsafe { libc::ioctl(f.as_raw_fd(), EVIOCGKEY as _, state.as_mut_ptr()) };
        if r >= 0 && bit(&state, code) {
            return true;
        }
    }
    false
}

pub struct Keys {
    devs: Vec<File>,
    /// 끝날 때 되돌릴 power_key_report
    restore: Vec<(PathBuf, String)>,
    held_at_start: HeldAtStart,
}

/// 메뉴를 열 때 이미 눌려 있던 키. 뗄 때까지 그 키의 누름·반복·뗌을 버린다.
/// 바뀐 곳(2026-12-09): 켤 때 음량 아래 키를 누른 채 메뉴가 뜨면, 그 키의 자동 반복(2)이 줄을 내리고 "아무것도 고르지
/// 않으면 60초 뒤 켭니다"의 시계를 멈췄다. 사람이 메뉴를 보고 새로 누른 키만 받는다
#[derive(Debug, Default)]
struct HeldAtStart(Vec<Key>);

impl HeldAtStart {
    fn filter(&mut self, input: Input) -> Option<Input> {
        match input {
            Input::Press(k) if self.0.contains(&k) => None,
            Input::Release(k) if self.0.contains(&k) => {
                self.0.retain(|&x| x != k);
                None
            }
            other => Some(other),
        }
    }
}

impl Keys {
    pub fn open() -> io::Result<Self> {
        let mut devs = Vec::new();
        let mut restore = Vec::new();
        let mut held_at_start = HeldAtStart::default();
        for path in event_devices() {
            let Ok(f) = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK)
                .open(&path)
            else {
                continue;
            };
            let Some(bits) = key_bits(&f) else { continue };
            if ![KEY_VOLUMEUP, KEY_VOLUMEDOWN, KEY_POWER]
                .iter()
                .any(|&k| bit(&bits, k))
            {
                continue;
            }
            // SAFETY: EVIOCGRAB은 정수 값을 받는다
            unsafe { libc::ioctl(f.as_raw_fd(), EVIOCGRAB as _, 1 as libc::c_int) };
            // 연 뒤에 읽으므로, 이 사이에 누른 키는 상태에도 대기열에도 있어 누름과 뗌이 함께 버려진다
            let mut state = [0u8; KEY_BYTES];
            // SAFETY: held()와 같다
            if unsafe { libc::ioctl(f.as_raw_fd(), EVIOCGKEY as _, state.as_mut_ptr()) } >= 0 {
                for (code, key) in [
                    (KEY_VOLUMEUP, Key::Up),
                    (KEY_VOLUMEDOWN, Key::Down),
                    (KEY_POWER, Key::Power),
                ] {
                    if bit(&state, code) && !held_at_start.0.contains(&key) {
                        held_at_start.0.push(key);
                    }
                }
            }
            if bit(&bits, KEY_POWER)
                && let Some(name) = path.file_name()
            {
                let report = PathBuf::from("/sys/class/input")
                    .join(name)
                    .join("device/device/power_key_report");
                if let Ok(old) = std::fs::read_to_string(&report)
                    && std::fs::write(&report, "press").is_ok()
                {
                    restore.push((report, old.trim().to_string()));
                }
            }
            devs.push(f);
        }
        if devs.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "no input device with the volume or power key",
            ));
        }
        Ok(Self {
            devs,
            restore,
            held_at_start,
        })
    }

    /// 키를 기다린다. timeout이 None이면 키가 올 때까지
    pub fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Vec<Input>> {
        let mut fds: Vec<libc::pollfd> = self
            .devs
            .iter()
            .map(|f| libc::pollfd {
                fd: f.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        let ms = timeout.map_or(-1, |d| d.as_millis().min(i32::MAX as u128) as i32);
        // SAFETY: fds는 살아 있는 pollfd 배열이다
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) };
        if n < 0 {
            let e = io::Error::last_os_error();
            return if e.kind() == io::ErrorKind::Interrupted {
                Ok(Vec::new())
            } else {
                Err(e)
            };
        }
        let mut out = Vec::new();
        let size = std::mem::size_of::<libc::input_event>();
        for (i, p) in fds.iter().enumerate() {
            if p.revents & libc::POLLIN == 0 {
                continue;
            }
            let mut buf = vec![0u8; size * 64];
            loop {
                match self.devs[i].read(&mut buf) {
                    Ok(0) => break,
                    Ok(len) => {
                        for ev in buf[..len - len % size].chunks_exact(size) {
                            // SAFETY: 커널이 넘긴 input_event 하나의 바이트다
                            let e: libc::input_event =
                                unsafe { std::ptr::read_unaligned(ev.as_ptr().cast()) };
                            if let Some(input) = translate(e.type_, e.code, e.value)
                                .and_then(|i| self.held_at_start.filter(i))
                            {
                                out.push(input);
                            }
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(out)
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        // 루트로 넘어가면 logind가 기본(click)을 기대한다
        for (path, old) in &self.restore {
            let _ = std::fs::write(path, old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_only_our_keys() {
        assert_eq!(
            translate(EV_KEY, KEY_VOLUMEUP, 1),
            Some(Input::Press(Key::Up))
        );
        assert_eq!(
            translate(EV_KEY, KEY_VOLUMEDOWN, 0),
            Some(Input::Release(Key::Down))
        );
        assert_eq!(
            translate(EV_KEY, KEY_POWER, 1),
            Some(Input::Press(Key::Power))
        );
        assert_eq!(
            translate(EV_KEY, KEY_VOLUMEDOWN, 2),
            Some(Input::Press(Key::Down)),
            "음량 키 반복은 누름"
        );
        assert_eq!(
            translate(EV_KEY, KEY_POWER, 2),
            None,
            "전원 키 반복은 버린다"
        );
        assert_eq!(translate(EV_KEY, 30, 1), None);
        assert_eq!(translate(0, KEY_POWER, 1), None, "EV_SYN");
        assert_eq!(translate(EV_KEY, KEY_POWER, 7), None);
    }

    #[test]
    fn keys_held_when_the_menu_opens_are_ignored_until_released() {
        let mut h = HeldAtStart(vec![Key::Down]);
        assert_eq!(h.filter(Input::Press(Key::Down)), None, "반복");
        assert_eq!(h.filter(Input::Press(Key::Up)), Some(Input::Press(Key::Up)));
        assert_eq!(h.filter(Input::Tick), Some(Input::Tick));
        assert_eq!(
            h.filter(Input::Release(Key::Down)),
            None,
            "처음 뗌도 버린다"
        );
        assert_eq!(
            h.filter(Input::Press(Key::Down)),
            Some(Input::Press(Key::Down)),
            "뗀 뒤에 새로 누른 것은 받는다"
        );
        assert_eq!(
            h.filter(Input::Release(Key::Down)),
            Some(Input::Release(Key::Down))
        );
        let mut none = HeldAtStart::default();
        assert_eq!(
            none.filter(Input::Release(Key::Power)),
            Some(Input::Release(Key::Power))
        );
    }

    #[test]
    fn bits_read_little_endian_bytes() {
        let mut b = [0u8; KEY_BYTES];
        b[KEY_POWER as usize / 8] = 1 << (KEY_POWER % 8);
        assert!(bit(&b, KEY_POWER));
        assert!(!bit(&b, KEY_VOLUMEUP));
        assert!(!bit(&b[..1], KEY_POWER), "짧은 배열은 없는 것으로 본다");
    }

    #[test]
    fn ioctl_numbers_match_the_kernel() {
        // include/uapi/linux/input.h: EVIOCGRAB _IOW('E', 0x90, int), EVIOCGKEY(len) _IOC(_IOC_READ, 'E', 0x18, len)
        assert_eq!(EVIOCGRAB, 0x4004_4590);
        assert_eq!(EVIOCGKEY, 0x8060_4518);
        assert_eq!(eviocgbit(1, 96), 0x8060_4521);
    }
}

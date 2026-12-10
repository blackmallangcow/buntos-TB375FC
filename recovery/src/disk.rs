// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 셸(recovery-action)이 initramfs에서 할 수 없는 디스크 일 둘.
//! - btrfs 스냅숏: initramfs에는 btrfs-progs가 없다(동적 링크, 라이브러리 여럿). ioctl 하나라 여기서 한다.
//! - misc의 AOSP bootloader_control: 활성 슬롯 바꾸기와 복구 명령 지우기. slot-keep(bash)과 같은 형식이다.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::Path;

use crate::png::crc32;

// --- btrfs --------------------------------------------------------------------------------------------------------

const BTRFS_SUBVOL_NAME_MAX: usize = 4039;
/// include/uapi/linux/btrfs.h의 btrfs_ioctl_vol_args_v2 (4096바이트)
#[repr(C)]
struct VolArgsV2 {
    fd: i64,
    transid: u64,
    flags: u64,
    unused: [u64; 4],
    name: [u8; BTRFS_SUBVOL_NAME_MAX + 1],
}
const BTRFS_IOC_SNAP_CREATE_V2: u64 =
    (1 << 30) | ((std::mem::size_of::<VolArgsV2>() as u64) << 16) | (0x94 << 8) | 23;
const BTRFS_SUBVOL_RDONLY: u64 = 1 << 1;

/// 서브볼륨 이름으로 쓸 수 있나: 빈 것, ".", "..", '/'와 NUL을 넣은 것, 너무 긴 것은 안 된다
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\0')
        && name.len() <= BTRFS_SUBVOL_NAME_MAX
}

/// src 서브볼륨의 스냅숏을 dst_dir 안에 name으로 만든다(같은 btrfs여야 한다). readonly가 아니면 쓸 수 있는 스냅숏
pub fn snapshot(src: &Path, dst_dir: &Path, name: &str, readonly: bool) -> io::Result<()> {
    if !valid_name(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("bad subvolume name {name:?}"),
        ));
    }
    if !is_subvolume(src) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a btrfs subvolume", src.display()),
        ));
    }
    let s = File::open(src)?;
    let d = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY)
        .open(dst_dir)?;
    let mut args = VolArgsV2 {
        fd: s.as_raw_fd() as i64,
        transid: 0,
        flags: if readonly { BTRFS_SUBVOL_RDONLY } else { 0 },
        unused: [0; 4],
        name: [0; BTRFS_SUBVOL_NAME_MAX + 1],
    };
    args.name[..name.len()].copy_from_slice(name.as_bytes());
    // SAFETY: args는 커널의 구조체와 같은 배치이고 호출 동안 살아 있다
    let r = unsafe {
        libc::ioctl(
            d.as_raw_fd(),
            BTRFS_IOC_SNAP_CREATE_V2 as _,
            &mut args as *mut VolArgsV2,
        )
    };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    // 이름이 바뀐 뒤 전원이 나가도 남게 한다
    // SAFETY: 열린 디렉터리 fd
    unsafe { libc::syncfs(d.as_raw_fd()) };
    Ok(())
}

/// 경로가 btrfs 서브볼륨의 뿌리인가(inode 256)
pub fn is_subvolume(p: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.ino() == 256)
}

// --- misc ---------------------------------------------------------------------------------------------------------

/// misc 안 bootloader_control의 자리(AOSP bootloader_message_ab의 slot_suffix 칸)
pub const BOOT_CTRL_OFFSET: u64 = 0x800;
/// 남은 횟수 칸(3비트)의 최대값. slot-keep도 이 값으로 되돌린다
pub const MAX_TRIES: u8 = 7;

/// 32바이트 bootloader_control. 슬롯 정보는 12바이트부터 두 바이트씩: 비트 0~3 우선순위, 4~6 남은 횟수,
/// 7 successful_boot (AOSP boot_control_definition.h, slot-keep과 같다)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootControl(pub [u8; 32]);

impl BootControl {
    pub fn parse(b: [u8; 32]) -> Result<Self, String> {
        if &b[4..8] != b"BCAB" {
            return Err("bootloader_control: magic is not BCAB".into());
        }
        if b[8] != 1 || b[9] & 7 != 2 {
            return Err(format!(
                "bootloader_control: version {} with {} slots",
                b[8],
                b[9] & 7
            ));
        }
        let want = u32::from_le_bytes([b[28], b[29], b[30], b[31]]);
        if crc32(&b[..28]) != want {
            return Err("bootloader_control: crc32 mismatch".into());
        }
        Ok(Self(b))
    }

    pub fn priority(&self, slot: usize) -> u8 {
        self.0[12 + 2 * slot] & 0x0f
    }

    /// 우선순위가 높은 슬롯(같으면 a). LK가 켜는 슬롯
    pub fn active(&self) -> usize {
        usize::from(self.priority(1) > self.priority(0))
    }

    /// 남은 횟수(0~7). LK가 그 슬롯으로 켤 때마다 줄이고, 0이 되면 다른 슬롯으로 간다
    pub fn tries(&self, slot: usize) -> u8 {
        (self.0[12 + 2 * slot] >> 4) & 7
    }

    /// slot이 활성 슬롯이면 남은 횟수를 7로 되돌린다(slot-keep과 같은 일). 우선순위와 successful_boot는 그대로
    /// 둔다. 바꿨으면 바꾸기 전 횟수, 활성 슬롯이 아니거나 이미 7이면 None
    pub fn restore_tries(&mut self, slot: usize) -> Option<u8> {
        let old = self.tries(slot);
        if self.active() != slot || old == MAX_TRIES {
            return None;
        }
        let i = 12 + 2 * slot;
        self.0[i] = (self.0[i] & 0x8f) | (MAX_TRIES << 4);
        self.update_crc();
        Some(old)
    }

    fn update_crc(&mut self) {
        let crc = crc32(&self.0[..28]);
        self.0[28..32].copy_from_slice(&crc.to_le_bytes());
    }

    /// AOSP libboot_control의 SetActiveBootSlot과 같다: 고른 슬롯은 우선순위 15, 남은 횟수 6(fastboot
    /// --set-active 뒤 기기에서 본 값과 같다). successful_boot는 그대로 둔다. verity_corrupted는 지금 켜진 슬롯이
    /// 아닌 쪽을 고를 때만 지운다. 다른 슬롯이 15면 14로 내린다. crc를 다시 계산한다
    pub fn set_active(&mut self, slot: usize, current: usize) {
        for s in 0..2 {
            let i = 12 + 2 * s;
            if s == slot {
                self.0[i] = (self.0[i] & 0x80) | (6 << 4) | 15;
                if slot != current {
                    self.0[i + 1] &= !1;
                }
            } else if self.0[i] & 0x0f == 15 {
                self.0[i] = (self.0[i] & 0xf0) | 14;
            }
        }
        self.update_crc();
    }
}

fn open_misc(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_DSYNC)
        .open(path)
}

/// 활성 슬롯을 바꾸고 다시 읽어 맞는지 본다. 바꾸기 전 활성 슬롯을 돌려준다.
/// current는 지금 켜진 슬롯(androidboot.slot_suffix). 모르면 바꾸기 전 활성 슬롯으로 본다
pub fn set_slot(misc: &Path, slot: usize, current: Option<usize>) -> Result<usize, String> {
    let f = open_misc(misc).map_err(|e| format!("{}: {e}", misc.display()))?;
    let mut bc = read_boot_control(&f)?;
    let before = bc.active();
    bc.set_active(slot, current.unwrap_or(before));
    write_boot_control(&f, &bc)?;
    Ok(before)
}

/// slot이 활성 슬롯이면 남은 횟수를 7로 되돌리고 다시 읽어 맞는지 본다. 바꿨으면 바꾸기 전 횟수.
/// 바뀐 곳(2026-12-10): 복구 메뉴처럼 루트의 slot-keep까지 가지 않는 부팅도 LK가 횟수를 줄여, 메뉴를 몇 번 열면
/// 안드로이드로 넘어갈 수 있었다(기기에서 _b가 1까지 내려감). 메뉴가 뜨면 커널은 산 것이라 여기서 되돌린다
pub fn keep_slot(misc: &Path, slot: usize) -> Result<Option<u8>, String> {
    let f = open_misc(misc).map_err(|e| format!("{}: {e}", misc.display()))?;
    let mut bc = read_boot_control(&f)?;
    let Some(old) = bc.restore_tries(slot) else {
        return Ok(None);
    };
    write_boot_control(&f, &bc)?;
    Ok(Some(old))
}

fn read_boot_control(f: &File) -> Result<BootControl, String> {
    let mut b = [0u8; 32];
    f.read_exact_at(&mut b, BOOT_CTRL_OFFSET)
        .map_err(|e| format!("read bootloader_control: {e}"))?;
    BootControl::parse(b)
}

fn write_boot_control(f: &File, bc: &BootControl) -> Result<(), String> {
    f.write_all_at(&bc.0, BOOT_CTRL_OFFSET)
        .map_err(|e| format!("write bootloader_control: {e}"))?;
    let mut back = [0u8; 32];
    f.read_exact_at(&mut back, BOOT_CTRL_OFFSET)
        .map_err(|e| format!("read back: {e}"))?;
    if back != bc.0 {
        return Err("bootloader_control did not read back as written".into());
    }
    Ok(())
}

/// misc 맨 앞 bootloader_message의 command(32바이트)가 "boot-recovery"면 지운다. 지웠으면 true
pub fn clear_recovery_command(misc: &Path) -> Result<bool, String> {
    let f = open_misc(misc).map_err(|e| format!("{}: {e}", misc.display()))?;
    let mut cmd = [0u8; 32];
    f.read_exact_at(&mut cmd, 0)
        .map_err(|e| format!("read bootloader_message: {e}"))?;
    if !cmd.starts_with(b"boot-recovery") {
        return Ok(false);
    }
    f.write_all_at(&[0u8; 32], 0)
        .map_err(|e| format!("write bootloader_message: {e}"))?;
    Ok(true)
}

/// 슬롯 글자(a, b)를 번호로
pub fn slot_index(s: &str) -> Option<usize> {
    match s.as_bytes() {
        b"a" | b"_a" => Some(0),
        b"b" | b"_b" => Some(1),
        _ => None,
    }
}

/// 커널 명령줄에서 androidboot.slot_suffix를 찾는다
pub fn booted_slot(cmdline: &str) -> Option<usize> {
    cmdline
        .split_ascii_whitespace()
        .find_map(|w| w.strip_prefix("androidboot.slot_suffix="))
        .and_then(slot_index)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 기기에서 본 것과 같은 꼴: _b 활성(우선순위 15, 7회), _a 14
    fn sample() -> [u8; 32] {
        let mut b = [0u8; 32];
        b[0..3].copy_from_slice(b"_b\0");
        b[4..8].copy_from_slice(b"BCAB");
        b[8] = 1;
        b[9] = 2;
        b[12] = 14 | (7 << 4) | 0x80;
        b[14] = 15 | (6 << 4);
        let crc = crc32(&b[..28]);
        b[28..32].copy_from_slice(&crc.to_le_bytes());
        b
    }

    #[test]
    fn struct_size_and_ioctl_number_match_the_kernel() {
        assert_eq!(std::mem::size_of::<VolArgsV2>(), 4096);
        // _IOW(BTRFS_IOCTL_MAGIC, 23, struct btrfs_ioctl_vol_args_v2)
        assert_eq!(BTRFS_IOC_SNAP_CREATE_V2, 0x5000_9417);
    }

    #[test]
    fn subvolume_names() {
        assert!(valid_name("buntos-full"));
        assert!(valid_name("buntos-full.before-rollback-20261209-101500"));
        for bad in ["", ".", "..", "a/b", "a\0b"] {
            assert!(!valid_name(bad), "{bad:?}");
        }
        assert!(valid_name(&"x".repeat(4039)));
        assert!(!valid_name(&"x".repeat(4040)));
    }

    #[test]
    fn parse_checks_magic_version_and_crc() {
        let bc = BootControl::parse(sample()).unwrap();
        assert_eq!(bc.active(), 1);
        let mut b = sample();
        b[4] = b'X';
        assert!(BootControl::parse(b).unwrap_err().contains("magic"));
        let mut b = sample();
        b[9] = 3;
        assert!(BootControl::parse(b).unwrap_err().contains("slots"));
        let mut b = sample();
        b[13] ^= 1;
        assert!(BootControl::parse(b).unwrap_err().contains("crc"));
    }

    #[test]
    fn set_active_follows_aosp() {
        let mut b = sample();
        b[13] = 1; // a에 verity_corrupted
        let crc = crc32(&b[..28]);
        b[28..32].copy_from_slice(&crc.to_le_bytes());
        let mut bc = BootControl::parse(b).unwrap();
        bc.set_active(0, 1);
        assert_eq!(bc.active(), 0);
        assert_eq!(
            bc.0[12],
            0x80 | (6 << 4) | 15,
            "a: 우선순위 15, 6회, successful_boot 그대로"
        );
        assert_eq!(bc.0[13], 0, "다른 슬롯으로 갈 때 verity_corrupted를 지운다");
        assert_eq!(bc.0[14] & 0x0f, 14, "b는 14로 내린다");
        assert_eq!(bc.0[14] >> 4, 6, "b의 남은 횟수는 그대로");
        assert!(BootControl::parse(bc.0).is_ok(), "crc를 다시 맞췄다");
        // 다른 칸은 그대로
        assert_eq!(&bc.0[..12], &sample()[..12]);
        assert_eq!(&bc.0[16..28], &sample()[16..28]);
        // 다시 b로. b가 지금 켜진 슬롯이면 verity_corrupted는 건드리지 않는다
        bc.0[15] = 1;
        bc.set_active(1, 1);
        assert_eq!(bc.active(), 1);
        assert_eq!(bc.0[12] & 0x0f, 14);
        assert_eq!(bc.0[14], 15 | (6 << 4));
        assert_eq!(bc.0[15], 1);
    }

    #[test]
    fn misc_file_round_trip() {
        let dir = std::env::temp_dir().join(format!("misc-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let misc = dir.join("misc");
        let mut img = vec![0u8; 0x1000];
        img[..13].copy_from_slice(b"boot-recovery");
        img[32..40].copy_from_slice(b"status!!");
        img[0x800..0x820].copy_from_slice(&sample());
        std::fs::write(&misc, &img).unwrap();

        assert_eq!(set_slot(&misc, 0, None).unwrap(), 1);
        let after = std::fs::read(&misc).unwrap();
        let bc = BootControl::parse(after[0x800..0x820].try_into().unwrap()).unwrap();
        assert_eq!(bc.active(), 0);
        assert_eq!(after.len(), 0x1000, "파일 크기는 그대로");

        assert!(clear_recovery_command(&misc).unwrap());
        let after = std::fs::read(&misc).unwrap();
        assert!(after[..32].iter().all(|&b| b == 0));
        assert_eq!(&after[32..40], b"status!!", "command 칸만 지운다");
        assert!(
            !clear_recovery_command(&misc).unwrap(),
            "두 번째는 할 일이 없다"
        );

        // bootloader_control이 망가져 있으면 쓰지 않는다
        let mut bad = img.clone();
        bad[0x804] = 0;
        std::fs::write(&misc, &bad).unwrap();
        assert!(set_slot(&misc, 0, None).is_err());
        assert_eq!(std::fs::read(&misc).unwrap(), bad);
        // 너무 짧은 장치
        std::fs::write(&misc, [0u8; 100]).unwrap();
        assert!(set_slot(&misc, 0, None).is_err());
        assert!(clear_recovery_command(&misc).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 기기에서 2026-12-10에 본 꼴: _a 0x96(우선순위 6, 1회, 성공), _b는 우선순위 7에 남은 횟수 tries
    fn device(tries: u8) -> [u8; 32] {
        let mut b = sample();
        b[12] = 0x96;
        b[14] = 7 | (tries << 4);
        let crc = crc32(&b[..28]);
        b[28..32].copy_from_slice(&crc.to_le_bytes());
        b
    }

    #[test]
    fn restore_tries_only_on_the_active_slot() {
        let mut bc = BootControl::parse(device(1)).unwrap();
        assert_eq!(bc.restore_tries(0), None, "_a는 활성 슬롯이 아니다");
        assert_eq!(bc.restore_tries(1), Some(1));
        assert_eq!(bc.0[14], 0x77, "우선순위 7은 그대로, 횟수만 7");
        assert_eq!(bc.0[12], 0x96, "_a는 건드리지 않는다");
        assert_eq!(BootControl::parse(bc.0), Ok(bc), "crc를 다시 계산했다");
        assert_eq!(bc.restore_tries(1), None, "이미 7이면 할 일이 없다");

        // successful_boot는 그대로 둔다(세우면 LK가 횟수를 세지 않아 안드로이드로 돌아갈 길이 없어진다)
        let mut b = device(0);
        b[14] |= 0x80;
        let crc = crc32(&b[..28]);
        b[28..32].copy_from_slice(&crc.to_le_bytes());
        let mut bc = BootControl::parse(b).unwrap();
        assert_eq!(bc.restore_tries(1), Some(0));
        assert_eq!(bc.0[14], 0xf7);

        // 우선순위가 같으면 LK는 _a를 켠다: _b를 활성으로 보지 않는다
        let mut b = device(3);
        b[12] = (b[12] & 0xf0) | 7;
        let crc = crc32(&b[..28]);
        b[28..32].copy_from_slice(&crc.to_le_bytes());
        let mut bc = BootControl::parse(b).unwrap();
        assert_eq!(bc.restore_tries(1), None);
    }

    #[test]
    fn keep_slot_on_a_misc_file() {
        let dir = std::env::temp_dir().join(format!("buntos-keep-slot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let misc = dir.join("misc");
        let mut img = vec![0u8; 0x1000];
        img[0x800..0x820].copy_from_slice(&device(2));
        std::fs::write(&misc, &img).unwrap();

        assert_eq!(keep_slot(&misc, 1).unwrap(), Some(2));
        let after = std::fs::read(&misc).unwrap();
        assert_eq!(after.len(), 0x1000, "파일 크기는 그대로");
        assert_eq!(
            &after[..0x800],
            &img[..0x800],
            "bootloader_control 밖은 그대로"
        );
        assert_eq!(&after[0x820..], &img[0x820..]);
        let bc = BootControl::parse(after[0x800..0x820].try_into().unwrap()).unwrap();
        assert_eq!((bc.active(), bc.tries(1)), (1, 7));
        assert_eq!(keep_slot(&misc, 1).unwrap(), None, "두 번째는 쓰지 않는다");

        // 망가진 bootloader_control에는 쓰지 않는다
        let mut bad = img.clone();
        bad[0x81c] ^= 1;
        std::fs::write(&misc, &bad).unwrap();
        assert!(keep_slot(&misc, 1).is_err());
        assert_eq!(std::fs::read(&misc).unwrap(), bad);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn slot_letters() {
        assert_eq!(slot_index("a"), Some(0));
        assert_eq!(slot_index("_b"), Some(1));
        assert_eq!(slot_index("c"), None);
        assert_eq!(slot_index(""), None);
        assert_eq!(
            booted_slot("console=x androidboot.slot_suffix=_b quiet"),
            Some(1)
        );
        assert_eq!(booted_slot("androidboot.slot_suffix=_a"), Some(0));
        assert_eq!(booted_slot("androidboot.slot=_a"), None);
        assert_eq!(booted_slot(""), None);
    }
}

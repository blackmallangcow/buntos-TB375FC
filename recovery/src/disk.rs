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

// 바뀐 곳(2026-12-12, 설치기·복구 설계안 4.1b절): 공장 초기화가 맨 위의 옛 루트·스냅숏을 지우고 빈 @home을 만들고
// 빈 블록을 UFS에 돌려준다. initramfs에는 btrfs-progs도 fstrim도 없어 여기서 ioctl로 한다.

/// include/uapi/linux/btrfs.h의 btrfs_ioctl_vol_args (4096바이트). 만들기·지우기(v1)가 받는다
#[repr(C)]
struct VolArgs {
    fd: i64,
    name: [u8; BTRFS_PATH_NAME_MAX + 1],
}
const BTRFS_PATH_NAME_MAX: usize = 4087;
const VOL_ARGS_SIZE: u64 = std::mem::size_of::<VolArgs>() as u64;
/// _IOW(BTRFS_IOCTL_MAGIC, 14, struct btrfs_ioctl_vol_args)
const BTRFS_IOC_SUBVOL_CREATE: u64 = (1 << 30) | (VOL_ARGS_SIZE << 16) | (0x94 << 8) | 14;
/// _IOW(BTRFS_IOCTL_MAGIC, 15, struct btrfs_ioctl_vol_args). v2(5.7부터)보다 오래된 커널도 안다
const BTRFS_IOC_SNAP_DESTROY: u64 = (1 << 30) | (VOL_ARGS_SIZE << 16) | (0x94 << 8) | 15;
/// _IOR(BTRFS_IOCTL_MAGIC, 25, __u64)
const BTRFS_IOC_SUBVOL_GETFLAGS: u64 = (2 << 30) | (8 << 16) | (0x94 << 8) | 25;
/// _IOW(BTRFS_IOCTL_MAGIC, 26, __u64)
const BTRFS_IOC_SUBVOL_SETFLAGS: u64 = (1 << 30) | (8 << 16) | (0x94 << 8) | 26;
/// include/uapi/linux/fs.h의 struct fstrim_range
#[repr(C)]
struct FstrimRange {
    start: u64,
    len: u64,
    minlen: u64,
}
/// _IOWR('X', 121, struct fstrim_range)
const FITRIM: u64 =
    (3 << 30) | ((std::mem::size_of::<FstrimRange>() as u64) << 16) | ((b'X' as u64) << 8) | 121;

fn invalid(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}

fn open_dir(p: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(p)
}

/// 디렉터리 dir 안에 이름 name인 서브볼륨을 다루는 ioctl(만들기, 지우기) 하나
fn vol_ioctl(dir: &Path, name: &str, request: u64) -> io::Result<()> {
    if !valid_name(name) || name.len() > BTRFS_PATH_NAME_MAX {
        return Err(invalid(format!("bad subvolume name {name:?}")));
    }
    let d = open_dir(dir)?;
    let mut args = VolArgs {
        fd: 0,
        name: [0; BTRFS_PATH_NAME_MAX + 1],
    };
    args.name[..name.len()].copy_from_slice(name.as_bytes());
    // SAFETY: args는 커널의 구조체와 같은 배치이고 호출 동안 살아 있다
    let r = unsafe { libc::ioctl(d.as_raw_fd(), request as _, &mut args as *mut VolArgs) };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: 열린 디렉터리 fd
    unsafe { libc::syncfs(d.as_raw_fd()) };
    Ok(())
}

/// dir 안에 빈 서브볼륨 name을 만든다
pub fn create_subvolume(dir: &Path, name: &str) -> io::Result<()> {
    vol_ioctl(dir, name, BTRFS_IOC_SUBVOL_CREATE)
}

fn subvolume_flags(p: &Path) -> io::Result<u64> {
    let f = open_dir(p)?;
    let mut flags: u64 = 0;
    // SAFETY: 커널이 u64 하나를 채운다
    if unsafe { libc::ioctl(f.as_raw_fd(), BTRFS_IOC_SUBVOL_GETFLAGS as _, &mut flags) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(flags)
}

/// 서브볼륨이 읽기 전용인가
pub fn is_readonly(p: &Path) -> io::Result<bool> {
    if !is_subvolume(p) {
        return Err(invalid(format!("{} is not a btrfs subvolume", p.display())));
    }
    Ok(subvolume_flags(p)? & BTRFS_SUBVOL_RDONLY != 0)
}

fn set_writable(p: &Path) -> io::Result<()> {
    let flags = subvolume_flags(p)? & !BTRFS_SUBVOL_RDONLY;
    let f = open_dir(p)?;
    // SAFETY: 커널이 u64 하나를 읽는다
    if unsafe { libc::ioctl(f.as_raw_fd(), BTRFS_IOC_SUBVOL_SETFLAGS as _, &flags) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// root 아래에 겹쳐 있는 서브볼륨의 뿌리들. 서브볼륨을 만나면 그 안으로는 내려가지 않는다(지우는 쪽이 따로 내려간다).
/// 심볼릭 링크는 따라가지 않는다. btrfs가 아닌 것이 붙어 있으면(다른 장치 번호인데 서브볼륨이 아니다) 멈춘다
fn nested_subvolumes(root: &Path) -> io::Result<Vec<std::path::PathBuf>> {
    use std::os::unix::fs::MetadataExt;
    let mut found = Vec::new();
    let mut stack = vec![(root.to_path_buf(), std::fs::symlink_metadata(root)?.dev())];
    while let Some((dir, dev)) = stack.pop() {
        for e in std::fs::read_dir(&dir)? {
            let p = e?.path();
            let m = std::fs::symlink_metadata(&p)?;
            if !m.is_dir() {
                continue;
            }
            if m.ino() == 256 {
                found.push(p);
            } else if is_snapshot_placeholder(&p, &m)? {
                // 바뀐 곳(2026-12-13 기기 공장 초기화가 "snapshots/…/swap is a mount point"로 멈춤): 스냅숏을 뜬 서브볼륨 안에
                // 겹친 서브볼륨(buntos-full의 /swap)이 있으면 스냅숏에는 그 자리에 빈 자리표시 디렉터리가 남는다. 장치 번호가
                // 달라 붙은 자리로 보였지만 스냅숏을 지우면 함께 없어지므로 건너뛴다
                continue;
            } else if m.dev() != dev {
                return Err(invalid(format!(
                    "{} is a mount point, not part of the subvolume",
                    p.display()
                )));
            } else {
                stack.push((p, dev));
            }
        }
    }
    Ok(found)
}

/// 스냅숏 안에서 겹친 서브볼륨 자리에 남는 btrfs의 빈 자리표시 디렉터리인가(BTRFS_EMPTY_SUBVOL_DIR_OBJECTID, inode 2).
/// 다른 파일 시스템이 붙은 자리와 가르려고 btrfs인지와 비었는지도 본다(ext4의 뿌리도 inode 2다)
fn is_snapshot_placeholder(p: &Path, m: &std::fs::Metadata) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    const BTRFS_EMPTY_SUBVOL_DIR_OBJECTID: u64 = 2;
    if m.ino() != BTRFS_EMPTY_SUBVOL_DIR_OBJECTID || !is_btrfs(p)? {
        return Ok(false);
    }
    Ok(std::fs::read_dir(p)?.next().is_none())
}

/// 경로가 btrfs 위에 있는가(statfs의 f_type)
fn is_btrfs(p: &Path) -> io::Result<bool> {
    use std::os::unix::ffi::OsStrExt;
    const BTRFS_SUPER_MAGIC: i64 = 0x9123_683e;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes())
        .map_err(|_| invalid(format!("bad path {}", p.display())))?;
    // SAFETY: libc::statfs는 정수 칸뿐인 C 구조체라 0으로 채운 값이 올바르다
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: c는 호출 동안 살아 있는 NUL로 끝나는 경로이고, st는 커널이 채울 같은 배치의 구조체다
    if unsafe { libc::statfs(c.as_ptr(), &mut st) } < 0 {
        return Err(io::Error::last_os_error());
    }
    // f_type의 자료형이 libc마다 다르다(glibc i64, musl u64)
    #[allow(clippy::unnecessary_cast)]
    let f_type = st.f_type as i64;
    Ok(f_type == BTRFS_SUPER_MAGIC)
}

/// 서브볼륨을 지운다. 안에 겹친 서브볼륨이 있으면 그것부터(안쪽부터) 지운다. 읽기 전용 서브볼륨 안의 것은 지울 수
/// 없어 그때만 쓰기 가능으로 바꾼다. 블록은 btrfs의 cleaner가 뒤에서 푼다
pub fn delete_subvolume(p: &Path) -> io::Result<()> {
    if !is_subvolume(p) {
        return Err(invalid(format!("{} is not a btrfs subvolume", p.display())));
    }
    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| invalid(format!("bad subvolume path {}", p.display())))?;
    let parent = p
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let children = nested_subvolumes(p)?;
    if !children.is_empty() && is_readonly(p)? {
        set_writable(p)?;
    }
    for c in &children {
        delete_subvolume(c)?;
    }
    vol_ioctl(parent, name, BTRFS_IOC_SNAP_DESTROY)
}

/// 무엇이든 지운다: 서브볼륨은 ioctl로(안쪽부터), 보통 디렉터리는 그 안의 서브볼륨을 먼저 지운 뒤 통째로, 파일과
/// 심볼릭 링크는 그것만. 공장 초기화가 맨 위의 옛 루트, 스냅숏, 옛 평평한 트리를 치울 때 쓴다. 없는 경로는 그대로 성공
pub fn purge(p: &Path) -> io::Result<()> {
    let m = match std::fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if !m.is_dir() {
        return std::fs::remove_file(p);
    }
    if is_subvolume(p) {
        return delete_subvolume(p);
    }
    for c in nested_subvolumes(p)? {
        delete_subvolume(&c)?;
    }
    std::fs::remove_dir_all(p)
}

/// 붙은 파일 시스템의 빈 자리를 장치에 돌려준다(fstrim). 돌려준 바이트 수를 낸다. 장치가 모르면 Unsupported
pub fn trim(mount: &Path) -> io::Result<u64> {
    let f = open_dir(mount)?;
    let mut range = FstrimRange {
        start: 0,
        len: u64::MAX,
        minlen: 0,
    };
    // SAFETY: range는 커널의 구조체와 같은 배치이고 호출 동안 살아 있다
    if unsafe { libc::ioctl(f.as_raw_fd(), FITRIM as _, &mut range as *mut FstrimRange) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(range.len)
}

/// 장치에 든 btrfs의 슈퍼블록(첫 벌, 64KiB 자리)에서 본 것
#[derive(Debug, PartialEq, Eq)]
pub struct Volume {
    /// `btrfs`, `blank`(비었거나 mkfs가 도중에 멈췄다), `other`
    pub kind: &'static str,
    pub label: String,
}

/// 설치 모드가 "아직 설치하지 않은 디스크"와 "설치하던 디스크"를 가를 때 쓴다. 붙이지 않고 읽기만 한다
pub fn volume(dev: &Path) -> io::Result<Volume> {
    const SUPER: u64 = 64 << 10;
    const MAGIC: usize = 0x40;
    const LABEL: usize = 0x12b;
    let mut b = [0u8; 4096];
    File::open(dev)?.read_exact_at(&mut b, SUPER)?;
    let kind = match &b[MAGIC..MAGIC + 8] {
        b"_BHRfS_M" => "btrfs",
        // mkfs.btrfs는 다 만들 때까지 이 표시를 적어 둔다
        b"!BHRfS_M" | [0, 0, 0, 0, 0, 0, 0, 0] => "blank",
        _ => "other",
    };
    let label = match kind {
        "btrfs" => b[LABEL..LABEL + 256]
            .split(|&c| c == 0)
            .next()
            .unwrap_or_default(),
        _ => &[],
    };
    Ok(Volume {
        kind,
        label: crate::facts::clean(&String::from_utf8_lossy(label), 64),
    })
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
    fn reads_the_btrfs_label() {
        let p = std::env::temp_dir().join(format!("buntos-volume-{}", std::process::id()));
        let see = |magic: &[u8], label: &[u8]| {
            let mut b = vec![0u8; 68 << 10];
            b[0x10040..0x10040 + magic.len()].copy_from_slice(magic);
            b[0x1012b..0x1012b + label.len()].copy_from_slice(label);
            std::fs::write(&p, b).unwrap();
            let v = volume(&p).unwrap();
            (v.kind, v.label)
        };
        assert_eq!(
            see(b"_BHRfS_M", b"buntos-install"),
            ("btrfs", "buntos-install".into())
        );
        assert_eq!(see(b"_BHRfS_M", b""), ("btrfs", String::new()));
        assert_eq!(see(b"!BHRfS_M", b"buntos"), ("blank", String::new()));
        assert_eq!(see(b"", b""), ("blank", String::new()));
        assert_eq!(see(b"F2FS", b"x"), ("other", String::new()));
        std::fs::write(&p, b"short").unwrap();
        assert!(volume(&p).is_err());
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn struct_size_and_ioctl_number_match_the_kernel() {
        assert_eq!(std::mem::size_of::<VolArgsV2>(), 4096);
        // _IOW(BTRFS_IOCTL_MAGIC, 23, struct btrfs_ioctl_vol_args_v2)
        assert_eq!(BTRFS_IOC_SNAP_CREATE_V2, 0x5000_9417);
        // 바뀐 곳(2026-12-12): 공장 초기화가 쓰는 ioctl. 값은 btrfs-progs의 ioctl.h와 strace로 본 번호다
        assert_eq!(std::mem::size_of::<VolArgs>(), 4096);
        assert_eq!(BTRFS_IOC_SUBVOL_CREATE, 0x5000_940e);
        assert_eq!(BTRFS_IOC_SNAP_DESTROY, 0x5000_940f);
        assert_eq!(BTRFS_IOC_SUBVOL_GETFLAGS, 0x8008_9419);
        assert_eq!(BTRFS_IOC_SUBVOL_SETFLAGS, 0x4008_941a);
        assert_eq!(FITRIM, 0xc018_5879);
    }

    #[test]
    fn delete_refuses_what_is_not_a_subvolume() {
        let d = std::env::temp_dir().join(format!("buntos-recovery-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let e = delete_subvolume(&d).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        assert!(is_readonly(&d).is_err());
        std::fs::remove_dir(&d).unwrap();
    }

    #[test]
    fn create_checks_the_name_before_the_kernel() {
        let tmp = std::env::temp_dir();
        for bad in ["", ".", "..", "a/b"] {
            let e = create_subvolume(&tmp, bad).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{bad:?}");
        }
        // v1 이름 칸(4087)이 v2(4039)보다 길어도 넘는 이름은 v2 기준에서 먼저 막힌다
        assert!(create_subvolume(&tmp, &"x".repeat(4040)).is_err());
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

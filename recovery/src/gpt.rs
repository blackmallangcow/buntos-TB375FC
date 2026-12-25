// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 설치 모드의 파티션 표(GPT) 고치기: 파티션 하나(userdata)의 뒤쪽을 떼어 새 파티션(buntos)을 만든다.
//!
//! 표는 디스크 앞과 뒤에 하나씩 있다. 뒤 표를 먼저 쓰고 다시 읽어 맞춘 다음 앞 표를 쓴다. 그래서 어디서 끊겨도 다음에
//! 켤 때 두 표를 견줘 이어서 끝낼 수 있다(`assess`).
//!
//! | 앞 표 | 뒤 표 | 뜻 |
//! |---|---|---|
//! | 새 파티션 없음 | 깨졌거나 앞 표와 같음 | 아직 바꾸지 않았다(`Fresh`). 뒤 표를 쓰다 끊긴 것도 여기다 |
//! | 새 파티션 없음 | 우리가 쓰려던 표 | 뒤 표까지 썼다(`Half`). 앞 표만 쓴다 |
//! | 깨짐 | 새 파티션 있음 | 앞 표를 쓰다 끊겼다(`Lost`). 뒤 표로 앞 표를 만든다 |
//! | 새 파티션 있음 | 무엇이든 | 다 썼다(`Ready`). 뒤 표가 다르면 앞 표로 다시 만든다 |
//!
//! 이 밖의 모양은 우리가 만든 것이 아니므로 쓰지 않고 멈춘다. 파티션의 내용(지우기, mkfs)은 여기서 다루지 않는다.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, FileTypeExt, OpenOptionsExt};
use std::path::Path;

use crate::png::crc32;

const ENTRY: usize = 128;
/// 새로 쓰는 표의 항목 수 한도. TB375FC의 프리로더는 항목 배열을 16KiB까지만 읽는다(docs/hw/lenovo-tb375fc.md 7절)
const MAX_ENTRIES: usize = 128;
/// 읽을 때 받아들이는 한도. 깨진 머리의 값대로 메모리를 잡지 않게 한다
const MAX_READ_ENTRIES: usize = 1024;
/// 파티션을 맞추는 단위
const ALIGN: u64 = 1024 * 1024;
/// 줄인 파티션에 적어도 남길 크기. 안드로이드가 켜지려면 자리가 있어야 한다
const KEEP_MIN: u64 = 8 * 1024 * 1024 * 1024;
/// Linux root (ARM64), b921b045-1df0-41c3-af44-4c6f280d3fae
const TYPE_ROOT_ARM64: [u8; 16] = [
    0x45, 0xb0, 0x21, 0xb9, 0xf0, 0x1d, 0xc3, 0x41, 0xaf, 0x44, 0x4c, 0x6f, 0x28, 0x0d, 0x3f, 0xae,
];

/// 읽고 쓰는 곳. 시험은 쓰다 끊기는 디스크를 끼운다
pub trait Disk {
    fn sector(&self) -> u64;
    /// 전체 섹터 수
    fn sectors(&self) -> u64;
    fn read_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()>;
    /// 쓰고, 매체까지 내려간 뒤에 돌아온다
    fn write_at(&self, buf: &[u8], offset: u64) -> io::Result<()>;
}

/// 블록 장치나 디스크 파일
pub struct FileDisk {
    file: File,
    sector: u64,
    sectors: u64,
    block: bool,
}

const BLKRRPART: u64 = 0x125f;
const BLKFLSBUF: u64 = 0x1261;
const BLKSSZGET: u64 = 0x1268;
const BLKGETSIZE64: u64 = 0x8008_1272;

impl FileDisk {
    /// sector는 파일일 때만 쓴다(블록 장치는 커널에 묻는다)
    pub fn open(path: &Path, sector: u64, write: bool) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(write)
            .custom_flags(libc::O_CLOEXEC)
            .open(path)?;
        let meta = file.metadata()?;
        let block = meta.file_type().is_block_device();
        let (sector, bytes) = if block {
            let mut ssz: libc::c_int = 0;
            let mut size: u64 = 0;
            // SAFETY: 커널이 int 하나와 u64 하나를 채운다
            let r = unsafe {
                libc::ioctl(file.as_raw_fd(), BLKSSZGET as _, &mut ssz)
                    | libc::ioctl(file.as_raw_fd(), BLKGETSIZE64 as _, &mut size)
            };
            if r < 0 || ssz <= 0 {
                return Err(io::Error::last_os_error());
            }
            (ssz as u64, size)
        } else {
            (sector, meta.len())
        };
        if !matches!(sector, 512 | 4096) {
            return Err(io::Error::other(format!("sector size {sector}")));
        }
        Ok(Self {
            file,
            sector,
            sectors: bytes / sector,
            block,
        })
    }

    /// 커널이 파티션 표를 다시 읽게 한다. 붙어 있는 파티션이 하나라도 있으면 EBUSY다
    pub fn reread(&self) -> io::Result<()> {
        // SAFETY: 인자 없는 ioctl
        if self.block && unsafe { libc::ioctl(self.file.as_raw_fd(), BLKRRPART as _, 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Disk for FileDisk {
    fn sector(&self) -> u64 {
        self.sector
    }
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()> {
        self.file.read_exact_at(buf, offset)
    }
    fn write_at(&self, buf: &[u8], offset: u64) -> io::Result<()> {
        self.file.write_all_at(buf, offset)?;
        self.file.sync_all()?;
        // 다음 읽기가 페이지 캐시가 아니라 매체에서 오게 한다
        // SAFETY: 인자 없는 ioctl
        if self.block && unsafe { libc::ioctl(self.file.as_raw_fd(), BLKFLSBUF as _, 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

// --- 표 하나 --------------------------------------------------------------------------------------------------------

/// 머리 한 섹터와 항목 배열. 모르는 칸을 잃지 않게 바이트 그대로 들고 필요한 칸만 고친다
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    head: Vec<u8>,
    entries: Vec<u8>,
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().expect("네 바이트"))
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().expect("여덟 바이트"))
}

impl Table {
    fn my_lba(&self) -> u64 {
        u64_at(&self.head, 24)
    }
    fn alt_lba(&self) -> u64 {
        u64_at(&self.head, 32)
    }
    pub fn first_usable(&self) -> u64 {
        u64_at(&self.head, 40)
    }
    pub fn last_usable(&self) -> u64 {
        u64_at(&self.head, 48)
    }
    fn entries_lba(&self) -> u64 {
        u64_at(&self.head, 72)
    }
    fn put(&mut self, offset: usize, v: u64) {
        self.head[offset..offset + 8].copy_from_slice(&v.to_le_bytes());
    }

    /// lba에 있는 표를 읽고 검사한다
    fn read(d: &dyn Disk, lba: u64) -> Result<Self, String> {
        let s = d.sector();
        let mut head = vec![0; s as usize];
        d.read_at(&mut head, lba * s).map_err(|e| e.to_string())?;
        if &head[..8] != b"EFI PART" {
            return Err("no signature".into());
        }
        let size = u32_at(&head, 12) as usize;
        if u32_at(&head, 8) != 0x0001_0000 || !(92..=s as usize).contains(&size) {
            return Err("unknown header revision".into());
        }
        let mut z = head[..size].to_vec();
        z[16..20].fill(0);
        if crc32(&z) != u32_at(&head, 16) {
            return Err("header checksum mismatch".into());
        }
        let count = u32_at(&head, 80) as usize;
        if u32_at(&head, 84) as usize != ENTRY || !(1..=MAX_READ_ENTRIES).contains(&count) {
            return Err(format!("{count} entries of {} bytes", u32_at(&head, 84)));
        }
        let mut t = Self {
            head,
            entries: vec![0; count * ENTRY],
        };
        let (first, last) = (t.first_usable(), t.last_usable());
        let span = (t.entries.len() as u64).div_ceil(s);
        let at = t.entries_lba();
        // 앞 표는 첫 쓸 수 있는 자리 앞에, 뒤 표는 마지막 쓸 수 있는 자리 뒤에 있어야 한다
        let placed = if lba < first {
            at > lba && at.checked_add(span).is_some_and(|e| e <= first)
        } else {
            at > last && at.checked_add(span).is_some_and(|e| e <= lba)
        };
        if t.my_lba() != lba || first > last || last >= d.sectors() || !placed {
            return Err("header fields out of range".into());
        }
        d.read_at(&mut t.entries, at * s)
            .map_err(|e| e.to_string())?;
        if crc32(&t.entries) != u32_at(&t.head, 88) {
            return Err("entries checksum mismatch".into());
        }
        Ok(t)
    }

    /// 칸을 고친 뒤 두 CRC를 다시 계산한다
    fn seal(&mut self) {
        let count = (self.entries.len() / ENTRY) as u32;
        self.head[80..84].copy_from_slice(&count.to_le_bytes());
        let crc = crc32(&self.entries);
        self.head[88..92].copy_from_slice(&crc.to_le_bytes());
        let size = u32_at(&self.head, 12) as usize;
        self.head[16..20].fill(0);
        let crc = crc32(&self.head[..size]);
        self.head[16..20].copy_from_slice(&crc.to_le_bytes());
    }

    /// 같은 내용으로 lba에 두는 짝을 만든다
    fn counterpart(&self, lba: u64, entries_lba: u64) -> Self {
        let mut t = self.clone();
        t.put(24, lba);
        t.put(32, self.my_lba());
        t.put(72, entries_lba);
        t.seal();
        t
    }

    /// 서로의 짝인가. 자리만 다르고 나머지가 같다
    fn mirrors(&self, o: &Self) -> bool {
        self.entries == o.entries
            && self.my_lba() == o.alt_lba()
            && self.alt_lba() == o.my_lba()
            && self.head[40..72] == o.head[40..72]
    }

    fn entry(&self, i: usize) -> Entry<'_> {
        Entry(&self.entries[i * ENTRY..(i + 1) * ENTRY])
    }

    fn used(&self) -> impl Iterator<Item = (usize, Entry<'_>)> {
        (0..self.entries.len() / ENTRY)
            .map(|i| (i, self.entry(i)))
            .filter(|(_, e)| e.used())
    }

    /// 이름이 name인 항목 하나. 둘 이상이면 어느 것인지 알 수 없으므로 오류다
    fn find(&self, name: &str) -> Result<Option<usize>, String> {
        let mut it = self.used().filter(|(_, e)| e.name() == name);
        let first = it.next().map(|(i, _)| i);
        if it.next().is_some() {
            return Err(format!("more than one partition named {name}"));
        }
        Ok(first)
    }

    /// 쓸 자리와 바이트. 머리와 항목이 이어져 있으면 한 번에 쓴다
    fn write(&self, d: &dyn Disk) -> Result<(), String> {
        let s = d.sector() as usize;
        let mut e = self.entries.clone();
        e.resize(e.len().next_multiple_of(s), 0);
        let (my, at) = (self.my_lba(), self.entries_lba());
        let span = (e.len() / s) as u64;
        let io = |e: io::Error| format!("partition table: {e}");
        if at == my + 1 {
            let buf = [self.head.as_slice(), &e].concat();
            d.write_at(&buf, my * s as u64).map_err(io)?;
        } else if at + span == my {
            let buf = [e.as_slice(), &self.head].concat();
            d.write_at(&buf, at * s as u64).map_err(io)?;
        } else {
            d.write_at(&e, at * s as u64).map_err(io)?;
            d.write_at(&self.head, my * s as u64).map_err(io)?;
        }
        match Self::read(d, my) {
            Ok(t) if t == *self => Ok(()),
            Ok(_) => Err("partition table: read back differently".into()),
            Err(e) => Err(format!("partition table: read back: {e}")),
        }
    }
}

struct Entry<'a>(&'a [u8]);

impl Entry<'_> {
    fn used(&self) -> bool {
        self.0[..16].iter().any(|&b| b != 0)
    }
    fn first(&self) -> u64 {
        u64_at(self.0, 32)
    }
    fn last(&self) -> u64 {
        u64_at(self.0, 40)
    }
    fn name(&self) -> String {
        let u: Vec<u16> = self.0[56..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&c| c != 0)
            .collect();
        String::from_utf16_lossy(&u)
    }
}

// --- 계획 -----------------------------------------------------------------------------------------------------------

/// 무엇을 만드나: from의 뒤쪽 bytes만큼을 new로
#[derive(Clone, Copy, Debug)]
pub struct Want<'a> {
    pub from: &'a str,
    pub new: &'a str,
    pub bytes: u64,
}

/// 섹터 범위. 끝을 포함한다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub first: u64,
    pub last: u64,
}

impl Range {
    pub fn sectors(&self) -> u64 {
        self.last - self.first + 1
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// 줄이기 전과 뒤의 from, 그리고 새 파티션
    pub before: Range,
    pub after: Range,
    pub new: Range,
    primary: Table,
    backup: Table,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Fresh(Change),
    Half(Change),
    Lost {
        new: Range,
        primary: Table,
    },
    Ready {
        new: Range,
        /// 뒤 표를 다시 써야 하면 그 표
        backup: Option<Table>,
    },
}

impl State {
    pub fn word(&self) -> &'static str {
        match self {
            State::Fresh(_) => "fresh",
            State::Half(_) => "half",
            State::Lost { .. } => "lost",
            State::Ready { .. } => "ready",
        }
    }
    /// from을 줄이는 일이 남아 있으면 그 계획
    pub fn change(&self) -> Option<&Change> {
        match self {
            State::Fresh(c) | State::Half(c) => Some(c),
            _ => None,
        }
    }
    pub fn new_range(&self) -> Range {
        match self {
            State::Fresh(c) | State::Half(c) => c.new,
            State::Lost { new, .. } | State::Ready { new, .. } => *new,
        }
    }
}

fn new_range(t: &Table, name: &str) -> Result<Option<Range>, String> {
    Ok(t.find(name)?.map(|i| Range {
        first: t.entry(i).first(),
        last: t.entry(i).last(),
    }))
}

fn plan(
    p: &Table,
    backup_entries: u64,
    want: Want,
    guid: [u8; 16],
    d: &dyn Disk,
) -> Result<Change, String> {
    let s = d.sector();
    let i = p
        .find(want.from)?
        .ok_or_else(|| format!("no partition named {}", want.from))?;
    let before = Range {
        first: p.entry(i).first(),
        last: p.entry(i).last(),
    };
    for (j, e) in p.used() {
        if e.first() > e.last() || e.first() < p.first_usable() || e.last() > p.last_usable() {
            return Err(format!("partition {} is out of range", e.name()));
        }
        if j != i && e.first() <= before.last && before.first <= e.last() {
            return Err(format!("partition {} overlaps {}", e.name(), want.from));
        }
    }
    let align = ALIGN / s;
    let need = want.bytes.div_ceil(s);
    // 새 파티션의 처음을 앞쪽으로 맞춘다. 그래서 크기는 바란 것보다 작아지지 않는다
    let first = (before.last + 1)
        .checked_sub(need)
        .map(|f| f / align * align)
        .filter(|&f| f >= before.first + KEEP_MIN / s)
        .ok_or_else(|| {
            format!(
                "{} is too small: {} GiB",
                want.from,
                before.sectors() * s / (1 << 30)
            )
        })?;
    let after = Range {
        first: before.first,
        last: first - 1,
    };
    let new = Range {
        first,
        last: before.last,
    };
    // 마지막으로 쓴 항목 바로 뒤에 둔다. 앞 파티션들의 번호(sdcN)가 바뀌지 않고, 배열이 짧으면 하나 늘린다
    let slot = p.used().map(|(j, _)| j + 1).max().unwrap_or(0);
    let count = (p.entries.len() / ENTRY).max(slot + 1);
    let span = ((count * ENTRY) as u64).div_ceil(s);
    if slot >= MAX_ENTRIES
        || p.entries_lba() + span > p.first_usable()
        || backup_entries + span > p.alt_lba()
    {
        return Err("no room for another partition entry".into());
    }
    let mut t = p.clone();
    t.entries.resize(count * ENTRY, 0);
    t.entries[i * ENTRY + 40..i * ENTRY + 48].copy_from_slice(&after.last.to_le_bytes());
    let e = &mut t.entries[slot * ENTRY..(slot + 1) * ENTRY];
    e.fill(0);
    e[..16].copy_from_slice(&TYPE_ROOT_ARM64);
    e[16..32].copy_from_slice(&guid);
    e[32..40].copy_from_slice(&new.first.to_le_bytes());
    e[40..48].copy_from_slice(&new.last.to_le_bytes());
    for (c, u) in e[56..]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(want.new.encode_utf16())
    {
        c.copy_from_slice(&u.to_le_bytes());
    }
    t.seal();
    let backup = t.counterpart(p.alt_lba(), backup_entries);
    Ok(Change {
        before,
        after,
        new,
        primary: t,
        backup,
    })
}

/// 두 표를 견줘 어디까지 됐는지 정한다. 여기서는 아무것도 쓰지 않는다
pub fn assess(d: &dyn Disk, want: Want, guid: [u8; 16]) -> Result<State, String> {
    if want.new.is_empty() || want.new.encode_utf16().count() > 35 || want.new == want.from {
        return Err(format!("bad partition name {:?}", want.new));
    }
    let primary = Table::read(d, 1);
    let end = match &primary {
        Ok(p) if p.alt_lba() > p.last_usable() && p.alt_lba() < d.sectors() => p.alt_lba(),
        Ok(_) => return Err("partition table: backup location out of range".into()),
        Err(_) => d.sectors().saturating_sub(1),
    };
    let backup = Table::read(d, end);
    match (primary, backup) {
        (Ok(p), b) => {
            let at = match &b {
                Ok(b) => b.entries_lba(),
                Err(_) => p.last_usable() + 1,
            };
            if let Some(new) = new_range(&p, want.new)? {
                let good = b.is_ok_and(|b| b.mirrors(&p));
                return Ok(State::Ready {
                    new,
                    backup: (!good).then(|| p.counterpart(end, at)),
                });
            }
            let theirs = match &b {
                Ok(b) => b.find(want.new)?.map(|i| b.entry(i).0[16..32].to_vec()),
                Err(_) => None,
            };
            let guid = theirs.and_then(|g| g.try_into().ok()).unwrap_or(guid);
            let c = plan(&p, at, want, guid, d)?;
            match b {
                Err(_) => Ok(State::Fresh(c)),
                Ok(b) if b.mirrors(&p) => Ok(State::Fresh(c)),
                Ok(b) if b == c.backup => Ok(State::Half(c)),
                Ok(_) => Err("the two partition tables disagree".into()),
            }
        }
        (Err(pe), Ok(b)) => match new_range(&b, want.new)? {
            // 앞 표의 항목은 늘 머리 바로 뒤에 있다
            Some(new) if b.alt_lba() == 1 => Ok(State::Lost {
                new,
                primary: b.counterpart(1, 2),
            }),
            _ => Err(format!("partition table: {pe}")),
        },
        (Err(pe), Err(be)) => Err(format!("partition tables: {pe}; {be}")),
    }
}

/// 새 파티션이 있는 표가 앞뒤에 다 있게 한다
pub fn apply(d: &dyn Disk, state: &State) -> Result<(), String> {
    match state {
        State::Fresh(c) => {
            c.backup.write(d)?;
            c.primary.write(d)
        }
        State::Half(c) => c.primary.write(d),
        State::Lost { primary, .. } => primary.write(d),
        State::Ready { backup, .. } => backup.as_ref().map_or(Ok(()), |b| b.write(d)),
    }
}

/// 표가 있는 앞뒤 구역 그대로: 보호 MBR부터 첫 쓸 수 있는 자리 앞까지, 마지막 쓸 수 있는 자리 뒤부터 끝까지
pub fn save(d: &dyn Disk) -> Result<(Vec<u8>, Vec<u8>), String> {
    let p = Table::read(d, 1).map_err(|e| format!("partition table: {e}"))?;
    let s = d.sector();
    let tail = d.sectors() - 1 - p.last_usable();
    // 8MiB를 넘으면 표가 아니라 다른 것이 있는 배치다
    if p.first_usable() * s > 8 * ALIGN || tail * s > 8 * ALIGN {
        return Err("partition table: unexpected layout".into());
    }
    let mut front = vec![0; (p.first_usable() * s) as usize];
    let mut back = vec![0; (tail * s) as usize];
    d.read_at(&mut front, 0).map_err(|e| e.to_string())?;
    d.read_at(&mut back, (p.last_usable() + 1) * s)
        .map_err(|e| e.to_string())?;
    Ok((front, back))
}

/// 새 파티션의 고유 GUID(무작위, 판 4)
pub fn random_guid() -> io::Result<[u8; 16]> {
    let mut g = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut g)?;
    g[7] = (g[7] & 0x0f) | 0x40;
    g[8] = (g[8] & 0x3f) | 0x80;
    Ok(g)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    const GIB: u64 = 1 << 30;
    const WANT: Want = Want {
        from: "userdata",
        new: "buntos",
        bytes: 80 * GIB,
    };
    const GUID: [u8; 16] = [7; 16];

    /// 쓴 섹터만 들고 있는 디스크. cut이 (n, 무늬)이면 n번째 쓰기에서 무늬에 든 섹터만 남기고 전원이 나간다
    #[derive(Clone)]
    struct Mem {
        sector: u64,
        sectors: u64,
        data: RefCell<HashMap<u64, Vec<u8>>>,
        writes: Cell<usize>,
        cut: Option<(usize, u32)>,
        log: RefCell<Vec<(u64, u64)>>,
    }

    impl Mem {
        fn new(sector: u64, sectors: u64) -> Self {
            Self {
                sector,
                sectors,
                data: RefCell::default(),
                writes: Cell::new(0),
                cut: None,
                log: RefCell::default(),
            }
        }
        fn zero(&self, lba: u64) {
            self.data.borrow_mut().remove(&lba);
        }
    }

    impl Disk for Mem {
        fn sector(&self) -> u64 {
            self.sector
        }
        fn sectors(&self) -> u64 {
            self.sectors
        }
        fn read_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()> {
            let s = self.sector as usize;
            let data = self.data.borrow();
            assert!(offset.is_multiple_of(self.sector), "섹터 단위");
            for (i, c) in buf.chunks_mut(s).enumerate() {
                let lba = offset / self.sector + i as u64;
                assert!(lba < self.sectors, "디스크 밖 읽기");
                match data.get(&lba) {
                    Some(v) => c.copy_from_slice(&v[..c.len()]),
                    None => c.fill(0),
                }
            }
            Ok(())
        }
        fn write_at(&self, buf: &[u8], offset: u64) -> io::Result<()> {
            let s = self.sector;
            assert!(offset.is_multiple_of(s), "섹터 단위");
            assert!((buf.len() as u64).is_multiple_of(s), "섹터 단위");
            let n = self.writes.get();
            self.writes.set(n + 1);
            let mask = match self.cut {
                Some((at, m)) if at == n => Some(m),
                Some((at, _)) if n > at => panic!("전원이 나간 뒤의 쓰기"),
                _ => None,
            };
            self.log
                .borrow_mut()
                .push((offset / s, buf.len() as u64 / s));
            for (i, c) in buf.chunks(s as usize).enumerate() {
                assert!(offset / s + (i as u64) < self.sectors, "디스크 밖 쓰기");
                if mask.is_none_or(|m| m & (1 << i) != 0) {
                    self.data
                        .borrow_mut()
                        .insert(offset / s + i as u64, c.to_vec());
                }
            }
            match mask {
                Some(_) => Err(io::Error::other("power lost")),
                None => Ok(()),
            }
        }
    }

    fn entry(name: &str, first: u64, last: u64, tag: u8) -> Vec<u8> {
        let mut e = vec![0; ENTRY];
        e[..16].fill(0xaa);
        e[16..32].fill(tag);
        e[32..40].copy_from_slice(&first.to_le_bytes());
        e[40..48].copy_from_slice(&last.to_le_bytes());
        for (c, u) in e[56..]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(name.encode_utf16())
        {
            c.copy_from_slice(&u.to_le_bytes());
        }
        e
    }

    /// 표 둘을 갖춘 디스크. first_usable과 뒤 표의 자리는 TB375FC처럼 잡는다
    fn disk(sector: u64, sectors: u64, first_usable: u64, parts: &[Vec<u8>], count: usize) -> Mem {
        let d = Mem::new(sector, sectors);
        let mut head = vec![0; sector as usize];
        head[..8].copy_from_slice(b"EFI PART");
        head[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        head[12..16].copy_from_slice(&92u32.to_le_bytes());
        head[84..88].copy_from_slice(&128u32.to_le_bytes());
        head[56..72].fill(0x5a);
        let mut entries = parts.concat();
        entries.resize(count * ENTRY, 0);
        let mut p = Table { head, entries };
        let last_usable = sectors - 1 - first_usable;
        for (o, v) in [
            (24, 1),
            (32, sectors - 1),
            (40, first_usable),
            (48, last_usable),
            (72, 2),
        ] {
            p.put(o, v);
        }
        p.seal();
        p.write(&d).unwrap();
        p.counterpart(sectors - 1, last_usable + 1)
            .write(&d)
            .unwrap();
        d.writes.set(0);
        d.log.borrow_mut().clear();
        d
    }

    /// 실기기(128GB)의 배치: 항목이 딱 82개이고 userdata 뒤에 작은 파티션이 있다
    fn tb375fc() -> Mem {
        let mut parts: Vec<_> = (0..80)
            .map(|i| entry(&format!("p{i}"), 256 + i * 256, 511 + i * 256, i as u8 + 1))
            .collect();
        parts.push(entry("userdata", 2_803_712, 31_170_551, 0x81));
        parts.push(entry("flashinfo", 31_170_552, 31_174_647, 0x82));
        disk(4096, 31_240_192, 8, &parts, 82)
    }

    fn installed(d: &Mem) -> (Table, Table) {
        let p = Table::read(d, 1).unwrap();
        let b = Table::read(d, d.sectors - 1).unwrap();
        assert!(b.mirrors(&p));
        (p, b)
    }

    #[test]
    fn matches_the_hand_edit_of_the_real_tablet() {
        let d = tb375fc();
        let before = Table::read(&d, 1).unwrap();
        let State::Fresh(c) = assess(&d, WANT, GUID).unwrap() else {
            panic!()
        };
        // docs/hw/lenovo-tb375fc.md 7절과 같은 값(2026-11-04에 손으로 고친 표)
        assert_eq!((c.before.first, c.before.last), (2_803_712, 31_170_551));
        assert_eq!((c.after.first, c.after.last), (2_803_712, 10_198_783));
        assert_eq!((c.new.first, c.new.last), (10_198_784, 31_170_551));
        assert_eq!(d.writes.get(), 0, "살펴보기만 했을 때는 쓰지 않는다");

        apply(&d, &State::Fresh(c)).unwrap();
        // 뒤 표 먼저, 저마다 한 번에. 머리 하나와 항목 세 섹터(83 × 128바이트)
        assert_eq!(*d.log.borrow(), [(31_240_184, 3), (31_240_191, 1), (1, 4)]);
        let (p, _) = installed(&d);
        assert_eq!(p.entries.len(), 83 * ENTRY);
        let e = p.entry(82);
        assert_eq!(e.name(), "buntos");
        assert_eq!(e.0[..16], TYPE_ROOT_ARM64);
        assert_eq!(e.0[16..32], GUID);
        // userdata의 끝 말고는 앞 항목이 한 바이트도 바뀌지 않는다
        for i in 0..82 {
            let (mut a, b) = (before.entry(i).0.to_vec(), p.entry(i).0);
            if i == 80 {
                a[40..48].copy_from_slice(&10_198_783u64.to_le_bytes());
            }
            assert_eq!(a, b, "항목 {i}");
        }
        let s = assess(&d, WANT, [9; 16]).unwrap();
        assert!(matches!(&s, State::Ready { backup: None, .. }));
        assert_eq!(s.new_range().first, 10_198_784);
    }

    #[test]
    fn larger_disks_and_small_sectors() {
        // 256GB: 같은 앞쪽 배치에 userdata만 길다
        let parts = [
            entry("super", 256, 2_803_711, 1),
            entry("userdata", 2_803_712, 62_000_000, 2),
        ];
        let d = disk(4096, 62_480_384, 8, &parts, 82);
        let s = assess(&d, WANT, GUID).unwrap();
        let State::Fresh(c) = &s else { panic!() };
        assert_eq!(c.new.first % 256, 0);
        assert_eq!(c.new.last, 62_000_000);
        assert!((80 * GIB..80 * GIB + ALIGN).contains(&(c.new.sectors() * 4096)));
        apply(&d, &s).unwrap();
        installed(&d);
        // 512바이트 섹터
        let parts = [entry("userdata", 2048, 250_000_000, 2)];
        let d = disk(512, 250_069_680, 34, &parts, 128);
        let s = assess(&d, WANT, GUID).unwrap();
        assert_eq!(s.new_range().first % 2048, 0);
        apply(&d, &s).unwrap();
        installed(&d);
    }

    /// 쓰기마다 섹터의 어느 부분집합만 남아도, 다음에 켤 때 같은 결과로 끝난다
    #[test]
    fn any_torn_write_can_be_finished() {
        let clean = tb375fc();
        let s = assess(&clean, WANT, GUID).unwrap();
        apply(&clean, &s).unwrap();
        let total = clean.writes.get();
        let (want_p, want_b) = installed(&clean);
        let mut seen = std::collections::BTreeSet::new();
        for at in 0..total {
            for mask in 0..16u32 {
                let mut d = tb375fc();
                d.cut = Some((at, mask));
                let s = assess(&d, WANT, GUID).unwrap();
                assert!(apply(&d, &s).unwrap_err().contains("power lost"));
                d.cut = None;
                let s = assess(&d, WANT, [9; 16])
                    .unwrap_or_else(|e| panic!("쓰기 {at} 무늬 {mask:04b}: {e}"));
                seen.insert(s.word());
                apply(&d, &s).unwrap();
                let (p, b) = installed(&d);
                assert_eq!(new_range(&p, "buntos").unwrap(), Some(s.new_range()));
                // 뒤 표가 이미 온전히 쓰였으면 그 GUID를 이어 쓴다
                if s.word() != "fresh" {
                    assert_eq!((p, b), (want_p.clone(), want_b.clone()));
                }
            }
        }
        assert_eq!(
            seen.into_iter().collect::<Vec<_>>(),
            ["fresh", "half", "lost", "ready"]
        );
    }

    #[test]
    fn stale_backup_is_rewritten() {
        let d = tb375fc();
        apply(&d, &assess(&d, WANT, GUID).unwrap()).unwrap();
        d.zero(31_240_191);
        let s = assess(&d, WANT, GUID).unwrap();
        assert!(matches!(
            &s,
            State::Ready {
                backup: Some(_),
                ..
            }
        ));
        apply(&d, &s).unwrap();
        installed(&d);
    }

    #[test]
    fn refuses_what_it_did_not_make() {
        let refused = |d: &Mem, why: &str| {
            let e = assess(d, WANT, GUID).unwrap_err();
            assert!(e.contains(why), "{e}");
            assert_eq!(d.writes.get(), 0);
        };
        // 앞이 깨졌는데 뒤에 새 파티션이 없다: 우리가 쓰다 끊긴 것이 아니다
        let d = tb375fc();
        d.zero(1);
        refused(&d, "no signature");
        d.zero(31_240_191);
        refused(&d, "partition tables:");
        // 뒤 표가 온전한데 앞과 다르다
        let d = tb375fc();
        let mut b = Table::read(&d, 31_240_191).unwrap();
        b.entries[16] ^= 1;
        b.seal();
        b.write(&d).unwrap();
        d.writes.set(0);
        refused(&d, "disagree");
        // 이름이 둘, 없음, 겹침, 너무 작음, 자리 없음
        let ud = |f, l| entry("userdata", f, l, 1);
        let two = [ud(256, 30_000_000), ud(30_000_256, 30_000_511)];
        refused(
            &disk(4096, 31_240_192, 8, &two, 82),
            "more than one partition named userdata",
        );
        refused(
            &disk(4096, 31_240_192, 8, &[entry("a", 256, 511, 1)], 82),
            "no partition named userdata",
        );
        let over = [ud(256, 30_000_000), entry("nv", 29_000_000, 29_000_001, 2)];
        refused(&disk(4096, 31_240_192, 8, &over, 82), "overlaps");
        // 87GiB에서는 80GiB를 떼면 8GiB가 남지 않는다
        let small = [ud(256, 255 + 87 * GIB / 4096)];
        refused(&disk(4096, 31_240_192, 8, &small, 82), "too small: 87 GiB");
        let tiny = [ud(256, 511)];
        refused(&disk(4096, 31_240_192, 8, &tiny, 82), "too small");
        let mut full: Vec<_> = (0..127)
            .map(|i| entry(&format!("p{i}"), 256 + i, 256 + i, 1))
            .collect();
        full.push(ud(1024, 30_000_000));
        refused(&disk(4096, 31_240_192, 8, &full, 128), "no room");
        // 항목 배열이 첫 파티션 자리까지 찬 배치에서는 늘리지 않는다(32개가 한 섹터)
        let mut tight: Vec<_> = (0..31)
            .map(|i| entry(&format!("p{i}"), 256 + i, 256 + i, 1))
            .collect();
        tight.push(ud(1024, 30_000_000));
        refused(&disk(4096, 31_240_192, 3, &tight, 32), "no room");
        assert!(assess(&tb375fc(), Want { new: "", ..WANT }, GUID).is_err());
        assert!(
            assess(
                &tb375fc(),
                Want {
                    new: "userdata",
                    ..WANT
                },
                GUID
            )
            .is_err()
        );
    }

    /// 헤더의 아무 바이트나 바뀌어도 받아들이지 않거나 같은 표로 읽는다. 큰 값으로 패닉하지 않는다
    #[test]
    fn corrupt_headers_never_panic() {
        for o in 0..92 {
            for v in [0x00, 0x7f, 0xff] {
                for fix in [false, true] {
                    let d = tb375fc();
                    let mut h = vec![0; 4096];
                    d.read_at(&mut h, 4096).unwrap();
                    h[o] = v;
                    if fix {
                        let size = (u32_at(&h, 12) as usize).min(4096);
                        h[16..20].fill(0);
                        let crc = crc32(&h[..size]);
                        h[16..20].copy_from_slice(&crc.to_le_bytes());
                    }
                    d.write_at(&h, 4096).unwrap();
                    let _ = assess(&d, WANT, GUID);
                    let _ = save(&d);
                }
            }
        }
    }

    #[test]
    fn save_keeps_both_ends() {
        let d = tb375fc();
        let (front, back) = save(&d).unwrap();
        assert_eq!((front.len(), back.len()), (8 * 4096, 8 * 4096));
        assert_eq!(&front[4096..4104], b"EFI PART");
        assert_eq!(&back[7 * 4096..7 * 4096 + 8], b"EFI PART");
        // 되돌리면 처음 표로 돌아간다
        apply(&d, &assess(&d, WANT, GUID).unwrap()).unwrap();
        d.write_at(&front, 0).unwrap();
        d.write_at(&back, 31_240_184 * 4096).unwrap();
        assert!(matches!(assess(&d, WANT, GUID).unwrap(), State::Fresh(_)));
    }

    #[test]
    fn random_guid_is_version_4() {
        let g = random_guid().unwrap();
        assert_eq!((g[7] >> 4, g[8] >> 6), (4, 2));
        assert_ne!(g, random_guid().unwrap());
    }
}

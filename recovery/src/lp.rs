// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 안드로이드의 super 파티션에서 논리 파티션 하나를 찾아 읽기 전용 블록 장치로 낸다. 설치 모드가 `vendor_a`에서
//! 펌웨어를 꺼낼 때 쓴다.
//!
//! 배치는 AOSP liblp의 형식(리틀 엔디언)이다. 자리는 512바이트 섹터로 센다.
//! - 앞 4096바이트는 비워 둔다. 그 뒤로 geometry 둘(4096바이트씩, 같은 내용)
//! - 그 뒤로 metadata를 슬롯 수만큼, 이어서 같은 것을 한 벌 더. 하나의 자리는 metadata_max_size다
//! - metadata는 머리(판 1.0은 128바이트, 1.2는 256바이트)와 표 넷(파티션, 구간, 묶음, 블록 장치)이고, 머리와 표마다 SHA-256이 있다
//!
//! 쓰지 않는다. 구간이 다른 블록 장치에 걸친 배치(A/B를 나중에 붙인 옛 기기)는 다루지 않는다.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

const RESERVED: u64 = 4096;
const GEOMETRY: u64 = 4096;
const GEOMETRY_MAGIC: u32 = 0x616c_4467;
const HEADER_MAGIC: u32 = 0x414c_5030;
/// 이보다 큰 metadata는 믿지 않는다. AOSP의 기본은 64KiB다
const MAX_METADATA: u32 = 1 << 20;
const MAX_SLOTS: u32 = 8;

/// 논리 파티션을 이루는 구간. 512바이트 섹터
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    pub sectors: u64,
    /// super 안의 시작 섹터. 없으면 0으로 찬 구간
    pub from: Option<u64>,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// at의 32바이트가, 그 자리를 0으로 두고 센 b의 SHA-256과 같은가
fn sealed(b: &[u8], at: usize) -> bool {
    let mut h = Sha256::new();
    h.update(&b[..at]);
    h.update([0u8; 32]);
    h.update(&b[at + 32..]);
    h.finalize()[..] == b[at..at + 32]
}

struct Geometry {
    max: u32,
    slots: u32,
}

fn geometry(b: &[u8]) -> Option<Geometry> {
    let size = u32_at(b, 4)? as usize;
    if u32_at(b, 0)? != GEOMETRY_MAGIC || !(52..=b.len()).contains(&size) || !sealed(&b[..size], 8)
    {
        return None;
    }
    let g = Geometry {
        max: u32_at(b, 40)?,
        slots: u32_at(b, 44)?,
    };
    ((256..=MAX_METADATA).contains(&g.max) && (1..=MAX_SLOTS).contains(&g.slots)).then_some(g)
}

/// metadata 하나에서 논리 파티션 name의 구간들. 머리나 표가 맞지 않으면 Err, 그 이름이 없으면 None
fn find(m: &[u8], name: &str) -> Result<Option<Vec<Extent>>, &'static str> {
    const BAD: &str = "bad metadata";
    let header = u32_at(m, 8).ok_or(BAD)? as usize;
    if u32_at(m, 0) != Some(HEADER_MAGIC) || !(128..=m.len()).contains(&header) {
        return Err(BAD);
    }
    if m[4..6] != [10, 0] {
        return Err("unknown metadata version");
    }
    let tables = u32_at(m, 44).ok_or(BAD)? as usize;
    let end = header
        .checked_add(tables)
        .filter(|&e| e <= m.len())
        .ok_or(BAD)?;
    let body = &m[header..end];
    if !sealed(&m[..header], 12) || Sha256::digest(body)[..] != m[48..80] {
        return Err("metadata checksum mismatch");
    }
    // 표의 i번째 항목. least는 우리가 읽는 만큼의 크기다
    let entry = |desc: usize, least: usize, i: u32| -> Option<&[u8]> {
        let (at, n, size) = (
            u32_at(m, desc)? as usize,
            u32_at(m, desc + 4)?,
            u32_at(m, desc + 8)? as usize,
        );
        if i >= n || size < least {
            return None;
        }
        let from = at.checked_add((i as usize).checked_mul(size)?)?;
        body.get(from..from.checked_add(size)?)
    };
    const PARTITIONS: usize = 80;
    const EXTENTS: usize = 92;
    let count = u32_at(m, PARTITIONS + 4).ok_or(BAD)?;
    for i in 0..count {
        let p = entry(PARTITIONS, 52, i).ok_or(BAD)?;
        let len = p[..36].iter().position(|&c| c == 0).unwrap_or(36);
        if &p[..len] != name.as_bytes() {
            continue;
        }
        let (first, n) = (u32_at(p, 40).ok_or(BAD)?, u32_at(p, 44).ok_or(BAD)?);
        let mut out = Vec::new();
        for i in 0..n {
            let e = first
                .checked_add(i)
                .and_then(|i| entry(EXTENTS, 24, i))
                .ok_or(BAD)?;
            let from = match (u32_at(e, 8), u32_at(e, 20)) {
                (Some(0), Some(0)) => Some(u64_at(e, 12).ok_or(BAD)?),
                (Some(1), _) => None,
                (Some(0), _) => return Err("the partition is not all in this super"),
                _ => return Err("unknown extent type"),
            };
            out.push(Extent {
                sectors: u64_at(e, 0).ok_or(BAD)?,
                from,
            });
        }
        return Ok(Some(out));
    }
    Ok(None)
}

/// super에서 논리 파티션 name을 찾는다. 슬롯마다 metadata가 따로라, 이름이 `_b`면 1번을 먼저 보고 나머지를 본다
pub fn extents(disk: &File, name: &str) -> Result<Vec<Extent>, String> {
    let size = {
        use std::io::{Seek, SeekFrom};
        let mut f = disk;
        f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?
    };
    let read = |at: u64, len: usize| -> io::Result<Vec<u8>> {
        let mut b = vec![0; len];
        disk.read_exact_at(&mut b, at).map(|()| b)
    };
    let g = [RESERVED, RESERVED + GEOMETRY]
        .into_iter()
        .find_map(|at| geometry(&read(at, GEOMETRY as usize).ok()?))
        .ok_or("no logical partitions")?;
    let own = u32::from(name.ends_with("_b"));
    let mut why = None;
    for slot in std::iter::once(own)
        .chain((0..g.slots).filter(|&s| s != own))
        .filter(|&s| s < g.slots)
    {
        for copy in 0..2 {
            let i = u64::from(copy * g.slots + slot);
            let at = RESERVED + 2 * GEOMETRY + i * u64::from(g.max);
            let r = read(at, g.max as usize)
                .map_err(|e| e.to_string())
                .and_then(|m| find(&m, name).map_err(str::to_string));
            match r {
                Ok(Some(e)) => {
                    let inside = |e: &Extent| {
                        e.sectors > 0
                            && e.from.is_none_or(|f| {
                                f.checked_add(e.sectors).is_some_and(|n| n <= size / 512)
                            })
                    };
                    return if !e.is_empty() && e.iter().all(inside) {
                        Ok(e)
                    } else {
                        Err(format!("{name}: bad extents"))
                    };
                }
                // 이 벌에는 그 이름이 없다. 같은 슬롯의 다른 벌은 볼 것 없다
                Ok(None) => break,
                Err(e) => why = Some(e),
            }
        }
    }
    Err(match why {
        Some(e) => format!("{name}: {e}"),
        None => format!("{name}: no such logical partition"),
    })
}

// --- device mapper ------------------------------------------------------------------------------------------------

const CONTROL: &str = "/dev/mapper/control";
const DEV_CREATE: u8 = 3;
const DEV_REMOVE: u8 = 4;
const DEV_SUSPEND: u8 = 6;
const TABLE_LOAD: u8 = 9;
const READONLY: u32 = 1;
/// include/uapi/linux/dm-ioctl.h의 struct dm_ioctl
const DM_SIZE: usize = 312;
/// struct dm_target_spec
const SPEC: usize = 40;

/// dm_ioctl 하나와 그 뒤의 표
fn request(name: &str, flags: u32, extents: &[Extent], source: &str) -> io::Result<Vec<u8>> {
    if name.is_empty() || name.len() > 127 || name.contains('/') {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let mut b = vec![0u8; DM_SIZE];
    let mut start = 0u64;
    for e in extents {
        let (kind, params) = match e.from {
            Some(at) => ("linear", format!("{source} {at}")),
            None => ("zero", String::new()),
        };
        let at = b.len();
        // 인자는 NUL로 끝나고, 다음 항목은 8바이트에 맞춘다
        let len = (SPEC + params.len() + 1).next_multiple_of(8);
        b.resize(at + len, 0);
        b[at..at + 8].copy_from_slice(&start.to_le_bytes());
        b[at + 8..at + 16].copy_from_slice(&e.sectors.to_le_bytes());
        b[at + 20..at + 24].copy_from_slice(&(len as u32).to_le_bytes());
        b[at + 24..at + 24 + kind.len()].copy_from_slice(kind.as_bytes());
        b[at + SPEC..at + SPEC + params.len()].copy_from_slice(params.as_bytes());
        start += e.sectors;
    }
    let size = b.len() as u32;
    for (at, v) in [
        (0, 4u32),
        (12, size),
        (16, DM_SIZE as u32),
        (20, extents.len() as u32),
        (28, flags),
    ] {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    b[48..48 + name.len()].copy_from_slice(name.as_bytes());
    Ok(b)
}

fn dm(control: &File, nr: u8, mut b: Vec<u8>) -> io::Result<u64> {
    let code = (3u64 << 30) | ((DM_SIZE as u64) << 16) | (0xfd << 8) | u64::from(nr);
    // SAFETY: b는 data_size에 적은 길이만큼이고 호출 동안 살아 있다
    if unsafe { libc::ioctl(control.as_raw_fd(), code as _, b.as_mut_ptr()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(u64_at(&b, 40).unwrap_or(0))
}

/// super의 논리 파티션 part를 dm 장치 name(읽기 전용)으로 내고 그 노드를 돌려준다
pub fn map(disk: &Path, part: &str, name: &str) -> Result<PathBuf, String> {
    let f = File::open(disk).map_err(|e| format!("{}: {e}", disk.display()))?;
    let extents = extents(&f, part)?;
    let source = {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let m = f
            .metadata()
            .map_err(|e| format!("{}: {e}", disk.display()))?;
        if !m.file_type().is_block_device() {
            return Err(format!("{}: not a block device", disk.display()));
        }
        format!("{}:{}", libc::major(m.rdev()), libc::minor(m.rdev()))
    };
    let fail = |e: io::Error| format!("device mapper: {e}");
    let c = OpenOptions::new()
        .read(true)
        .write(true)
        .open(CONTROL)
        .map_err(|e| format!("{CONTROL}: {e}"))?;
    let bare = |flags| request(name, flags, &[], "");
    // 앞서 멈춘 일이 남긴 것이 있으면 치운다
    let _ = dm(&c, DEV_REMOVE, bare(0).map_err(fail)?);
    let dev = dm(&c, DEV_CREATE, bare(0).map_err(fail)?).map_err(fail)?;
    let ready = request(name, READONLY, &extents, &source)
        .and_then(|t| dm(&c, TABLE_LOAD, t))
        // SUSPEND 깃발 없이 부르면 올린 표로 돌기 시작한다
        .and_then(|_| dm(&c, DEV_SUSPEND, bare(READONLY)?));
    if let Err(e) = ready {
        let _ = bare(0).and_then(|b| dm(&c, DEV_REMOVE, b));
        return Err(fail(e));
    }
    Ok(PathBuf::from(format!("/dev/dm-{}", libc::minor(dev))))
}

pub fn unmap(name: &str) -> Result<(), String> {
    let c = OpenOptions::new()
        .read(true)
        .write(true)
        .open(CONTROL)
        .map_err(|e| format!("{CONTROL}: {e}"))?;
    request(name, 0, &[], "")
        .and_then(|b| dm(&c, DEV_REMOVE, b))
        .map(|_| ())
        .map_err(|e| format!("device mapper: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: usize = 65536;

    fn seal(b: &mut [u8], at: usize) {
        b[at..at + 32].fill(0);
        let h = Sha256::digest(&b[..]);
        b[at..at + 32].copy_from_slice(&h);
    }

    type Parts<'a> = &'a [(&'a str, &'a [(u64, u32, u64, u32)])];

    /// 슬롯 하나의 metadata. 구간은 (섹터 수, 종류, 시작, 장치 번호)
    fn metadata(parts: Parts, header: usize) -> Vec<u8> {
        let (mut p, mut x) = (Vec::new(), Vec::new());
        for (i, (name, extents)) in parts.iter().enumerate() {
            let mut e = vec![0u8; 52];
            e[..name.len()].copy_from_slice(name.as_bytes());
            e[36] = 1;
            e[40..44].copy_from_slice(&((x.len() / 24) as u32).to_le_bytes());
            e[44..48].copy_from_slice(&(extents.len() as u32).to_le_bytes());
            e[48] = i as u8;
            p.extend(e);
            for (n, kind, at, dev) in *extents {
                x.extend(n.to_le_bytes());
                x.extend(kind.to_le_bytes());
                x.extend(at.to_le_bytes());
                x.extend(dev.to_le_bytes());
            }
        }
        let mut b = vec![0u8; header];
        b[..4].copy_from_slice(&HEADER_MAGIC.to_le_bytes());
        b[4] = 10;
        b[6] = if header > 128 { 2 } else { 0 };
        b[8..12].copy_from_slice(&(header as u32).to_le_bytes());
        b[44..48].copy_from_slice(&((p.len() + x.len()) as u32).to_le_bytes());
        for (at, off, n, size) in [
            (80, 0, parts.len(), 52u32),
            (92, p.len(), x.len() / 24, 24),
            (104, p.len() + x.len(), 0, 48),
            (116, p.len() + x.len(), 0, 64),
        ] {
            b[at..at + 4].copy_from_slice(&(off as u32).to_le_bytes());
            b[at + 4..at + 8].copy_from_slice(&(n as u32).to_le_bytes());
            b[at + 8..at + 12].copy_from_slice(&size.to_le_bytes());
        }
        let body = [p, x].concat();
        b[48..80].copy_from_slice(&Sha256::digest(&body));
        seal(&mut b, 12);
        b.extend(body);
        b
    }

    /// 슬롯마다의 metadata로 super 하나
    fn image(slots: &[Vec<u8>]) -> Vec<u8> {
        let mut g = vec![0u8; 4096];
        g[..4].copy_from_slice(&GEOMETRY_MAGIC.to_le_bytes());
        g[4] = 52;
        g[40..44].copy_from_slice(&(MAX as u32).to_le_bytes());
        g[44] = slots.len() as u8;
        g[48..52].copy_from_slice(&4096u32.to_le_bytes());
        seal(&mut g[..52], 8);
        let mut b = vec![0u8; 4096];
        b.extend(&g);
        b.extend(&g);
        for m in slots.iter().chain(slots) {
            let at = b.len();
            b.extend(m);
            b.resize(at + MAX, 0);
        }
        b.resize(4 << 20, 0);
        b
    }

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(name: &str, b: &[u8]) -> Self {
            let p = std::env::temp_dir().join(format!("buntos-lp-{}-{name}", std::process::id()));
            std::fs::write(&p, b).unwrap();
            Self(p)
        }
        fn find(&self, name: &str) -> Result<Vec<Extent>, String> {
            extents(&File::open(&self.0).unwrap(), name)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn linear(sectors: u64, from: u64) -> Extent {
        Extent {
            sectors,
            from: Some(from),
        }
    }

    #[test]
    fn finds_the_partition_of_its_slot() {
        let a = metadata(
            &[
                ("system_a", &[(100, 0, 2048, 0)]),
                (
                    "vendor_a",
                    &[(8, 0, 2200, 0), (16, 1, 0, 0), (8, 0, 4096, 0)],
                ),
                ("vendor_b", &[]),
            ],
            256,
        );
        let b = metadata(&[("vendor_a", &[]), ("vendor_b", &[(64, 0, 3000, 0)])], 128);
        let t = Tmp::new("slots", &image(&[a.clone(), b]));
        let zero = Extent {
            sectors: 16,
            from: None,
        };
        assert_eq!(
            t.find("vendor_a").unwrap(),
            [linear(8, 2200), zero, linear(8, 4096)]
        );
        assert_eq!(t.find("vendor_b").unwrap(), [linear(64, 3000)]);
        // 이름의 앞부분만 같은 것은 다른 파티션이다
        assert_eq!(
            t.find("vendor").unwrap_err(),
            "vendor: no such logical partition"
        );
        // 슬롯이 하나뿐인 super에서도 _b를 찾아본다
        let one = Tmp::new("one", &image(&[a]));
        assert_eq!(one.find("vendor_b").unwrap_err(), "vendor_b: bad extents");
    }

    #[test]
    fn uses_the_backup_copies() {
        let m = metadata(&[("vendor_a", &[(8, 0, 2200, 0)])], 256);
        let mut b = image(&[m]);
        b[4096 + 9] ^= 1;
        b[3 * 4096 + 300] ^= 1;
        assert_eq!(
            Tmp::new("backup", &b).find("vendor_a").unwrap(),
            [linear(8, 2200)]
        );
        b[3 * 4096 + MAX + 300] ^= 1;
        assert_eq!(
            Tmp::new("both", &b).find("vendor_a").unwrap_err(),
            "vendor_a: metadata checksum mismatch"
        );
        b[2 * 4096 + 9] ^= 1;
        assert_eq!(
            Tmp::new("none", &b).find("vendor_a").unwrap_err(),
            "no logical partitions"
        );
    }

    #[test]
    fn refuses_what_it_cannot_map() {
        for (e, why) in [
            ((8, 0, 8190, 0), "vendor_a: bad extents"),
            ((8, 0, u64::MAX, 0), "vendor_a: bad extents"),
            ((0, 0, 2048, 0), "vendor_a: bad extents"),
            (
                (8, 0, 2048, 1),
                "vendor_a: the partition is not all in this super",
            ),
            ((8, 7, 2048, 0), "vendor_a: unknown extent type"),
        ] {
            let t = Tmp::new("refuse", &image(&[metadata(&[("vendor_a", &[e])], 256)]));
            assert_eq!(t.find("vendor_a").unwrap_err(), why);
        }
    }

    /// 해시가 맞아도 표의 자리와 수는 믿지 않는다
    #[test]
    fn wild_tables_never_panic() {
        let good = metadata(&[("vendor_a", &[(8, 0, 2200, 0)])], 256);
        for at in (80..104).step_by(4) {
            for v in [1, 2, 53, 255, 4096, 0x8000_0000, u32::MAX] {
                let mut m = good.clone();
                m[at..at + 4].copy_from_slice(&v.to_le_bytes());
                seal(&mut m[..256], 12);
                let _ = find(&m, "vendor_a");
            }
        }
        for n in 0..good.len() {
            assert!(find(&good[..n], "vendor_a").is_err());
        }
    }

    #[test]
    fn table_for_the_kernel() {
        let e = [
            linear(8, 2200),
            Extent {
                sectors: 16,
                from: None,
            },
        ];
        let b = request("buntos-vendor", READONLY, &e, "8:32").unwrap();
        assert_eq!(b.len(), DM_SIZE + 56 + 48);
        assert_eq!(u32_at(&b, 12), Some(b.len() as u32));
        assert_eq!(u32_at(&b, 20), Some(2));
        assert_eq!(&b[48..62], b"buntos-vendor\0");
        let t = &b[DM_SIZE..];
        assert_eq!((u64_at(t, 0), u64_at(t, 8)), (Some(0), Some(8)));
        assert_eq!(u32_at(t, 20), Some(56));
        assert_eq!(&t[24..31], b"linear\0");
        assert_eq!(&t[40..50], b"8:32 2200\0");
        let t = &t[56..];
        assert_eq!((u64_at(t, 0), u64_at(t, 8)), (Some(8), Some(16)));
        assert_eq!(&t[24..29], b"zero\0");
        assert!(request("a/b", 0, &[], "").is_err());
    }
}

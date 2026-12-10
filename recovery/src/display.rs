// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 화면: DRM 덤 버퍼 하나를 연결된 커넥터에 띄우고, 바뀐 곳만 옮긴 뒤 DIRTYFB로 알린다.
//! initramfs에서는 simpledrm(LK가 켜 둔 화면)이고, 시험(QEMU)에서는 bochs·virtio-gpu다. 꺼진 채 충전 화면
//! (charging-screen)이 쓰는 방식과 같다. 원자적 모드 설정은 쓰지 않는다(덤 버퍼 하나면 옛 SETCRTC로 충분하다).

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::OpenOptionsExt;

use drm::Device;
use drm::buffer::DrmFourcc;
use drm::control::dumbbuffer::DumbBuffer;
use drm::control::{
    ClipRect, Device as ControlDevice, ModeTypeFlags, connector, crtc, framebuffer,
};

use crate::canvas::{Canvas, Rect};

struct Card(File);

impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl Device for Card {}
impl ControlDevice for Card {}

pub struct Display {
    card: Card,
    db: DumbBuffer,
    fb: framebuffer::Handle,
    pub width: usize,
    pub height: usize,
    pub name: String,
}

impl Display {
    /// /dev/dri/card*를 차례로 열어 연결된 커넥터가 있는 첫 장치를 쓴다
    pub fn open() -> io::Result<Self> {
        let mut cards: Vec<_> = std::fs::read_dir("/dev/dri")?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("card"))
            })
            .collect();
        cards.sort();
        let mut last = io::Error::new(io::ErrorKind::NotFound, "no /dev/dri/card*");
        for path in cards {
            let file = match OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_CLOEXEC)
                .open(&path)
            {
                Ok(f) => f,
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            match Self::setup(Card(file), path.display().to_string()) {
                Ok(d) => return Ok(d),
                Err(e) => last = io::Error::new(e.kind(), format!("{}: {e}", path.display())),
            }
        }
        Err(last)
    }

    fn setup(card: Card, name: String) -> io::Result<Self> {
        // initramfs에는 다른 DRM 마스터가 없다. 이미 마스터이면(처음 연 프로세스) 실패해도 된다
        let _ = card.acquire_master_lock();
        let res = card.resource_handles()?;
        let mut chosen = None;
        for &h in res.connectors() {
            // 처음에는 탐침 없이, 모드가 없으면 한 번 탐침한다
            let mut info = card.get_connector(h, false)?;
            if info.modes().is_empty() {
                info = card.get_connector(h, true)?;
            }
            if info.state() == connector::State::Connected && !info.modes().is_empty() {
                chosen = Some(info);
                break;
            }
        }
        let conn = chosen
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no connected connector"))?;
        let mode = conn
            .modes()
            .iter()
            .find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))
            .copied()
            .unwrap_or(conn.modes()[0]);
        let crtc = Self::pick_crtc(&card, &conn, res.crtcs(), &res)?;
        let (w, h) = mode.size();
        let mut db = card.create_dumb_buffer((w as u32, h as u32), DrmFourcc::Xrgb8888, 32)?;
        {
            let mut map = card.map_dumb_buffer(&mut db)?;
            map.as_mut().fill(0);
        }
        let fb = card.add_framebuffer(&db, 24, 32)?;
        card.set_crtc(crtc, Some(fb), (0, 0), &[conn.handle()], Some(mode))?;
        Ok(Self {
            card,
            db,
            fb,
            width: w as usize,
            height: h as usize,
            name,
        })
    }

    fn pick_crtc(
        card: &Card,
        conn: &connector::Info,
        crtcs: &[crtc::Handle],
        res: &drm::control::ResourceHandles,
    ) -> io::Result<crtc::Handle> {
        if let Some(enc) = conn.current_encoder()
            && let Ok(e) = card.get_encoder(enc)
            && let Some(c) = e.crtc()
        {
            return Ok(c);
        }
        for &enc in conn.encoders() {
            if let Ok(e) = card.get_encoder(enc)
                && let Some(&c) = res.filter_crtcs(e.possible_crtcs()).first()
            {
                return Ok(c);
            }
        }
        crtcs
            .first()
            .copied()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no CRTC"))
    }

    /// canvas의 damage 칸을 화면으로 옮긴다
    pub fn present(&mut self, canvas: &Canvas, damage: Rect) -> io::Result<()> {
        if damage.is_empty() {
            return Ok(());
        }
        let pitch = drm::buffer::Buffer::pitch(&self.db) as usize;
        let (x0, x1) = (
            damage.x0.max(0) as usize,
            (damage.x1 as usize).min(self.width).min(canvas.width),
        );
        let (y0, y1) = (
            damage.y0.max(0) as usize,
            (damage.y1 as usize).min(self.height).min(canvas.height),
        );
        {
            let mut map = self.card.map_dumb_buffer(&mut self.db)?;
            let bytes = map.as_mut();
            for y in y0..y1 {
                let src = &canvas.pixels[y * canvas.width + x0..y * canvas.width + x1];
                let dst = &mut bytes[y * pitch + x0 * 4..y * pitch + x1 * 4];
                for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src) {
                    d.copy_from_slice(&s.to_le_bytes());
                }
            }
        }
        // simpledrm은 그림자 버퍼를 DIRTYFB로 옮긴다. 이 ioctl이 없는 드라이버(곧바로 비추는 것)는 무시한다
        let clip = ClipRect::new(x0 as u16, y0 as u16, x1 as u16, y1 as u16);
        let _ = self.card.dirty_framebuffer(self.fb, &[clip]);
        Ok(())
    }
}

/// 앞 화면과 다른 픽셀을 모두 덮는 칸. 같으면 빈 칸
pub fn damage(prev: &[u32], next: &Canvas) -> Rect {
    if prev.len() != next.pixels.len() {
        return Rect {
            x0: 0,
            y0: 0,
            x1: next.width as i32,
            y1: next.height as i32,
        };
    }
    let w = next.width;
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (y, (a, b)) in prev
        .chunks_exact(w)
        .zip(next.pixels.chunks_exact(w))
        .enumerate()
    {
        if a == b {
            continue;
        }
        let first = a.iter().zip(b).position(|(p, q)| p != q).unwrap_or(0);
        let last = w - a
            .iter()
            .rev()
            .zip(b.iter().rev())
            .position(|(p, q)| p != q)
            .unwrap_or(0);
        x0 = x0.min(first);
        x1 = x1.max(last);
        y0 = y0.min(y);
        y1 = y + 1;
    }
    if x0 == usize::MAX {
        return Rect {
            x0: 0,
            y0: 0,
            x1: 0,
            y1: 0,
        };
    }
    Rect {
        x0: x0 as i32,
        y0: y0 as i32,
        x1: x1 as i32,
        y1: y1 as i32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_covers_exactly_the_changed_pixels() {
        let mut c = Canvas::new(10, 8);
        let prev = c.pixels.clone();
        assert!(damage(&prev, &c).is_empty());
        c.pixels[3 * 10 + 4] = 1;
        c.pixels[5 * 10 + 7] = 1;
        assert_eq!(
            damage(&prev, &c),
            Rect {
                x0: 4,
                y0: 3,
                x1: 8,
                y1: 6
            }
        );
        // 크기가 다르면(처음) 모두
        assert_eq!(
            damage(&[], &c),
            Rect {
                x0: 0,
                y0: 0,
                x1: 10,
                y1: 8
            }
        );
        // 모서리 픽셀
        let mut d = Canvas::new(10, 8);
        d.pixels[0] = 1;
        d.pixels[79] = 1;
        assert_eq!(
            damage(&prev, &d),
            Rect {
                x0: 0,
                y0: 0,
                x1: 10,
                y1: 8
            }
        );
    }
}

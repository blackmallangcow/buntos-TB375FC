// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 화면 미러링 (macOS 「다음으로 사용: ‹화면› 미러링」). 한 화면이 원본이고 다른 화면(복제본)은 원본의 장면을
//! 그대로 보인다.
//! - 원본을 그릴 때(udev.rs의 render_output) 만든 장면(커서 포함)을 텍스처(`Capture`)에 한 번 더 그린다. 화면
//!   기록(recording.rs)이 장면을 읽는 틀과 같고, 손상 추적으로 바뀐 곳만 다시 그린다
//! - 복제본은 그 텍스처 하나(`MirrorElement`)를 비율을 지켜 가운데에 그리고 남는 곳은 검게 둔다(`fit`). 늘이지
//!   않는다(KWin과 같다). 복제본은 자기 화면의 주사율로 돌고 가장 새 텍스처를 낸다
//! - 복제본은 Space와 `wl_output` 밖에 있다. 셸은 그 화면의 막대를 닫고, 앱은 그 화면을 모르고, 포인터는 원본
//!   안에서만 움직인다. 복제본이 기기에 붙은 화면이면 그 터치는 원본의 자리로 옮긴다(`to_source`)
//! - 잠금: 복제본이 잠긴 장면을 낸 것까지 세어야 잠금 화면에 잠겼다고 알린다(session_lock.rs). 텍스처는 어떤
//!   장면에서 그렸는지(`locked`)를 함께 지닌다
//! - 같은 화면은 원본과 복제본을 함께 하지 않는다(사슬 없음, `check`, `plan`)
//!
//! 늘이지 않고 비율을 지키는 것, 미러 대상 화면을 Space 밖에 두는 것은 KWin의 미러링(버그 481222)을 따랐다.
//! 하드웨어로 두 CRTC가 한 버퍼를 읽는 방식은 MT6897의 OVL에 크기 조절이 없어 쓰지 않는다

use std::collections::BTreeMap;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Frame, Offscreen,
            damage::OutputDamageTracker,
            element::{Element, Id, Kind, RenderElement},
            gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture},
            utils::{CommitCounter, DamageSet, OpaqueRegions},
        },
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform},
};

use crate::{render::OutputRenderElements, texture_shader};

/// 원본 장면을 그려 둔 텍스처. 원본 화면마다 하나이고, 복제본이 여럿이어도 함께 쓴다
pub struct Capture {
    texture: GlesTexture,
    damage: OutputDamageTracker,
    /// 텍스처 크기 = 원본 화면의 물리 크기 (보이는 방향)
    size: Size<i32, Physical>,
    scale: f64,
    /// 텍스처 내용이 바뀔 때마다 는다. 복제본의 손상 추적이 쓴다
    commit: CommitCounter,
    /// 마지막으로 그린 장면이 잠긴 장면이면 Some(잠금 화면까지 들었는지)
    locked: Option<bool>,
    /// 한 번도 그리지 않았다
    empty: bool,
    id: Id,
}

impl std::fmt::Debug for Capture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Capture")
            .field("size", &self.size)
            .field("scale", &self.scale)
            .field("commit", &self.commit)
            .field("locked", &self.locked)
            .finish()
    }
}

impl Capture {
    /// `size`(원본의 물리 크기, 보이는 방향)와 `scale`(원본 배율)의 텍스처를 만든다
    pub fn new(
        renderer: &mut GlesRenderer,
        size: Size<i32, Physical>,
        scale: f64,
    ) -> Result<Self, String> {
        let texture: GlesTexture = renderer
            .create_buffer(
                Fourcc::Abgr8888,
                size.to_logical(1).to_buffer(1, Transform::Normal),
            )
            .map_err(|err| err.to_string())?;
        Ok(Self {
            texture,
            damage: OutputDamageTracker::new(size, scale, Transform::Normal),
            size,
            scale,
            commit: CommitCounter::default(),
            locked: None,
            empty: true,
            id: Id::new(),
        })
    }

    /// 원본 화면의 크기나 배율이 바뀌면 텍스처를 새로 만들어야 한다. 장면 요소가 새 배율로 만들어진다
    pub fn fits(&self, size: Size<i32, Physical>, scale: f64) -> bool {
        self.size == size && self.scale == scale
    }

    /// 마지막으로 그린 장면이 잠긴 장면이면 Some(잠금 화면까지 들었는지). 한 번도 그리지 않았으면 None
    pub fn locked(&self) -> Option<bool> {
        if self.empty { None } else { self.locked }
    }

    /// 아직 아무것도 그리지 않았다. 복제본은 앞 화면을 그대로 둔다
    pub fn is_empty(&self) -> bool {
        self.empty
    }

    /// 원본 장면(앞의 요소부터)을 텍스처에 그린다. 처음 뒤로는 바뀐 곳만 다시 그린다. `locked`는 이 장면이 잠긴
    /// 장면인지(session_lock.rs의 drawing_lock_screen). 복제본이 다시 그려야 하면 true
    pub fn draw(
        &mut self,
        renderer: &mut GlesRenderer,
        elements: &[&OutputRenderElements],
        clear: [f32; 4],
        locked: Option<bool>,
    ) -> Result<bool, String> {
        let first = self.empty;
        let elements = texture_shader::precise(renderer, elements);
        let mut framebuffer = renderer
            .bind(&mut self.texture)
            .map_err(|err| err.to_string())?;
        let age = if first { 0 } else { 1 };
        let rendered = self
            .damage
            .render_output(renderer, &mut framebuffer, age, &elements, clear)
            .map_err(|err| format!("{err:?}"))?;
        // 잠금 상태만 바뀌고 픽셀이 같아도(이미 검은 화면) 복제본이 다시 내야 잠금 확인을 셀 수 있다
        let changed = first || rendered.damage.is_some() || locked != self.locked;
        self.empty = false;
        self.locked = locked;
        if changed {
            self.commit.increment();
        }
        Ok(changed)
    }

    /// 복제본 화면(물리 크기 `screen`, 보이는 방향)에 이 텍스처를 그리는 요소
    pub fn element(&self, screen: Size<i32, Physical>) -> MirrorElement {
        MirrorElement {
            id: self.id.clone(),
            commit: self.commit,
            texture: self.texture.clone(),
            source: self.size,
            dst: fit(self.size, screen),
        }
    }
}

/// 복제본 화면에 원본 텍스처를 그리는 요소. 크기는 배율과 상관없이 물리 픽셀로 정한다(`fit`). 복제본의 배율은
/// 미러를 끝낸 뒤 쓰려고 그대로 둔다
#[derive(Debug, Clone)]
pub struct MirrorElement {
    id: Id,
    commit: CommitCounter,
    texture: GlesTexture,
    /// 텍스처 크기
    source: Size<i32, Physical>,
    /// 복제본 화면 안의 자리 (물리 좌표, 보이는 방향)
    dst: Rectangle<i32, Physical>,
}

impl Element for MirrorElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(
            self.source
                .to_logical(1)
                .to_buffer(1, Transform::Normal)
                .to_f64(),
        )
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.dst
    }

    fn damage_since(
        &self,
        _scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        // 텍스처가 바뀌면 통째로 다시 그린다. 원본의 손상을 줄여 옮기는 것보다 단순하고, 복제본 한 장을 그리는 값은
        // GPU에 작다
        if commit == Some(self.commit) {
            DamageSet::default()
        } else {
            DamageSet::from_slice(&[Rectangle::from_size(self.dst.size)])
        }
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        // 원본 장면은 배경화면이나 잠금 화면의 검은 바탕이 늘 덮어 불투명하다. 요소 기준 좌표다
        OpaqueRegions::from_slice(&[Rectangle::from_size(self.dst.size)])
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<GlesRenderer> for MirrorElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        // GlesFrame에는 셰이더를 함께 받는 같은 이름의 메서드가 있다. 기본 셰이더로 그린다
        Frame::render_texture_from_to(
            frame,
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            Transform::Normal,
            1.0,
        )
    }
}

/// 원본(`source`)을 복제본 화면(`screen`)에 비율을 지켜 가운데에 맞춘 자리 (물리 좌표). 남는 곳은 검은 띠다.
/// 2944×1840을 1920×1080에 내면 1728×1080이고 좌우에 96픽셀씩, 1920×1080을 2944×1840에 내면 2944×1656이고
/// 위아래에 92픽셀씩이다. 홀수로 남으면 오른쪽·아래 띠가 한 픽셀 더 넓다
pub fn fit(source: Size<i32, Physical>, screen: Size<i32, Physical>) -> Rectangle<i32, Physical> {
    if source.w <= 0 || source.h <= 0 || screen.w <= 0 || screen.h <= 0 {
        return Rectangle::from_size((screen.w.max(0), screen.h.max(0)).into());
    }
    // 넓은 쪽에 맞추고 다른 쪽을 비율로 정한다. 정수로 견줘 같은 비율에서 띠가 생기지 않게 한다
    let (w, h) = if i64::from(source.w) * i64::from(screen.h)
        >= i64::from(screen.w) * i64::from(source.h)
    {
        let h = (f64::from(screen.w) * f64::from(source.h) / f64::from(source.w)).round() as i32;
        (screen.w, h.clamp(1, screen.h))
    } else {
        let w = (f64::from(screen.h) * f64::from(source.w) / f64::from(source.h)).round() as i32;
        (w.clamp(1, screen.w), screen.h)
    };
    Rectangle::new(
        ((screen.w - w) / 2, (screen.h - h) / 2).into(),
        (w, h).into(),
    )
}

/// 복제본 화면 안의 자리(`at`: 0~1로 나눈 값, 보이는 방향)를 원본 화면 안의 자리(0~1)로 옮긴다. 검은 띠에 닿으면
/// 원본의 가장 가까운 가장자리로 둔다: 가장자리 스와이프(숨은 막대 꺼내기)가 띠에서 시작해도 된다
pub fn to_source(
    at: Point<f64, Physical>,
    source: Size<i32, Physical>,
    screen: Size<i32, Physical>,
) -> Point<f64, Physical> {
    let placed = fit(source, screen);
    if placed.size.w <= 0 || placed.size.h <= 0 {
        return at;
    }
    let x = (at.x * f64::from(screen.w) - f64::from(placed.loc.x)) / f64::from(placed.size.w);
    let y = (at.y * f64::from(screen.h) - f64::from(placed.loc.y)) / f64::from(placed.size.h);
    (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)).into()
}

/// SetOutputMirror(name, source)를 받아들일 수 있는지. `outputs`는 꽂힌 화면과 지금 복제하는 원본이다.
/// 없는 화면, 자기 자신, 복제본을 원본으로(사슬), 다른 화면의 원본을 복제본으로(사슬) 하는 것은 거절한다
pub fn check(outputs: &[(String, Option<String>)], name: &str, source: &str) -> Result<(), String> {
    let mirror_of = |wanted: &str| {
        outputs
            .iter()
            .find(|(output, _)| output == wanted)
            .map(|(_, mirror_of)| mirror_of.as_deref())
    };
    if mirror_of(name).is_none() {
        return Err(format!("no output named {name}"));
    }
    let Some(source_mirrors) = mirror_of(source) else {
        return Err(format!("no output named {source}"));
    };
    if name == source {
        return Err(format!("{name} cannot mirror itself"));
    }
    if let Some(of) = source_mirrors {
        return Err(format!("{source} already mirrors {of}"));
    }
    if let Some((replica, _)) = outputs
        .iter()
        .find(|(output, mirror_of)| output != name && mirror_of.as_deref() == Some(name))
    {
        return Err(format!("{replica} mirrors {name}"));
    }
    Ok(())
}

/// 저장된 미러 설정(`wanted`: 화면 이름 → 원본 이름)을 꽂힌 화면(`connected`)에 맞춰 복제본 → 원본 표로 만든다.
/// 원본이 꽂혀 있지 않으면 그 화면은 혼자 켜진다(원본을 다시 꽂으면 미러로 돌아간다). 설정 파일을 손으로 고쳐 사슬이
/// 생겨도 이름순으로 앞의 것만 받아 사슬을 만들지 않는다
pub fn plan(
    connected: &[String],
    wanted: impl Fn(&str) -> Option<String>,
) -> BTreeMap<String, String> {
    let mut names: Vec<&String> = connected.iter().collect();
    names.sort();
    let mut plan = BTreeMap::new();
    for name in names {
        let Some(source) = wanted(name) else {
            continue;
        };
        if source == *name || !connected.contains(&source) {
            continue;
        }
        // 원본이 이미 복제본이거나, 이 화면을 복제하는 화면이 이미 있으면 사슬이다
        if plan.contains_key(&source) || plan.values().any(|of| of == name) {
            continue;
        }
        plan.insert(name.clone(), source);
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(w: i32, h: i32) -> Size<i32, Physical> {
        (w, h).into()
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn a_wider_source_gets_bars_above_and_below() {
        // 바깥 1920×1080(16:9) → 태블릿 2944×1840(16:10)
        assert_eq!(
            fit(size(1920, 1080), size(2944, 1840)),
            rect(0, 92, 2944, 1656)
        );
    }

    #[test]
    fn a_taller_source_gets_bars_on_the_sides() {
        // 태블릿 2944×1840 → 바깥 1920×1080
        assert_eq!(
            fit(size(2944, 1840), size(1920, 1080)),
            rect(96, 0, 1728, 1080)
        );
    }

    #[test]
    fn the_same_ratio_fills_the_screen() {
        assert_eq!(
            fit(size(1920, 1080), size(1280, 720)),
            rect(0, 0, 1280, 720)
        );
        assert_eq!(
            fit(size(2944, 1840), size(1472, 920)),
            rect(0, 0, 1472, 920)
        );
        assert_eq!(fit(size(800, 600), size(800, 600)), rect(0, 0, 800, 600));
    }

    #[test]
    fn odd_leftovers_round_and_stay_inside() {
        // 160×100 → 161×90: 너비 144, 남는 17픽셀은 왼쪽 8, 오른쪽 9
        let placed = fit(size(160, 100), size(161, 90));
        assert_eq!(placed, rect(8, 0, 144, 90));
        // 반올림: 3×2 → 4×3은 높이 3에 너비 4.5 → 너비 쪽이 넘치므로 너비 4, 높이 2.67 → 3
        assert_eq!(fit(size(3, 2), size(4, 3)), rect(0, 0, 4, 3));
        for (source, screen) in [
            (size(2944, 1840), size(1366, 768)),
            (size(1840, 2944), size(1920, 1080)),
            (size(1, 1000), size(1920, 1080)),
            (size(1000, 1), size(1920, 1080)),
        ] {
            let placed = fit(source, screen);
            assert!(placed.size.w >= 1 && placed.size.h >= 1, "{placed:?}");
            assert!(placed.loc.x >= 0 && placed.loc.y >= 0, "{placed:?}");
            assert!(placed.loc.x + placed.size.w <= screen.w, "{placed:?}");
            assert!(placed.loc.y + placed.size.h <= screen.h, "{placed:?}");
        }
    }

    #[test]
    fn a_rotated_source_is_fitted_as_seen() {
        // 세로로 돌린 태블릿(보이는 방향 1840×2944)을 가로 모니터에 내면 좌우가 넓게 빈다
        assert_eq!(
            fit(size(1840, 2944), size(1920, 1080)),
            rect(622, 0, 675, 1080)
        );
    }

    #[test]
    fn empty_sizes_do_not_divide_by_zero() {
        assert_eq!(fit(size(0, 0), size(1920, 1080)), rect(0, 0, 1920, 1080));
        assert_eq!(fit(size(1920, 1080), size(0, 0)), rect(0, 0, 0, 0));
    }

    /// 0~1로 나눈 자리는 부동소수점이라 조금 어긋나도 같다고 본다
    fn close(a: Point<f64, Physical>, b: (f64, f64)) -> bool {
        (a.x - b.0).abs() < 1e-9 && (a.y - b.1).abs() < 1e-9
    }

    #[test]
    fn touches_map_back_to_the_source() {
        let source = size(1920, 1080);
        let screen = size(2944, 1840); // 위아래 92픽셀 띠
        let at = |x: f64, y: f64| -> Point<f64, Physical> { (x / 2944.0, y / 1840.0).into() };
        // 가운데는 가운데로
        assert!(close(
            to_source(at(1472.0, 920.0), source, screen),
            (0.5, 0.5)
        ));
        // 띠가 끝나는 곳이 원본의 맨 위, 띠가 시작하는 곳이 맨 아래
        assert!(close(to_source(at(0.0, 92.0), source, screen), (0.0, 0.0)));
        assert!(close(
            to_source(at(2944.0, 1748.0), source, screen),
            (1.0, 1.0)
        ));
        // 띠 안은 가장 가까운 가장자리로
        assert_eq!(to_source(at(100.0, 10.0), source, screen).y, 0.0);
        assert_eq!(to_source(at(100.0, 1839.0), source, screen).y, 1.0);
        // 좌우 띠 (태블릿 원본을 바깥 화면에 냈을 때 바깥 화면의 터치)
        let sides = to_source(
            (10.0 / 1920.0, 0.5).into(),
            size(2944, 1840),
            size(1920, 1080),
        );
        assert!(close(sides, (0.0, 0.5)));
        // 비율이 같으면 그대로
        let same = to_source((0.25, 0.75).into(), size(1920, 1080), size(1280, 720));
        assert!(close(same, (0.25, 0.75)));
    }

    /// 왼쪽 반은 빨강, 오른쪽 반은 초록인 Argb8888 그림
    fn halves(width: usize, height: usize) -> Vec<u8> {
        let mut pixels = Vec::with_capacity(width * height * 4);
        for _ in 0..height {
            for x in 0..width {
                let [r, g, b] = if x < width / 2 {
                    [255, 0, 0]
                } else {
                    [0, 255, 0]
                };
                pixels.extend_from_slice(&[b, g, r, 255]);
            }
        }
        pixels
    }

    /// 원본 장면을 텍스처에 그리고, 비율이 다른 복제본에 비율을 지켜 낸다(llvmpipe). 원본 160×100(16:10)을
    /// 160×90(16:9)에 내면 144×90이고 좌우 8픽셀이 검다. 장면이 그대로면 다시 그리지 않고, 잠금 상태만 바뀌어도
    /// 복제본이 다시 낸다
    #[test]
    fn the_replica_shows_the_source_scene_with_bars() {
        use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

        use crate::testing::{self, Frames};

        let _gl = testing::gl_lock();
        let Some(mut renderer) = testing::software_renderer() else {
            eprintln!("no software EGL device; skipping");
            return;
        };
        let picture = halves(160, 100);
        let buffer = MemoryRenderBuffer::from_slice(
            &picture,
            Fourcc::Argb8888,
            (160, 100),
            1,
            Transform::Normal,
            None,
        );
        let scene = [testing::background(&mut renderer, &buffer)];
        let scene: Vec<&OutputRenderElements> = scene.iter().collect();
        let clear = [0.08, 0.08, 0.1, 1.0];

        let mut capture = Capture::new(&mut renderer, size(160, 100), 1.0).expect("texture");
        assert!(capture.is_empty());
        assert_eq!(capture.locked(), None);
        assert!(capture.draw(&mut renderer, &scene, clear, None).unwrap());
        // 같은 장면은 다시 그리지 않는다: 복제본도 쉰다
        assert!(!capture.draw(&mut renderer, &scene, clear, None).unwrap());
        assert!(capture.fits(size(160, 100), 1.0));
        assert!(!capture.fits(size(160, 100), 2.0));

        let element = capture.element(size(160, 90));
        assert_eq!(element.geometry(Scale::from(1.0)), rect(8, 0, 144, 90));
        let mut replica = Frames::new(&mut renderer, size(160, 90), 1.0);
        let shown = replica.render(
            &mut renderer,
            &[OutputRenderElements::Mirror(element.clone())],
        );
        let at = |x: usize, y: usize| testing::pixel(&shown, 160, x, y);
        // 좌우 띠는 검다 (Frames가 지우는 색)
        assert_eq!(at(0, 45), [0, 0, 0, 255]);
        assert_eq!(at(7, 45), [0, 0, 0, 255]);
        assert_eq!(at(152, 45), [0, 0, 0, 255]);
        assert_eq!(at(159, 0), [0, 0, 0, 255]);
        // 원본의 왼쪽 반(빨강)은 8~79, 오른쪽 반(초록)은 80~151
        assert_eq!(at(8, 0), [255, 0, 0, 255]);
        assert_eq!(at(60, 89), [255, 0, 0, 255]);
        assert_eq!(at(100, 45), [0, 255, 0, 255]);
        assert_eq!(at(151, 89), [0, 255, 0, 255]);

        // 텍스처가 그대로면 복제본의 손상도 없다
        let same = capture.element(size(160, 90));
        assert_eq!(same.current_commit(), element.current_commit());
        assert!(
            same.damage_since(Scale::from(1.0), Some(element.current_commit()))
                .is_empty()
        );
        // 잠금 상태만 바뀌어도(같은 픽셀) 복제본이 다시 내야 잠금 확인이 이 화면을 센다
        assert!(
            capture
                .draw(&mut renderer, &scene, clear, Some(false))
                .unwrap()
        );
        assert_eq!(capture.locked(), Some(false));
        let locked = capture.element(size(160, 90));
        assert_ne!(locked.current_commit(), element.current_commit());
        assert_eq!(
            locked
                .damage_since(Scale::from(1.0), Some(element.current_commit()))
                .to_vec(),
            vec![Rectangle::from_size(size(144, 90))]
        );
    }

    fn outputs(list: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
        list.iter()
            .map(|(name, of)| (name.to_string(), of.map(str::to_string)))
            .collect()
    }

    #[test]
    fn mirror_requests_are_checked() {
        let two = outputs(&[("DSI-1", None), ("DP-1", None)]);
        assert_eq!(check(&two, "DP-1", "DSI-1"), Ok(()));
        assert_eq!(check(&two, "DSI-1", "DP-1"), Ok(()));
        assert!(
            check(&two, "HDMI-A-1", "DSI-1")
                .unwrap_err()
                .contains("no output")
        );
        assert!(
            check(&two, "DP-1", "HDMI-A-1")
                .unwrap_err()
                .contains("no output")
        );
        assert!(check(&two, "DP-1", "DP-1").unwrap_err().contains("itself"));

        // DP-1이 DSI-1을 복제하는 중
        let mirrored = outputs(&[("DSI-1", None), ("DP-1", Some("DSI-1")), ("DP-2", None)]);
        // 복제본을 원본으로 삼으면 사슬이다
        assert!(
            check(&mirrored, "DP-2", "DP-1")
                .unwrap_err()
                .contains("already mirrors")
        );
        // 다른 화면의 원본을 복제본으로 삼아도 사슬이다
        assert!(
            check(&mirrored, "DSI-1", "DP-2")
                .unwrap_err()
                .contains("DP-1 mirrors DSI-1")
        );
        // 둘째 복제본은 된다
        assert_eq!(check(&mirrored, "DP-2", "DSI-1"), Ok(()));
        // 복제본이 원본을 바꾸는 것은 된다
        assert_eq!(check(&mirrored, "DP-1", "DP-2"), Ok(()));
        // 서로 복제하는 것은 안 된다
        assert!(check(&mirrored, "DSI-1", "DP-1").is_err());
    }

    fn planned(connected: &[&str], wanted: &[(&str, &str)]) -> Vec<(String, String)> {
        let connected: Vec<String> = connected.iter().map(|name| name.to_string()).collect();
        plan(&connected, |name| {
            wanted
                .iter()
                .find(|(output, _)| *output == name)
                .map(|(_, source)| source.to_string())
        })
        .into_iter()
        .collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn saved_mirrors_follow_what_is_plugged_in() {
        // 원본이 꽂혀 있으면 미러한다
        assert_eq!(
            planned(&["DSI-1", "DP-1"], &[("DP-1", "DSI-1")]),
            pairs(&[("DP-1", "DSI-1")])
        );
        // 원본이 빠지면 혼자 켜진다(설정은 그대로라 다시 꽂으면 미러로 돌아간다)
        assert_eq!(planned(&["DP-1"], &[("DP-1", "DSI-1")]), pairs(&[]));
        // 복제본이 빠지면 표에서 빠진다
        assert_eq!(planned(&["DSI-1"], &[("DP-1", "DSI-1")]), pairs(&[]));
        // 자기 자신은 받지 않는다
        assert_eq!(planned(&["DP-1"], &[("DP-1", "DP-1")]), pairs(&[]));
        // 한 원본에 복제본 둘
        assert_eq!(
            planned(
                &["DSI-1", "DP-1", "DP-2"],
                &[("DP-1", "DSI-1"), ("DP-2", "DSI-1")]
            ),
            pairs(&[("DP-1", "DSI-1"), ("DP-2", "DSI-1")])
        );
    }

    #[test]
    fn hand_edited_chains_keep_only_the_first() {
        // DP-1 → DSI-1 → DP-2: 이름순으로 DP-1이 먼저 받히고, DSI-1은 이미 원본이라 받지 않는다
        assert_eq!(
            planned(
                &["DSI-1", "DP-1", "DP-2"],
                &[("DP-1", "DSI-1"), ("DSI-1", "DP-2")]
            ),
            pairs(&[("DP-1", "DSI-1")])
        );
        // 서로 복제
        assert_eq!(
            planned(&["DSI-1", "DP-1"], &[("DP-1", "DSI-1"), ("DSI-1", "DP-1")]),
            pairs(&[("DP-1", "DSI-1")])
        );
        // 원본이 뒤에 오는 사슬: DP-2 → DP-3, DP-3 → DP-1
        assert_eq!(
            planned(
                &["DP-1", "DP-2", "DP-3"],
                &[("DP-2", "DP-3"), ("DP-3", "DP-1")]
            ),
            pairs(&[("DP-2", "DP-3")])
        );
    }
}

// SPDX-FileCopyrightText: 2017 Victor Berger and Victoria Brekenfeld
// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later AND MIT
//
// Smithay anvil의 udev.rs(MIT)를 바탕으로 했다.

//! DRM/KMS + libinput 백엔드 (그리는 GPU 하나). Smithay anvil의 udev 백엔드 구조를 단순화했다.
//! 화면 장치는 여럿일 수 있다: 주 장치 말고도 DisplayLink 독(EVDI) 같은 USB 화면 장치를 붙이면, 주 GPU가 그린
//! 버퍼를 그 장치에 dmabuf로 넘겨 화면에 올린다 (`add_card`).
//! 하드웨어 GPU가 없는 VM에서는 Mesa의 소프트웨어 렌더러(llvmpipe)로 그린다.

use std::{
    cell::Cell,
    cmp::Reverse,
    collections::HashMap,
    error::Error,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use smithay::{
    backend::{
        allocator::{
            Format, Fourcc, Modifier,
            dmabuf::AsDmabuf,
            format::FormatSet,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
        },
        drm::{
            DrmDevice, DrmDeviceFd, DrmError, DrmEvent, DrmNode, NodeType, Planes,
            compositor::{DrmCompositor, FrameError, FrameFlags, PrimaryPlaneElement},
            exporter::{ExportFramebuffer, gbm::GbmFramebufferExporter},
        },
        egl::{EGLContext, EGLDisplay, context::ContextPriority},
        input::InputEvent,
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{
            Color32F, ImportDma, ImportMemWl,
            element::{
                Element, Id, Kind, RenderElementStates, default_primary_scanout_output_compare,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                surface::render_elements_from_surface_tree,
            },
            gles::GlesRenderer,
            utils::with_renderer_surface_state,
        },
        session::{Event as SessionEvent, Session, libseat::LibSeatSession},
        udev::{UdevBackend, UdevEvent, all_gpus, primary_gpu},
    },
    desktop::{
        LayerSurface, Window, layer_map_for_output,
        space::space_render_elements,
        utils::{
            send_frames_surface_tree, surface_primary_scanout_output,
            update_surface_primary_scanout_output, with_surfaces_surface_tree,
        },
    },
    input::{
        keyboard::LedState,
        pointer::{CursorIcon, CursorImageStatus, CursorImageSurfaceData},
    },
    output::{Mode as WlMode, Output, PhysicalProperties, Scale as OutputScale},
    reexports::{
        calloop::{
            EventLoop, RegistrationToken,
            timer::{TimeoutAction, Timer},
        },
        drm::{
            ClientCapability, Device as _,
            control::{
                Device as ControlDevice, Mode as DrmMode, ModeTypeFlags, connector, crtc, plane,
            },
        },
        input::{ClickMethod, Device as InputDevice, DeviceCapability, Libinput, TapButtonMap},
        rustix::fs::OFlags,
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{Display, backend::GlobalId, protocol::wl_surface::WlSurface},
    },
    utils::{DeviceFd, IsAlive, Logical, Physical, Point, Rectangle, Scale, Size, Transform},
    wayland::{
        compositor::{SurfaceAttributes, SurfaceData, with_states},
        shell::wlr_layer::Layer,
    },
};

use crate::{
    background_effect::BackgroundEffectState,
    blur::{Blur, BlurTarget},
    config::{Config, parse_hex_color},
    cursor::Cursor,
    dbus::{Command, OutputInfo, PointerDevice},
    dmabuf::{self, Dmabufs},
    frame_floor::{GpuFloor, IDLE_RELEASE, INTERACTIVE_FOR},
    gpu::{GSK_RENDERER, Rendering, renderer_name},
    handover::{self, Wanted},
    keyboard_kind::{self, KeyboardKind},
    layout, lid,
    mirror::{self, Capture},
    pointer_list::{self, BTN_LEFT, PointerNode},
    prefs::{ModePref, PointerPrefs, SecondaryClick, TouchpadPrefs},
    render::{self, OutputRenderElements},
    screenshot,
    state::{BuntState, follows_primary},
    texture_shader,
};

type Allocator = GbmAllocator<DrmDeviceFd>;
type Exporter = GbmFramebufferExporter<DrmDeviceFd>;
type Compositor = DrmCompositor<Allocator, Exporter, (), DrmDeviceFd>;
type Buffer = <Allocator as smithay::backend::allocator::Allocator>::Buffer;
/// `Compositor`의 오류
type CompositorError = FrameError<
    <Allocator as smithay::backend::allocator::Allocator>::Error,
    <Buffer as AsDmabuf>::Error,
    <Exporter as ExportFramebuffer<Buffer>>::Error,
>;
type Elements = OutputRenderElements;

/// 출력이 쓰는 CRTC: 어느 화면 장치(`card`, DRM 카드의 장치 번호)의 어느 CRTC인가. CRTC 번호는 장치마다 따로
/// 매기므로, 화면 장치가 여럿이면(DisplayLink 독의 EVDI) 번호만으로는 출력이 겹칠 수 있다. 전에는 장치가 하나라
/// 번호만으로 찾았다
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CrtcId {
    card: libc::dev_t,
    handle: crtc::Handle,
}

impl CrtcId {
    /// 출력마다 다른 수 (프레임 바닥이 화면을 구분할 때)
    fn key(self) -> u64 {
        self.card.rotate_left(32) ^ u64::from(u32::from(self.handle))
    }
}

/// 화면 장치 하나. 주 장치(`UdevData::primary`)는 렌더러와 버퍼를 함께 쓴다. 다른 장치는 주 GPU가 그린 버퍼를
/// dmabuf로 가져가 화면에 올린다(GbmFramebufferExporter가 장치가 다른 버퍼를 가져온다, `add_card`)
struct Card {
    drm: DrmDevice,
    gbm: GbmDevice<DrmDeviceFd>,
    exporter: Exporter,
    /// 장치 노드 이름(card2). 커넥터 이름이 다른 장치와 겹칠 때 출력 이름에 붙인다
    name: String,
    /// 페이지 플립 이벤트 소스. 장치를 뺄 때 지운다. 주 장치의 것은 끝까지 두므로 None
    notifier: Option<RegistrationToken>,
}

/// 렌더러가 없는 USB 화면 장치의 드라이버. 이것들은 그리지 못하므로 주 장치로 고르지 않는다: DisplayLink(evdi),
/// 옛 DisplayLink(udl), USB 화면 가젯(gud)
const USB_DISPLAY_DRIVERS: [&str; 3] = ["evdi", "udl", "gud"];

/// 화면 버퍼의 색 형식. 앞의 것부터 시험한다
const COLOR_FORMATS: [Fourcc; 2] = [Fourcc::Abgr8888, Fourcc::Argb8888];
/// 다른 화면 장치(USB 화면 장치)의 색 형식. DisplayLink는 X11에서 쓰던 XRGB8888(ARGB8888의 불투명판)을 먼저
/// 준다: Wayland 컴포지터가 ABGR8888을 주면 DisplayLink 화면이 멈추거나 다시 켜지기를 되풀이한다는 보고가 있다(EVDI
/// 이슈 459). 주 장치처럼 ABGR8888을 주어도 TB375FC에서는 보였다
const SECONDARY_COLOR_FORMATS: [Fourcc; 2] = [Fourcc::Argb8888, Fourcc::Abgr8888];

/// 고를 수 있는 회전: 모니터를 시계 방향으로 돌린 각도 (SetOutputRotation)
pub(crate) const ROTATIONS: [u32; 4] = [0, 90, 180, 270];

/// 화면의 주사율을 모를 때 프레임 사이의 간격 (60Hz)
const DEFAULT_FRAME: Duration = Duration::from_micros(16_667);
/// 바뀐 것 없는 프레임이 이만큼 이어지면 렌더 루프가 쉰다. 다음 커밋, 입력, 요청이 깨운다(queue_redraw_all).
/// 전에는 바뀐 것이 없어도 16ms마다 다시 그려, 가만히 둔 화면에서도 1초에 약 62번 깨어났다
const IDLE_AFTER: u32 = 2;
/// 소프트웨어 렌더러에서 프레임 사이의 최소 간격 (60Hz)
const SOFTWARE_FRAME: Duration = Duration::from_micros(16_667);
/// 소프트웨어 렌더러에서 앞에 있지 않은 창에 프레임 알림을 보내는 간격 (30Hz)
const BACKGROUND_FRAME: Duration = Duration::from_micros(33_333);
/// 화면에 보이지 않은 표면(다른 창에 다 가려진 창, 숨은 막대)에 프레임 알림을 보내는 간격
const HIDDEN_FRAME_INTERVAL: Option<Duration> = Some(Duration::from_secs(1));
/// 세션이 시작될 때 셸이 첫 화면을 낼 때까지 기다리는 시간. 그때까지 화면을 그리지 않는다. 셸이 더 늦으면
/// 설정의 배경화면을 그린다
const FIRST_FRAME_WAIT: Duration = Duration::from_secs(5);
const CLEAR_COLOR: [f32; 4] = [0.08, 0.08, 0.1, 1.0];
/// 미러 복제본에서 원본 장면이 덮지 않는 띠의 색 (mirror.rs)
const MIRROR_BARS: Color32F = Color32F::BLACK;
const FALLBACK_TOP: [u8; 3] = [0x5b, 0x7c, 0xfa];
const FALLBACK_BOTTOM: [u8; 3] = [0xf2, 0xa7, 0xc3];
/// 배율을 고를 때 남겨야 하는 가장 작은 논리 화면 크기. macOS의 "더 큰 텍스트"도 1024×640보다
/// 작아지지 않는다. 이보다 작으면 메뉴바, Dock, 앱의 최소 크기가 화면을 넘는다
const MIN_LOGICAL_WIDTH: f64 = 1024.0;
const MIN_LOGICAL_HEIGHT: f64 = 640.0;
/// 배율 단계. wp_fractional_scale_v1은 1/120 단위라 0.25 단위는 그대로 전해진다
const SCALE_STEP: f64 = 0.25;
const MAX_SCALE: f64 = 4.0;
/// 시스템 설정에 보이는 배율 선택지 수 (macOS도 다섯 개를 보인다)
const SCALE_CHOICES: usize = 5;
/// 기본 배율이 맞추려는 논리 화면 밀도(ppi). 노트북·태블릿 화면은 macOS 노트북의 기본값,
/// 모니터는 macOS 5K 모니터의 기본값 가까이
const BUILTIN_PPI: f64 = 125.0;
const EXTERNAL_PPI: f64 = 110.0;

pub struct UdevData {
    pub session: LibSeatSession,
    renderer: GlesRenderer,
    /// 화면 장치들. 전에는 smithay의 DrmOutputManager가 가졌는데, 그것은 출력을 만들 때 검은 프레임을 바로
    /// 화면에 올려서 앞 세션의 마지막 화면이 사라졌다 (handover.rs). 전에는 장치가 하나였다
    cards: HashMap<libc::dev_t, Card>,
    /// 렌더러와 같은 GPU 쪽 화면 장치 (`cards`의 키). 앞 세션의 화면을 넘겨받고 넘기는 장치다
    primary: libc::dev_t,
    /// 화면 버퍼를 주 GPU에 만든다. 다른 화면 장치의 버퍼도 여기서 만든다
    allocator: Allocator,
    /// 렌더러가 그릴 수 있는 형식
    render_formats: Vec<Format>,
    outputs: HashMap<CrtcId, OutputSurface>,
    cursor: Cursor,
    /// 컴포지터가 그리는 커서(기본 화살표, 앱이 모양으로 고른 커서). 모양, 출력 배율, 크기가 바뀌면
    /// 다시 만든다
    cursor_buffer: MemoryRenderBuffer,
    cursor_hotspot: Point<f64, Logical>,
    cursor_key: Option<(CursorIcon, i32, u32)>,
    /// 연결된 포인터 장치(마우스, 터치패드). 시스템 설정의 마우스 설정을 쓴다
    pointer_devices: Vec<InputDevice>,
    /// 연결된 키보드. Caps Lock 같은 불을 키보드 상태에 맞춘다
    keyboard_devices: Vec<InputDevice>,
    /// 셸 유리 뒤 흐림 (blur.rs)
    blur: Blur,
    /// 렌더러로 정한 그리기 방식 (gpu.rs). 전에는 CPU로 그리는지만 적었다(software)
    rendering: Rendering,
    /// 컴포지터가 띄우는 프로그램에 더할 환경 변수 (gpu.rs)
    client_env: Vec<(&'static str, &'static str)>,
    /// 앱이 GPU로 그린 버퍼 (dmabuf.rs)
    pub dmabufs: Dmabufs,
    /// 앱 창 뒤 흐림 요청 (background_effect.rs)
    pub background_effects: BackgroundEffectState,
    /// 프레임이 떨어지면 GPU의 최소 클럭을 올린다 (frame_floor.rs). GPU가 받지 않으면 None
    frame_floor: Option<GpuFloor>,
    /// 최소 클럭을 건 동안 움직임이 멈추는 것을 보는 타이머
    frame_floor_timer: Option<RegistrationToken>,
}

impl UdevData {
    pub fn seat_name(&self) -> String {
        self.session.seat()
    }

    /// 화면 밖에 따로 그릴 때 (에이전트의 창 스크린샷), 앱의 dmabuf를 가져올 때
    pub fn renderer(&mut self) -> &mut GlesRenderer {
        &mut self.renderer
    }

    /// 컴포지터가 띄우는 프로그램에 더할 환경 변수 (앱의 그리기 방식)
    pub fn client_env(&self) -> &[(&'static str, &'static str)] {
        &self.client_env
    }

    /// 출력 하나를 만든다. 화면에는 아직 아무것도 올리지 않는다: 첫 프레임을 그릴 때까지 앞 세션이 남긴 화면이
    /// 그대로 있다. 형식과 모드는 커널에 시험해 보므로 쓸 수 없는 조합이면 여기서 실패한다
    fn new_compositor(
        &mut self,
        crtc: CrtcId,
        mode: DrmMode,
        connector: connector::Handle,
        output: &Output,
        planes: Option<Planes>,
    ) -> Result<Compositor, CompositorError> {
        let create = |backend: &mut Self, implicit: bool| {
            let primary = crtc.card == backend.primary;
            let card = backend
                .cards
                .get_mut(&crtc.card)
                .ok_or(FrameError::DrmError(DrmError::DeviceInactive))?;
            let surface = card
                .drm
                .create_surface(crtc.handle, mode, &[connector])
                .map_err(FrameError::DrmError)?;
            // 다른 장치는 주 GPU가 만든 버퍼를 가져가므로 두 장치가 같이 읽는 배치(선형)만 쓴다. 타일 modifier는
            // 그 장치가 모른다
            let formats: Vec<Format> = backend
                .render_formats
                .iter()
                .copied()
                .filter(|format| {
                    if primary {
                        !implicit || format.modifier == Modifier::Invalid
                    } else {
                        matches!(format.modifier, Modifier::Linear | Modifier::Invalid)
                    }
                })
                .collect();
            Compositor::new(
                output,
                surface,
                planes.clone(),
                backend.allocator.clone(),
                card.exporter.clone(),
                if primary {
                    COLOR_FORMATS
                } else {
                    SECONDARY_COLOR_FORMATS
                },
                formats,
                card.drm.cursor_size(),
                // 커서 평면의 버퍼는 그 장치에 만든다. 다른 장치에는 커서 평면을 주지 않는다(connector_connected)
                primary.then(|| card.gbm.clone()),
            )
        };
        create(self, false).or_else(|err| {
            tracing::warn!("failed to set up crtc {crtc:?}, lowering the bandwidth: {err:?}");
            self.with_less_bandwidth(create)
        })
    }

    /// 출력의 모드를 바꾼다. 다음 프레임에 화면에 오른다
    fn use_mode(&mut self, crtc: CrtcId, mode: DrmMode) -> Result<(), CompositorError> {
        let change = |backend: &mut Self, _implicit: bool| match backend.outputs.get_mut(&crtc) {
            Some(surface) => surface.compositor.use_mode(mode),
            None => Ok(()),
        };
        match change(self, false) {
            Err(err @ FrameError::DrmError(DrmError::TestFailed(_))) => {
                tracing::warn!("failed to set the mode of {crtc:?}, lowering the bandwidth: {err}");
                self.with_less_bandwidth(change)
            }
            result => result,
        }
    }

    /// 화면을 켜거나 모드를 바꾸는 `attempt`가 실패했을 때 대역폭을 줄이고 다시 해 본다. 평면과 커서를 내려 보고,
    /// 그래도 안 되면 모두 암묵적 modifier로 바꿔 본다(`attempt`의 둘째 인자). 전에 smithay의 DrmOutputManager가
    /// 하던 차례 그대로다
    fn with_less_bandwidth<T>(
        &mut self,
        attempt: impl Fn(&mut Self, bool) -> Result<T, CompositorError>,
    ) -> Result<T, CompositorError> {
        for surface in self.outputs.values_mut() {
            blank_frame(&mut surface.compositor, &mut self.renderer);
        }
        match attempt(self, false) {
            Ok(value) => return Ok(value),
            Err(err) => tracing::warn!("still failing, trying implicit modifiers: {err:?}"),
        }
        self.set_implicit_modifiers(true);
        let result = attempt(self, true);
        if result.is_err() {
            self.set_implicit_modifiers(false);
        }
        result
    }

    /// 모든 화면의 버퍼를 암묵적 modifier로, 또는 렌더러가 고를 수 있는 modifier로 다시 만든다
    fn set_implicit_modifiers(&mut self, implicit: bool) {
        // 다른 장치의 출력은 처음부터 선형 버퍼만 쓴다 (new_compositor)
        let primary = self.primary;
        for surface in self
            .outputs
            .iter_mut()
            .filter(|(crtc, _)| crtc.card == primary)
            .map(|(_, surface)| surface)
        {
            let code = surface.compositor.format();
            let modifiers: Vec<Modifier> = if implicit {
                vec![Modifier::Invalid]
            } else {
                self.render_formats
                    .iter()
                    .filter(|format| format.code == code)
                    .map(|format| format.modifier)
                    .collect()
            };
            if let Err(err) = surface
                .compositor
                .set_format(self.allocator.clone(), code, modifiers)
            {
                tracing::warn!("failed to change the buffer modifiers: {err:?}");
                continue;
            }
            blank_frame(&mut surface.compositor, &mut self.renderer);
        }
    }

    /// 세션이 끝날 때 화면을 다음 컴포지터에 넘긴다. CRTC를 켜 둔 채 끝나고, `keep_last_frame`이면 마지막 화면도
    /// 남겨 둔다 (handover.rs). 다른 VT에 가 있으면 화면이 이미 다른 세션의 것이므로 아무것도 하지 않는다
    fn hand_over_screens(&mut self, keep_last_frame: bool) {
        if !self.cards[&self.primary].drm.is_active() {
            return;
        }
        if keep_last_frame {
            for (crtc, surface) in &self.outputs {
                let Some(card) = self.cards.get(&crtc.card) else {
                    continue;
                };
                // 6.8보다 오래된 커널에서는 실패한다. 그때는 다음 세션이 그릴 때까지 화면이 검다
                if let Err(err) = handover::keep_last_frame(&card.drm, surface.compositor.plane()) {
                    tracing::warn!("failed to keep the last frame: {err}");
                }
            }
        }
        // 꺼 두면 smithay가 끝날 때 CRTC를 끄지 않고, 처음 본 상태로 되돌리지도 않는다
        for card in self.cards.values_mut() {
            card.drm.pause();
        }
        // 닫은 프레임버퍼를 smithay가 다시 지우면 경고만 남는다. 곧 프로세스가 끝나고 커널이 나머지를 치운다
        std::mem::forget(std::mem::take(&mut self.outputs));
    }
}

/// 화면 버퍼 하나에 검은 화면을 그려 바로 올린다. 평면을 쓰지 않아 대역폭이 가장 적다
fn blank_frame(compositor: &mut Compositor, renderer: &mut GlesRenderer) {
    let frame =
        compositor.render_frame::<_, Elements>(renderer, &[], Color32F::BLACK, FrameFlags::empty());
    match frame {
        Ok(frame) => {
            if frame.needs_sync()
                && let PrimaryPlaneElement::Swapchain(primary) = frame.primary_element
            {
                let _ = primary.sync.wait();
            }
        }
        Err(err) => {
            tracing::warn!("failed to render a blank frame: {err:?}");
            return;
        }
    }
    match compositor.commit_frame() {
        Ok(()) | Err(FrameError::EmptyFrame) => {}
        Err(err) => tracing::warn!("failed to show a blank frame: {err:?}"),
    }
}

/// 뒤에 있는 창에 마지막으로 프레임 알림을 보낸 때 (BACKGROUND_FRAME)
struct BackgroundFrame(Cell<Duration>);

struct OutputSurface {
    output: Output,
    /// 화면 크기로 고른 기본 배율 (recommended_scale)
    preferred_scale: f64,
    compositor: Compositor,
    connector: connector::Handle,
    /// 커넥터가 알려 준 모드. 화면이 권하는 모드가 먼저다 (sorted_modes)
    modes: Vec<DrmMode>,
    mode: DrmMode,
    /// 기기에 붙은 화면 (eDP, LVDS, DSI)
    builtin: bool,
    /// EDID의 모니터 이름이나 제조사. 모르면 빈 문자열
    description: String,
    wallpaper: MemoryRenderBuffer,
    /// 페이지 플립을 기다리는 프레임이 있다
    frame_pending: bool,
    /// 마지막으로 프레임을 내보낸 때 (소프트웨어 렌더러의 60Hz 제한)
    rendered_at: Option<Instant>,
    /// 마지막으로 그려 본 때(바뀐 것이 없어 내보내지 않은 프레임 포함). 다시 그리기를 한 프레임 간격 넘게 띄운다
    tried_at: Option<Instant>,
    /// 바뀐 것 없이 이어진 프레임 수 (IDLE_AFTER)
    idle_frames: u32,
    /// 잡아 둔 다시 그리기와 그 시각
    redraw_timer: Option<(RegistrationToken, Instant)>,
    /// 셸의 첫 화면을 이때까지 기다린다. 첫 프레임을 그린 뒤에는 None이다
    first_frame_deadline: Option<Instant>,
    /// 앱과 셸에 알린 wl_output. 미러 복제본인 동안은 None이다: 앱과 셸은 그 화면을 모른다 (mirror.rs)
    global: Option<GlobalId>,
    /// 이 화면이 복제하는 원본 화면의 이름. Some이면 Space 밖에 있고 원본의 장면만 그린다 (mirror.rs)
    mirror_of: Option<String>,
    /// 이 화면을 복제하는 화면이 있으면 장면을 따로 그려 두는 텍스처 (mirror.rs)
    mirror: Option<Capture>,
    /// 덮개를 닫아 끈 화면 (lid.rs). 그리지 않고 CRTC를 끈다. 다른 화면이 Space에 있으면 Space에서도 빼고(wl_output
    /// 없음), 혼자 남은 화면이면 Space에 둔 채 어둡게만 둔다
    off: bool,
}

impl OutputSurface {
    /// 프레임 사이의 간격: 화면의 주사율. 소프트웨어 렌더러는 60Hz보다 자주 그리지 않는다
    fn frame_interval(&self, cpu_composited: bool) -> Duration {
        let interval = u64::try_from(WlMode::from(self.mode).refresh)
            .ok()
            .filter(|millihertz| *millihertz > 0)
            .map_or(DEFAULT_FRAME, |millihertz| {
                Duration::from_nanos(1_000_000_000_000 / millihertz)
            });
        if cpu_composited {
            interval.max(SOFTWARE_FRAME)
        } else {
            interval
        }
    }
}

pub fn run(config: Config) -> Result<(), Box<dyn Error>> {
    let mut event_loop: EventLoop<'static, BuntState> = EventLoop::try_new()?;
    let display: Display<BuntState> = Display::new()?;
    // 바뀐 곳(2026-12-09): 이벤트가 몰릴 때 클라이언트를 끊지 않게 버퍼 상한을 올린다 (state.rs의 CLIENT_BUFFER_MAX)
    display
        .handle()
        .set_default_max_buffer_size(crate::state::CLIENT_BUFFER_MAX);

    let (mut session, session_notifier) = LibSeatSession::new()?;
    let seat_name = session.seat();

    let udev = UdevBackend::new(&seat_name)?;
    // SoC에서는 화면 장치와 GPU가 따로라서 카드가 둘이다. 그리기만 하는 GPU(panthor 등)에는 커넥터가 없으므로
    // 커넥터가 있는 카드를 먼저 고른다. Mesa가 화면 장치에서 렌더 노드를 찾아 준다. USB 화면 장치(DisplayLink 독)는
    // 커넥터가 있어도 그리지 못하므로 주 장치로 고르지 않는다: 독을 꽂은 채 로그인하면 그것이 먼저 잡힐 수 있다
    let gpus = all_gpus(&seat_name).unwrap_or_default();
    let can_lead = |path: &PathBuf| has_connectors(path) && !is_usb_display(path);
    let gpu = primary_gpu(&seat_name)?
        .filter(can_lead)
        .or_else(|| gpus.iter().find(|path| can_lead(path)).cloned())
        .or_else(|| gpus.first().cloned())
        .and_then(|path| DrmNode::from_path(path).ok())
        .ok_or("no GPU found")?;
    let primary = gpu
        .node_with_type(NodeType::Primary)
        .and_then(Result::ok)
        .unwrap_or(gpu);
    let path: PathBuf = udev
        .device_list()
        .find(|(device_id, _)| *device_id == primary.dev_id())
        .map(|(_, path)| path.to_owned())
        .ok_or("GPU is not known to udev")?;
    let primary_id = primary.dev_id();
    tracing::info!("using GPU {}", path.display());

    let fd = session.open(
        &path,
        OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
    )?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    // 가상 GPU(virtio-gpu 등)의 커널은 커서 핫스폿을 알리겠다고 한 클라이언트에게만 커서 평면을
    // 보인다. smithay는 이 기능을 켜지 않아 커서를 늘 화면에 합성했다. 이 기능은 원자적 모드를 켠
    // 뒤라야 켜지고, smithay는 DrmDevice를 만들 때 본 평면만 쓰므로 DrmDevice보다 먼저 둘 다 켠다.
    // 핫스폿 속성은 0으로 남지만, smithay가 커서 평면을 핫스폿만큼 옮겨 놓으므로 커서는 제자리에 그려진다
    if fd
        .set_client_capability(ClientCapability::Atomic, true)
        .is_ok()
        && fd
            .set_client_capability(ClientCapability::CursorPlaneHotspot, true)
            .is_ok()
    {
        tracing::info!("virtual cursor plane enabled");
    }
    // 켜진 CRTC를 끄지 않는다. 쓰지 않을 것은 출력을 만들 때 끈다 (take_over_screens, handover.rs)
    let (drm, drm_notifier) = DrmDevice::new(fd.clone(), false)?;
    let gbm = GbmDevice::new(fd)?;

    // 안전: GBM 장치는 EGL 디스플레이보다 오래 산다 (둘 다 UdevData가 끝까지 가진다)
    let egl_display = unsafe { EGLDisplay::new(gbm.clone())? };
    // 앱의 GPU 작업이 많을 때도 컴포지터의 그리기가 먼저 돌게 높은 우선순위를 달라고 한다. EGL_IMG_context_priority가
    // 없거나 드라이버가 권한(CAP_SYS_NICE 등)을 보고 거절하면 보통 우선순위로 만든다
    let egl_context = EGLContext::new_with_priority(&egl_display, ContextPriority::High)?;
    let mut renderer = unsafe { GlesRenderer::new(egl_context)? };
    // 렌더러가 CPU로 그리는지만 보던 것을, 앱이 GPU로 그릴 수 있는지까지 정하게 바꿨다 (gpu.rs)
    let renderer_name = renderer_name(&mut renderer);
    let mut rendering = Rendering::from_renderer_name(&renderer_name);
    tracing::info!("renderer: {renderer_name}");
    let render_formats: FormatSet = renderer.egl_context().dmabuf_render_formats().clone();
    let shm_formats: Vec<_> = renderer.shm_formats().collect();
    // 앱이 GPU로 그릴 수 있으면 컴포지터가 그리는 GPU의 렌더 노드로 linux-dmabuf를 연다. 화면 장치의 렌더
    // 노드만 보던 것을 EGL이 알리는 장치부터 보게 바꿨다(화면 장치와 GPU가 다른 SoC, dmabuf.rs)
    let render_node = dmabuf::render_node(&egl_display, Some(gpu));
    if rendering.gpu_clients && render_node.is_none() {
        tracing::info!("linux-dmabuf disabled: no render node for {gpu}");
    }
    let dmabuf_device = render_node
        .filter(|_| rendering.gpu_clients)
        .map(|node| (node, renderer.dmabuf_formats()));
    let dmabufs = Dmabufs::new::<BuntState>(&display.handle(), dmabuf_device);
    // linux-dmabuf를 열지 못했으면(렌더 노드나 형식이 없다) 앱이 GPU로 그린 버퍼를 보낼 곳이 없으므로
    // GTK도 CPU로 그리게 한다
    rendering.gpu_clients &= dmabufs.enabled();
    let inherited = std::env::var(GSK_RENDERER)
        .ok()
        .filter(|value| !value.is_empty());
    let client_env = rendering.client_env(inherited.as_deref());
    match (&inherited, client_env.first()) {
        (Some(value), _) => tracing::info!("apps: {GSK_RENDERER}={value} from the session"),
        (None, None) => tracing::info!("apps: GTK picks its GPU renderer"),
        (None, Some((_, value))) if rendering.gpu_clients => {
            tracing::info!("apps: drawn with the GPU ({GSK_RENDERER}={value})");
        }
        (None, Some((_, value))) => {
            tracing::info!("apps: drawn with the CPU ({GSK_RENDERER}={value})");
        }
    }
    let background_effects =
        BackgroundEffectState::new::<BuntState>(&display.handle(), config.effects.blur);
    // 프레임 바닥: 컴포지터가 그리는 GPU가 최소 클럭을 받을 때만 (frame_floor.rs)
    let frame_floor = render_node.and_then(|node| {
        GpuFloor::open(
            node.major(),
            node.minor(),
            config.gpu.min_fps,
            config.gpu.min_fps_max_mhz,
        )
    });
    if let Some(floor) = &frame_floor {
        tracing::info!(
            "frame floor: {} frames a second while the person moves the screen, GPU up to {} MHz",
            config.gpu.min_fps,
            floor.top_mhz()
        );
    }

    let allocator = GbmAllocator::new(
        gbm.clone(),
        GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
    );
    // 앱 버퍼(dmabuf)를 화면 평면에 바로 올리지 않는다 (dmabuf.rs). 전에는 카드 노드를 주었지만
    // 앱 버퍼가 없어 쓰이지 않았다
    let exporter = GbmFramebufferExporter::new(gbm.clone(), None);

    let cursor = Cursor::load(&config.cursor.theme, config.cursor.size);
    let (cursor_buffer, cursor_hotspot) = cursor.buffer(CursorIcon::Default, 1);

    let card_name = card_name(&path);
    let backend = UdevData {
        session,
        renderer,
        cards: HashMap::from([(
            primary_id,
            Card {
                drm,
                gbm,
                exporter,
                name: card_name,
                notifier: None,
            },
        )]),
        primary: primary_id,
        allocator,
        render_formats: render_formats.into_iter().collect(),
        outputs: HashMap::new(),
        cursor,
        cursor_buffer,
        cursor_hotspot,
        cursor_key: None,
        pointer_devices: Vec::new(),
        keyboard_devices: Vec::new(),
        blur: Blur::default(),
        rendering,
        client_env,
        dmabufs,
        background_effects,
        frame_floor,
        frame_floor_timer: None,
    };
    let mut state = BuntState::new(
        display,
        event_loop.handle(),
        event_loop.get_signal(),
        config,
        backend,
    )?;
    state.shm_state.update_formats(shm_formats);
    state.apply_pointer_prefs();

    event_loop
        .handle()
        .insert_source(drm_notifier, move |event, _, state| match event {
            DrmEvent::VBlank(handle) => state.frame_finish(CrtcId {
                card: primary_id,
                handle,
            }),
            DrmEvent::Error(err) => tracing::error!("DRM error: {err:?}"),
        })
        .map_err(|err| err.error)?;

    state.take_over_screens();
    if state.backend.outputs.is_empty() {
        return Err("no connected display".into());
    }
    // 세션 전에 꽂혀 있던 다른 화면 장치(DisplayLink 독)
    let others: Vec<(libc::dev_t, PathBuf)> = udev
        .device_list()
        .filter(|(device_id, _)| *device_id != primary_id)
        .map(|(device_id, path)| (device_id, path.to_owned()))
        .collect();
    for (device_id, path) in others {
        state.add_card(device_id, &path);
    }
    state.scan_connectors();
    // 저장된 미러를 켠다 (mirror.rs). 복제본은 원본이 처음 그릴 때까지 앞 세션의 마지막 화면을 둔다
    state.apply_mirrors();
    // 덮개가 닫힌 채 뜨면 libinput이 장치를 붙일 때 알린다 (lid.rs). 그 전에는 열린 것으로 본다
    state.update_lid();
    state.arrange_outputs();
    state.publish_outputs();
    // 화면을 꽂거나 빼거나, 화면이 권하는 모드가 바뀌면(VM 창 크기 변경 등) 커널이 알린다
    event_loop
        .handle()
        .insert_source(udev, move |event, _, state| match event {
            // DisplayLink 독을 꽂으면 DisplayLinkManager가 EVDI 장치를 만든다
            UdevEvent::Added { device_id, path } => {
                if state.add_card(device_id, &path) {
                    state.connectors_changed();
                }
            }
            UdevEvent::Changed { device_id } => {
                if state.backend.cards.contains_key(&device_id) {
                    state.connectors_changed();
                }
            }
            UdevEvent::Removed { device_id } => state.remove_card(device_id),
        })
        .map_err(|err| err.error)?;

    let mut libinput = Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(
        state.backend.session.clone().into(),
    );
    libinput
        .udev_assign_seat(&seat_name)
        .map_err(|()| "failed to assign libinput seat")?;
    // 좌석을 붙이며 쌓인 장치 추가 이벤트는 fd를 읽히게 하지 않으므로 첫 루프에서 꺼내게 깨운다
    // (libinput_source.rs). 세션이 돌아와 libinput을 다시 켤 때도 같다
    let (input, wake_input) = crate::libinput_source::LibinputSource::new(libinput.clone())?;
    wake_input.ping();
    event_loop
        .handle()
        .insert_source(input, |event, _, state| {
            // 장치가 붙고 떨어지면 입력 모드를 다시 정한다 (input_mode.rs)
            state.track_input_device(&event);
            match &event {
                InputEvent::DeviceAdded { device } => {
                    state.pointer_device_added(device);
                    state.keyboard_device_added(device);
                    state.lid_device_added(device);
                }
                InputEvent::DeviceRemoved { device } => {
                    state.pointer_device_removed(device);
                    state.keyboard_device_removed(device);
                    state.lid_device_removed(device);
                }
                _ => {}
            }
            // 덮개 스위치와, 덮개가 닫힌 동안의 내장 입력 (lid.rs). 사람의 입력으로 세기(process_input_event의
            // agent_guard) 전에 거른다: 닫힌 덮개 밑에서 눌린 것은 사람이 한 일이 아니다
            if state.lid_event(&event) {
                return;
            }
            // 쓰지 않을 때 끈 화면을 깨우는 입력은 앱에 보내지 않는다 (idle.rs). 그래도 사람이 한 일이다
            if state.idle_event(&event) {
                state.idle_swallowed_human(&event);
                return;
            }
            state.process_input_event(event);
            // 키와 단추는 컴포지터가 그리는 것(스크린샷 영역, 막대, 창 자리)도 바꾼다
            state.queue_redraw_all();
        })
        .map_err(|err| err.error)?;

    // 쓰지 않을 때 화면을 끄는 시계 (idle.rs)
    event_loop
        .handle()
        .insert_source(Timer::from_duration(crate::idle::TICK), |_, _, state| {
            state.idle_tick();
            TimeoutAction::ToDuration(crate::idle::TICK)
        })
        .map_err(|err| err.error)?;

    event_loop
        .handle()
        .insert_source(session_notifier, move |event, _, state| match event {
            SessionEvent::PauseSession => {
                libinput.suspend();
                for card in state.backend.cards.values_mut() {
                    card.drm.pause();
                }
                // 다른 가상 터미널로 가면 누르고 있던 키와 단추를 떼는 이벤트가 오지 않는다 (agent_guard.rs)
                state.agent_guard.human.release_all();
                state.caps_key.forget();
                if let Some(floor) = &mut state.backend.frame_floor {
                    floor.release(Instant::now());
                }
            }
            SessionEvent::ActivateSession => {
                if libinput.resume().is_err() {
                    tracing::warn!("failed to resume libinput");
                }
                wake_input.ping();
                for card in state.backend.cards.values_mut() {
                    if let Err(err) = card.drm.activate(false) {
                        tracing::warn!("failed to activate DRM device {}: {err}", card.name);
                    }
                }
                for surface in state.backend.outputs.values_mut() {
                    if let Err(err) = surface.compositor.reset_state() {
                        tracing::warn!("failed to reset DRM surface state: {err}");
                    }
                    surface.frame_pending = false;
                }
                state.render_all();
            }
        })
        .map_err(|err| err.error)?;

    tracing::info!("listening on {:?}", state.socket_name);
    for command in state.config.session.prepare.clone() {
        state.run_and_wait(&command);
    }
    // 셸이 끝나면 [session] exit-with-shell을 따른다 (session.rs)
    state.spawn_shell();
    state.spawn_input_method();
    for command in state.config.session.startup.clone() {
        state.spawn(&command);
    }
    state.render_all();

    event_loop.run(None, &mut state, |state| {
        state.space.refresh();
        state.popups.cleanup();
        // 글 입력이 켜지거나 꺼졌으면 셸의 화면 키보드에 알린다 (osk.rs). 앱의 요청, 포커스 바꾸기, 잠금이 모두 바꾼다
        state.publish_text_input();
        if let Err(err) = state.display_handle.flush_clients() {
            tracing::warn!("failed to flush clients: {err}");
        }
    })?;
    // 클라이언트의 연결이 아직 살아 있을 때 실행한다. 이 함수가 끝나면 화면(Wayland 소켓)이 사라진다
    for command in state.config.session.finish.clone() {
        state.run_and_wait(&command);
    }
    state.hand_over_screens();
    Ok(())
}

impl BuntState {
    /// 컴포지터가 끝날 때. 창이 남은 채 끝나면(⌃⌥⌫) 앱의 내용을 다음 세션까지 화면에 두지 않는다. 잠긴 동안에는
    /// 잠금 화면이 보이므로 남겨도 된다 (handover.rs)
    fn hand_over_screens(&mut self) {
        let keep_last_frame = self.session_lock.is_locked() || self.all_windows().next().is_none();
        self.backend.hand_over_screens(keep_last_frame);
    }

    /// 컴포지터가 뜰 때: 앞 컴포지터가 켜 둔 화면을 끄지 않고 넘겨받고, 쓰지 않을 것만 끈다 (handover.rs)
    fn take_over_screens(&mut self) {
        let primary = self.backend.primary;
        let connected = self.connected_screens(primary);
        let drm = &mut self
            .backend
            .cards
            .get_mut(&primary)
            .expect("the primary card")
            .drm;
        let result = if drm.is_atomic() {
            let mut kept: Vec<plane::Handle> = Vec::new();
            let keep: Vec<_> = connected
                .iter()
                .filter_map(|(info, crtc)| {
                    let planes = drm.planes(&crtc.handle).ok()?;
                    let primary = planes
                        .primary
                        .iter()
                        .map(|plane| plane.handle)
                        .find(|plane| !kept.contains(plane))?;
                    kept.push(primary);
                    Some((info.handle(), crtc.handle, primary))
                })
                .collect();
            handover::turn_off_unused(drm, &keep).map_err(|err| err.to_string())
        } else {
            Err("this driver has no atomic modesetting".to_owned())
        };
        // 켜진 것을 하나하나 끄지 못하면 전처럼 다 끄고 시작한다. 패널이 다시 켜지지만 화면은 맞다
        if let Err(err) = result {
            tracing::warn!("resetting the display: {err}");
            if let Err(err) = drm.reset_state() {
                tracing::warn!("failed to reset the display: {err}");
            }
        }
        for (info, crtc) in connected {
            self.connector_connected(info, crtc);
        }
        // 커널 콘솔이 있으면 앞 세션의 마지막 화면은 이미 없다: 앞 세션의 파일이 닫힐 때 콘솔이 화면을 가져갔다.
        // 첫 화면을 낼 때까지 콘솔 글자가 보이지 않게 검게 덮는다. CRTC는 끄지 않는다
        if handover::kernel_console_present() {
            let UdevData {
                outputs, renderer, ..
            } = &mut self.backend;
            for surface in outputs.values_mut() {
                blank_frame(&mut surface.compositor, renderer);
            }
        }
    }

    /// 연결된 커넥터 가운데 아직 출력이 없는 것에 출력을 만든다. 주 장치의 것부터 만든다
    fn scan_connectors(&mut self) {
        let primary = self.backend.primary;
        let mut cards: Vec<libc::dev_t> = self.backend.cards.keys().copied().collect();
        cards.sort_by_key(|card| (*card != primary, *card));
        for card in cards {
            for (info, crtc) in self.connected_screens(card) {
                self.connector_connected(info, crtc);
            }
        }
    }

    /// 화면 장치 `card`의 연결된 커넥터 가운데 아직 출력이 없는 것과 쓸 CRTC
    fn connected_screens(&self, card: libc::dev_t) -> Vec<(connector::Info, CrtcId)> {
        let Some(device) = self.backend.cards.get(&card).map(|card| &card.drm) else {
            return Vec::new();
        };
        let resources = match device.resource_handles() {
            Ok(resources) => resources,
            Err(err) => {
                tracing::warn!("failed to read DRM resources: {err}");
                return Vec::new();
            }
        };
        let on_card = || {
            self.backend
                .outputs
                .iter()
                .filter(move |(crtc, _)| crtc.card == card)
        };
        let used: Vec<crtc::Handle> = on_card().map(|(crtc, _)| crtc.handle).collect();
        let known: Vec<connector::Handle> =
            on_card().map(|(_, surface)| surface.connector).collect();
        let mut infos = Vec::new();
        let mut wanted = Vec::new();
        for handle in resources.connectors() {
            if known.contains(handle) {
                continue;
            }
            let Ok(info) = device.get_connector(*handle, true) else {
                continue;
            };
            if info.state() != connector::State::Connected || info.modes().is_empty() {
                continue;
            }
            wanted.push(Wanted {
                connector: infos.len(),
                current: handover::current_crtc(device, &info),
                possible: info
                    .encoders()
                    .iter()
                    .filter_map(|encoder| device.get_encoder(*encoder).ok())
                    .flat_map(|encoder| resources.filter_crtcs(encoder.possible_crtcs()))
                    .collect(),
            });
            infos.push(info);
        }
        handover::assign_crtcs(&wanted, &used)
            .into_iter()
            .map(|(index, handle)| (infos[index].clone(), CrtcId { card, handle }))
            .collect()
    }

    fn connector_connected(&mut self, info: connector::Info, crtc: CrtcId) {
        let Some(card) = self.backend.cards.get(&crtc.card) else {
            return;
        };
        let primary = crtc.card == self.backend.primary;
        let card_name = card.name.clone();
        let edid = edid_blob(&card.drm, info.handle());
        // 다른 장치에는 주 평면만 쓴다. 커서와 앱 창은 주 GPU가 화면 버퍼에 함께 그린다: 커서 버퍼를 그 장치에
        // 따로 만들 필요가 없고, 앱 버퍼를 그 장치에 바로 올리지도 않는다
        let planes = card.drm.planes(&crtc.handle).ok().map(|planes| {
            if primary {
                planes
            } else {
                Planes {
                    primary: planes.primary,
                    cursor: Vec::new(),
                    overlay: Vec::new(),
                }
            }
        });
        let cursor_size = card.drm.cursor_size();
        let name = format!("{}-{}", info.interface().as_str(), info.interface_id());
        // 커넥터 이름은 장치마다 따로 매긴다. 다른 장치의 출력과 겹치면 장치 이름을 붙인다(설정이 이름으로 기억한다)
        let name = unique_output_name(
            name,
            &card_name,
            self.backend
                .outputs
                .values()
                .map(|surface| surface.output.name()),
        );
        let modes = sorted_modes(&info);
        // 사용자가 고정한 모드가 있으면 그것을, 없으면 화면이 권하는 모드를 쓴다
        let saved = self.prefs.output(&name).cloned();
        let saved_rotation = saved.as_ref().and_then(|prefs| prefs.rotation);
        let drm_mode = saved
            .as_ref()
            .and_then(|prefs| prefs.mode)
            .and_then(|pin| find_mode(&modes, pin))
            .unwrap_or(modes[0]);
        let wl_mode = WlMode::from(drm_mode);
        let (width_mm, height_mm) = info.size().unwrap_or((0, 0));
        let builtin = matches!(
            info.interface(),
            connector::Interface::EmbeddedDisplayPort
                | connector::Interface::LVDS
                | connector::Interface::DSI
        );
        let preferred_scale = recommended_scale(
            WlMode::from(modes[0]).size,
            (width_mm as i32, height_mm as i32),
            builtin,
        );
        // 사용자가 고른 배율이 없으면 화면 크기로 고른 기본 배율을 쓴다
        let scale = saved
            .and_then(|prefs| prefs.scale)
            .unwrap_or(preferred_scale);
        let scale = nearest_scale(&scales_for(wl_mode.size.w, wl_mode.size.h), scale);
        // 시스템 설정에서 고른 회전 (모니터를 세워 쓴다)
        let transform = saved_rotation.map_or(Transform::Normal, rotation_transform);
        let (make, model) = edid.map(|edid| parse_edid(&edid)).unwrap_or_default();
        let description = if model.is_empty() {
            make.clone()
        } else {
            model.clone()
        };

        let output = Output::new(
            name.clone(),
            PhysicalProperties {
                size: (width_mm as i32, height_mm as i32).into(),
                subpixel: info.subpixel().into(),
                make: if make.is_empty() {
                    "Unknown".into()
                } else {
                    make
                },
                model: if model.is_empty() {
                    "Unknown".into()
                } else {
                    model
                },
            },
        );
        let global = output.create_global::<BuntState>(&self.display_handle);
        let x = self
            .space
            .outputs()
            .filter_map(|output| self.space.output_geometry(output))
            .map(|geo| geo.loc.x + geo.size.w)
            .max()
            .unwrap_or(0);
        output.set_preferred(WlMode::from(modes[0]));
        output.change_current_state(
            Some(wl_mode),
            Some(transform),
            Some(output_scale(scale)),
            Some((x, 0).into()),
        );
        self.space.map_output(&output, (x, 0));

        if let Some(planes) = &planes {
            tracing::info!(
                "output {name}: {}planes primary {}, cursor {}, overlay {}; cursor size {:?}",
                if primary {
                    String::new()
                } else {
                    format!("on {card_name}, drawn by the main GPU; ")
                },
                planes.primary.len(),
                planes.cursor.len(),
                planes.overlay.len(),
                cursor_size
            );
        }
        let compositor =
            match self
                .backend
                .new_compositor(crtc, drm_mode, info.handle(), &output, planes)
            {
                Ok(compositor) => compositor,
                Err(err) => {
                    tracing::warn!("failed to set up output {name}: {err:?}");
                    self.space.unmap_output(&output);
                    self.display_handle.remove_global::<BuntState>(global);
                    return;
                }
            };
        // 앞 컴포지터의 모드를 그대로 쓰면 첫 프레임이 페이지 플립이다. e2e 1번이 이 기록을 본다
        tracing::info!(
            "output {name}: {}",
            if compositor.surface().commit_pending() {
                "the first frame sets the mode"
            } else {
                "keeping the mode of the previous compositor"
            }
        );

        let wallpaper = self.config.wallpaper_buffer(wl_mode, transform);
        tracing::info!(
            "output {name}: {}x{} @ {} mHz, scale {scale}",
            wl_mode.size.w,
            wl_mode.size.h,
            wl_mode.refresh
        );
        self.backend.outputs.insert(
            crtc,
            OutputSurface {
                output,
                preferred_scale,
                compositor,
                connector: info.handle(),
                modes,
                mode: drm_mode,
                builtin,
                description,
                wallpaper,
                frame_pending: false,
                rendered_at: None,
                tried_at: None,
                idle_frames: 0,
                redraw_timer: None,
                first_frame_deadline: Some(Instant::now() + FIRST_FRAME_WAIT),
                global: Some(global),
                mirror_of: None,
                mirror: None,
                off: false,
            },
        );
    }

    /// 화면을 꽂거나 뺐거나 화면이 권하는 모드가 바뀌었을 때(udev change 이벤트). 사용자가 모드를
    /// 고정하지 않은 출력은 화면이 새로 권하는 모드로 바꾼다
    fn connectors_changed(&mut self) {
        let mut removed = Vec::new();
        let mut changed = false;
        let crtcs: Vec<CrtcId> = self.backend.outputs.keys().copied().collect();
        for crtc in crtcs {
            let connector = self.backend.outputs[&crtc].connector;
            let info = match self
                .backend
                .cards
                .get(&crtc.card)
                .map(|card| card.drm.get_connector(connector, true))
            {
                Some(Ok(info))
                    if info.state() == connector::State::Connected && !info.modes().is_empty() =>
                {
                    info
                }
                _ => {
                    removed.push(crtc);
                    continue;
                }
            };
            let modes = sorted_modes(&info);
            let surface = self.backend.outputs.get_mut(&crtc).unwrap();
            if modes
                .iter()
                .map(mode_key)
                .eq(surface.modes.iter().map(mode_key))
            {
                continue;
            }
            changed = true;
            surface.output.set_preferred(WlMode::from(modes[0]));
            surface.modes = modes;
            let pinned = self
                .prefs
                .output(&surface.output.name())
                .and_then(|prefs| prefs.mode)
                .and_then(|pin| find_mode(&surface.modes, pin));
            let target = pinned.unwrap_or(surface.modes[0]);
            if mode_key(&target) != mode_key(&surface.mode) {
                self.apply_mode(crtc, target);
            }
        }
        for crtc in removed {
            self.remove_output(crtc);
            changed = true;
        }
        let before = self.backend.outputs.len();
        self.scan_connectors();
        // 꽂은 화면이 저장된 미러의 복제본이거나 원본이면 미러로 돌아가고, 원본이 빠진 복제본은 혼자 켜진다
        // (mirror.rs). 배치는 아래에서 다시 한다
        let mirrors_changed = self.apply_mirrors();
        // 새로 꽂은 화면은 아직 그린 적이 없다
        self.queue_redraw_all();
        if changed || mirrors_changed || self.backend.outputs.len() != before {
            self.arrange_outputs();
            self.refit_windows();
            self.publish_outputs();
        }
    }

    /// 화면 장치가 늘었을 때: DisplayLink 독을 꽂아 DisplayLinkManager가 EVDI 장치를 만들었다. 장치를 열어 두고
    /// 출력은 부른 쪽이 만든다(connectors_changed, scan_connectors). 커넥터가 없는 장치(그리기만 하는 GPU)와 이미 연
    /// 장치는 건너뛴다. 장치를 열었으면 true
    fn add_card(&mut self, card: libc::dev_t, path: &Path) -> bool {
        if self.backend.cards.contains_key(&card) || !has_connectors(path) {
            return false;
        }
        match self.open_card(card, path) {
            Ok(()) => {
                tracing::info!(
                    "display device {}: frames drawn by the main GPU",
                    path.display()
                );
                true
            }
            Err(err) => {
                tracing::warn!("failed to open display device {}: {err}", path.display());
                false
            }
        }
    }

    fn open_card(&mut self, card: libc::dev_t, path: &Path) -> Result<(), Box<dyn Error>> {
        let fd = self.backend.session.open(
            path,
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
        )?;
        let fd = DrmDeviceFd::new(DeviceFd::from(fd));
        let (drm, notifier) = DrmDevice::new(fd.clone(), false)?;
        // 이 장치의 GBM은 주 GPU가 만든 버퍼를 dmabuf로 가져오는 데만 쓴다. 그리는 것은 주 GPU다
        let gbm = GbmDevice::new(fd)?;
        let exporter = GbmFramebufferExporter::new(gbm.clone(), None);
        let token = self
            .loop_handle
            .insert_source(notifier, move |event, _, state| match event {
                DrmEvent::VBlank(handle) => state.frame_finish(CrtcId { card, handle }),
                DrmEvent::Error(err) => tracing::error!("DRM error: {err:?}"),
            })
            .map_err(|err| err.error)?;
        self.backend.cards.insert(
            card,
            Card {
                drm,
                gbm,
                exporter,
                name: card_name(path),
                notifier: Some(token),
            },
        );
        Ok(())
    }

    /// 화면 장치가 빠졌을 때: DisplayLink 독을 뽑아 EVDI 장치가 사라졌다. 그 장치의 출력을 지우고 장치를 닫는다.
    /// 주 장치는 빠지지 않는 것으로 본다
    fn remove_card(&mut self, card: libc::dev_t) {
        if card == self.backend.primary || !self.backend.cards.contains_key(&card) {
            return;
        }
        let crtcs: Vec<CrtcId> = self
            .backend
            .outputs
            .keys()
            .filter(|crtc| crtc.card == card)
            .copied()
            .collect();
        let removed = !crtcs.is_empty();
        for crtc in crtcs {
            self.remove_output(crtc);
        }
        // 출력(DrmCompositor)이 장치의 fd를 함께 쥐므로 출력을 먼저 지운다
        if let Some(Card {
            name,
            notifier: Some(token),
            ..
        }) = self.backend.cards.remove(&card)
        {
            self.loop_handle.remove(token);
            tracing::info!("display device {name} removed");
        }
        if removed {
            self.apply_mirrors();
            self.queue_redraw_all();
            self.arrange_outputs();
            self.refit_windows();
            self.publish_outputs();
        }
    }

    fn remove_output(&mut self, crtc: CrtcId) {
        let Some(surface) = self.backend.outputs.remove(&crtc) else {
            return;
        };
        tracing::info!("output {} disconnected", surface.output.name());
        if let Some((token, _)) = surface.redraw_timer {
            self.loop_handle.remove(token);
        }
        // 마지막으로 Space에 남은 화면을 빼면 메뉴 막대와 Dock이 갈 곳이 없어 닫힌다. 덮개로 꺼 둔 화면이 있으면 먼저
        // 어두운 채로 Space에 돌려 놓는다 (lid.rs: 클램쉘 중 바깥 화면을 뽑았다)
        if surface.global.is_some() && self.active_outputs().next().is_none() {
            self.attach_dark_output();
        }
        self.detach_output(&surface.output);
        // 미러 복제본이던 화면은 알린 wl_output이 없다
        if let Some(global) = surface.global {
            self.display_handle.remove_global::<BuntState>(global);
        }
    }

    /// 화면 하나를 Space에서 뺀다: 화면을 뺐을 때(remove_output)와 미러 복제본이 될 때(start_mirror). 메뉴 막대와
    /// Dock은 남은 화면으로 옮기고(arrange_outputs가 주 디스플레이로 다시 옮긴다) 출력을 고른 레이어는 닫는다.
    /// wl_output은 부른 쪽이 지운다
    fn detach_output(&mut self, output: &Output) {
        let (moved, closed): (Vec<LayerSurface>, Vec<LayerSurface>) = layer_map_for_output(output)
            .layers()
            .cloned()
            .partition(follows_primary);
        {
            let mut map = layer_map_for_output(output);
            for layer in moved.iter().chain(&closed) {
                map.unmap_layer(layer);
            }
        }
        for layer in &closed {
            layer.layer_surface().send_close();
        }
        self.space.unmap_output(output);
        match self.space.outputs().next().cloned() {
            Some(next) => {
                let mut map = layer_map_for_output(&next);
                for layer in &moved {
                    if let Err(err) = map.map_layer(layer) {
                        tracing::warn!("failed to move a layer surface: {err}");
                    }
                }
            }
            None => {
                for layer in &moved {
                    layer.layer_surface().send_close();
                }
            }
        }
    }

    /// 출력의 모드를 바꾼다. 실패하면 false
    fn apply_mode(&mut self, crtc: CrtcId, mode: DrmMode) -> bool {
        let Some(name) = self
            .backend
            .outputs
            .get(&crtc)
            .map(|surface| surface.output.name())
        else {
            return false;
        };
        if let Err(err) = self.backend.use_mode(crtc, mode) {
            tracing::warn!("failed to change the mode of {name}: {err:?}");
            return false;
        }
        let Some(surface) = self.backend.outputs.get_mut(&crtc) else {
            return false;
        };
        surface.mode = mode;
        let wl_mode = WlMode::from(mode);
        surface
            .output
            .change_current_state(Some(wl_mode), None, None, None);
        tracing::info!(
            "output {}: {}x{} @ {} mHz",
            surface.output.name(),
            wl_mode.size.w,
            wl_mode.size.h,
            wl_mode.refresh
        );
        // 지금 배율로는 화면이 너무 작아지면 쓸 수 있는 가장 가까운 배율로 바꾼다
        let scale = surface.output.current_scale().fractional_scale();
        let fitted = nearest_scale(&scales_for(wl_mode.size.w, wl_mode.size.h), scale);
        if fitted != scale {
            surface
                .output
                .change_current_state(None, None, Some(output_scale(fitted)), None);
        }
        self.output_resized(crtc);
        true
    }

    /// 출력의 모드나 배율이 바뀐 뒤 배경화면, 레이어(메뉴바, Dock), 창을 새 크기에 맞춘다
    fn output_resized(&mut self, crtc: CrtcId) {
        let Some(surface) = self.backend.outputs.get_mut(&crtc) else {
            return;
        };
        let output = surface.output.clone();
        if let Some(mode) = output.current_mode() {
            surface.wallpaper = self
                .config
                .wallpaper_buffer(mode, output.current_transform());
        }
        // 크기가 바뀌면 화면들이 겹치거나 떨어진다. 다시 맞춰 놓는다 (Space도 새 크기를 읽는다)
        self.arrange_outputs();
        layer_map_for_output(&output).arrange();
        self.refit_windows();
        self.send_scale_to_all();
        self.render_output(crtc);
    }

    /// 시스템 설정이 고른 모드로 바꾸고 기억한다. 화면이 권하는 모드를 고르면 고정을 푼다
    pub fn set_output_mode(&mut self, name: &str, width: i32, height: i32, refresh: i32) {
        let pin = ModePref {
            width,
            height,
            refresh,
        };
        let found = self.backend.outputs.iter().find_map(|(crtc, surface)| {
            (surface.output.name() == name)
                .then(|| find_mode(&surface.modes, pin).map(|mode| (*crtc, mode)))
                .flatten()
        });
        let Some((crtc, mode)) = found else {
            tracing::warn!("{name} has no mode {width}x{height}@{refresh}");
            return;
        };
        if self.apply_mode(crtc, mode) {
            let preferred = self.backend.outputs[&crtc].modes.first().map(mode_key)
                == Some((width, height, refresh));
            let scale = self.backend.outputs[&crtc]
                .output
                .current_scale()
                .fractional_scale();
            let prefs = self.prefs.output_mut(name);
            prefs.mode = (!preferred).then_some(pin);
            prefs.scale = Some(scale);
            self.prefs.save();
        }
        self.publish_outputs();
    }

    /// 시스템 설정이 고른 배율로 바꾸고 기억한다
    pub fn set_output_scale(&mut self, name: &str, scale: f64) {
        let Some(crtc) = self
            .backend
            .outputs
            .iter()
            .find_map(|(crtc, surface)| (surface.output.name() == name).then_some(*crtc))
        else {
            tracing::warn!("no output named {name}");
            return;
        };
        let output = self.backend.outputs[&crtc].output.clone();
        output.change_current_state(None, None, Some(output_scale(scale)), None);
        tracing::info!("output {name}: scale {scale}");
        self.prefs.output_mut(name).scale = Some(scale);
        self.prefs.save();
        self.output_resized(crtc);
        self.publish_outputs();
    }

    /// 시스템 설정이 고른 회전으로 화면을 돌리고 기억한다. `degrees`는 모니터를 시계 방향으로 돌린 각도다
    pub fn set_output_rotation(&mut self, name: &str, degrees: u32) {
        let Some(crtc) = self
            .backend
            .outputs
            .iter()
            .find_map(|(crtc, surface)| (surface.output.name() == name).then_some(*crtc))
        else {
            tracing::warn!("no output named {name}");
            return;
        };
        let output = self.backend.outputs[&crtc].output.clone();
        output.change_current_state(None, Some(rotation_transform(degrees)), None, None);
        tracing::info!("output {name}: rotated {degrees} degrees");
        self.prefs.output_mut(name).rotation = (degrees != 0).then_some(degrees);
        self.prefs.save();
        // 가로세로가 바뀌므로 배치, 레이어, 창, 앱에 알리는 회전을 다시 맞춘다
        self.output_resized(crtc);
        self.publish_outputs();
    }

    /// 주 디스플레이: 고른 화면이 꽂혀 있으면 그것, 아니면 기기에 붙은 화면, 그것도 없으면 이름순 첫 화면.
    /// 미러 복제본은 주 디스플레이가 되지 않는다(고른 화면이 복제본이면 미러를 끝낼 때 돌아온다)
    fn primary_output_name(&self) -> Option<String> {
        let names: Vec<(String, bool)> = self
            .active_outputs()
            .map(|surface| (surface.output.name(), surface.builtin))
            .collect();
        self.prefs
            .primary_output
            .clone()
            .filter(|chosen| names.iter().any(|(name, _)| name == chosen))
            .or_else(|| {
                names
                    .iter()
                    .filter(|(_, builtin)| *builtin)
                    .map(|(name, _)| name.clone())
                    .min()
            })
            .or_else(|| names.iter().map(|(name, _)| name.clone()).min())
    }

    /// 화면들을 맞춘 자리에 놓는다 (layout.rs). 주 디스플레이를 Space의 첫 출력으로 놓는다: 메뉴 막대,
    /// Dock, 쓸 수 있는 영역, 새 창은 첫 출력을 쓴다. 주 디스플레이를 따르는 레이어도 그리로 옮긴다
    pub fn arrange_outputs(&mut self) {
        let Some(primary) = self.primary_output_name() else {
            return;
        };
        // 미러 복제본은 Space 밖에 있다 (mirror.rs)
        let mut outputs: Vec<Output> = self
            .active_outputs()
            .map(|surface| surface.output.clone())
            .collect();
        outputs.sort_by_key(|output| (output.name() != primary, output.name()));
        let items: Vec<layout::Item> = outputs
            .iter()
            .enumerate()
            .map(|(index, output)| {
                let size = logical_size(output);
                layout::Item {
                    name: output.name(),
                    size: (size.w, size.h),
                    desired: (index > 0)
                        .then(|| {
                            self.prefs
                                .output(&output.name())
                                .and_then(|prefs| prefs.position)
                        })
                        .flatten(),
                }
            })
            .collect();
        let placed = layout::arrange(&items);
        // 화면이 옮겨 가면 그 위의 창도 함께 옮긴다 (macOS). 화면마다 옮긴 만큼을 잰다
        let windows: Vec<(Window, Option<Output>)> = self
            .space
            .elements()
            .map(|window| {
                let output = self
                    .space
                    .element_geometry(window)
                    .and_then(|geo| self.output_for(geo));
                (window.clone(), output)
            })
            .collect();
        let shifts: Vec<(Output, Point<i32, Logical>)> = outputs
            .iter()
            .zip(&placed)
            .filter_map(|(output, (_, location))| {
                let old = self.space.output_geometry(output)?.loc;
                Some((output.clone(), Point::from(*location) - old))
            })
            .collect();
        for output in &outputs {
            self.space.unmap_output(output);
        }
        for (output, (_, location)) in outputs.iter().zip(&placed) {
            output.change_current_state(None, None, None, Some((*location).into()));
            self.space.map_output(output, *location);
        }
        let mut moved = false;
        for (window, output) in &windows {
            let Some((_, shift)) = shifts.iter().find(|(shifted, shift)| {
                Some(shifted) == output.as_ref() && *shift != Point::default()
            }) else {
                continue;
            };
            if let Some(loc) = self.space.element_location(window) {
                self.space.map_element(window.clone(), loc + *shift, false);
                moved = true;
            }
        }
        // map_element는 옮긴 창을 맨 위로 올린다. 원래 쌓인 순서대로 다시 올린다
        if moved {
            for (window, _) in &windows {
                self.space.raise_element(window, false);
            }
        }
        let primary_output = outputs[0].clone();
        for output in &outputs[1..] {
            let moved: Vec<LayerSurface> = layer_map_for_output(output)
                .layers()
                .filter(|layer| follows_primary(layer))
                .cloned()
                .collect();
            if moved.is_empty() {
                continue;
            }
            {
                let mut map = layer_map_for_output(output);
                for layer in &moved {
                    map.unmap_layer(layer);
                }
            }
            let mut map = layer_map_for_output(&primary_output);
            for layer in &moved {
                if let Err(err) = map.map_layer(layer) {
                    tracing::warn!("failed to move a layer surface: {err}");
                }
            }
        }
        for output in &outputs {
            layer_map_for_output(output).arrange();
        }
        tracing::info!("outputs arranged: {placed:?}, primary {primary}");
    }

    /// 지금 자리를 주 디스플레이의 왼쪽 위에서 잰 자리로 기억한다 (`primary`는 기준으로 삼을 화면)
    fn remember_positions(&mut self, primary: &str) {
        let locations: Vec<(String, Point<i32, Logical>)> = self
            .space
            .outputs()
            .filter_map(|output| Some((output.name(), self.space.output_geometry(output)?.loc)))
            .collect();
        let Some(origin) = locations
            .iter()
            .find(|(name, _)| name == primary)
            .map(|(_, loc)| *loc)
        else {
            return;
        };
        for (name, loc) in &locations {
            if name != primary {
                self.prefs.output_mut(name).position = Some((loc.x - origin.x, loc.y - origin.y));
            }
        }
        self.prefs.save();
    }

    /// 시스템 설정의 화면 배치에서 옮긴 자리: 맞춰 놓고 기억한다
    pub fn set_output_position(&mut self, name: &str, x: i32, y: i32) {
        let Some(primary) = self.primary_output_name() else {
            return;
        };
        let mut locations: Vec<(String, (i32, i32))> = self
            .space
            .outputs()
            .filter_map(|output| {
                let loc = self.space.output_geometry(output)?.loc;
                Some((output.name(), (loc.x, loc.y)))
            })
            .collect();
        for (output, loc) in locations.iter_mut() {
            if output == name {
                *loc = (x, y);
            }
        }
        let Some(origin) = locations
            .iter()
            .find(|(output, _)| *output == primary)
            .map(|(_, loc)| *loc)
        else {
            return;
        };
        for (output, loc) in &locations {
            if *output != primary {
                self.prefs.output_mut(output).position = Some((loc.0 - origin.0, loc.1 - origin.1));
            }
        }
        self.arrange_outputs();
        self.remember_positions(&primary);
        self.refit_windows();
        self.queue_redraw_all();
        self.publish_outputs();
    }

    /// 시스템 설정이 고른 주 디스플레이. 화면 배치는 그대로 두고 기준만 바꾼다
    pub fn set_primary_output(&mut self, name: &str) {
        if self.primary_output_name().as_deref() == Some(name) {
            return;
        }
        self.prefs.primary_output = Some(name.to_owned());
        // 미러 복제본이면 기억만 한다: 미러를 끝내면 주 디스플레이가 된다 (primary_output_name은 복제본을 건너뛴다).
        // 시스템 설정은 미러를 끝내는 요청 뒤에 이것을 보내므로 보통은 이미 Space에 돌아와 있다
        if self
            .backend
            .outputs
            .values()
            .any(|surface| surface.output.name() == name && surface.mirror_of.is_some())
        {
            self.prefs.save();
            self.publish_outputs();
            return;
        }
        self.remember_positions(name);
        self.arrange_outputs();
        self.refit_windows();
        self.queue_redraw_all();
        self.publish_outputs();
    }

    /// 시스템 설정이 읽는 출력 목록을 새로 적고 바뀌었다고 알린다
    pub fn publish_outputs(&self) {
        let primary = self.primary_output_name();
        let mut outputs: Vec<OutputInfo> = self
            .backend
            .outputs
            .values()
            .map(|surface| {
                let mode = WlMode::from(surface.mode);
                let size = surface.output.physical_properties().size;
                let scale = surface.output.current_scale().fractional_scale();
                let scales = scales_for(mode.size.w, mode.size.h);
                let preferred_scale = nearest_scale(&scales, surface.preferred_scale);
                // 미러 복제본은 Space 밖에 있다. 배치 판에는 원본 자리에 겹쳐 보인다 (mirror.rs)
                let geo = match &surface.mirror_of {
                    Some(source) => Rectangle::new(
                        self.output_named(source)
                            .and_then(|source| self.space.output_geometry(source))
                            .unwrap_or_default()
                            .loc,
                        logical_size(&surface.output),
                    ),
                    None => self
                        .space
                        .output_geometry(&surface.output)
                        .unwrap_or_default(),
                };
                OutputInfo {
                    name: surface.output.name(),
                    description: surface.description.clone(),
                    builtin: surface.builtin,
                    width: mode.size.w,
                    height: mode.size.h,
                    refresh: mode.refresh,
                    scale,
                    modes: surface.modes.iter().map(mode_key).collect(),
                    scales: scale_choices(&scales, &[scale, preferred_scale]),
                    preferred_scale,
                    physical_width: size.w,
                    physical_height: size.h,
                    x: geo.loc.x,
                    y: geo.loc.y,
                    logical_width: geo.size.w,
                    logical_height: geo.size.h,
                    primary: primary.as_deref() == Some(surface.output.name().as_str()),
                    mirror_of: surface.mirror_of.clone().unwrap_or_default(),
                    active: !surface.off,
                    rotation: transform_degrees(surface.output.current_transform()),
                }
            })
            .collect();
        outputs.sort_by(|a, b| a.name.cmp(&b.name));
        self.dbus.update(|snapshot| snapshot.outputs = outputs);
        self.dbus.send(Command::OutputsChanged);
    }

    /// Space에 놓인 화면: wl_output을 알린 화면. 미러 복제본(mirror.rs)과 덮개로 끄며 Space에서 뺀 화면(lid.rs)은
    /// 빠진다
    fn active_outputs(&self) -> impl Iterator<Item = &OutputSurface> {
        self.backend
            .outputs
            .values()
            .filter(|surface| surface.global.is_some())
    }

    fn output_named(&self, name: &str) -> Option<&Output> {
        self.backend
            .outputs
            .values()
            .map(|surface| &surface.output)
            .find(|output| output.name() == name)
    }

    /// 이 화면(`crtc`)을 복제하는 화면들
    fn replicas_of(&self, crtc: CrtcId) -> Vec<CrtcId> {
        let Some(name) = self
            .backend
            .outputs
            .get(&crtc)
            .map(|surface| surface.output.name())
        else {
            return Vec::new();
        };
        self.backend
            .outputs
            .iter()
            .filter(|(_, surface)| surface.mirror_of.as_deref() == Some(name.as_str()))
            .map(|(crtc, _)| *crtc)
            .collect()
    }

    /// 미러 복제본의 이름. 잠금 확인은 Space의 화면과 함께 이 화면들도 잠긴 장면을 냈는지 센다 (session_lock.rs)
    pub(crate) fn mirror_replica_names(&self) -> Vec<String> {
        self.backend
            .outputs
            .values()
            .filter(|surface| surface.mirror_of.is_some())
            .map(|surface| surface.output.name())
            .collect()
    }

    /// 기기에 붙은 화면이 미러 복제본이면 (그 화면, 원본 화면). 그 화면의 터치는 원본의 자리로 간다 (touch.rs)
    pub(crate) fn builtin_replica(&self) -> Option<(Output, Output)> {
        let replica = self
            .backend
            .outputs
            .values()
            .find(|surface| surface.builtin && surface.mirror_of.is_some())?;
        let source = self.output_named(replica.mirror_of.as_deref()?)?;
        Some((replica.output.clone(), source.clone()))
    }

    /// 시스템 설정이 고른 미러 (SetOutputMirror): `name` 화면이 `source` 화면을 복제한다. `source`가 비면 미러를
    /// 끝낸다. 다음 로그인에도 쓴다. D-Bus가 이미 확인했지만 그 사이에 화면이 빠졌을 수 있어 다시 본다
    pub fn set_output_mirror(&mut self, name: &str, source: &str) {
        if source.is_empty() {
            if self.output_named(name).is_none() {
                tracing::warn!("no output named {name}");
                return;
            }
        } else {
            let links: Vec<(String, Option<String>)> = self
                .backend
                .outputs
                .values()
                .map(|surface| (surface.output.name(), surface.mirror_of.clone()))
                .collect();
            if let Err(err) = mirror::check(&links, name, source) {
                tracing::warn!("not mirroring: {err}");
                return;
            }
        }
        self.prefs.output_mut(name).mirror_of = (!source.is_empty()).then(|| source.to_owned());
        self.prefs.save();
        if self.apply_mirrors() {
            self.arrange_outputs();
            self.refit_windows();
            self.keep_pointer_on_screens();
            self.queue_redraw_all();
        }
        self.publish_outputs();
    }

    /// 저장된 미러 설정을 꽂힌 화면에 맞춘다 (mirror::plan). 바뀐 것이 있으면 true이고, 그때 부른 쪽이 배치를 다시
    /// 한다(arrange_outputs). 미러를 끝낼 화면을 먼저 Space에 돌려, 복제본이 될 화면의 메뉴 막대가 옮겨 갈 곳을 둔다
    fn apply_mirrors(&mut self) -> bool {
        // 덮개로 끈 화면은 없는 화면으로 본다: 그 화면을 복제하던 화면은 혼자 켜지고, 덮개를 열면 미러로 돌아간다
        let connected: Vec<String> = self
            .backend
            .outputs
            .values()
            .filter(|surface| !surface.off)
            .map(|surface| surface.output.name())
            .collect();
        let plan = mirror::plan(&connected, |name| {
            self.prefs
                .output(name)
                .and_then(|prefs| prefs.mirror_of.clone())
        });
        let mut stop = Vec::new();
        let mut start = Vec::new();
        for (crtc, surface) in &mut self.backend.outputs {
            if surface.off {
                continue;
            }
            let wanted = plan.get(&surface.output.name()).cloned();
            match (surface.mirror_of.clone(), wanted) {
                (None, None) => {}
                (Some(now), Some(source)) if now == source => {}
                (Some(_), None) => stop.push(*crtc),
                (None, Some(source)) => start.push((*crtc, source)),
                // 원본만 바꾼다. Space 밖에 그대로 있다
                (Some(_), Some(source)) => {
                    tracing::info!("output {} mirrors {source}", surface.output.name());
                    surface.mirror_of = Some(source);
                    surface.idle_frames = 0;
                }
            }
        }
        let changed = !stop.is_empty() || !start.is_empty();
        for crtc in stop {
            self.stop_mirror(crtc);
        }
        for (crtc, source) in start {
            self.start_mirror(crtc, source);
        }
        changed
    }

    /// 화면을 미러 복제본으로 바꾼다: Space에서 빼고(화면을 뺀 것과 같다) wl_output을 지운다. 셸은 그 화면의 막대를
    /// 닫고, 그 화면에 있던 창은 refit_windows가 주 디스플레이로 데려온다. DRM 출력은 그대로 둔다
    fn start_mirror(&mut self, crtc: CrtcId, source: String) {
        let Some(surface) = self.backend.outputs.get_mut(&crtc) else {
            return;
        };
        let output = surface.output.clone();
        tracing::info!("output {} mirrors {source}", output.name());
        surface.mirror_of = Some(source);
        // 복제본은 원본이 되지 않는다 (mirror::plan)
        surface.mirror = None;
        let global = surface.global.take();
        self.detach_output(&output);
        if let Some(global) = global {
            self.display_handle.remove_global::<BuntState>(global);
        }
        // 그 화면을 찍으려던 스크린샷은 그만둔다(잠글 때와 같다). 화면 기록은 check_recording이 멈춘다
        if self
            .screenshot_capture
            .as_ref()
            .is_some_and(|capture| capture.output == output)
        {
            self.screenshot_capture = None;
        }
    }

    /// 미러를 끝낸다: wl_output을 다시 알린다. Space에는 부른 쪽의 arrange_outputs가 저장된 자리에 놓는다. 셸이 새
    /// 화면을 보고 막대를 연다
    fn stop_mirror(&mut self, crtc: CrtcId) {
        let Some(surface) = self.backend.outputs.get_mut(&crtc) else {
            return;
        };
        tracing::info!("output {} no longer mirrors", surface.output.name());
        surface.mirror_of = None;
        surface.idle_frames = 0;
        if surface.global.is_none() {
            surface.global = Some(
                surface
                    .output
                    .create_global::<BuntState>(&self.display_handle),
            );
        }
    }

    /// 덮개 스위치, 화면, 입력 장치, 설정으로 내장 화면을 끄거나 켜고 잠근다 (lid.rs). 덮개가 움직이거나, 화면이나
    /// 입력 장치가 붙고 떨어지거나, 클램쉘 설정이 바뀔 때 부른다
    pub(crate) fn update_lid(&mut self) {
        let inputs = lid::Inputs {
            closed: self.lid.closed,
            external_display: self
                .backend
                .outputs
                .values()
                .any(|surface| !surface.builtin),
            external_input: !self.lid.external_devices.is_empty(),
            clamshell: self.prefs.clamshell.unwrap_or(true),
        };
        let outcome = lid::decide(inputs);
        // 세션이 막 떠 입력 장치가 붙는 중이면 잠그는 결정을 미뤘다가 다시 정한다 (lid.rs의 SETTLE)
        if let Some(until) = self.lid.defer(outcome, Instant::now()) {
            if !self.lid.recheck_pending {
                tracing::info!("lid: {inputs:?} -> waiting for the input devices before locking");
                let token =
                    self.loop_handle
                        .insert_source(Timer::from_deadline(until), |_, _, state| {
                            state.lid.recheck_pending = false;
                            state.update_lid();
                            TimeoutAction::Drop
                        });
                match token {
                    Ok(_) => self.lid.recheck_pending = true,
                    Err(err) => tracing::warn!("failed to wait for the lid: {}", err.error),
                }
            }
            if self.lid.recheck_pending {
                self.publish_clamshell();
                return;
            }
        }
        let change = self.lid.update(outcome);
        if let Some(change) = change {
            tracing::info!("lid: {inputs:?} -> {outcome:?}");
            let builtin = self
                .backend
                .outputs
                .iter()
                .find(|(_, surface)| surface.builtin)
                .map(|(crtc, _)| *crtc);
            if let Some(crtc) = builtin {
                self.set_output_power(crtc, change.builtin_on);
            }
            // 덮개를 닫는 순간 화면에 닿아 있던 손가락은 앱에서 거둔다
            if !change.builtin_on {
                self.cancel_touches();
            }
        }
        // 바깥 화면이 붙거나 빠져도 다시 맞춘다: 꺼 둔 내장 화면이 혼자면 Space에 두고, 다른 화면이 있으면 뺀다
        let settled = self.settle_dark_outputs();
        if change.is_some() || settled {
            self.apply_mirrors();
            self.arrange_outputs();
            self.refit_windows();
            self.keep_pointer_on_screens();
            self.queue_redraw_all();
            self.publish_outputs();
        }
        if change.is_some_and(|change| change.lock) {
            self.lock_screen("the lid is closed");
        }
        self.publish_clamshell();
    }

    /// 덮개로 화면을 끄거나 켠다. 끌 때는 CRTC를 끄고 그리지 않는다(Space의 처리는 settle_dark_outputs). 켤 때는
    /// 다음 프레임이 CRTC를 켠다. 미러 복제본이던 화면은 미러를 끊어 두고, 켠 뒤 apply_mirrors가 되돌린다
    fn set_output_power(&mut self, crtc: CrtcId, on: bool) {
        let Some(surface) = self.backend.outputs.get_mut(&crtc) else {
            return;
        };
        if surface.off != on {
            return;
        }
        surface.off = !on;
        surface.idle_frames = 0;
        let name = surface.output.name();
        if on {
            tracing::info!("output {name} turns on (lid)");
            surface.first_frame_deadline = None;
            return;
        }
        tracing::info!("output {name} turns off (lid)");
        if let Some((token, _)) = surface.redraw_timer.take() {
            self.loop_handle.remove(token);
        }
        surface.mirror = None;
        surface.mirror_of = None;
        // 미루어 둔 페이지 플립은 버린다. 끄는 커밋은 smithay가 바로 한다
        surface.frame_pending = false;
        if let Err(err) = surface.compositor.clear() {
            tracing::warn!("failed to turn off {name}: {err}");
        }
    }

    /// 덮개로 끈 화면이 Space에 있어야 하는지 다시 맞춘다. 클램쉘로 쓰는 중이면 화면을 뺀 것처럼 Space에서 빼
    /// (메뉴 막대, Dock, 창이 바깥 화면으로 간다), 아니면 어두운 채로 Space에 둔다. 켠 화면은 wl_output을 다시 알린다.
    /// 바뀐 것이 있으면 true
    ///
    /// 잠그는 경우(바깥 입력 장치가 없거나 클램쉘을 껐다)에도 처음에는 빼서 막대와 Dock을 바깥 화면으로 옮겼다. 덮개를
    /// 열면 다시 옮겨 와, 몇 초 사이에 셸의 레이어가 배율이 다른 화면을 오가며 GTK가 배치를 되풀이하다 그만두었고 그
    /// 뒤 Dock이 눌리지 않았다(TB375FC, 2026-12-08). 잠긴 동안에는 쓸 수 없으므로 옮기지 않는다
    fn settle_dark_outputs(&mut self) -> bool {
        let mut changed = false;
        let clamshell = self
            .lid
            .applied
            .is_some_and(|outcome| outcome.is_clamshell());
        let crtcs: Vec<CrtcId> = self.backend.outputs.keys().copied().collect();
        for crtc in crtcs {
            let others =
                self.backend.outputs.iter().any(|(other, surface)| {
                    *other != crtc && !surface.off && surface.global.is_some()
                });
            let Some(surface) = self.backend.outputs.get_mut(&crtc) else {
                continue;
            };
            let wanted = !surface.off || !others || !clamshell;
            match (surface.global.is_some(), wanted) {
                (false, true) if surface.mirror_of.is_none() => {
                    surface.global = Some(
                        surface
                            .output
                            .create_global::<BuntState>(&self.display_handle),
                    );
                    changed = true;
                }
                (true, false) => {
                    let output = surface.output.clone();
                    let global = surface.global.take();
                    self.detach_output(&output);
                    if let Some(global) = global {
                        self.display_handle.remove_global::<BuntState>(global);
                    }
                    if self
                        .screenshot_capture
                        .as_ref()
                        .is_some_and(|capture| capture.output == output)
                    {
                        self.screenshot_capture = None;
                    }
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }

    /// 덮개로 꺼 둔 화면 하나를 어두운 채로 Space에 돌려 놓는다. 마지막 켜진 화면이 빠지기 직전에 부른다
    fn attach_dark_output(&mut self) {
        let Some(surface) = self
            .backend
            .outputs
            .values_mut()
            .find(|surface| surface.off && surface.global.is_none())
        else {
            return;
        };
        let output = surface.output.clone();
        surface.global = Some(output.create_global::<BuntState>(&self.display_handle));
        let location = output.current_location();
        self.space.map_output(&output, location);
        tracing::info!("keeping {} in the layout while it is dark", output.name());
    }

    /// 덮개로 꺼서 그리지 않는 화면. 잠금 확인은 이 화면을 세지 않는다: 아무것도 보이지 않는다 (session_lock.rs)
    pub(crate) fn dark_output_names(&self) -> Vec<String> {
        self.backend
            .outputs
            .values()
            .filter(|surface| surface.off)
            .map(|surface| surface.output.name())
            .collect()
    }

    /// 클램쉘 상태를 시스템 설정에 알린다
    fn publish_clamshell(&self) {
        let state = crate::dbus::Clamshell {
            enabled: self.prefs.clamshell.unwrap_or(true),
            available: self.lid.present,
            lid_closed: self.lid.closed,
            active: self
                .lid
                .applied
                .is_some_and(|outcome| outcome.is_clamshell()),
        };
        if self.dbus.snapshot(|snapshot| snapshot.clamshell) != state {
            self.dbus.update(|snapshot| snapshot.clamshell = state);
            self.dbus.send(Command::ClamshellChanged);
        }
    }

    /// 시스템 설정의 클램쉘 모드. 다음 로그인에도 쓴다
    pub fn set_clamshell(&mut self, enabled: bool) {
        self.prefs.clamshell = (!enabled).then_some(false);
        self.prefs.save();
        tracing::info!("clamshell mode {}", if enabled { "on" } else { "off" });
        self.update_lid();
        self.publish_clamshell();
    }

    /// 입력 장치가 붙었다: 덮개 스위치, 내장 장치(INTERNAL_PROPERTY), 바깥 키보드·포인터를 가린다 (lid.rs)
    fn lid_device_added(&mut self, device: &InputDevice) {
        use smithay::reexports::input::event::switch::Switch;
        let name = device.sysname().to_owned();
        if device.has_capability(DeviceCapability::Switch)
            && device.switch_has_switch(Switch::Lid) == Ok(true)
        {
            tracing::info!("lid switch: {} ({name})", device.name());
            self.lid.present = true;
            self.lid.switch_added(Instant::now());
            self.publish_clamshell();
        }
        // 안전: udev 장치는 libinput 장치(device)가 사는 동안 쓴다
        let udev = unsafe { device.udev_device() };
        let property = |key: &str| {
            udev.as_ref()
                .and_then(|udev| udev.property_value(key))
                .is_some_and(|value| value == "1")
        };
        if property(lid::INTERNAL_PROPERTY) {
            tracing::info!("internal input device: {} ({name})", device.name());
            self.lid.internal_devices.push(name);
            return;
        }
        // 전원 키·음량 키도 키보드 능력을 알린다. 글자판이 있는 키보드만 센다(udev의 ID_INPUT_KEYBOARD)
        let keyboard =
            device.has_capability(DeviceCapability::Keyboard) && property("ID_INPUT_KEYBOARD");
        let pointer = device.has_capability(DeviceCapability::Pointer)
            && !device.has_capability(DeviceCapability::Touch);
        if keyboard || pointer {
            tracing::info!("external input device: {} ({name})", device.name());
            self.lid.external_devices.push(name);
            self.update_lid();
        }
    }

    fn lid_device_removed(&mut self, device: &InputDevice) {
        let name = device.sysname();
        self.lid.internal_devices.retain(|known| known != name);
        let before = self.lid.external_devices.len();
        self.lid.external_devices.retain(|known| known != name);
        if self.lid.external_devices.len() != before {
            self.update_lid();
        }
    }

    /// 덮개 스위치를 받고, 덮개가 닫힌 동안 내장 장치의 입력을 버린다. 버렸으면 true. 떼는 이벤트(키·단추를 놓기,
    /// 손가락 떼기, 제스처 끝)는 그대로 보낸다: 닫기 전에 누른 것이 눌린 채로 남지 않게 한다
    fn lid_event(&mut self, event: &InputEvent<LibinputInputBackend>) -> bool {
        use smithay::{
            backend::input::{ButtonState, Event, KeyState, KeyboardKeyEvent, PointerButtonEvent},
            reexports::input::event::switch::{Switch, SwitchState},
        };
        if let InputEvent::SwitchToggle { event } = event {
            if event.switch() == Some(Switch::Lid) {
                let closed = event.switch_state() == SwitchState::On;
                tracing::info!("lid {}", if closed { "closed" } else { "opened" });
                self.lid.present = true;
                self.lid.closed = closed;
                self.update_lid();
                // 덮개를 여닫는 것도 사람이 한 일이다: 쓰지 않을 때 끈 화면을 깨운다
                self.idle_wake();
            }
            return true;
        }
        if !self.lid.blocks_internal_input() || self.lid.internal_devices.is_empty() {
            return false;
        }
        let device = match event {
            InputEvent::Keyboard { event } if event.state() == KeyState::Pressed => event.device(),
            InputEvent::PointerMotion { event } => event.device(),
            InputEvent::PointerMotionAbsolute { event } => event.device(),
            InputEvent::PointerButton { event } if event.state() == ButtonState::Pressed => {
                event.device()
            }
            InputEvent::PointerAxis { event } => event.device(),
            InputEvent::TouchDown { event } => event.device(),
            InputEvent::TouchMotion { event } => event.device(),
            // 제스처는 끝까지 버린다: 앱은 시작 없이 끝만 받으면 안 된다
            InputEvent::GestureSwipeBegin { event } => event.device(),
            InputEvent::GestureSwipeUpdate { event } => event.device(),
            InputEvent::GestureSwipeEnd { event } => event.device(),
            InputEvent::GesturePinchBegin { event } => event.device(),
            InputEvent::GesturePinchUpdate { event } => event.device(),
            InputEvent::GesturePinchEnd { event } => event.device(),
            InputEvent::GestureHoldBegin { event } => event.device(),
            InputEvent::GestureHoldEnd { event } => event.device(),
            _ => return false,
        };
        let name = device.sysname();
        self.lid.internal_devices.iter().any(|known| known == name)
    }

    /// 사람의 입력을 유휴 시계에 알린다. 쓰지 않을 때 끈 화면을 깨운 입력이면 true: 앱에 보내지 않는다 (idle.rs)
    fn idle_event(&mut self, event: &InputEvent<LibinputInputBackend>) -> bool {
        use smithay::backend::input::{
            ButtonState, KeyState, KeyboardKeyEvent, PointerButtonEvent, TouchEvent,
        };
        // 화면을 깨운 손가락의 나머지는 끝까지 버린다: 앱은 시작 없이 움직임이나 뗌만 받으면 안 된다
        match event {
            InputEvent::TouchMotion { event } if self.idle.swallowed.contains(&event.slot()) => {
                return true;
            }
            InputEvent::TouchUp { event } if self.idle.swallowed.remove(&event.slot()) => {
                return true;
            }
            InputEvent::TouchCancel { event } if self.idle.swallowed.remove(&event.slot()) => {
                return true;
            }
            _ => {}
        }
        // 전원 메뉴를 쓰거나 깨어 있기면 전원 키를 컴포지터가 가진다(sync_power_key). 짧은 누름은 떼는 때에 한다:
        // 누를 때 하면 길게 누르는지 알 수 없다. 깨어 있기면 잠들지 않고 화면만 끄고(그동안 AI나 내려받기가 Wi-Fi와
        // 함께 계속 돈다), 아니면 logind처럼 잠든다. 0.8초 누르고 있으면 전원 메뉴(셸)를 띄운다. 놓음은 늘 삼킨다:
        // 화면을 끈 누름의 놓음을 활동으로 세면 화면을 바로 다시 켰다. 꺼진 화면에서 누르면 다른 키처럼 깨우고, 계속
        // 누르고 있으면 메뉴도 띄운다
        if let InputEvent::Keyboard { event } = event
            && event.key_code().raw().saturating_sub(8) == crate::idle::KEY_POWER
            && (self.idle.power_menu || self.idle.stay_awake)
            && self.idle.power_key.is_some()
        {
            match event.state() {
                // 잠들거나 막 깬 때의 누름은 기기를 깨운 누름이다: 깨기만 한다(PrepareForSleep(false)가 화면을 켠다)
                KeyState::Pressed
                    if crate::idle::wake_press(
                        self.idle.sleeping,
                        self.idle.resumed_at,
                        Instant::now(),
                    ) =>
                {
                    tracing::info!("power key: the press that woke the device");
                    self.idle.power_pressed_at = None;
                    return true;
                }
                KeyState::Pressed => {
                    self.start_power_hold();
                    if !self.idle.blanked {
                        self.idle.power_pressed_at = Some(Instant::now());
                        return true;
                    }
                }
                KeyState::Released => {
                    if let Some(token) = self.idle.power_hold_timer.take() {
                        self.loop_handle.remove(token);
                    }
                    let menu_shown = std::mem::take(&mut self.idle.power_menu_shown);
                    let short = self
                        .idle
                        .power_pressed_at
                        .take()
                        .is_some_and(|at| crate::idle::short_press(at.elapsed(), menu_shown));
                    if short && !self.idle.blanked {
                        if self.idle.stay_awake {
                            tracing::info!("power key: screen off, staying awake");
                            self.idle_blank();
                        } else {
                            tracing::info!("power key: sleep");
                            self.idle.sleep_requested = true;
                            crate::logind::suspend();
                        }
                    }
                    return true;
                }
            }
        }
        // 활동이면 Some(누름인가). 누름만 버린다: 놓음은 눌린 채 남지 않게 보낸다
        let press = match event {
            InputEvent::Keyboard { event } => Some(event.state() == KeyState::Pressed),
            InputEvent::PointerButton { event } => Some(event.state() == ButtonState::Pressed),
            InputEvent::TouchDown { .. } => Some(true),
            InputEvent::PointerMotion { .. }
            | InputEvent::PointerMotionAbsolute { .. }
            | InputEvent::PointerAxis { .. }
            | InputEvent::GestureSwipeBegin { .. }
            | InputEvent::GesturePinchBegin { .. }
            | InputEvent::GestureHoldBegin { .. }
            | InputEvent::TouchMotion { .. }
            | InputEvent::TabletToolAxis { .. }
            | InputEvent::TabletToolProximity { .. }
            | InputEvent::TabletToolTip { .. }
            | InputEvent::TabletToolButton { .. } => Some(false),
            _ => None,
        };
        let Some(press) = press else {
            return false;
        };
        let was_blank = self.idle.blanked;
        self.idle.last_input = Instant::now();
        if !was_blank {
            return false;
        }
        self.idle_wake();
        if !press {
            return false;
        }
        if let InputEvent::TouchDown { event } = event {
            self.idle.swallowed.insert(event.slot());
        }
        // 깨운 키와 단추의 놓음도 앱에 가지 않게 하려면 놓은 쪽까지 거르는 상태가 필요하지만, 놓음만 가는 것은
        // 앱이 흔히 무시한다. 눌린 것이 남는 쪽이 더 나빠 놓음은 보낸다
        true
    }

    /// [`Self::idle_event`]가 앱에 보내지 않은 입력을 agent_guard에 사람의 입력으로 알린다. process_input_event가
    /// 알리는 것과 같게 한다: 키는 keyboard_kind로 바꾼 코드로 적어야 뒤에 앱으로 가는 놓음이 눌린 키를 지운다
    fn idle_swallowed_human(&mut self, event: &InputEvent<LibinputInputBackend>) {
        use smithay::backend::input::{
            ButtonState, Device as _, Event, KeyState, KeyboardKeyEvent, PointerButtonEvent,
        };
        let now = Instant::now();
        match event {
            InputEvent::Keyboard { event } => {
                let code = self.keyboard_kinds.remap(
                    || event.device().id(),
                    event
                        .key_code()
                        .raw()
                        .saturating_sub(keyboard_kind::EVDEV_OFFSET),
                ) + keyboard_kind::EVDEV_OFFSET;
                let pressed = event.state() == KeyState::Pressed;
                self.agent_guard.human.key(code, pressed, false, now);
            }
            InputEvent::PointerButton { event } => {
                let pressed = event.state() == ButtonState::Pressed;
                self.agent_guard
                    .human
                    .button(event.button_code(), pressed, now);
            }
            InputEvent::TouchDown { .. } => self.agent_guard.human.touch_down(now),
            InputEvent::TouchMotion { .. }
            | InputEvent::TouchUp { .. }
            | InputEvent::TouchCancel { .. } => self.agent_guard.human.pointer(now),
            _ => {}
        }
    }

    /// 시스템 설정의 화면 끄기와 자동 잠자기 시간. 다음 로그인에도 쓴다
    pub fn set_idle_times(&mut self, blank: u32, sleep: u32) {
        self.prefs.idle_blank_secs = Some(blank);
        self.prefs.idle_sleep_secs = Some(sleep);
        self.prefs.save();
        tracing::info!("idle: screen off after {blank} s, sleep on battery after {sleep} s");
        self.idle.last_input = Instant::now();
        self.publish_idle();
    }

    /// 지금 쓰는 시간을 시스템 설정에 알린다
    fn publish_idle(&self) {
        let secs = |limit: Option<Duration>| {
            limit.map_or(0, |limit| {
                u32::try_from(limit.as_secs()).unwrap_or(u32::MAX)
            })
        };
        let blank = std::env::var(crate::idle::ENV).ok();
        let sleep = std::env::var(crate::idle::SLEEP_ENV).ok();
        let state = (
            secs(crate::idle::timeout(
                self.prefs.idle_blank_secs,
                blank.as_deref(),
            )),
            secs(crate::idle::sleep_timeout(
                self.prefs.idle_sleep_secs,
                sleep.as_deref(),
            )),
        );
        if self.dbus.snapshot(|snapshot| snapshot.idle) != state {
            self.dbus.update(|snapshot| snapshot.idle = state);
        }
        // 지난 로그인에서 켠 깨어 있기를 셸과 시스템 설정에 알린다 (prefs.stay_awake)
        let stay_awake = self.idle.stay_awake;
        if self.dbus.snapshot(|snapshot| snapshot.stay_awake) != stay_awake {
            self.dbus
                .update(|snapshot| snapshot.stay_awake = stay_awake);
            self.dbus
                .send(crate::dbus::Command::StayAwakeChanged(stay_awake));
        }
        let lock_after = self.prefs.lock_after_blank_secs.unwrap_or(0);
        if self.dbus.snapshot(|snapshot| snapshot.lock_after) != lock_after {
            self.dbus
                .update(|snapshot| snapshot.lock_after = lock_after);
        }
    }

    /// 시스템 설정의 화면이 꺼진 뒤 잠그기까지의 초. 다음 로그인에도 쓴다
    pub fn set_lock_after(&mut self, secs: u32) {
        self.prefs.lock_after_blank_secs = Some(secs);
        self.prefs.save();
        tracing::info!("idle: lock {secs} s after the screen turns off");
        self.publish_idle();
    }

    /// 화면이 꺼진 뒤 정한 시간(lock_after_blank_secs, 기본 바로)이 지나도록 꺼져 있으면 잠근다. 그 전에 화면을
    /// 켜면 잠그지 않는다(idle_wake가 타이머를 지운다). 잠그기 전까지 앱은 꺼진 화면 뒤에서 그대로 돈다
    fn lock_when_blanked(&mut self) {
        if let Some(token) = self.idle.lock_timer.take() {
            self.loop_handle.remove(token);
        }
        let delay = match crate::idle::lock_delay(self.prefs.lock_after_blank_secs) {
            crate::idle::LockDelay::Never => return,
            crate::idle::LockDelay::Now => {
                self.lock_screen("the screen turned off");
                return;
            }
            crate::idle::LockDelay::After(delay) => delay,
        };
        let token = self
            .loop_handle
            .insert_source(Timer::from_duration(delay), |_, _, state| {
                state.idle.lock_timer = None;
                if state.idle.blanked {
                    state.lock_screen("the screen was off for a while");
                }
                TimeoutAction::Drop
            });
        match token {
            Ok(token) => self.idle.lock_timer = Some(token),
            Err(err) => {
                // 타이머를 못 걸면 잠그지 않은 채 두지 않는다
                tracing::warn!("failed to time the lock: {}", err.error);
                self.lock_screen("the screen turned off");
            }
        }
    }

    /// 깨어 있기를 켜거나 끈다. 전원 키를 지금 맞추고, 제어 센터와 시스템 설정에 알린다. 다음 로그인에도 쓴다
    pub fn set_stay_awake(&mut self, on: bool) {
        if self.idle.stay_awake == on {
            return;
        }
        self.idle.stay_awake = on;
        self.prefs.stay_awake = Some(on);
        self.prefs.save();
        tracing::info!("stay awake {}", if on { "on" } else { "off" });
        self.idle.last_input = Instant::now();
        self.sync_power_key();
        self.dbus.update(|snapshot| snapshot.stay_awake = on);
        self.dbus.send(crate::dbus::Command::StayAwakeChanged(on));
    }

    /// 전원 키를 누른 때부터 길게 누르는지 잰다. 다 차면 셸에 전원 메뉴를 청하고(session.power-menu), 그 누름은
    /// 떼도 짧은 누름이 아니다(short_press). 셸이 없으면(로그인 화면) 청한 것은 아무도 받지 않는다. 잠긴 화면 위에는
    /// 셸의 창이 보이지 않아 메뉴를 청하지 않고, 0186처럼 2초 안에 떼면 짧은 누름이다. 메뉴가 없어도 10초 잡으면
    /// 커널이 끈다(패치 0186)
    fn start_power_hold(&mut self) {
        if let Some(token) = self.idle.power_hold_timer.take() {
            self.loop_handle.remove(token);
        }
        self.idle.power_menu_shown = false;
        if !self.idle.power_menu {
            return;
        }
        let token = self.loop_handle.insert_source(
            Timer::from_duration(crate::idle::POWER_MENU_HOLD),
            |_, _, state| {
                state.idle.power_hold_timer = None;
                if state.session_lock.is_locked() {
                    tracing::info!("power key held on the lock screen: no menu");
                } else {
                    tracing::info!("power key held: power menu");
                    state.idle.power_menu_shown = true;
                    state.dbus.send(crate::dbus::Command::ShortcutActivated(
                        "session.power-menu",
                    ));
                }
                TimeoutAction::Drop
            },
        );
        match token {
            Ok(token) => self.idle.power_hold_timer = Some(token),
            Err(err) => tracing::warn!("failed to time the power key hold: {}", err.error),
        }
    }

    /// logind의 전원 키 처리를 지금 필요한 대로 막거나 돌려준다 (Idle::wants_power_key)
    fn sync_power_key(&mut self) {
        if !self.idle.wants_power_key() {
            self.idle.power_key = None;
        } else if self.idle.power_key.is_none() {
            self.idle.power_key = crate::logind::block_power_key();
        }
        self.sync_press_report();
    }

    /// 전원 메뉴를 쓰려고 전원 키를 가진 동안만 키가 누름과 뗌을 바로 알리게 한다 (idle.rs의 PressReport). 길게
    /// 누르기를 재려면 press가 필요하다. 그 밖에는 click으로 두어, 키를 가진 컴포지터가 없을 때도 0186의 거르기가
    /// 깨운 누름에 다시 잠드는 것을 막는다
    fn sync_press_report(&mut self) {
        let want = self.idle.power_menu && self.idle.power_key.is_some();
        if want != self.idle.press_report.is_some() {
            self.idle.press_report = want.then(crate::idle::PressReport::press);
        }
    }

    /// 시계를 한 번 본다 (idle.rs의 TICK마다)
    fn idle_tick(&mut self) {
        self.publish_idle();
        if !self.backend.session.is_active() {
            return;
        }
        // 처음 한 번 전원 키를 맞춘다: logind가 짧은 누름으로 잠드는 기기면 전원 메뉴를 쓰고, 지난 로그인에서 켠
        // 깨어 있기도 전원 키를 가진다
        if !std::mem::replace(&mut self.idle.power_key_synced, true) {
            self.idle.power_menu = crate::logind::power_key_suspends();
            self.sync_power_key();
        }
        // 화면 끄기·켜기가 키를 따로 가지거나 놓은 것도 맞춘다
        self.sync_press_report();
        let now = Instant::now();
        let env = std::env::var(crate::idle::ENV).ok();
        let timeout = crate::idle::timeout(self.prefs.idle_blank_secs, env.as_deref());
        // 깨어 있기는 앱이 막는 것과 같다: 시계를 다시 시작하고 잠들지 않는다
        let inhibited = self.idle.inhibited() || self.idle.stay_awake;
        match crate::idle::step(
            self.idle.last_input,
            now,
            timeout,
            inhibited,
            self.idle.blanked,
        ) {
            crate::idle::Step::Wait => {}
            crate::idle::Step::Restart => self.idle.last_input = now,
            crate::idle::Step::Blank => self.idle_blank(),
        }
        // 배터리로 쓰는 중 오래 쓰지 않으면 잠든다. 전원 장치는 화면이 꺼진 뒤에만 읽는다
        if self.idle.blanked && !self.idle.sleep_requested {
            let env = std::env::var(crate::idle::SLEEP_ENV).ok();
            let limit = crate::idle::sleep_timeout(self.prefs.idle_sleep_secs, env.as_deref());
            if crate::idle::should_sleep(
                self.idle.last_input,
                now,
                limit,
                crate::idle::on_battery(),
                inhibited,
                false,
            ) {
                tracing::info!("idle: on battery and unused, asking logind to sleep");
                self.idle.sleep_requested = true;
                crate::logind::suspend();
            }
        }
    }

    /// 켜진 화면을 모두 끄고, 정한 시간이 지나면 잠근다(lock_when_blanked). 덮개가 끈 화면과 같은 길(set_output_power)이다
    fn idle_blank(&mut self) {
        let crtcs: Vec<CrtcId> = self
            .backend
            .outputs
            .iter()
            .filter(|(_, surface)| !surface.off)
            .map(|(crtc, _)| *crtc)
            .collect();
        if crtcs.is_empty() {
            return;
        }
        tracing::info!("idle: turning {} screen(s) off", crtcs.len());
        // 꺼진 동안의 전원 키는 화면만 깨운다: logind가 그 누름으로 재우지 않게 막는다 (logind.rs)
        if let Some(token) = self.idle.power_key_timer.take() {
            self.loop_handle.remove(token);
        }
        if self.idle.power_key.is_none() {
            self.idle.power_key = crate::logind::block_power_key();
        }
        for crtc in crtcs {
            self.set_output_power(crtc, false);
        }
        self.idle.blanked = true;
        // 화면에 닿아 있던 손가락은 앱에서 거둔다
        self.cancel_touches();
        self.lock_when_blanked();
    }

    /// 쓰지 않을 때 끈 화면을 켠다. 덮개가 닫혀 있으면 내장 화면은 켜지 않는다 (lid.rs가 정한다)
    pub(crate) fn idle_wake(&mut self) {
        self.idle.last_input = Instant::now();
        self.idle.sleep_requested = false;
        if let Some(token) = self.idle.lock_timer.take() {
            self.loop_handle.remove(token);
        }
        if !std::mem::take(&mut self.idle.blanked) {
            return;
        }
        let lid_closed = self.lid.closed;
        let crtcs: Vec<CrtcId> = self
            .backend
            .outputs
            .iter()
            .filter(|(_, surface)| surface.off && !(surface.builtin && lid_closed))
            .map(|(crtc, _)| *crtc)
            .collect();
        tracing::info!("idle: waking {} screen(s)", crtcs.len());
        for crtc in crtcs {
            self.set_output_power(crtc, true);
        }
        // 깨운 누름이 지난 뒤 전원 키를 logind에 돌려준다: 그 뒤의 누름은 다시 잠자기다
        if let Some(token) = self.idle.power_key_timer.take() {
            self.loop_handle.remove(token);
        }
        let token = self.loop_handle.insert_source(
            Timer::from_duration(crate::idle::POWER_KEY_GRACE),
            |_, _, state| {
                state.idle.power_key_timer = None;
                // 깨어 있기면 그대로 가진다
                state.sync_power_key();
                TimeoutAction::Drop
            },
        );
        match token {
            Ok(token) => self.idle.power_key_timer = Some(token),
            Err(err) => {
                tracing::warn!("failed to time the power key: {}", err.error);
                self.idle.power_key = None;
            }
        }
        self.apply_mirrors();
        self.arrange_outputs();
        self.refit_windows();
        self.keep_pointer_on_screens();
        self.queue_redraw_all();
        self.publish_outputs();
    }

    /// 포인터가 놓인 화면이 복제본이 되어 어느 화면에도 없으면 가장 가까운 화면으로 옮긴다. 두면 다음에 움직일
    /// 때까지 커서가 보이지 않는다
    fn keep_pointer_on_screens(&mut self) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let from = pointer.current_location();
        let screens: Vec<(i32, i32, i32, i32)> = self
            .space
            .outputs()
            .filter_map(|output| self.space.output_geometry(output))
            .map(|geo| (geo.loc.x, geo.loc.y, geo.size.w, geo.size.h))
            .collect();
        let to = layout::clamp_motion(&screens, (from.x, from.y), (from.x, from.y));
        if to != (from.x, from.y) {
            let time = self.start_time.elapsed().as_millis() as u32;
            self.pointer_moved(to.into(), time);
        }
    }

    /// 미러 복제본을 그린다: 원본이 그려 둔 텍스처를 비율을 지켜 가운데에 두고 남는 곳은 검게 둔다 (mirror.rs).
    /// 원본이 아직 그리지 않았으면 앞 화면(앞 세션의 마지막 화면)을 그대로 둔다. 원본이 텍스처를 바꾸면 다시 부른다
    fn render_replica(&mut self, crtc: CrtcId, source: &str) {
        let UdevData {
            renderer,
            outputs,
            rendering,
            ..
        } = &mut self.backend;
        let Some(screen) = outputs.get(&crtc).map(|surface| {
            surface
                .output
                .current_transform()
                .transform_size(WlMode::from(surface.mode).size)
        }) else {
            return;
        };
        let Some((element, locked)) = outputs
            .values()
            .find(|surface| surface.output.name() == source)
            .and_then(|surface| surface.mirror.as_ref())
            .filter(|capture| !capture.is_empty())
            .map(|capture| (capture.element(screen), capture.locked()))
        else {
            return;
        };
        let Some(surface) = outputs.get_mut(&crtc) else {
            return;
        };
        if surface.frame_pending {
            return;
        }
        surface.first_frame_deadline = None;
        let output = surface.output.clone();
        let interval = surface.frame_interval(rendering.cpu_composited);
        let elements = [Elements::Mirror(element)];
        // 원본과 같은 셰이더로 그린다 (texture_shader.rs: Panfrost에서 큰 텍스처 좌표의 정밀도)
        let elements = texture_shader::precise(renderer, &elements);
        let rendered =
            surface
                .compositor
                .render_frame(renderer, &elements, MIRROR_BARS, FrameFlags::DEFAULT);
        // render_output과 같다: 렌더 펜스를 커밋에 실을 수 없는 드라이버에서는 다 그릴 때까지 기다린다
        if let Ok(frame) = &rendered
            && frame.needs_sync()
            && let PrimaryPlaneElement::Swapchain(primary) = &frame.primary_element
            && let Err(err) = primary.sync.wait()
        {
            tracing::warn!("failed to wait for rendering: {err:?}");
        }
        let queued = match rendered {
            Ok(frame) => {
                !frame.is_empty
                    && match surface.compositor.queue_frame(()) {
                        Ok(()) => true,
                        Err(err) => {
                            tracing::warn!("failed to queue a mirrored frame: {err:?}");
                            false
                        }
                    }
            }
            Err(err) => {
                tracing::warn!("failed to render a mirrored frame: {err:?}");
                false
            }
        };
        surface.frame_pending = queued;
        surface.tried_at = Some(Instant::now());
        if queued {
            surface.rendered_at = surface.tried_at;
            surface.idle_frames = 0;
        } else {
            surface.idle_frames = surface.idle_frames.saturating_add(1);
        }
        let idle_frames = surface.idle_frames;
        // 잠긴 장면을 복제해 냈으면 잠금 확인이 이 화면도 센다 (session_lock.rs)
        self.replica_frame_done(&output, locked, queued);
        if !queued && (self.is_animating() || idle_frames < IDLE_AFTER) {
            self.schedule_redraw_after(crtc, interval);
        }
    }

    fn render_all(&mut self) {
        let crtcs: Vec<_> = self.backend.outputs.keys().copied().collect();
        for crtc in crtcs {
            self.render_output(crtc);
        }
    }

    fn frame_finish(&mut self, crtc: CrtcId) {
        self.frame_floor_frame(crtc);
        let Some(surface) = self.backend.outputs.get_mut(&crtc) else {
            return;
        };
        if let Err(err) = surface.compositor.frame_submitted() {
            tracing::warn!("frame submission failed: {err:?}");
        }
        surface.frame_pending = false;
        // 소프트웨어 렌더러는 화면 주사율(QEMU 창은 Mac 화면을 따라 120~144Hz)과 상관없이 60Hz로
        // 그린다. 프레임마다 CPU로 합성하므로 그보다 자주 그리면 CPU만 쓴다. 앱도 프레임 알림을
        // 그만큼 받으므로 애니메이션을 60Hz로 그린다
        let since = surface.rendered_at.map(|at| at.elapsed());
        if self.backend.rendering.cpu_composited
            && let Some(since) = since.filter(|since| *since < SOFTWARE_FRAME)
        {
            self.schedule_redraw_after(crtc, SOFTWARE_FRAME - since);
            return;
        }
        self.render_output(crtc);
    }

    /// 프레임이 화면에 나갔다: 프레임 바닥에 알린다. 사람이 방금 입력했거나 컴포지터 애니메이션이 도는 동안만
    /// 프레임을 지킨다 (frame_floor.rs)
    fn frame_floor_frame(&mut self, crtc: CrtcId) {
        if self.backend.frame_floor.is_none() {
            return;
        }
        let now = Instant::now();
        let interactive =
            self.agent_guard.human.active_within(INTERACTIVE_FOR, now) || self.is_animating();
        let Some(refresh) = self
            .backend
            .outputs
            .get(&crtc)
            .map(|surface| surface.frame_interval(false))
        else {
            return;
        };
        let Some(floor) = &mut self.backend.frame_floor else {
            return;
        };
        let held = floor.frame(crtc.key(), refresh, now, interactive);
        if !held || self.backend.frame_floor_timer.is_some() {
            return;
        }
        // 최소 클럭을 건 채 움직임이 멈추면 프레임이 더 오지 않는다. 타이머로 보고 푼다
        let token =
            self.loop_handle
                .insert_source(Timer::from_duration(IDLE_RELEASE), |_, _, state| {
                    let left = state
                        .backend
                        .frame_floor
                        .as_mut()
                        .and_then(|floor| floor.idle(Instant::now()));
                    match left {
                        Some(left) => TimeoutAction::ToDuration(left),
                        None => {
                            state.backend.frame_floor_timer = None;
                            TimeoutAction::Drop
                        }
                    }
                });
        match token {
            Ok(token) => self.backend.frame_floor_timer = Some(token),
            Err(err) => tracing::warn!("failed to watch the frame floor: {}", err.error),
        }
    }

    /// `delay` 뒤에 그 화면을 그린다. 그보다 이르게 잡아 둔 다시 그리기가 있으면 그것을 쓰고, 늦게 잡아 둔
    /// 것(가려진 창의 프레임 알림)은 앞당긴다
    fn schedule_redraw_after(&mut self, crtc: CrtcId, delay: Duration) {
        let Some(surface) = self.backend.outputs.get_mut(&crtc) else {
            return;
        };
        let deadline = Instant::now() + delay;
        if let Some((token, at)) = surface.redraw_timer {
            if at <= deadline {
                return;
            }
            self.loop_handle.remove(token);
            surface.redraw_timer = None;
        }
        let token =
            self.loop_handle
                .insert_source(Timer::from_deadline(deadline), move |_, _, state| {
                    if let Some(surface) = state.backend.outputs.get_mut(&crtc) {
                        surface.redraw_timer = None;
                    }
                    state.render_output(crtc);
                    TimeoutAction::Drop
                });
        match token {
            Ok(token) => surface.redraw_timer = Some((token, deadline)),
            Err(err) => tracing::warn!("failed to schedule redraw: {}", err.error),
        }
    }

    /// 포인터 장치가 연결됐다. 마우스 설정을 쓰고 시스템 설정에 알린다. 터치 화면은 포인터를 함께 알려도 마우스로
    /// 보지 않는다(입력 모드의 나누기와 같다, input_mode.rs)
    fn pointer_device_added(&mut self, device: &InputDevice) {
        if !device.has_capability(DeviceCapability::Pointer)
            || device.has_capability(DeviceCapability::Touch)
        {
            return;
        }
        let mut device = device.clone();
        apply_pointer(&mut device, self.pointer_prefs(), self.touchpad_prefs());
        tracing::info!("pointer device: {}", device.name());
        self.backend.pointer_devices.push(device);
        self.publish_pointer_devices();
    }

    /// 키보드가 연결됐다. 지금 키보드 상태대로 불을 켠다: Caps Lock을 켠 채 붙인 키보드와, 다른 가상
    /// 터미널에 갔다 돌아와 다시 붙은 키보드에도 불이 맞는다. 전원 단추처럼 불이 없는 장치는 커널이 무시한다
    fn keyboard_device_added(&mut self, device: &InputDevice) {
        if !device.has_capability(DeviceCapability::Keyboard) {
            return;
        }
        let mut device = device.clone();
        if let Some(keyboard) = self.seat.get_keyboard() {
            device.led_update(keyboard.led_state().into());
        }
        // 키보드의 종류는 기기의 BSP가 udev 속성으로 알린다 (keyboard_kind.rs)
        // 안전: udev 장치는 libinput 장치(device)가 사는 동안 쓴다
        let kind = unsafe { device.udev_device() }.and_then(|udev| {
            udev.property_value(keyboard_kind::PROPERTY)
                .map(|kind| kind.to_string_lossy().into_owned())
        });
        let kind = KeyboardKind::from_property(kind.as_deref());
        if kind != KeyboardKind::Standard {
            tracing::info!("keyboard device: {} ({kind:?})", device.name());
        }
        self.keyboard_kinds
            .added(smithay::backend::input::Device::id(&device), kind);
        self.backend.keyboard_devices.push(device);
    }

    fn keyboard_device_removed(&mut self, device: &InputDevice) {
        self.keyboard_kinds
            .removed(&smithay::backend::input::Device::id(device));
        self.backend
            .keyboard_devices
            .retain(|known| known != device);
    }

    /// 키보드의 불(Caps Lock, Num Lock, Scroll Lock)을 키보드 상태에 맞춘다. 컴포지터가 하지 않으면 아무도
    /// 하지 않는다: 커널의 kbd-capslock은 가상 터미널이 글자 모드일 때만 불을 바꾼다
    pub(crate) fn set_keyboard_leds(&mut self, leds: LedState) {
        for device in &mut self.backend.keyboard_devices {
            device.led_update(leds.into());
        }
    }

    fn pointer_device_removed(&mut self, device: &InputDevice) {
        let before = self.backend.pointer_devices.len();
        self.backend.pointer_devices.retain(|known| known != device);
        if self.backend.pointer_devices.len() != before {
            self.publish_pointer_devices();
        }
    }

    /// 시스템 설정에 연결된 마우스를 알린다. 마우스 설정은 노드마다 쓰지만 목록은 물리 장치마다 한 줄이다
    fn publish_pointer_devices(&mut self) {
        // 2026-12-09: 노드마다 한 줄씩 알리던 것을 물리 장치마다 한 줄로 바꿨다. 마우스 동글 하나가 세 줄,
        // 키보드의 미디어 키가 마우스 한 줄로 보였다 (pointer_list.rs)
        let nodes = self
            .backend
            .pointer_devices
            .iter()
            .map(|device| PointerNode {
                group: device.device_group(),
                has_left_button: device.pointer_has_button(BTN_LEFT).unwrap_or(false),
                device: device_info(device),
            });
        let devices = pointer_list::listed(nodes);
        self.dbus
            .update(|snapshot| snapshot.pointer_devices = devices);
        self.dbus.send(Command::PointerDevicesChanged);
    }

    /// 시스템 설정이 마우스 설정을 바꿨다. 다음 로그인에도 쓴다
    pub fn set_pointer_prefs(&mut self, prefs: PointerPrefs) {
        self.prefs.pointer = Some(prefs);
        self.prefs.save();
        self.apply_pointer_prefs();
        tracing::info!(
            "pointer: speed {}, natural scroll {}, left handed {}, scroll {}x, cursor {}px",
            prefs.speed,
            prefs.natural_scroll,
            prefs.left_handed,
            prefs.scroll_speed,
            prefs.cursor_size
        );
    }

    /// 시스템 설정이 트랙패드 설정을 바꿨다. 다음 로그인에도 쓴다. 자연스러운 스크롤은 마우스와 같은
    /// 값이라 마우스 설정에도 쓴다(macOS와 같다)
    pub fn set_touchpad_prefs(&mut self, prefs: TouchpadPrefs, natural_scroll: bool) {
        let mut pointer = self.pointer_prefs();
        pointer.natural_scroll = natural_scroll;
        self.prefs.pointer = Some(pointer);
        self.prefs.touchpad = Some(prefs);
        self.prefs.save();
        self.apply_pointer_prefs();
        tracing::info!(
            "touchpad: tap to click {}, secondary click {}, speed {}, natural scroll {}",
            prefs.tap_to_click,
            prefs.secondary_click.name(),
            prefs.speed,
            natural_scroll
        );
    }

    /// 마우스와 트랙패드 설정을 연결된 장치와 커서에 쓴다
    pub fn apply_pointer_prefs(&mut self) {
        let prefs = self.pointer_prefs();
        let touchpad = self.touchpad_prefs();
        for device in &mut self.backend.pointer_devices {
            apply_pointer(device, prefs, touchpad);
        }
        self.backend.cursor.set_size(prefs.cursor_size);
        self.dbus.update(|snapshot| {
            snapshot.pointer = prefs;
            snapshot.touchpad = touchpad;
        });
    }

    /// 표면마다 이번 프레임에 그 출력에 보였는지 적는다 (프레임 알림을 줄 표면을 고를 때 쓴다)
    fn note_visible_surfaces(&self, output: &Output, states: &RenderElementStates) {
        let update = |surface: &WlSurface, data: &SurfaceData| {
            update_surface_primary_scanout_output(
                surface,
                output,
                data,
                states,
                default_primary_scanout_output_compare,
            );
        };
        for window in self.space.elements() {
            window.with_surfaces(update);
        }
        for layer in layer_map_for_output(output).layers() {
            layer.with_surfaces(update);
        }
        if let CursorImageStatus::Surface(cursor_surface) = &self.cursor_status {
            with_surfaces_surface_tree(cursor_surface, update);
        }
        if let Some(icon) = &self.dnd_icon {
            with_surfaces_surface_tree(&icon.surface, update);
        }
    }

    /// 셸의 배경화면(Background 레이어)이나 창이 버퍼를 올렸는지, 또는 화면이 잠겼는지
    fn output_has_content(&self, output: &Output) -> bool {
        let drawn = |surface: &WlSurface| {
            with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false)
        };
        self.session_lock.is_locked()
            || layer_map_for_output(output)
                .layers()
                .any(|layer| layer.layer() == Layer::Background && drawn(layer.wl_surface()))
            || self.space.elements().any(|window| {
                window
                    .toplevel()
                    .is_some_and(|toplevel| drawn(toplevel.wl_surface()))
            })
    }

    /// 이 화면을 지금 그릴지 정한다. 기다리는 동안 앞 세션이 남긴 화면이나 부팅 화면이 그대로 있다
    fn hold_decision(&mut self, crtc: CrtcId) -> Hold {
        let Some(output) = self
            .backend
            .outputs
            .get(&crtc)
            .map(|surface| surface.output.clone())
        else {
            return Hold::Draw;
        };
        let has_content = self.output_has_content(&output);
        let exit_with_shell = self.config.session.exit_with_shell;
        let Some(surface) = self.backend.outputs.get_mut(&crtc) else {
            return Hold::Draw;
        };
        let hold = hold_for(
            surface.first_frame_deadline,
            Instant::now(),
            has_content,
            exit_with_shell,
        );
        if hold == Hold::Draw {
            surface.first_frame_deadline = None;
        }
        hold
    }

    fn render_output(&mut self, crtc: CrtcId) {
        if !self.backend.session.is_active() {
            return;
        }
        // 덮개로 끈 화면은 그리지 않는다 (lid.rs). 다시 켤 때 첫 프레임이 CRTC를 켠다
        if self
            .backend
            .outputs
            .get(&crtc)
            .is_none_or(|surface| surface.off)
        {
            return;
        }
        // 미러 복제본은 원본이 그려 둔 텍스처만 낸다 (mirror.rs)
        if let Some(source) = self
            .backend
            .outputs
            .get(&crtc)
            .and_then(|surface| surface.mirror_of.clone())
        {
            self.render_replica(crtc, &source);
            return;
        }
        match self.hold_decision(crtc) {
            Hold::Draw => {}
            Hold::Until(wait) => {
                self.schedule_redraw_after(crtc, wait);
                return;
            }
            Hold::Stay => return,
        }
        if let CursorImageStatus::Surface(surface) = &self.cursor_status
            && !surface.alive()
        {
            self.cursor_status = CursorImageStatus::default_named();
        }

        // 뒤를 흐릴 표면: 셸 유리와, 앱이 요청한 영역(background_effect.rs. 셸 유리로 흐리는 표면은 뺀다).
        // 회전한 출력에서는 흐리지 않는다 (blur.rs는 회전하지 않은 화면만 안다). 전에는 셸 표면만 모았다
        let blur_output = self
            .backend
            .outputs
            .get(&crtc)
            .map(|surface| surface.output.clone())
            .filter(|output| {
                self.config.effects.blur && output.current_transform() == Transform::Normal
            });
        let blur_targets: Vec<BlurTarget> = match blur_output {
            Some(output) => {
                let glass = self.blur_surfaces(&output);
                let apps = self.backend.background_effects.targets();
                glass
                    .iter()
                    .cloned()
                    .map(BlurTarget::glass)
                    .chain(
                        apps.into_iter()
                            .filter(|target| !glass.contains(&target.surface)),
                    )
                    .collect()
            }
            None => Vec::new(),
        };

        // 막대를 숨길지 다시 보고(앞의 창이 최대화했을 수 있다), 다 보이지 않는 막대의 자리를 정한다.
        // 숨기고 꺼낼 때의 미끄러짐은 이 렌더 루프가 프레임마다 그린다. 최소화 효과는 칸의 자리를 새로 본다
        self.update_bars(None);
        self.update_minimize_effects();
        self.check_recording();
        let bar_places = match self.backend.outputs.get(&crtc) {
            Some(surface) => self.bar_places(&surface.output),
            None => Vec::new(),
        };
        // AI 대상 강조 (agent_target.rs): 창의 지금 자리를 따르고, 그 창의 쌓인 자리에 그린다. 잠긴 동안에는 그리지 않는다
        let agent_target = if self.session_lock.is_locked() {
            None
        } else {
            self.agent_target_rect()
        };
        let agent_target_ids = if agent_target.is_some() {
            self.agent_target_ids()
        } else {
            Vec::new()
        };
        // 끌기 아이콘의 자리 (dnd.rs). 아래에서 backend를 빌리기 전에 읽는다
        let dnd_icon = self.dnd_icon_place();
        // 이 화면을 복제하는 화면 (mirror.rs). 있으면 장면을 텍스처에도 그리고, 바뀌었으면 그 화면들을 다시 그린다
        let replicas = self.replicas_of(crtc);
        let primary_card = self.backend.primary;

        let UdevData {
            renderer,
            outputs,
            cursor,
            cursor_buffer,
            cursor_hotspot,
            cursor_key,
            blur,
            background_effects,
            rendering,
            ..
        } = &mut self.backend;
        let Some(surface) = outputs.get_mut(&crtc) else {
            return;
        };
        if surface.frame_pending {
            return;
        }
        let output = surface.output.clone();
        let Some(output_geo) = self.space.output_geometry(&output) else {
            return;
        };
        let scale = Scale::from(output.current_scale().fractional_scale());

        // 앞(위)에 그릴 요소부터 넣는다: 커서, 레이어와 창, 배경화면
        let mut elements: Vec<Elements> = Vec::new();

        let pointer_pos = self
            .seat
            .get_pointer()
            .map(|pointer| pointer.current_location())
            .unwrap_or_default();
        if self.input_devices.cursor_shown() && output_geo.to_f64().contains(pointer_pos) {
            let local = pointer_pos - output_geo.loc.to_f64();
            match &self.cursor_status {
                CursorImageStatus::Hidden => {}
                CursorImageStatus::Surface(cursor_surface) => {
                    let hotspot = with_states(cursor_surface, |states| {
                        states
                            .data_map
                            .get::<CursorImageSurfaceData>()
                            .map(|data| data.lock().unwrap().hotspot)
                            .unwrap_or_default()
                    });
                    let location = (local - hotspot.to_f64()).to_physical(scale).to_i32_round();
                    elements.extend(
                        render_elements_from_surface_tree(
                            renderer,
                            cursor_surface,
                            location,
                            scale,
                            1.0,
                            Kind::Cursor,
                        )
                        .into_iter()
                        .map(OutputRenderElements::Surface),
                    );
                }
                CursorImageStatus::Named(icon) => {
                    let key = (*icon, output.current_scale().integer_scale(), cursor.size());
                    if *cursor_key != Some(key) {
                        (*cursor_buffer, *cursor_hotspot) = cursor.buffer(key.0, key.1);
                        *cursor_key = Some(key);
                    }
                    let location = (local - *cursor_hotspot).to_physical(scale);
                    match MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        location,
                        cursor_buffer,
                        None,
                        None,
                        None,
                        Kind::Cursor,
                    ) {
                        Ok(element) => elements.push(OutputRenderElements::Memory(element)),
                        Err(err) => tracing::warn!("failed to draw cursor: {err}"),
                    }
                }
            }
        }
        // 끌기 아이콘 (dnd.rs): 커서 바로 아래. 손가락으로 끌 때는 커서가 없어도 그린다
        if let Some(icon) = dnd_icon
            && output_geo.to_f64().contains(icon.point)
        {
            let location = (icon.top_left - output_geo.loc.to_f64())
                .to_physical(scale)
                .to_i32_round();
            elements.extend(
                render_elements_from_surface_tree(
                    renderer,
                    &icon.surface,
                    location,
                    scale,
                    1.0,
                    Kind::Unspecified,
                )
                .into_iter()
                .map(OutputRenderElements::Surface),
            );
        }
        // AI 대상 강조 테두리. 창과 막대를 모은 뒤 대상 창의 자리에 끼운다
        let highlight =
            self.agent_target
                .element(renderer, &output.name(), output_geo, agent_target, scale.x);
        // 스크린샷에는 커서를 넣지 않는다 (AI 대상 강조 테두리도 아래에서 더한다)
        let mut cursor_ids: Vec<Id> = elements
            .iter()
            .map(|element| element.id().clone())
            .collect();

        // ⇧⌘4로 고르는 영역과 ⇧⌘5의 선택 영역: 창과 막대 위, ⇧⌘5 도구 막대 아래(screenshot.rs의
        // place_overlay). 전에는 커서 바로 아래에 넣었는데, ⇧⌘5의 선택 영역 위에는 도구 막대가 남아야 한다
        let selection = self
            .screenshot_area
            .as_mut()
            .map(|selection| selection.elements(renderer, output_geo, scale))
            .unwrap_or_default();

        // 잠긴 동안에는 잠금 표면과 검은 바탕만 그린다. 창과 셸 막대는 넣지 않는다 (session_lock.rs)
        let lock_scene = self
            .session_lock
            .scene(renderer, &output, output_geo.size, scale);
        let locked = lock_scene.is_some();
        // 미러 텍스처가 어떤 장면을 담는지 (잠금 확인이 복제본까지 세게 한다, session_lock.rs)
        let mirror_lock = self.session_lock.drawing_lock_screen(&output);
        elements.extend(lock_scene.into_iter().flatten());
        // 최소화 효과 (minimize.rs): 창과 막대 위. 잠긴 동안에는 그리지 않는다
        if !locked {
            elements.extend(self.minimize_effects.elements(output_geo, scale));
        }
        let space_start = elements.len();
        match space_render_elements::<_, smithay::desktop::Window, _>(
            renderer,
            [&self.space],
            &output,
            1.0,
        ) {
            Ok(_) if locked => {}
            Ok(mut space_elements) => {
                render::place_bars(renderer, &mut space_elements, &bar_places, scale);
                // 최소화 칸에서 나오는 창은 효과가 그리는 동안 공간에서 빼 둔다
                self.minimize_effects.hide_restoring(&mut space_elements);
                elements.extend(space_elements.into_iter().map(OutputRenderElements::Space))
            }
            Err(err) => tracing::warn!("failed to collect windows: {err:?}"),
        }
        if !locked {
            screenshot::place_overlay(&mut elements, space_start, selection, &output);
        }
        // AI 대상 강조 테두리: 대상 창의 맨 앞 표면(열린 메뉴 포함) 바로 위에 끼운다. 그 창을 덮은 창과 막대가 테두리도
        // 덮어, 사람이 쓰는 창 위에 AI 테두리가 뜨지 않는다. 입력을 받지 않는 그림일 뿐이다. 커서처럼 스크린샷에는 넣지
        // 않고 화면 기록에는 넣는다. 에이전트의 창 그림(capture_window)은 창만 그려 들지 않는다. 그 창이 이 화면에 없으면
        // 그리지 않는다
        let space_start = space_start.min(elements.len());
        if let Some(element) = highlight
            && let Some(at) = elements[space_start..]
                .iter()
                .position(|element| agent_target_ids.contains(element.id()))
        {
            cursor_ids.push(element.id().clone());
            elements.insert(space_start + at, OutputRenderElements::Highlight(element));
        }

        // 배경화면은 물리 픽셀 크기로 만들었으므로 논리 크기를 주어 배율과 상관없이 화면을 채운다
        match MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            (0.0, 0.0),
            &surface.wallpaper,
            None,
            None,
            Some(output_geo.size),
            Kind::Unspecified,
        ) {
            Ok(element) => elements.push(OutputRenderElements::Memory(element)),
            Err(err) => tracing::warn!("failed to draw wallpaper: {err}"),
        }
        // 흐림은 화면 버퍼에 먼저 그려진 아래 장면을 복사한다. 아래 창이 오버레이 평면에 따로 올라가면
        // 복사에서 빠지므로, 흐릴 때는 오버레이 평면에 내보내지 않는다
        let flags = if blur.insert(renderer, &mut elements, &blur_targets, &output, scale) {
            FrameFlags::DEFAULT.difference(FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT)
        } else {
            FrameFlags::DEFAULT
        };

        // 스크린샷: 커서를 뺀 같은 장면을 따로 그려 읽는다. 저장과 알림은 프레임을 낸 뒤에 한다
        let screenshot = match self.screenshot_capture.take() {
            Some(capture) if capture.output == output => {
                let scene: Vec<&Elements> = elements
                    .iter()
                    .filter(|element| !cursor_ids.contains(element.id()))
                    .collect();
                let image =
                    screenshot::capture_scene(renderer, &scene, &output, capture.area, CLEAR_COLOR)
                        .inspect_err(|err| tracing::warn!("failed to take a screenshot: {err}"))
                        .ok();
                Some((capture.clipboard, image))
            }
            other => {
                self.screenshot_capture = other;
                None
            }
        };
        // 화면 기록 (recording.rs): 기록하는 화면이면 커서까지 넣은 같은 장면을 따로 그려 읽는다
        if let Some(recording) = self
            .recording
            .as_mut()
            .filter(|recording| *recording.output() == output)
        {
            let scene: Vec<&Elements> = elements.iter().collect();
            recording.capture(renderer, &scene);
        }
        // 미러링 (mirror.rs): 이 화면을 복제하는 화면이 있으면 커서까지 넣은 같은 장면을 텍스처에 그린다. 화면
        // 기록과 같은 자리, 같은 방식이고 바뀐 곳만 다시 그린다. 복제본이 없으면 텍스처를 버린다
        let mut mirrored = false;
        if replicas.is_empty() {
            surface.mirror = None;
        } else {
            let size = output
                .current_transform()
                .transform_size(WlMode::from(surface.mode).size);
            if !surface
                .mirror
                .as_ref()
                .is_some_and(|capture| capture.fits(size, scale.x))
            {
                surface.mirror = Capture::new(renderer, size, scale.x)
                    .inspect_err(|err| tracing::warn!("failed to set up mirroring: {err}"))
                    .ok();
            }
            if let Some(capture) = &mut surface.mirror {
                let scene: Vec<&Elements> = elements.iter().collect();
                match capture.draw(renderer, &scene, CLEAR_COLOR, mirror_lock) {
                    Ok(changed) => mirrored = changed,
                    Err(err) => {
                        // 다음 프레임에 텍스처를 새로 만든다
                        tracing::warn!("failed to draw the mirrored scene: {err}");
                        surface.mirror = None;
                    }
                }
            }
        }

        let elements = texture_shader::precise(renderer, &elements);

        // 한 프레임 간격보다 오래 걸린 프레임은 디버그 기록에 남긴다 (RUST_LOG=bunt_comp=debug)
        let interval = surface.frame_interval(rendering.cpu_composited);
        let started = std::time::Instant::now();
        let rendered = surface
            .compositor
            .render_frame(renderer, &elements, CLEAR_COLOR, flags);
        // 렌더 펜스를 커밋에 실을 수 없으면(simpledrm처럼 DRM syncobj가 없는 드라이버) 커널이 렌더링을
        // 기다려 주지 않는다. llvmpipe는 스레드에서 그리고 simpledrm은 커밋 때 버퍼를 화면으로 한 번 복사하므로,
        // 기다리지 않으면 덜 그린 버퍼가 화면에 남는다. 다른 화면 장치(EVDI)도 기다린다: 펜스를 받아도 커밋 때
        // 기다리지 않고 버퍼를 CPU로 읽어 간다
        if let Ok(frame) = &rendered
            && (frame.needs_sync() || crtc.card != primary_card)
            && let PrimaryPlaneElement::Swapchain(primary) = &frame.primary_element
            && let Err(err) = primary.sync.wait()
        {
            tracing::warn!("failed to wait for rendering: {err:?}");
        }
        let elapsed = started.elapsed();
        if elapsed > interval {
            tracing::debug!("slow frame on {}: {elapsed:?}", output.name());
        }
        // 흐림 셰이더를 만들지 못했으면 앱에도 흐림이 없다고 알린다
        if blur.broken() {
            background_effects.set_blur(false);
        }
        let (queued, states) = match rendered {
            Ok(frame) => {
                let queued = !frame.is_empty
                    && match surface.compositor.queue_frame(()) {
                        Ok(()) => true,
                        Err(err) => {
                            tracing::warn!("failed to queue frame: {err:?}");
                            false
                        }
                    };
                (queued, Some(frame.states))
            }
            Err(err) => {
                tracing::warn!("failed to render frame: {err:?}");
                (false, None)
            }
        };
        surface.frame_pending = queued;
        surface.tried_at = Some(Instant::now());
        if queued {
            surface.rendered_at = surface.tried_at;
            surface.idle_frames = 0;
        } else {
            surface.idle_frames = surface.idle_frames.saturating_add(1);
        }
        let idle_frames = surface.idle_frames;
        if let Some(states) = &states {
            self.note_visible_surfaces(&output, states);
        }
        // 잠긴 장면을 모든 화면에 낸 뒤에야 잠금 화면에 잠겼다고 알린다 (session_lock.rs)
        self.lock_frame_done(&output, queued);
        if mirrored {
            for replica in &replicas {
                self.queue_redraw(*replica);
            }
        }
        if let Some((clipboard, image)) = screenshot {
            self.screenshot_taken(clipboard, image);
        }

        // 이번 프레임에 보인 표면만 바로 다음 프레임 알림을 받는다. 다른 창에 다 가려진 창, 숨은
        // 막대처럼 보이지 않은 표면은 HIDDEN_FRAME_INTERVAL마다 한 번만 받아, 보이지 않는
        // 애니메이션(시스템 모니터의 그래프 등)이 계속 그려지며 CPU를 쓰지 않게 한다
        let elapsed = self.start_time.elapsed();
        for window in self.space.elements() {
            // 소프트웨어 렌더러에서는 앞에 있지 않은 창(시스템 모니터의 그래프 등)이 애니메이션을
            // 30Hz로 그리게 한다. 뒤의 창이 60Hz로 그리면 그 합성만으로 CPU 한 코어의 절반을 썼다
            if self.backend.rendering.cpu_composited
                && !window.toplevel().is_some_and(|toplevel| {
                    Self::has_state(toplevel, xdg_toplevel::State::Activated)
                })
            {
                let last = window
                    .user_data()
                    .get_or_insert(|| BackgroundFrame(Cell::new(Duration::ZERO)));
                if elapsed.saturating_sub(last.0.get()) < BACKGROUND_FRAME {
                    continue;
                }
                last.0.set(elapsed);
            }
            window.send_frame(
                &output,
                elapsed,
                HIDDEN_FRAME_INTERVAL,
                surface_primary_scanout_output,
            );
        }
        for layer in layer_map_for_output(&output).layers() {
            layer.send_frame(
                &output,
                elapsed,
                HIDDEN_FRAME_INTERVAL,
                surface_primary_scanout_output,
            );
        }
        self.session_lock.send_frames(&output, elapsed);
        if let CursorImageStatus::Surface(cursor_surface) = &self.cursor_status {
            send_frames_surface_tree(
                cursor_surface,
                &output,
                elapsed,
                HIDDEN_FRAME_INTERVAL,
                surface_primary_scanout_output,
            );
        }
        if let Some(icon) = &self.dnd_icon {
            send_frames_surface_tree(
                &icon.surface,
                &output,
                elapsed,
                HIDDEN_FRAME_INTERVAL,
                surface_primary_scanout_output,
            );
        }

        // 새로 보낸 프레임이 없으면 플립 이벤트가 오지 않는다. 애니메이션이 돌거나 방금 바뀐 것이 있었으면
        // 한 프레임 뒤에 다시 그리고, 아니면 쉰다. 쉬는 동안에도 프레임 알림을 기다리는 표면이 있으면 알림을
        // 보낼 때 깨어난다
        if !queued {
            if self.is_animating() || idle_frames < IDLE_AFTER {
                self.schedule_redraw_after(crtc, interval);
            } else if let Some(wait) = self.frame_callback_wait(&output) {
                self.schedule_redraw_after(crtc, wait);
            }
        }
    }

    /// 프레임 알림을 기다리는 표면이 남았으면 다음 알림까지 기다릴 시간. 이번 프레임에 보인 표면은 늘 알림을
    /// 받으므로, 남는 것은 소프트웨어 렌더러에서 앞에 있지 않은 창(BACKGROUND_FRAME)과 가려진 표면
    /// (HIDDEN_FRAME_INTERVAL)이다
    fn frame_callback_wait(&self, output: &Output) -> Option<Duration> {
        let (mut visible, mut hidden) = (false, false);
        let mut waiting = |surface: &WlSurface, states: &SurfaceData| {
            let pending = !states
                .cached_state
                .get::<SurfaceAttributes>()
                .current()
                .frame_callbacks
                .is_empty();
            if !pending {
                return;
            }
            if surface_primary_scanout_output(surface, states).as_ref() == Some(output) {
                visible = true;
            } else {
                hidden = true;
            }
        };
        for window in self.space.elements() {
            window.with_surfaces(&mut waiting);
        }
        for layer in layer_map_for_output(output).layers() {
            layer.with_surfaces(&mut waiting);
        }
        if visible {
            Some(BACKGROUND_FRAME)
        } else if hidden {
            HIDDEN_FRAME_INTERVAL
        } else {
            None
        }
    }
}

impl Config {
    /// 출력 모드 크기(물리 픽셀)의 그라데이션 배경화면
    /// 화면의 배경화면. 돌린 화면(`transform`)은 보이는 방향의 위에서 아래로 그라데이션을 그린다
    fn wallpaper_buffer(&self, mode: WlMode, transform: Transform) -> MemoryRenderBuffer {
        let top = parse_hex_color(&self.wallpaper.top).unwrap_or(FALLBACK_TOP);
        let bottom = parse_hex_color(&self.wallpaper.bottom).unwrap_or(FALLBACK_BOTTOM);
        render::wallpaper(top, bottom, transform.transform_size(mode.size))
    }
}

/// D-Bus와 저장 파일에서 모드를 가리키는 값: (너비, 높이, mHz)
fn mode_key(mode: &DrmMode) -> (i32, i32, i32) {
    let mode = WlMode::from(*mode);
    (mode.size.w, mode.size.h, mode.refresh)
}

fn find_mode(modes: &[DrmMode], pin: ModePref) -> Option<DrmMode> {
    modes
        .iter()
        .find(|mode| mode_key(mode) == (pin.width, pin.height, pin.refresh))
        .copied()
}

/// 커넥터의 모드를 화면이 권하는 것부터, 그다음 큰 해상도와 높은 주사율 순으로 늘어놓는다.
/// 크기와 주사율이 같은 모드가 여럿이면 앞의 것만 둔다
fn sorted_modes(info: &connector::Info) -> Vec<DrmMode> {
    let mut modes = info.modes().to_vec();
    modes.sort_by_key(|mode| {
        let (width, height) = mode.size();
        (
            !mode.mode_type().contains(ModeTypeFlags::PREFERRED),
            Reverse(u32::from(width) * u32::from(height)),
            Reverse(mode_key(mode).2),
        )
    });
    let mut seen = Vec::new();
    modes.retain(|mode| {
        let key = mode_key(mode);
        let new = !seen.contains(&key);
        seen.push(key);
        new
    });
    modes
}

/// 고를 수 있는 배율: 1배와, 배율로 나눈 논리 화면이 너무 작아지지 않는 0.25 단위 배율.
/// 소수 배율을 모르는 앱은 올림한 정수 배율로 그리고 컴포지터가 줄여 그린다 (macOS의 HiDPI와 같다)
fn scales_for(width: i32, height: i32) -> Vec<f64> {
    let fits = |scale: f64| {
        f64::from(width) / scale >= MIN_LOGICAL_WIDTH - 1e-6
            && f64::from(height) / scale >= MIN_LOGICAL_HEIGHT - 1e-6
    };
    let mut scales = vec![1.0];
    scales.extend(
        (1..)
            .map(|step| 1.0 + f64::from(step) * SCALE_STEP)
            .take_while(|scale| *scale <= MAX_SCALE && fits(*scale)),
    );
    scales
}

/// 시스템 설정에 보일 배율: 많으면 양 끝(가장 큰 텍스트, 가장 넓은 공간) 사이를 고르게 나눠 다섯 개를
/// 고른다. 거리가 같으면 고르기 쉬운 0.5 단위(150%, 200%)를 고르고, `keep`(지금 배율, 기본 배율)은
/// 늘 넣는다
fn scale_choices(scales: &[f64], keep: &[f64]) -> Vec<f64> {
    if scales.len() <= SCALE_CHOICES {
        return scales.to_vec();
    }
    let (first, last) = (scales[0], scales[scales.len() - 1]);
    let half_step = |scale: f64| (scale * 2.0).fract() == 0.0;
    let nearest = |target: f64| {
        scales
            .iter()
            .copied()
            .min_by(|a, b| {
                (a - target)
                    .abs()
                    .total_cmp(&(b - target).abs())
                    .then(half_step(*b).cmp(&half_step(*a)))
            })
            .unwrap_or(target)
    };
    let mut picks: Vec<f64> = (0..SCALE_CHOICES)
        .map(|index| nearest(first + (last - first) * index as f64 / (SCALE_CHOICES - 1) as f64))
        .collect();
    picks.dedup();
    for &scale in keep {
        if !scales.contains(&scale) || picks.contains(&scale) {
            continue;
        }
        // 양 끝과 지킬 값은 두고, 가장 가까운 자리를 바꾼다
        if let Some(slot) = picks
            .iter_mut()
            .filter(|pick| **pick != first && **pick != last && !keep.contains(pick))
            .min_by(|a, b| (**a - scale).abs().total_cmp(&(**b - scale).abs()))
        {
            *slot = scale;
        }
        picks.sort_by(f64::total_cmp);
    }
    picks
}

/// `scales` 가운데 `scale`에 가장 가까운 배율 (같으면 작은 쪽)
fn nearest_scale(scales: &[f64], scale: f64) -> f64 {
    scales
        .iter()
        .copied()
        .min_by(|a, b| (a - scale).abs().total_cmp(&(b - scale).abs()))
        .unwrap_or(1.0)
}

/// 이 카드 노드(`/dev/dri/cardN`)에 커넥터가 있는지. 커널은 sysfs의 `cardN/cardN-<커넥터>`로 알린다. 장치를 열지 않고 본다
/// 모니터를 시계 방향으로 `degrees`만큼 돌렸을 때 출력의 회전. Wayland의 출력 회전은 화면 내용을 반시계 방향으로
/// 돌리는 각도라 같은 숫자다: 시계 방향으로 90° 세운 모니터는 패널의 왼쪽 끝이 위가 되므로, 내용을 반시계 방향으로
/// 90° 돌려 그 끝에 내용의 위를 둔다. 없는 각도는 표준
fn rotation_transform(degrees: u32) -> Transform {
    match degrees {
        90 => Transform::_90,
        180 => Transform::_180,
        270 => Transform::_270,
        _ => Transform::Normal,
    }
}

/// `rotation_transform`의 반대. 뒤집힌 회전(시스템 설정에서 고를 수 없다)은 뒤집기를 뺀 각도
fn transform_degrees(transform: Transform) -> u32 {
    match transform {
        Transform::_90 | Transform::Flipped90 => 90,
        Transform::_180 | Transform::Flipped180 => 180,
        Transform::_270 | Transform::Flipped270 => 270,
        Transform::Normal | Transform::Flipped => 0,
    }
}

/// 장치 노드의 이름 (/dev/dri/card2 → card2)
fn card_name(card: &Path) -> String {
    card.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 렌더러가 없는 USB 화면 장치인가 (USB_DISPLAY_DRIVERS)
fn is_usb_display(card: &Path) -> bool {
    is_usb_display_in(Path::new("/sys/class/drm"), card)
}

fn is_usb_display_in(class_drm: &Path, card: &Path) -> bool {
    let driver = std::fs::read_link(class_drm.join(card_name(card)).join("device/driver"));
    driver.is_ok_and(|driver| {
        driver
            .file_name()
            .is_some_and(|name| USB_DISPLAY_DRIVERS.iter().any(|usb| name == *usb))
    })
}

/// 출력 이름. 커넥터 이름(DP-1)은 장치마다 따로 매기므로, 다른 장치의 출력이 이미 그 이름을 쓰면 장치 이름을
/// 붙인다(DP-1-card2). 설정(화면 배치, 배율, 미러)이 출력 이름으로 기억하므로 이름이 겹치면 안 된다
fn unique_output_name(name: String, card: &str, taken: impl IntoIterator<Item = String>) -> String {
    let taken: Vec<String> = taken.into_iter().collect();
    if taken.contains(&name) {
        format!("{name}-{card}")
    } else {
        name
    }
}

fn has_connectors(card: &Path) -> bool {
    has_connectors_in(Path::new("/sys/class/drm"), card)
}

fn has_connectors_in(class_drm: &Path, card: &Path) -> bool {
    let Some(name) = card.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let prefix = format!("{name}-");
    std::fs::read_dir(class_drm.join(name)).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
    })
}

/// 화면의 실제 크기(mm)로 고른 기본 배율. 논리 밀도가 BUILTIN_PPI나 EXTERNAL_PPI에 가깝게 한다.
/// 크기를 모르거나(0) 믿기 어려우면(프로젝터의 센티미터 값, 가로세로 비가 픽셀과 다름) 1배
fn recommended_scale(pixels: Size<i32, Physical>, millimeters: (i32, i32), builtin: bool) -> f64 {
    let (width_mm, height_mm) = millimeters;
    if width_mm < 100 || height_mm < 60 || pixels.w <= 0 || pixels.h <= 0 {
        return 1.0;
    }
    let pixel_ratio = f64::from(pixels.w) / f64::from(pixels.h);
    let size_ratio = f64::from(width_mm) / f64::from(height_mm);
    if (pixel_ratio / size_ratio - 1.0).abs() > 0.15 {
        return 1.0;
    }
    let ppi = f64::from(pixels.w) * 25.4 / f64::from(width_mm);
    let target = if builtin { BUILTIN_PPI } else { EXTERNAL_PPI };
    nearest_scale(&scales_for(pixels.w, pixels.h), ppi / target)
}

/// 출력이 Space에서 차지하는 논리 크기 (모드를 돌리고 배율로 나눈다)
fn logical_size(output: &Output) -> Size<i32, Logical> {
    let Some(mode) = output.current_mode() else {
        return Size::from((0, 0));
    };
    output
        .current_transform()
        .transform_size(mode.size)
        .to_f64()
        .to_logical(output.current_scale().fractional_scale())
        .to_i32_round()
}

fn output_scale(scale: f64) -> OutputScale {
    if scale.fract() == 0.0 {
        OutputScale::Integer(scale as i32)
    } else {
        OutputScale::Fractional(scale)
    }
}

/// 커넥터의 EDID
fn edid_blob(device: &impl ControlDevice, connector: connector::Handle) -> Option<Vec<u8>> {
    let properties = device.get_properties(connector).ok()?;
    let (handles, values) = properties.as_props_and_values();
    handles.iter().zip(values).find_map(|(handle, value)| {
        let info = device.get_property(*handle).ok()?;
        (info.name().to_bytes() == b"EDID")
            .then(|| device.get_property_blob(*value).ok())
            .flatten()
    })
}

/// EDID에서 제조사 코드(예: RHT)와 모니터 이름(예: QEMU Monitor)을 읽는다
fn parse_edid(edid: &[u8]) -> (String, String) {
    if edid.len() < 128 || edid[..8] != [0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0] {
        return Default::default();
    }
    let id = u16::from_be_bytes([edid[8], edid[9]]);
    let letters: Option<String> = [10, 5, 0]
        .iter()
        .map(|shift| {
            let code = ((id >> shift) & 0x1f) as u8;
            (1..=26)
                .contains(&code)
                .then(|| char::from(b'A' + code - 1))
        })
        .collect();
    // 설명자 4개 가운데 모니터 이름(0xfc) 설명자
    let name = (0..4)
        .map(|index| &edid[54 + index * 18..72 + index * 18])
        .find(|descriptor| descriptor[..3] == [0, 0, 0] && descriptor[3] == 0xfc)
        .map(|descriptor| {
            String::from_utf8_lossy(&descriptor[5..])
                .trim_end_matches(['\n', ' ', '\0'])
                .to_owned()
        })
        .unwrap_or_default();
    (letters.unwrap_or_default(), name)
}

/// 장치가 지원하는 설정만 쓴다 (절대 좌표 장치에는 가속이 없다). 탭을 아는 장치는 트랙패드다. 트랙패드는
/// 트랙패드의 이동 속도와 클릭 설정을 쓰고, 마우스의 보조 클릭(왼손잡이)은 쓰지 않는다(macOS와 같다).
/// 자연스러운 스크롤은 함께 쓴다
fn apply_pointer(device: &mut InputDevice, prefs: PointerPrefs, touchpad: TouchpadPrefs) {
    let is_touchpad = device.config_tap_finger_count() > 0;
    if device.config_accel_is_available() {
        let speed = if is_touchpad {
            touchpad.speed
        } else {
            prefs.speed
        };
        let _ = device.config_accel_set_speed(speed.clamp(-1.0, 1.0));
    }
    if device.config_scroll_has_natural_scroll() {
        let _ = device.config_scroll_set_natural_scroll_enabled(prefs.natural_scroll);
    }
    let left_handed = prefs.left_handed && !is_touchpad;
    if device.config_left_handed_is_available() {
        let _ = device.config_left_handed_set(left_handed);
    }
    if is_touchpad {
        apply_touchpad(device, touchpad);
    }
}

/// 탭하여 클릭하기와 보조 클릭. 탭은 한 손가락이 클릭, 두 손가락이 보조 클릭, 세 손가락이 가운데
/// 클릭이다. 누르는 트랙패드(clickpad)는 보조 클릭 방식에 따라 두 손가락으로 누르거나 오른쪽 아래
/// 모서리를 누르면 보조 클릭이다. libinput은 누르는 트랙패드에서 탭을 기본으로 끈다
fn apply_touchpad(device: &mut InputDevice, prefs: TouchpadPrefs) {
    let _ = device.config_tap_set_enabled(prefs.tap_to_click);
    let _ = device.config_tap_set_button_map(TapButtonMap::LeftRightMiddle);
    let method = match prefs.secondary_click {
        SecondaryClick::TwoFingers => ClickMethod::Clickfinger,
        SecondaryClick::BottomRight => ClickMethod::ButtonAreas,
    };
    if device.config_click_methods().contains(&method) {
        let _ = device.config_click_set_method(method);
    }
}

/// 시스템 설정에 보일 장치 정보. 연결 방식은 udev의 ID_BUS다 (usb, bluetooth 등)
fn device_info(device: &InputDevice) -> PointerDevice {
    // 안전: udev 장치는 libinput 장치(device)가 사는 동안 쓴다
    let bus = unsafe { device.udev_device() }
        .and_then(|udev| {
            udev.property_value("ID_BUS")
                .map(|bus| bus.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    PointerDevice {
        name: device.name().to_owned(),
        vendor: device.id_vendor(),
        product: device.id_product(),
        bus,
        touchpad: device.config_tap_finger_count() > 0,
    }
}

impl BuntState {
    /// 화면이 바뀌었다(앱의 커밋, 입력, 셸과 에이전트의 요청, 창과 막대의 변화). 화면마다 다음 프레임을 그린다.
    /// 프레임을 낸 화면은 플립 뒤(frame_finish)에 이어 그리고, 쉬던 화면은 한 프레임 간격을 띄워 그린다.
    /// 컴포지터가 직접 그리는 것(선택 사각형, 효과)이 바뀌어도 부른다
    pub fn queue_redraw_all(&mut self) {
        let crtcs: Vec<_> = self.backend.outputs.keys().copied().collect();
        for crtc in crtcs {
            self.queue_redraw(crtc);
        }
    }

    fn queue_redraw(&mut self, crtc: CrtcId) {
        let cpu_composited = self.backend.rendering.cpu_composited;
        let Some(surface) = self.backend.outputs.get_mut(&crtc) else {
            return;
        };
        surface.idle_frames = 0;
        if surface.frame_pending {
            return;
        }
        // 바로 앞에 그려 본 때부터 한 프레임 간격을 띄운다. 그리는 것 없이 프레임 알림만 바라는 앱이 빈
        // 프레임을 쉬지 않고 그리게 하지 않는다
        let delay = surface.tried_at.map_or(Duration::ZERO, |at| {
            surface
                .frame_interval(cpu_composited)
                .saturating_sub(at.elapsed())
        });
        self.schedule_redraw_after(crtc, delay);
    }

    /// 컴포지터가 그리는 애니메이션(막대 미끄러짐, 최소화 효과)이 도는 중이거나, 화면 기록이 건너뛴 프레임을
    /// 읽으려고 다음 프레임을 그려야 한다. 그동안은 프레임마다 그린다
    pub fn is_animating(&self) -> bool {
        self.bars_sliding()
            || self.minimize_effects.is_running()
            || self
                .recording
                .as_ref()
                .is_some_and(crate::recording::Recording::wants_frame)
    }
}

/// 화면을 그릴지 정한 결과
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    Draw,
    /// 셸의 첫 화면을 기다린다. 커밋이 오면 그때 다시 정하고, 이만큼 지나면 그냥 그린다
    Until(Duration),
    /// 로그인 화면이 끝나는 중이다. 다음 세션이 그릴 때까지 마지막 화면을 둔다
    Stay,
}

/// 세션이 시작될 때 설정의 배경화면이 잠깐 보이지 않게 셸의 첫 화면을 기다린다. 로그인 화면(`exit_with_shell`)은
/// 창이 사라지면 곧 끝나므로, 그 사이에 빈 배경화면을 내지 않는다
fn hold_for(
    deadline: Option<Instant>,
    now: Instant,
    has_content: bool,
    exit_with_shell: bool,
) -> Hold {
    if has_content {
        return Hold::Draw;
    }
    match deadline {
        Some(deadline) if now < deadline => Hold::Until(deadline - now),
        Some(_) => Hold::Draw,
        None if exit_with_shell => Hold::Stay,
        None => Hold::Draw,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_frame_waits_for_the_shell_until_the_deadline() {
        let now = Instant::now();
        let later = now + Duration::from_secs(2);
        assert_eq!(
            hold_for(Some(later), now, false, false),
            Hold::Until(Duration::from_secs(2))
        );
        assert_eq!(hold_for(Some(later), now, true, false), Hold::Draw);
        assert_eq!(hold_for(Some(now), later, false, false), Hold::Draw);
    }

    #[test]
    fn the_login_screen_keeps_its_last_frame_when_its_window_goes_away() {
        let now = Instant::now();
        assert_eq!(hold_for(None, now, false, true), Hold::Stay);
        assert_eq!(hold_for(None, now, true, true), Hold::Draw);
        // 사용자 세션은 창이 다 닫혀도 배경화면을 그린다
        assert_eq!(hold_for(None, now, false, false), Hold::Draw);
    }

    #[test]
    fn edid_names() {
        let mut edid = vec![0u8; 128];
        edid[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
        // RHT: R=18, H=8, T=20
        edid[8..10].copy_from_slice(&((18u16 << 10) | (8 << 5) | 20).to_be_bytes());
        edid[72..77].copy_from_slice(&[0, 0, 0, 0xfc, 0]);
        edid[77..90].copy_from_slice(b"QEMU Monitor\n");
        assert_eq!(
            parse_edid(&edid),
            ("RHT".to_owned(), "QEMU Monitor".to_owned())
        );
        assert_eq!(parse_edid(&edid[..64]), Default::default());
    }

    #[test]
    fn scales_keep_a_usable_logical_size() {
        assert_eq!(scales_for(1280, 800), vec![1.0, 1.25]);
        assert_eq!(scales_for(1366, 768), vec![1.0]);
        assert_eq!(scales_for(1920, 1080), vec![1.0, 1.25, 1.5]);
        assert_eq!(
            scales_for(2560, 1600),
            vec![1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5]
        );
    }

    #[test]
    fn five_choices_keep_the_ends_and_the_current_scale() {
        let laptop = scales_for(2560, 1600);
        assert_eq!(scale_choices(&laptop, &[]), vec![1.0, 1.5, 1.75, 2.0, 2.5]);
        assert_eq!(
            scale_choices(&laptop, &[2.25, 1.75]),
            vec![1.0, 1.5, 1.75, 2.25, 2.5]
        );
        // 4K: 1920×1080처럼 보이는 200%와 2560×1440처럼 보이는 150%가 들어간다
        let monitor = scales_for(3840, 2160);
        assert_eq!(
            scale_choices(&monitor, &[1.0]),
            vec![1.0, 1.5, 2.0, 2.75, 3.25]
        );
        assert_eq!(
            scale_choices(&monitor, &[1.75, 1.0]),
            vec![1.0, 1.75, 2.0, 2.75, 3.25]
        );
        assert_eq!(scale_choices(&[1.0, 1.25], &[1.0]), vec![1.0, 1.25]);
    }

    #[test]
    fn only_a_card_with_connectors_can_show_anything() {
        let sys = std::env::temp_dir().join(format!("bunt-comp-drm-{}", std::process::id()));
        // 화면 드라이버는 커넥터가 있고, 그리기만 하는 GPU(panthor)는 카드 폴더에 다른 것만 있다
        std::fs::create_dir_all(sys.join("card2/card2-DSI-1")).unwrap();
        std::fs::create_dir_all(sys.join("card1/device")).unwrap();
        assert!(has_connectors_in(&sys, Path::new("/dev/dri/card2")));
        assert!(!has_connectors_in(&sys, Path::new("/dev/dri/card1")));
        // 이름이 앞부분만 같은 다른 카드의 폴더에 속지 않고, 없는 카드도 없는 것으로 본다
        std::fs::create_dir_all(sys.join("card1/card10-DSI-1")).unwrap();
        assert!(!has_connectors_in(&sys, Path::new("/dev/dri/card1")));
        assert!(!has_connectors_in(&sys, Path::new("/dev/dri/card9")));
        std::fs::remove_dir_all(&sys).unwrap();
    }

    #[test]
    fn a_usb_display_is_never_the_main_card() {
        let sys = std::env::temp_dir().join(format!("bunt-comp-usb-drm-{}", std::process::id()));
        let drivers = sys.join("bus");
        for driver in ["mediatek-drm", "evdi", "udl", "gud", "evdi-like"] {
            std::fs::create_dir_all(drivers.join(driver)).unwrap();
        }
        // sysfs처럼 카드의 device/driver가 드라이버 폴더를 가리킨다
        let card = |name: &str, driver: &str| {
            std::fs::create_dir_all(sys.join(name).join("device")).unwrap();
            std::os::unix::fs::symlink(drivers.join(driver), sys.join(name).join("device/driver"))
                .unwrap();
        };
        card("card1", "mediatek-drm");
        card("card2", "evdi");
        card("card3", "udl");
        card("card4", "gud");
        card("card5", "evdi-like");
        assert!(!is_usb_display_in(&sys, Path::new("/dev/dri/card1")));
        assert!(is_usb_display_in(&sys, Path::new("/dev/dri/card2")));
        assert!(is_usb_display_in(&sys, Path::new("/dev/dri/card3")));
        assert!(is_usb_display_in(&sys, Path::new("/dev/dri/card4")));
        // 이름이 앞부분만 같은 드라이버와, 드라이버를 모르는 카드(없는 카드)는 USB 화면 장치가 아니다
        assert!(!is_usb_display_in(&sys, Path::new("/dev/dri/card5")));
        assert!(!is_usb_display_in(&sys, Path::new("/dev/dri/card9")));
        std::fs::remove_dir_all(&sys).unwrap();
    }

    #[test]
    fn rotations_map_to_output_transforms_and_back() {
        for degrees in ROTATIONS {
            assert_eq!(transform_degrees(rotation_transform(degrees)), degrees);
        }
        // 시계 방향으로 90° 세운 모니터: 내용의 위가 패널의 왼쪽 끝으로 간다(반시계 방향 90°)
        assert_eq!(rotation_transform(90), Transform::_90);
        assert_eq!(rotation_transform(270), Transform::_270);
        // 고를 수 없는 각도는 표준
        assert_eq!(rotation_transform(45), Transform::Normal);
        assert_eq!(rotation_transform(360), Transform::Normal);
        // 세운 화면은 논리 크기의 가로세로가 바뀐다 (배치 판과 배경화면이 이 크기를 쓴다)
        let size: Size<i32, Physical> = (1920, 1080).into();
        assert_eq!(
            rotation_transform(90).transform_size(size),
            (1080, 1920).into()
        );
        assert_eq!(rotation_transform(180).transform_size(size), size);
        assert_eq!(transform_degrees(Transform::Flipped270), 270);
    }

    #[test]
    fn output_names_stay_unique_across_cards() {
        let taken = || ["DSI-1".to_owned(), "DP-1".to_owned()];
        // 겹치지 않으면 커넥터 이름 그대로 (설정에 저장된 이름이 바뀌지 않는다)
        assert_eq!(
            unique_output_name("DVI-I-1".into(), "card2", taken()),
            "DVI-I-1"
        );
        assert_eq!(unique_output_name("DP-2".into(), "card2", taken()), "DP-2");
        // 다른 장치에 같은 이름이 있으면 장치 이름을 붙인다
        assert_eq!(
            unique_output_name("DP-1".into(), "card2", taken()),
            "DP-1-card2"
        );
        assert_eq!(
            unique_output_name("DP-1".into(), "card2", Vec::new()),
            "DP-1"
        );
        assert_eq!(card_name(Path::new("/dev/dri/card2")), "card2");
    }

    #[test]
    fn crtcs_of_different_cards_are_different_outputs() {
        let handle =
            |raw: u32| -> crtc::Handle { smithay::reexports::drm::control::from_u32(raw).unwrap() };
        let main = CrtcId {
            card: 0xe201,
            handle: handle(80),
        };
        // DisplayLink의 EVDI도 CRTC 번호를 1부터 매기므로 주 장치의 번호와 겹칠 수 있다
        let usb = CrtcId {
            card: 0xe202,
            handle: handle(80),
        };
        assert_ne!(main, usb);
        assert_ne!(main.key(), usb.key());
        let mut outputs = HashMap::new();
        outputs.insert(main, "DSI-1");
        outputs.insert(usb, "DVI-I-1");
        assert_eq!(outputs.len(), 2);
        assert_eq!(outputs[&usb], "DVI-I-1");
        // 같은 장치의 다른 CRTC도 다르다
        let other = CrtcId {
            card: 0xe201,
            handle: handle(81),
        };
        assert_ne!(main.key(), other.key());
    }

    #[test]
    fn recommended_scale_follows_the_pixel_density() {
        // QEMU의 가상 화면 (약 100ppi)
        assert_eq!(
            recommended_scale((1280, 800).into(), (320, 200), false),
            1.0
        );
        // 13.3형 2560×1600 노트북 (227ppi) → 1440×900에 가깝게
        assert_eq!(
            recommended_scale((2560, 1600).into(), (286, 179), true),
            1.75
        );
        // 27형 4K 모니터 (163ppi) → 2560×1440
        assert_eq!(
            recommended_scale((3840, 2160).into(), (597, 336), false),
            1.5
        );
        // 크기를 모르거나 믿을 수 없는 화면
        assert_eq!(recommended_scale((2560, 1600).into(), (0, 0), true), 1.0);
        assert_eq!(recommended_scale((1920, 1080).into(), (16, 9), false), 1.0);
    }
}

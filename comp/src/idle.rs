// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 쓰지 않을 때 화면 끄기. 사람의 입력이 [`Prefs::idle_blank_secs`](crate::prefs::Prefs)초 동안 없으면 켜진 화면을
//! 모두 끄고, 입력이 오면 다시 켠다. 기본은 끄지 않음이다: 사용자가 시스템 설정의 배터리에서 고를 때만 끈다
//! (화면 자동 끄기는 기본으로 하지 않는 제품 결정). 끄고 켜는 길은 덮개가 화면을 끄는 길과 같다
//! (udev.rs의 `set_output_power`: CRTC를 끄고 그리지 않는다). 화면이 꺼진 뒤
//! [`Prefs::lock_after_blank_secs`](crate::prefs::Prefs)초(기본 바로)가 지나도록 꺼져 있으면 잠근다. 「잠그지
//! 않음」이면 잠들 때도 잠그지 않는다([`lock_delay`]).
//!
//! - 화면을 깨운 입력은 앱에 보내지 않는다. 꺼진 화면을 아무 데나 눌러 깨울 때 그 밑의 단추가 눌리면 안 된다.
//!   깨운 손가락의 나머지 이벤트(움직임, 뗌)도 끝까지 버린다. 키와 단추는 누름만 버리고 놓음은 보낸다. 버린 입력도
//!   사람이 한 일이므로 agent_guard에는 알린다 (udev.rs의 `idle_swallowed_human`)
//! - 앱이 idle-inhibit 프로토콜로 막고 있는 동안(영상 재생, 발표)은 끄지 않는다. 막은 창이 죽으면 푼 것으로 본다
//! - 시계는 사람의 입력(libinput)만 센다. 덮개 스위치와 잠자기에서 깨어난 것도 입력으로 센다
//! - 화면이 꺼진 동안 전원 키는 화면만 깨운다: 그동안 logind의 전원 키 처리(HandlePowerKey)를 막는다
//!   (logind.rs의 `block_power_key`). 막지 않으면 깨우려고 누른 키로 잠들었다
//! - 깨어 있기(제어 센터, 시스템 설정의 배터리)를 켜 두면 쓰지 않아도 화면을 끄거나 잠들지 않고, 전원 키는 잠들지
//!   않고 화면만 끈다(그동안 logind의 전원 키 처리를 늘 막는다). AI 에이전트나 내려받기가 화면을 끈 채 계속 돈다.
//!   화면 끄기·잠자기 시간은 그대로 두고 그동안 쓰지 않을 뿐이다. 다음 로그인에도 그대로다(prefs.stay_awake)
//! - logind가 전원 키의 짧은 누름으로 잠드는 기기(HandlePowerKey=suspend, TB375FC)에서는 세션 동안 전원 키를
//!   컴포지터가 가진다. [`POWER_MENU_HOLD`]만큼 누르고 있으면 셸이 전원 메뉴(시스템 종료, 다시 시작, 잠자기)를
//!   띄우고, 그보다 짧게 떼면 logind처럼 잠든다(깨어 있기면 화면만 끈다). 잠긴 화면에서는 메뉴 없이 0186처럼
//!   [`POWER_CLICK_MAX`] 안에 떼면 잠든다. 다른 동작을 고른 기기(PC의 기본은 poweroff)에서는 짧은 누름을
//!   logind에 그대로 둔다. 길게 잡아 끄는 것은 커널(패치 0186)이 그대로 한다
//! - 설정이 없거나 0초이면 끄지 않는다. 환경 변수 `BUNT_IDLE_BLANK_SECS`가 설정보다 앞선다 (시험용)
//! - 배터리로 쓰는 중이면 입력이 [`Prefs::idle_sleep_secs`](crate::prefs::Prefs)초 없을 때 logind에 잠자기를
//!   청한다. 이것도 기본은 하지 않음이다. 잠자기(s2idle)는 끄는 것이 아니다: 앱은 그대로 있고 전원 키로 바로 깬다.
//!   충전기나 컴퓨터에 꽂혀 있으면 잠들지 않는다(노트북처럼 쓴다). 앱이 막고 있어도 잠들지 않는다.
//!   환경 변수 `BUNT_IDLE_SLEEP_SECS`가 설정보다 앞선다 (시험용)
//!
//! 이 파일은 정하는 규칙과 상태만 가진다. 화면을 끄고 켜는 것은 udev.rs가 한다

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use smithay::{
    backend::input::TouchSlot,
    delegate_idle_inhibit,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    wayland::idle_inhibit::IdleInhibitHandler,
};

use crate::state::BuntState;

/// 시계를 보는 간격. 끄는 시각이 이 간격만큼 늦을 수 있다
pub const TICK: Duration = Duration::from_secs(1);

/// 깨운 뒤 전원 키를 logind에 돌려주기까지 기다리는 시간. 깨운 누름을 logind가 늦게 읽어도 잠들지 않게 한다
pub const POWER_KEY_GRACE: Duration = Duration::from_millis(1500);

/// 전원 키의 evdev 코드 (KEY_POWER)
pub const KEY_POWER: u32 = 116;
/// 전원 키를 이만큼 누르고 있으면 전원 메뉴(시스템 종료, 다시 시작, 잠자기)를 띄운다. 휴대폰과 같다
pub const POWER_MENU_HOLD: Duration = Duration::from_millis(800);
/// 이보다 오래 누르다 뗀 것은 짧은 누름이 아니다: 커널의 강제 종료(10초)를 하려다 그만둔 것이다. 패치 0186이
/// 클릭으로 알리지 않는 길이(MTK_PMIC_CLICK_MAX_MS)와 같다
pub const POWER_CLICK_MAX: Duration = Duration::from_secs(2);
/// 잠자기에서 깬 뒤 이만큼은 전원 키 누름을 깨우는 누름으로만 본다. 전원 키가 누를 때와 뗄 때 바로 알리면
/// ([`PressReport`]) 깨운 누름이 깬 뒤에 온다: 화면 끄기·잠자기로 세면 바로 다시 잠든다. logind의 깸
/// 알림(PrepareForSleep)과 키 중 무엇이 먼저 올지는 정해져 있지 않다
pub const WAKE_PRESS_GRACE: Duration = Duration::from_millis(2000);

/// 전원 키 드라이버가 누름과 뗌을 바로 알리게 하는 sysfs 속성 (패치 0257의 mtk-pmic-keys). 기본값은 click이다:
/// 뗄 때 짧은 누름만 알리고, 깨운 누름과 2초 넘게 누른 것은 알리지 않는다(패치 0186)
const POWER_KEY_REPORT: &str = "power_key_report";

/// 전원 메뉴를 쓰려고 컴포지터가 전원 키를 가진 동안 키가 누름과 뗌을 바로 알리게 해 둔 것(power_key_report를
/// press로). 놓으면(drop) click으로 되돌린다: 컴포지터가 키를 갖지 않을 때 press면 logind가 누를 때 바로 잠들고,
/// 깨운 누름에 다시 잠들 수 있다(0186이 click으로 막던 것). 컴포지터가 죽으면 되돌리지 못하지만, 다음 컴포지터가
/// 키를 가질 때 다시 맞춘다. 속성은 기기 BSP의 udev 규칙이 input 그룹에 연다
#[derive(Debug)]
pub struct PressReport(Vec<PathBuf>);

impl PressReport {
    /// 전원 키 드라이버마다 press로 둔다. 쓰지 못하면(로그인 화면의 _greetd는 input 그룹이 아니다) click 그대로다:
    /// 짧은 누름은 그대로 되고 길게 누르기(전원 메뉴)만 알 수 없다
    pub fn press() -> Self {
        Self::press_in(Path::new("/sys/class/input"))
    }

    fn press_in(root: &Path) -> Self {
        let mut set = Vec::new();
        for file in power_key_report_files(root) {
            match std::fs::write(&file, "press") {
                Ok(()) => set.push(file),
                Err(err) => {
                    tracing::info!(
                        "the power key reports only clicks ({}: {err})",
                        file.display()
                    );
                }
            }
        }
        if !set.is_empty() {
            tracing::info!("the power key reports presses while the compositor holds it");
        }
        Self(set)
    }
}

impl Drop for PressReport {
    fn drop(&mut self) {
        for file in &self.0 {
            if let Err(err) = std::fs::write(file, "click") {
                tracing::warn!(
                    "cannot give the power key back its clicks ({}): {err}",
                    file.display()
                );
            }
        }
    }
}

/// `root`(/sys/class/input)의 입력 장치마다 그 드라이버 장치에 있는 power_key_report
fn power_key_report_files(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("input"))
        .map(|entry| entry.path().join("device").join(POWER_KEY_REPORT))
        .filter(|file| file.is_file())
        .collect();
    files.sort();
    files
}

/// 이 전원 키 누름이 기기를 깨운 누름인가: 잠드는 중이거나 깬 지 [`WAKE_PRESS_GRACE`]가 지나지 않았다
pub fn wake_press(sleeping: bool, resumed_at: Option<Instant>, now: Instant) -> bool {
    sleeping || resumed_at.is_some_and(|at| now.saturating_duration_since(at) < WAKE_PRESS_GRACE)
}

/// 뗀 전원 키가 짧은 누름(잠자기나 화면 끄기)인가. 메뉴를 띄웠거나 너무 오래 눌렀으면 아니다
pub fn short_press(held: Duration, menu_shown: bool) -> bool {
    !menu_shown && held <= POWER_CLICK_MAX
}

/// 화면이 꺼진 뒤 언제 잠그나
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockDelay {
    /// 끄자마자 잠근다
    Now,
    /// 이만큼 꺼져 있으면 잠근다. 그 전에 켜면 잠그지 않는다
    After(Duration),
    /// 잠그지 않는다. 잠들 때도 잠그지 않는다
    Never,
}

/// 설정(초)을 읽는다. 없거나 0이면 바로, u32::MAX면 잠그지 않는다
pub fn lock_delay(setting: Option<u32>) -> LockDelay {
    match setting.unwrap_or(0) {
        0 => LockDelay::Now,
        u32::MAX => LockDelay::Never,
        secs => LockDelay::After(Duration::from_secs(u64::from(secs))),
    }
}

/// 시험용 환경 변수
pub const ENV: &str = "BUNT_IDLE_BLANK_SECS";

/// 잠자기 시간의 시험용 환경 변수
pub const SLEEP_ENV: &str = "BUNT_IDLE_SLEEP_SECS";

/// 잠들기까지 기다리는 시간. 잠들지 않으면 None. 환경 변수, 설정 순으로 보고 둘 다 없으면 잠들지 않는다
pub fn sleep_timeout(setting: Option<u32>, env: Option<&str>) -> Option<Duration> {
    seconds(setting, env)
}

/// 환경 변수(시험용), 설정 순으로 본 시간. 둘 다 없거나 0이면 None
fn seconds(setting: Option<u32>, env: Option<&str>) -> Option<Duration> {
    let secs = env
        .and_then(|value| value.trim().parse::<u32>().ok())
        .or(setting)
        .unwrap_or(0);
    (secs > 0).then(|| Duration::from_secs(u64::from(secs)))
}

/// 지금 잠자기를 청할까. 한 번의 유휴에 한 번만 청한다(`requested`)
pub fn should_sleep(
    last_input: Instant,
    now: Instant,
    timeout: Option<Duration>,
    on_battery: bool,
    inhibited: bool,
    requested: bool,
) -> bool {
    let Some(timeout) = timeout else {
        return false;
    };
    on_battery && !inhibited && !requested && now.saturating_duration_since(last_input) >= timeout
}

/// 기기를 움직이는 배터리인가. 무선 마우스나 키보드의 배터리(scope가 Device)는 아니다
fn system_battery(path: &std::path::Path) -> bool {
    let read = |name| std::fs::read_to_string(path.join(name)).unwrap_or_default();
    read("type").trim() == "Battery" && read("scope").trim() != "Device"
}

/// 충전기나 컴퓨터(USB, 어댑터)에서 전원을 받는 중이 아니다. 전원 장치를 읽지 못하면 꽂힌 것으로 본다: 모를 때는
/// 재우지 않는 쪽이 안전하다
pub fn on_battery() -> bool {
    on_battery_in(std::path::Path::new("/sys/class/power_supply"))
}

fn on_battery_in(root: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(root) else {
        return false;
    };
    let mut battery = false;
    for entry in entries.flatten() {
        let path = entry.path();
        if system_battery(&path) {
            battery = true;
            continue;
        }
        let kind = std::fs::read_to_string(path.join("type")).unwrap_or_default();
        match kind.trim() {
            "USB" | "Mains" => {
                let online = std::fs::read_to_string(path.join("online")).unwrap_or_default();
                if online.trim() == "1" {
                    return false;
                }
            }
            _ => {}
        }
    }
    battery
}

/// 화면을 끄기까지 기다리는 시간. 끄지 않으면 None. 환경 변수, 설정 순으로 보고 둘 다 없으면 끄지 않는다
pub fn timeout(setting: Option<u32>, env: Option<&str>) -> Option<Duration> {
    seconds(setting, env)
}

/// 지금 할 일
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// 아직 끄지 않는다
    Wait,
    /// 켜진 화면을 모두 끈다
    Blank,
    /// 앱이 막고 있다: 시계를 다시 시작한다
    Restart,
}

/// 시계를 한 번 볼 때 정한다
pub fn step(
    last_input: Instant,
    now: Instant,
    timeout: Option<Duration>,
    inhibited: bool,
    blanked: bool,
) -> Step {
    let Some(timeout) = timeout else {
        return Step::Wait;
    };
    if blanked {
        return Step::Wait;
    }
    if inhibited {
        return Step::Restart;
    }
    if now.saturating_duration_since(last_input) >= timeout {
        Step::Blank
    } else {
        Step::Wait
    }
}

/// 유휴 상태 (BuntState::idle)
#[derive(Debug)]
pub struct Idle {
    /// 마지막 사람의 입력
    pub last_input: Instant,
    /// 화면을 유휴로 꺼 두었다
    pub blanked: bool,
    /// 화면을 깨운 손가락. 이 손가락의 이벤트는 앱에 보내지 않는다
    pub swallowed: HashSet<TouchSlot>,
    /// idle-inhibit으로 끄지 말라는 창
    inhibitors: Vec<WlSurface>,
    /// 이번 유휴에 잠자기를 청했다. 입력이 오면 지운다
    pub sleep_requested: bool,
    /// 전원 키를 logind에 돌려줄 타이머
    pub power_key_timer: Option<smithay::reexports::calloop::RegistrationToken>,
    /// logind의 전원 키 처리를 막는 잠금. 닫으면 풀린다
    pub power_key: Option<std::os::fd::OwnedFd>,
    /// 깨어 있기: 쓰지 않아도 화면을 끄거나 잠들지 않고, 전원 키는 화면만 끈다
    pub stay_awake: bool,
    /// 화면이 꺼진 뒤 잠글 타이머
    pub lock_timer: Option<smithay::reexports::calloop::RegistrationToken>,
    /// 시작한 뒤 전원 키를 한 번 맞췄다 (지난 로그인의 깨어 있기, 전원 메뉴)
    pub power_key_synced: bool,
    /// logind가 전원 키의 짧은 누름으로 잠든다(HandlePowerKey=suspend): 컴포지터가 전원 키를 늘 가지고 길게
    /// 누르면 전원 메뉴를 띄운다
    pub power_menu: bool,
    /// 전원 키를 길게 누르는지 재는 타이머 (POWER_MENU_HOLD)
    pub power_hold_timer: Option<smithay::reexports::calloop::RegistrationToken>,
    /// 켜진 화면에서 전원 키를 누른 때: 짧게 떼면 잠자기나 화면 끄기다
    pub power_pressed_at: Option<Instant>,
    /// 이번 누름으로 전원 메뉴를 띄웠다: 떼어도 아무것도 하지 않는다
    pub power_menu_shown: bool,
    /// logind가 잠들려 한다(PrepareForSleep(true))부터 깰 때까지
    pub sleeping: bool,
    /// 마지막으로 잠자기에서 깬 때
    pub resumed_at: Option<Instant>,
    /// 전원 키가 누름과 뗌을 바로 알리게 해 두었다 (전원 메뉴를 쓰고 키를 가진 동안)
    pub press_report: Option<PressReport>,
}

impl Idle {
    /// 지난 로그인의 깨어 있기를 그대로 두고 시작한다 (prefs.stay_awake)
    pub fn with_stay_awake(stay_awake: bool) -> Self {
        Self {
            stay_awake,
            ..Self::default()
        }
    }

    /// 지금 logind의 전원 키 처리를 막아야 하는가: 전원 메뉴를 쓰거나, 화면이 꺼져 있거나, 깨운 누름을 기다리거나,
    /// 깨어 있기
    pub fn wants_power_key(&self) -> bool {
        self.power_menu || self.stay_awake || self.blanked || self.power_key_timer.is_some()
    }
}

impl Default for Idle {
    fn default() -> Self {
        Self {
            last_input: Instant::now(),
            blanked: false,
            swallowed: HashSet::new(),
            inhibitors: Vec::new(),
            sleep_requested: false,
            power_key_timer: None,
            power_key: None,
            stay_awake: false,
            power_key_synced: false,
            lock_timer: None,
            power_menu: false,
            power_hold_timer: None,
            power_pressed_at: None,
            power_menu_shown: false,
            sleeping: false,
            resumed_at: None,
            press_report: None,
        }
    }
}

impl Idle {
    /// 살아 있는 창이 끄지 말라고 하는 중이다
    pub fn inhibited(&mut self) -> bool {
        self.inhibitors.retain(|surface| surface.is_alive());
        !self.inhibitors.is_empty()
    }
}

impl IdleInhibitHandler for BuntState {
    fn inhibit(&mut self, surface: WlSurface) {
        tracing::info!("idle blanking is inhibited by an app");
        self.idle.inhibitors.push(surface);
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.idle.inhibitors.retain(|known| *known != surface);
    }
}

delegate_idle_inhibit!(BuntState);

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, secs: u64) -> Instant {
        start + Duration::from_secs(secs)
    }

    #[test]
    fn nothing_turns_off_unless_asked() {
        assert_eq!(timeout(None, None), None);
        assert_eq!(timeout(Some(300), None), Some(Duration::from_secs(300)));
        assert_eq!(timeout(None, Some("15")), Some(Duration::from_secs(15)));
    }

    #[test]
    fn zero_turns_it_off() {
        assert_eq!(timeout(Some(0), None), None);
        assert_eq!(timeout(None, Some("0")), None);
    }

    #[test]
    fn the_environment_beats_the_setting() {
        assert_eq!(
            timeout(Some(300), Some("15")),
            Some(Duration::from_secs(15))
        );
        assert_eq!(
            timeout(Some(300), Some(" 20 ")),
            Some(Duration::from_secs(20))
        );
    }

    #[test]
    fn a_bad_environment_value_falls_back_to_the_setting() {
        assert_eq!(
            timeout(Some(300), Some("soon")),
            Some(Duration::from_secs(300))
        );
        assert_eq!(timeout(None, Some("")), None);
    }

    #[test]
    fn blanks_only_after_the_timeout() {
        let start = Instant::now();
        let limit = Some(Duration::from_secs(60));
        assert_eq!(step(start, at(start, 59), limit, false, false), Step::Wait);
        assert_eq!(step(start, at(start, 60), limit, false, false), Step::Blank);
        assert_eq!(
            step(start, at(start, 600), limit, false, false),
            Step::Blank
        );
    }

    #[test]
    fn an_inhibitor_restarts_the_clock() {
        let start = Instant::now();
        let limit = Some(Duration::from_secs(60));
        assert_eq!(
            step(start, at(start, 600), limit, true, false),
            Step::Restart
        );
    }

    #[test]
    fn nothing_happens_when_off_or_already_blank() {
        let start = Instant::now();
        assert_eq!(step(start, at(start, 600), None, false, false), Step::Wait);
        let limit = Some(Duration::from_secs(60));
        assert_eq!(step(start, at(start, 600), limit, false, true), Step::Wait);
        assert_eq!(step(start, at(start, 600), limit, true, true), Step::Wait);
    }

    #[test]
    fn sleep_is_off_unless_asked_and_zero_turns_it_off() {
        assert_eq!(sleep_timeout(None, None), None);
        assert_eq!(
            sleep_timeout(Some(600), None),
            Some(Duration::from_secs(600))
        );
        assert_eq!(sleep_timeout(Some(0), None), None);
        assert_eq!(
            sleep_timeout(Some(900), Some("30")),
            Some(Duration::from_secs(30))
        );
    }

    #[test]
    fn sleeps_only_on_battery_without_inhibitors_once() {
        let start = Instant::now();
        let limit = Some(Duration::from_secs(600));
        let late = at(start, 601);
        assert!(should_sleep(start, late, limit, true, false, false));
        assert!(!should_sleep(
            start,
            at(start, 599),
            limit,
            true,
            false,
            false
        ));
        assert!(
            !should_sleep(start, late, limit, false, false, false),
            "plugged in"
        );
        assert!(
            !should_sleep(start, late, limit, true, true, false),
            "an app inhibits"
        );
        assert!(
            !should_sleep(start, late, limit, true, false, true),
            "already asked"
        );
        assert!(
            !should_sleep(start, late, None, true, false, false),
            "turned off"
        );
    }

    fn supply(root: &std::path::Path, name: &str, kind: &str, online: Option<&str>) {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("type"), format!("{kind}\n")).unwrap();
        if let Some(online) = online {
            std::fs::write(dir.join("online"), format!("{online}\n")).unwrap();
        }
    }

    #[test]
    fn reads_the_power_supplies() {
        let root = std::env::temp_dir().join(format!("bunt-idle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        supply(&root, "mm8013", "Battery", None);
        supply(&root, "mt6375-charger", "USB", Some("0"));
        supply(&root, "upm6720-direct", "USB", Some("0"));
        assert!(on_battery_in(&root));
        supply(&root, "mt6375-charger", "USB", Some("1"));
        assert!(!on_battery_in(&root));
        let _ = std::fs::remove_dir_all(&root);
        assert!(!on_battery_in(&root), "unknown counts as plugged in");
        let empty = root.join("none");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(!on_battery_in(&empty), "no battery is not on battery");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_wireless_mouse_battery_is_not_the_devices() {
        let root = std::env::temp_dir().join(format!("bunt-idle-mouse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        supply(&root, "hidpp_battery_0", "Battery", None);
        std::fs::write(root.join("hidpp_battery_0/scope"), "Device\n").unwrap();
        assert!(!on_battery_in(&root));
        supply(&root, "BAT0", "Battery", None);
        std::fs::write(root.join("BAT0/scope"), "System\n").unwrap();
        assert!(on_battery_in(&root));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stay_awake_keeps_the_power_key_and_starts_from_the_saved_state() {
        let idle = Idle::default();
        assert!(!idle.stay_awake);
        assert!(!idle.wants_power_key());
        let idle = Idle::with_stay_awake(true);
        assert!(idle.stay_awake);
        assert!(idle.wants_power_key());
        let idle = Idle {
            blanked: true,
            ..Idle::default()
        };
        assert!(
            idle.wants_power_key(),
            "a blank screen wakes on the power key"
        );
    }

    #[test]
    fn locks_at_once_by_default_and_never_on_max() {
        assert_eq!(lock_delay(None), LockDelay::Now);
        assert_eq!(lock_delay(Some(0)), LockDelay::Now);
        assert_eq!(
            lock_delay(Some(300)),
            LockDelay::After(Duration::from_secs(300))
        );
        assert_eq!(lock_delay(Some(u32::MAX)), LockDelay::Never);
    }

    #[test]
    fn the_power_menu_keeps_the_power_key_for_the_session() {
        let idle = Idle {
            power_menu: true,
            ..Idle::default()
        };
        assert!(idle.wants_power_key());
    }

    #[test]
    fn the_power_key_reports_presses_only_while_held() {
        let root = std::env::temp_dir().join(format!("bunt-idle-power-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let keys = root.join("input3/device");
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::write(keys.join(POWER_KEY_REPORT), "click").unwrap();
        std::fs::create_dir_all(root.join("input4/device")).unwrap();
        std::fs::create_dir_all(root.join("event3")).unwrap();
        let read = || std::fs::read_to_string(keys.join(POWER_KEY_REPORT)).unwrap();
        let report = PressReport::press_in(&root);
        assert_eq!(report.0, [keys.join(POWER_KEY_REPORT)]);
        assert_eq!(read(), "press");
        drop(report);
        assert_eq!(read(), "click");
        let _ = std::fs::remove_dir_all(&root);
        assert!(PressReport::press_in(&root).0.is_empty(), "no such device");
    }

    #[test]
    fn a_press_right_after_waking_only_wakes() {
        let now = Instant::now();
        assert!(wake_press(true, None, now), "still going to sleep");
        assert!(wake_press(
            false,
            Some(now),
            now + Duration::from_millis(1999)
        ));
        assert!(!wake_press(false, Some(now), now + WAKE_PRESS_GRACE));
        assert!(!wake_press(false, None, now));
    }

    #[test]
    fn only_a_short_press_without_the_menu_sleeps() {
        assert!(short_press(Duration::from_millis(100), false));
        assert!(short_press(POWER_CLICK_MAX, false));
        assert!(
            !short_press(Duration::from_millis(900), true),
            "the menu is up"
        );
        assert!(
            !short_press(Duration::from_secs(5), false),
            "a power off given up on"
        );
    }

    #[test]
    fn a_clock_that_runs_backwards_does_not_blank() {
        let start = Instant::now();
        let later = at(start, 100);
        assert_eq!(
            step(later, start, Some(Duration::from_secs(60)), false, false),
            Step::Wait
        );
    }
}

// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 설치 모드의 화면 상태. 키, 시간, 컴퓨터의 모습(link.rs)만 받아 다음 화면과 할 일을 정한다. 디스크 일은
//! install-action(셸)이 하고 main.rs가 잇는다.
//!
//! 어디까지 됐는지는 화면이 기억하지 않는다. 켤 때와 다시 시도할 때마다 `install-action probe`가 디스크를 보고 정한다.
//!
//! - `new`: 아직 아무것도 바꾸지 않았다. 컴퓨터의 청과 전원 키 3초를 기다린다
//! - `receive`: 저장 공간을 나눴다. 이미지를 (이어) 받는다
//! - `finish`: 이미지를 다 받았다. 컴퓨터 없이 마저 한다. 끝난 단계는 셸이 건너뛴다

use std::path::PathBuf;
use std::time::Duration;

use crate::app::{Exit, HOLD_TO_ERASE, IDLE_POWEROFF, Input, Key, Outcome};
use crate::facts::clean;
use crate::link::{Request, Seen, State};

/// 받는 중에 이만큼 조용하면 끊긴 것으로 본다
const LOST: Duration = Duration::from_secs(5);
/// 확인 화면에서 이만큼 조용하면 컴퓨터가 떠난 것으로 보고 거둔다
const GONE: Duration = Duration::from_secs(10);
/// 다 된 뒤 컴퓨터가 그것을 읽을 틈
const FAREWELL: Duration = Duration::from_secs(3);

/// 화면에 보이는 단계. 차례대로다
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Split,
    Receive,
    Unpack,
    Firmware,
    Finish,
}

impl Step {
    pub const ALL: [Step; 5] = [
        Step::Split,
        Step::Receive,
        Step::Unpack,
        Step::Firmware,
        Step::Finish,
    ];

    /// 전체 막대에서 차지하는 몫(%). 걸리는 시간의 어림이다
    fn weight(self) -> f32 {
        match self {
            Step::Split => 2.0,
            Step::Receive => 54.0,
            Step::Unpack => 32.0,
            Step::Firmware => 2.0,
            Step::Finish => 10.0,
        }
    }

    /// 이 단계가 part(0~1)만큼 됐을 때 전체에서 된 몫(0~1)
    pub fn overall(self, part: f32) -> f32 {
        let before: f32 = Self::ALL
            .iter()
            .filter(|&&s| s < self)
            .map(|s| s.weight())
            .sum();
        (before + self.weight() * part.clamp(0.0, 1.0)) / 100.0
    }
}

/// install-action에 시키는 일
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Probe,
    Prepare,
    Unpack,
    Firmware,
    Finish,
    Android,
}

impl Act {
    pub fn word(self) -> &'static str {
        match self {
            Act::Probe => "probe",
            Act::Prepare => "prepare",
            Act::Unpack => "unpack",
            Act::Firmware => "firmware",
            Act::Finish => "finish",
            Act::Android => "android",
        }
    }

    fn step(self) -> Option<Step> {
        match self {
            Act::Prepare => Some(Step::Split),
            Act::Unpack => Some(Step::Unpack),
            Act::Firmware => Some(Step::Firmware),
            Act::Finish => Some(Step::Finish),
            Act::Probe | Act::Android => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    New,
    Receive,
    Finish,
}

/// `install-action probe`가 낸 사실(`열쇠=값`)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub model: String,
    pub board: String,
    pub disk: Option<PathBuf>,
    pub stage: Stage,
    /// 안드로이드가 쓰는 자리의 지금과 설치 뒤 크기, buntOS의 크기(바이트)
    pub android_now: u64,
    pub android_after: u64,
    pub root: u64,
    /// 안드로이드로 돌아갈 수 있나
    pub android: bool,
    /// receive와 finish일 때: 받는 이미지. receive면 그 파일과 받아 둔 크기도
    pub request: Option<Request>,
    pub image: Option<PathBuf>,
    pub offset: u64,
}

impl Facts {
    pub fn parse(text: &str) -> Result<Self, String> {
        let get = |k: &str| {
            text.lines()
                .filter_map(|l| l.split_once('='))
                .find(|(a, _)| *a == k)
                .map(|(_, v)| v.trim())
                .filter(|v| !v.is_empty())
        };
        let num = |k: &str| get(k).and_then(|v| v.parse().ok()).unwrap_or(0);
        let stage = match get("stage") {
            Some("new") => Stage::New,
            Some("receive") => Stage::Receive,
            Some("finish") => Stage::Finish,
            other => return Err(format!("probe: stage {other:?}")),
        };
        let request = match stage {
            Stage::New => None,
            // 거의 끝난 디스크에는 청의 기록이 이미 지워졌을 수 있다
            Stage::Finish if get("sha256").is_none() => None,
            _ => Some(Request::parse(
                get("version").unwrap_or(""),
                get("size").unwrap_or(""),
                get("sha256").unwrap_or(""),
            )?),
        };
        let image = get("image").map(PathBuf::from);
        if stage == Stage::Receive && image.is_none() {
            return Err("probe: no image path".into());
        }
        Ok(Self {
            model: clean(get("model").unwrap_or("buntOS"), 32),
            board: clean(get("board").unwrap_or(""), 64),
            disk: get("disk").map(PathBuf::from),
            stage,
            android_now: num("android_now"),
            android_after: num("android_after"),
            root: num("root"),
            android: get("android") == Some("1"),
            request,
            image,
            offset: num("offset"),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Wait,
    Confirm {
        held_since: Option<Duration>,
    },
    Working {
        step: Step,
    },
    Paused,
    Error {
        step: Option<Step>,
        detail: String,
        changed: bool,
    },
}

/// main.rs가 할 일. 차례대로 한다
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Run(Act),
    /// 컴퓨터에 보일 상태
    Tell(State, String),
    /// 이미지 받기를 연다(`facts`의 파일, 이미지, 크기로)
    Open,
    Exit(Exit),
}

pub struct Installer {
    pub facts: Facts,
    pub screen: Screen,
    /// 컴퓨터가 청한(또는 받고 있는) 이미지
    pub request: Option<Request>,
    /// 받은 크기. 메모리에 있는 조각도 든다
    pub received: u64,
    /// 셸이 하는 단계의 진행(0~1)
    pub part: f32,
    /// 돌고 있는 일
    running: Option<Act>,
    /// 다 됐다. 이때 다시 켠다
    leave_at: Option<Duration>,
    /// 디스크를 바꾼 적이 있다
    changed: bool,
    last_input: Duration,
}

impl Installer {
    pub fn new(now: Duration) -> (Self, Vec<Effect>) {
        let mut s = Self {
            facts: Facts {
                model: "buntOS".into(),
                ..Facts::default()
            },
            screen: Screen::Wait,
            request: None,
            received: 0,
            part: 0.0,
            running: None,
            leave_at: None,
            changed: false,
            last_input: now,
        };
        let e = s.run(Act::Probe);
        (s, vec![e])
    }

    fn run(&mut self, act: Act) -> Effect {
        self.running = Some(act);
        self.part = 0.0;
        if let Some(step) = act.step() {
            self.screen = Screen::Working { step };
        }
        Effect::Run(act)
    }

    /// 화면 막대의 전체 진행(0~1)
    pub fn overall(&self) -> f32 {
        match (&self.screen, &self.request) {
            (
                Screen::Paused
                | Screen::Working {
                    step: Step::Receive,
                },
                Some(r),
            ) => Step::Receive.overall(self.received as f32 / r.size as f32),
            (Screen::Working { step }, _) => step.overall(self.part),
            _ => 0.0,
        }
    }

    pub fn hold_progress(&self, now: Duration) -> f32 {
        match self.screen {
            Screen::Confirm {
                held_since: Some(t),
            } => {
                (now.saturating_sub(t).as_secs_f32() / HOLD_TO_ERASE.as_secs_f32()).clamp(0.0, 1.0)
            }
            _ => 0.0,
        }
    }

    pub fn animating(&self) -> bool {
        matches!(
            self.screen,
            Screen::Working { .. }
                | Screen::Confirm {
                    held_since: Some(_)
                }
        )
    }

    pub fn key(&mut self, input: Input, now: Duration) -> Vec<Effect> {
        let Input::Press(key) = input else {
            if let (Input::Release(Key::Power), Screen::Confirm { held_since }) =
                (input, &mut self.screen)
            {
                *held_since = None;
            }
            return vec![];
        };
        self.last_input = now;
        match (&mut self.screen, key) {
            (Screen::Confirm { held_since }, Key::Power) => {
                *held_since = Some(now);
                vec![]
            }
            (Screen::Confirm { .. }, _) => self.withdraw("cancelled"),
            // 살펴보기가 도는 동안은 다른 일을 겹치지 않는다
            _ if self.running.is_some() => vec![],
            (Screen::Wait | Screen::Paused, Key::Power) if self.facts.android => {
                vec![
                    Effect::Tell(State::Starting, String::new()),
                    self.run(Act::Android),
                ]
            }
            (Screen::Error { .. }, Key::Power) => {
                self.screen = Screen::Wait;
                vec![
                    Effect::Tell(State::Starting, String::new()),
                    self.run(Act::Probe),
                ]
            }
            (Screen::Error { .. }, _) if self.facts.android => vec![self.run(Act::Android)],
            _ => vec![],
        }
    }

    /// 확인 화면을 거둔다
    fn withdraw(&mut self, why: &str) -> Vec<Effect> {
        self.screen = Screen::Wait;
        self.request = None;
        vec![Effect::Tell(State::Ready, why.into())]
    }

    /// 시간이 흘렀거나 컴퓨터가 무엇을 했다
    pub fn tick(&mut self, seen: &Seen, now: Duration) -> Vec<Effect> {
        if let Some(t) = self.leave_at {
            return if now >= t {
                vec![Effect::Exit(Exit::Reboot)]
            } else {
                vec![]
            };
        }
        if let Some(why) = &seen.broken {
            return self.fail(Some(Step::Receive), why.clone());
        }
        // 컴퓨터 없이 마저 하는 단계라면 USB가 없어도 된다
        if let Some(why) = &seen.usb
            && matches!(self.screen, Screen::Wait | Screen::Paused)
        {
            return self.fail(None, why.clone());
        }
        if let Some(r) = &seen.asked {
            self.request = Some(r.clone());
            if self.facts.stage == Stage::New {
                self.last_input = now;
                self.screen = Screen::Confirm { held_since: None };
                return vec![];
            }
            return vec![self.run(Act::Prepare)];
        }
        let quiet = seen.quiet.unwrap_or(Duration::MAX);
        match self.screen {
            Screen::Confirm { .. } if seen.cancelled => self.withdraw("cancelled"),
            Screen::Confirm { .. } if quiet >= GONE => self.withdraw("computer left"),
            Screen::Confirm {
                held_since: Some(t),
            } if now.saturating_sub(t) >= HOLD_TO_ERASE => {
                vec![
                    Effect::Tell(State::Preparing, String::new()),
                    self.run(Act::Prepare),
                ]
            }
            Screen::Working {
                step: Step::Receive,
            }
            | Screen::Paused => {
                self.received = seen.received;
                if self
                    .request
                    .as_ref()
                    .is_some_and(|r| seen.written == r.size)
                {
                    return self.unpack();
                }
                self.screen = if quiet >= LOST {
                    Screen::Paused
                } else {
                    self.last_input = now;
                    Screen::Working {
                        step: Step::Receive,
                    }
                };
                self.idle(quiet, now)
            }
            _ => self.idle(quiet, now),
        }
    }

    /// 오래 아무도 없으면 전지를 아끼려고 끈다. 일하는 중에는 세지 않는다
    fn idle(&self, quiet: Duration, now: Duration) -> Vec<Effect> {
        let waiting = matches!(
            self.screen,
            Screen::Wait | Screen::Paused | Screen::Error { .. }
        );
        if waiting
            && self.running.is_none()
            && quiet >= IDLE_POWEROFF
            && now.saturating_sub(self.last_input) >= IDLE_POWEROFF
        {
            return vec![Effect::Exit(Exit::PowerOff)];
        }
        vec![]
    }

    fn unpack(&mut self) -> Vec<Effect> {
        vec![
            Effect::Tell(State::Installing, String::new()),
            self.run(Act::Unpack),
        ]
    }

    fn fail(&mut self, step: Option<Step>, detail: String) -> Vec<Effect> {
        self.screen = Screen::Error {
            step,
            detail: detail.clone(),
            changed: self.changed,
        };
        vec![Effect::Tell(State::Failed, detail)]
    }

    /// 시킨 일이 끝났다. stdout은 probe의 사실이다
    pub fn finished(&mut self, outcome: Outcome, stdout: &str, now: Duration) -> Vec<Effect> {
        let Some(act) = self.running.take() else {
            return vec![];
        };
        self.last_input = now;
        if let Outcome::Failed { detail, changed } = outcome {
            self.changed |= changed;
            return self.fail(act.step(), detail);
        }
        match act {
            Act::Probe => match Facts::parse(stdout) {
                Ok(f) => {
                    self.facts = f;
                    self.staged()
                }
                Err(e) => self.fail(None, e),
            },
            // 나눈 결과(이미지를 둘 자리, 받아 둔 크기)는 디스크에서 다시 읽는다. 화면은 나누기에 머문다
            Act::Prepare => {
                self.changed = true;
                vec![self.run(Act::Probe)]
            }
            Act::Unpack => vec![self.run(Act::Firmware)],
            Act::Firmware => vec![self.run(Act::Finish)],
            Act::Finish => {
                self.part = 1.0;
                self.leave_at = Some(now + FAREWELL);
                vec![Effect::Tell(State::Done, String::new())]
            }
            Act::Android => vec![Effect::Exit(Exit::Reboot)],
        }
    }

    fn staged(&mut self) -> Vec<Effect> {
        self.request.clone_from(&self.facts.request);
        self.changed |= self.facts.stage != Stage::New;
        match self.facts.stage {
            Stage::New => {
                self.screen = Screen::Wait;
                vec![Effect::Tell(State::Ready, String::new())]
            }
            Stage::Receive => {
                self.received = self.facts.offset;
                self.screen = Screen::Working {
                    step: Step::Receive,
                };
                vec![Effect::Open]
            }
            Stage::Finish => self.unpack(),
        }
    }

    /// Open이 안 됐다
    pub fn open_failed(&mut self, why: String) -> Vec<Effect> {
        self.fail(Some(Step::Receive), why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "aa11bb22cc33dd44ee55ff6600112233445566778899aabbccddeeff00112233";
    const NEW: &str = "model=TB375FC\nboard=lenovo-tb375fc\ndisk=/dev/sdc\nstage=new\nandroid=1\n\
                       android_now=116190576640\nandroid_after=30291263488\nroot=85900361728\n";

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn ask() -> Request {
        Request::parse("1.0.6", "4194304", SHA).unwrap()
    }

    fn later(stage: &str, offset: u64) -> String {
        format!(
            "stage={stage}\nandroid=1\nversion=1.0.6\nsize=4194304\nsha256={SHA}\n\
             image=/x/image\noffset={offset}\n"
        )
    }

    /// 살펴보기까지 끝난 설치 모드
    fn at(probe: &str) -> (Installer, Vec<Effect>) {
        let (mut i, e) = Installer::new(secs(0));
        assert_eq!(e, [Effect::Run(Act::Probe)]);
        let e = i.finished(Outcome::Menu, probe, secs(1));
        (i, e)
    }

    fn here(written: u64) -> Seen {
        Seen {
            quiet: Some(Duration::ZERO),
            written,
            received: written,
            ..Seen::default()
        }
    }

    fn asked() -> Seen {
        Seen {
            asked: Some(ask()),
            ..here(0)
        }
    }

    fn tell(s: State) -> Effect {
        Effect::Tell(s, String::new())
    }

    #[test]
    fn a_whole_install() {
        let (mut i, e) = at(NEW);
        assert_eq!(e, [tell(State::Ready)]);
        assert_eq!(i.facts.model, "TB375FC");
        assert!(i.tick(&here(0), secs(2)).is_empty());
        assert!(i.tick(&asked(), secs(3)).is_empty());
        assert_eq!(i.screen, Screen::Confirm { held_since: None });

        // 3초를 채우기 전에 떼면 처음부터 다시 센다
        i.key(Input::Press(Key::Power), secs(10));
        assert!(i.tick(&here(0), secs(12)).is_empty());
        i.key(Input::Release(Key::Power), secs(12));
        assert!(i.tick(&here(0), secs(14)).is_empty());
        i.key(Input::Press(Key::Power), secs(20));
        assert!((i.hold_progress(secs(21)) - 1.0 / 3.0).abs() < 1e-3);
        assert_eq!(
            i.tick(&here(0), secs(23)),
            [tell(State::Preparing), Effect::Run(Act::Prepare)]
        );
        assert_eq!(i.screen, Screen::Working { step: Step::Split });
        assert_eq!(
            i.finished(Outcome::Menu, "", secs(24)),
            [Effect::Run(Act::Probe)]
        );
        assert_eq!(i.screen, Screen::Working { step: Step::Split });
        assert_eq!(
            i.finished(Outcome::Menu, &later("receive", 0), secs(25)),
            [Effect::Open]
        );
        assert!(i.tick(&here(1 << 20), secs(26)).is_empty());
        let quarter = Step::Receive.overall(0.25);
        assert!((i.overall() - quarter).abs() < 1e-6);

        // 끊겼다 이어진다
        let gone = Seen {
            quiet: Some(secs(5)),
            ..here(1 << 20)
        };
        i.tick(&gone, secs(40));
        assert_eq!(i.screen, Screen::Paused);
        assert!((i.overall() - quarter).abs() < 1e-6);
        i.tick(&here(2 << 20), secs(41));
        assert_eq!(
            i.screen,
            Screen::Working {
                step: Step::Receive
            }
        );

        assert_eq!(
            i.tick(&here(4 << 20), secs(50)),
            [tell(State::Installing), Effect::Run(Act::Unpack)]
        );
        // 이제 선을 빼도 멈추지 않는다
        let gone = Seen {
            quiet: Some(secs(3000)),
            ..here(4 << 20)
        };
        assert!(i.tick(&gone, secs(3050)).is_empty());
        for (act, now) in [(Act::Firmware, 60), (Act::Finish, 61)] {
            assert_eq!(i.finished(Outcome::Menu, "", secs(now)), [Effect::Run(act)]);
        }
        assert_eq!(
            i.finished(Outcome::Reboot, "", secs(62)),
            [tell(State::Done)]
        );
        assert_eq!(i.overall(), 1.0);
        assert!(i.tick(&here(4 << 20), secs(64)).is_empty());
        assert_eq!(
            i.tick(&here(4 << 20), secs(65)),
            [Effect::Exit(Exit::Reboot)]
        );
    }

    #[test]
    fn confirmation_can_be_withdrawn() {
        type Act = fn(&mut Installer) -> Vec<Effect>;
        let cases: [(&str, Act); 4] = [
            ("cancelled", |i| i.key(Input::Press(Key::Up), secs(5))),
            ("cancelled", |i| i.key(Input::Press(Key::Down), secs(5))),
            ("cancelled", |i| {
                let s = Seen {
                    cancelled: true,
                    ..here(0)
                };
                i.tick(&s, secs(5))
            }),
            ("computer left", |i| {
                // 전원 키를 누르고 있어도 컴퓨터가 없으면 지우지 않는다
                i.key(Input::Press(Key::Power), secs(5));
                let s = Seen {
                    quiet: Some(secs(10)),
                    ..here(0)
                };
                i.tick(&s, secs(8))
            }),
        ];
        for (why, act) in cases {
            let (mut i, _) = at(NEW);
            i.tick(&asked(), secs(3));
            assert_eq!(act(&mut i), [Effect::Tell(State::Ready, why.into())]);
            assert_eq!(i.screen, Screen::Wait);
            assert!(i.tick(&here(0), secs(30)).is_empty());
        }
    }

    #[test]
    fn restart_continues_where_the_disk_is() {
        let (mut i, e) = at(&later("receive", 1 << 20));
        assert_eq!(e, [Effect::Open]);
        assert_eq!(i.received, 1 << 20);
        // 컴퓨터가 아직 없다
        i.tick(
            &Seen {
                written: 1 << 20,
                received: 1 << 20,
                ..Seen::default()
            },
            secs(2),
        );
        assert_eq!(i.screen, Screen::Paused);
        // 다른 이미지를 청하면 묻지 않고 자리만 새로 만든다
        assert_eq!(i.tick(&asked(), secs(3)), [Effect::Run(Act::Prepare)]);

        let (i, e) = at(&later("finish", 4 << 20));
        assert_eq!(e, [tell(State::Installing), Effect::Run(Act::Unpack)]);
        assert_eq!(i.screen, Screen::Working { step: Step::Unpack });
    }

    #[test]
    fn failures_say_whether_anything_changed_and_can_be_retried() {
        let failed = |why: &str, changed| Outcome::Failed {
            detail: why.into(),
            changed,
        };
        let (mut i, _) = Installer::new(secs(0));
        let e = i.finished(failed("no vendor_a", false), "", secs(1));
        assert_eq!(e, [Effect::Tell(State::Failed, "no vendor_a".into())]);
        assert_eq!(
            i.screen,
            Screen::Error {
                step: None,
                detail: "no vendor_a".into(),
                changed: false
            }
        );
        // 안드로이드로 갈 수 있는지 아직 모른다
        assert!(i.key(Input::Press(Key::Up), secs(2)).is_empty());
        assert_eq!(
            i.key(Input::Press(Key::Power), secs(2)),
            [tell(State::Starting), Effect::Run(Act::Probe)]
        );
        // 도는 동안의 키는 겹쳐 시키지 않는다
        assert!(i.key(Input::Press(Key::Power), secs(2)).is_empty());
        i.finished(Outcome::Menu, &later("finish", 4 << 20), secs(3));
        i.finished(failed("btrfs: No space left on device", true), "", secs(4));
        assert_eq!(
            i.screen,
            Screen::Error {
                step: Some(Step::Unpack),
                detail: "btrfs: No space left on device".into(),
                changed: true
            }
        );
        assert_eq!(
            i.key(Input::Press(Key::Down), secs(5)),
            [Effect::Run(Act::Android)]
        );
        assert_eq!(
            i.finished(Outcome::Reboot, "", secs(6)),
            [Effect::Exit(Exit::Reboot)]
        );

        // 받은 것을 못 썼다. 나눈 뒤이므로 바뀐 것이 있다
        let (mut i, _) = at(&later("receive", 0));
        let s = Seen {
            broken: Some("write image: I/O error".into()),
            ..here(0)
        };
        i.tick(&s, secs(2));
        assert!(matches!(
            i.screen,
            Screen::Error {
                step: Some(Step::Receive),
                changed: true,
                ..
            }
        ));
        // 살펴본 사실이 이상하면 멈춘다
        for bad in ["", "stage=odd\n", "stage=receive\nversion=../x\nsize=1\n"] {
            let (i, _) = at(bad);
            assert!(matches!(i.screen, Screen::Error { .. }), "{bad}");
        }
    }

    #[test]
    fn an_empty_room_powers_off_but_work_does_not() {
        let alone = Seen::default();
        let (mut i, _) = at(NEW);
        assert!(i.tick(&alone, secs(600)).is_empty());
        assert_eq!(i.tick(&alone, secs(601)), [Effect::Exit(Exit::PowerOff)]);
        // 설치 페이지가 열려 있으면 켜 둔다
        assert!(i.tick(&here(0), secs(5000)).is_empty());
        let (mut i, _) = at(&later("finish", 4 << 20));
        assert!(i.tick(&alone, secs(5000)).is_empty());
        let (mut i, _) = at(&later("receive", 0));
        assert!(i.tick(&alone, secs(2)).is_empty());
        assert_eq!(i.tick(&alone, secs(700)), [Effect::Exit(Exit::PowerOff)]);
    }

    #[test]
    fn progress_only_moves_forward() {
        let mut last = -1.0;
        for s in Step::ALL {
            for p in [0.0, 0.5, 1.0] {
                let o = s.overall(p);
                assert!(o >= last, "{s:?} {p}");
                last = o;
            }
        }
        assert!((last - 1.0).abs() < 1e-6);
        assert!(
            (Step::Receive.overall(0.6) - 0.344).abs() < 1e-3,
            "시안의 34%"
        );
    }
}

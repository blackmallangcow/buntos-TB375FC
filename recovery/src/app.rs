// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 복구 화면의 상태. 키와 시간만 받아 다음 화면과 할 일을 정한다. 화면, 키 장치, 셸은 모른다(main.rs가 잇는다).
//! 시간은 시작부터 잰 단조 시간(Duration)으로 받아 시험에서 마음대로 흘린다.

use std::time::Duration;

use crate::facts::{Facts, Item};

/// 어떻게 들어왔나
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// 같은 루트가 세 번 이어서 켜지지 않았거나 루트로 넘어가지 못했다. "이전 시스템으로 켜기"를 미리 고른다
    Auto,
    /// 켤 때 음량 아래 키를 누르고 있었다. 60초 동안 아무것도 고르지 않으면 그대로 켠다
    Manual,
    /// LK가 복구 모드(2)로 켰다(fastboot reboot recovery 등)
    Bootloader,
    /// 바뀐 곳(2026-12-12, 설치기·복구 설계안 4.1b절): 공장 초기화가 끝나기 전에 꺼졌다(맨 위에 표시가 남았다).
    /// 이미 확인을 받은 일이라 묻지 않고 진행 화면에서 마저 한다
    Factory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Press(Key),
    Release(Key),
    /// 시간만 흘렀다
    Tick,
}

/// 동작(recovery-action)이 끝난 결과
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// 다시 켠다
    Reboot,
    /// 메뉴로 돌아간다(사실을 다시 읽는다)
    Menu,
    /// 켜 둔 채 기다린다(파일 꺼내기, 터미널)
    Hold,
    /// 실패. detail은 기기가 낸 까닭 한 줄, changed는 디스크를 바꿨는지
    Failed { detail: String, changed: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Menu {
        selected: usize,
    },
    /// 공장 초기화 확인. 전원 키를 누른 때
    Confirm {
        held_since: Option<Duration>,
    },
    Working {
        item: Item,
    },
    Hold {
        item: Item,
    },
    Error {
        item: Item,
        detail: String,
        changed: bool,
    },
}

/// main.rs가 할 일
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// 화면을 다시 그린다
    Redraw,
    /// 항목의 동작을 돌린다(화면은 이미 Working이다)
    Run(Item),
    /// 켜 둔 것을 끈다(화면은 이미 Working이다)
    Stop(Item),
    /// 사실을 다시 읽어 `set_facts`로 준다
    Reprobe,
    Exit(Exit),
}

/// 프로그램이 끝나며 init에 알리는 것(표준 출력 한 낱말)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// 손으로 들어와 60초 동안 아무것도 고르지 않았다: 그대로 켠다
    Boot,
    Reboot,
    /// 오래 아무도 없었다: 전지를 아끼려고 끈다
    PowerOff,
}

impl Exit {
    pub fn word(self) -> &'static str {
        match self {
            Exit::Boot => "boot",
            Exit::Reboot => "reboot",
            Exit::PowerOff => "poweroff",
        }
    }
}

pub const MANUAL_TIMEOUT: Duration = Duration::from_secs(60);
/// 자동이나 LK로 들어온 메뉴에 아무도 없을 때 끄는 시간. 켜 둔 채(파일 꺼내기, 터미널)와 동작 중에는 세지 않는다
pub const IDLE_POWEROFF: Duration = Duration::from_secs(10 * 60);
pub const HOLD_TO_ERASE: Duration = Duration::from_secs(3);

pub struct App {
    pub facts: Facts,
    pub items: Vec<Item>,
    pub screen: Screen,
    pub entry: Entry,
    /// 손으로 들어와 아직 아무 키도 누르지 않았다(띠와 60초 시계)
    pub waiting_for_choice: bool,
    last_input: Duration,
}

impl App {
    pub fn new(facts: Facts, entry: Entry, now: Duration) -> Self {
        let items = facts.items();
        let selected = match entry {
            Entry::Auto => items
                .iter()
                .position(|&i| i == Item::PrevSystem)
                .unwrap_or(0),
            _ => 0,
        };
        let screen = match entry {
            Entry::Factory => Screen::Working {
                item: Item::Factory,
            },
            _ => Screen::Menu { selected },
        };
        Self {
            facts,
            items,
            screen,
            entry,
            waiting_for_choice: entry == Entry::Manual,
            last_input: now,
        }
    }

    #[cfg(test)]
    pub fn selected_item(&self) -> Option<Item> {
        match self.screen {
            Screen::Menu { selected } => self.items.get(selected).copied(),
            _ => None,
        }
    }

    /// 공장 초기화 확인에서 전원 키를 누른 정도(0~1)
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

    /// 다음에 저절로 깨어날 때. None이면 키만 기다린다. 움직이는 그림(돌기, 누르기)은 main.rs가 따로 잰다
    pub fn deadline(&self) -> Option<Duration> {
        match &self.screen {
            Screen::Confirm {
                held_since: Some(t),
            } => Some(*t + HOLD_TO_ERASE),
            Screen::Working { .. } | Screen::Hold { .. } => None,
            _ if self.waiting_for_choice => Some(self.last_input + MANUAL_TIMEOUT),
            _ if self.entry != Entry::Manual => Some(self.last_input + IDLE_POWEROFF),
            _ => None,
        }
    }

    pub fn handle(&mut self, input: Input, now: Duration) -> Effect {
        if let Input::Press(_) = input {
            self.last_input = now;
            if self.waiting_for_choice {
                // 사람이 있다: 띠를 내리고 60초 시계를 멈춘다
                self.waiting_for_choice = false;
                if !matches!(self.screen, Screen::Menu { .. }) {
                    return Effect::Redraw;
                }
                if let Input::Press(Key::Up | Key::Down) = input {
                    self.step(input);
                }
                return Effect::Redraw;
            }
        }
        match (&mut self.screen, input) {
            (Screen::Menu { .. }, Input::Press(Key::Up | Key::Down)) => {
                self.step(input);
                Effect::Redraw
            }
            (Screen::Menu { selected }, Input::Press(Key::Power)) => {
                match self.items.get(*selected).copied() {
                    Some(Item::Factory) => {
                        self.screen = Screen::Confirm { held_since: None };
                        Effect::Redraw
                    }
                    Some(item) => {
                        self.screen = Screen::Working { item };
                        Effect::Run(item)
                    }
                    None => Effect::None,
                }
            }
            (Screen::Confirm { held_since }, Input::Press(Key::Power)) => {
                *held_since = Some(now);
                Effect::Redraw
            }
            (Screen::Confirm { held_since }, Input::Release(Key::Power)) => {
                *held_since = None;
                Effect::Redraw
            }
            (Screen::Confirm { .. }, Input::Press(Key::Up | Key::Down)) => {
                self.back_to_menu(Item::Factory);
                Effect::Redraw
            }
            (Screen::Hold { item }, Input::Press(Key::Power)) => {
                let item = *item;
                self.screen = Screen::Working { item };
                Effect::Stop(item)
            }
            (Screen::Error { item, .. }, Input::Press(Key::Power)) => {
                let item = *item;
                self.back_to_menu(item);
                Effect::Reprobe
            }
            (_, Input::Tick) => self.tick(now),
            _ => Effect::None,
        }
    }

    fn tick(&mut self, now: Duration) -> Effect {
        if let Screen::Confirm {
            held_since: Some(t),
        } = self.screen
            && now.saturating_sub(t) >= HOLD_TO_ERASE
        {
            self.screen = Screen::Working {
                item: Item::Factory,
            };
            return Effect::Run(Item::Factory);
        }
        match self.deadline() {
            Some(d) if now >= d && self.waiting_for_choice => Effect::Exit(Exit::Boot),
            Some(d)
                if now >= d
                    && !matches!(
                        self.screen,
                        Screen::Confirm {
                            held_since: Some(_)
                        }
                    ) =>
            {
                Effect::Exit(Exit::PowerOff)
            }
            _ => Effect::None,
        }
    }

    /// 동작이 끝났다
    pub fn finished(
        &mut self,
        item: Item,
        stopping: bool,
        outcome: Outcome,
        now: Duration,
    ) -> Effect {
        self.last_input = now;
        match outcome {
            Outcome::Reboot => Effect::Exit(Exit::Reboot),
            Outcome::Hold if !stopping => {
                self.screen = Screen::Hold { item };
                Effect::Redraw
            }
            Outcome::Hold | Outcome::Menu => {
                self.back_to_menu(item);
                Effect::Reprobe
            }
            Outcome::Failed { detail, changed } => {
                self.screen = Screen::Error {
                    item,
                    detail,
                    changed,
                };
                Effect::Redraw
            }
        }
    }

    /// 다시 읽은 사실. 고른 항목이 남아 있으면 그대로 고른다
    pub fn set_facts(&mut self, facts: Facts) {
        let keep = match &self.screen {
            Screen::Menu { selected } => self.items.get(*selected).copied(),
            _ => None,
        };
        self.facts = facts;
        self.items = self.facts.items();
        if let Screen::Menu { selected } = &mut self.screen {
            *selected = keep
                .and_then(|k| self.items.iter().position(|&i| i == k))
                .unwrap_or(0);
        }
    }

    fn back_to_menu(&mut self, item: Item) {
        let selected = self.items.iter().position(|&i| i == item).unwrap_or(0);
        self.screen = Screen::Menu { selected };
    }

    fn step(&mut self, input: Input) {
        let n = self.items.len();
        if let Screen::Menu { selected } = &mut self.screen
            && n > 0
        {
            *selected = match input {
                Input::Press(Key::Up) => (*selected + n - 1) % n,
                Input::Press(Key::Down) => (*selected + 1) % n,
                _ => *selected,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(secs: f32) -> Duration {
        Duration::from_secs_f32(secs)
    }

    fn full() -> Facts {
        Facts::parse(
            "prev_system=2026-12-01\nprev_kernel=371\nexport=1\nandroid=1\nfactory=1\nterminal=1\n",
        )
    }

    fn press(app: &mut App, k: Key, t: f32) -> Effect {
        app.handle(Input::Press(k), s(t))
    }

    #[test]
    fn auto_entry_preselects_the_previous_system() {
        let app = App::new(full(), Entry::Auto, s(0.0));
        assert_eq!(app.selected_item(), Some(Item::PrevSystem));
        assert!(!app.waiting_for_choice);
        // 이전 시스템이 없으면 맨 위
        let app = App::new(Facts::parse("terminal=1"), Entry::Auto, s(0.0));
        assert_eq!(app.selected_item(), Some(Item::Retry));
    }

    #[test]
    fn volume_keys_move_and_wrap() {
        let mut app = App::new(full(), Entry::Bootloader, s(0.0));
        assert_eq!(app.selected_item(), Some(Item::Retry));
        assert_eq!(press(&mut app, Key::Up, 1.0), Effect::Redraw);
        assert_eq!(
            app.selected_item(),
            Some(Item::Terminal),
            "맨 위에서 위로 가면 맨 아래"
        );
        press(&mut app, Key::Down, 2.0);
        assert_eq!(app.selected_item(), Some(Item::Retry));
        press(&mut app, Key::Down, 3.0);
        assert_eq!(app.selected_item(), Some(Item::PrevSystem));
    }

    #[test]
    fn power_runs_the_selected_item() {
        let mut app = App::new(full(), Entry::Auto, s(0.0));
        assert_eq!(
            press(&mut app, Key::Power, 1.0),
            Effect::Run(Item::PrevSystem)
        );
        assert_eq!(
            app.screen,
            Screen::Working {
                item: Item::PrevSystem
            }
        );
        // 동작 중에는 키를 듣지 않는다
        assert_eq!(press(&mut app, Key::Power, 2.0), Effect::None);
        assert_eq!(press(&mut app, Key::Down, 2.0), Effect::None);
        assert_eq!(
            app.finished(Item::PrevSystem, false, Outcome::Reboot, s(5.0)),
            Effect::Exit(Exit::Reboot)
        );
    }

    #[test]
    fn manual_entry_boots_after_60_seconds_untouched() {
        let mut app = App::new(full(), Entry::Manual, s(0.0));
        assert!(app.waiting_for_choice);
        assert_eq!(app.deadline(), Some(s(60.0)));
        assert_eq!(app.handle(Input::Tick, s(59.9)), Effect::None);
        assert_eq!(app.handle(Input::Tick, s(60.0)), Effect::Exit(Exit::Boot));
    }

    #[test]
    fn a_key_in_manual_entry_stops_the_clock_and_still_moves() {
        let mut app = App::new(full(), Entry::Manual, s(0.0));
        assert_eq!(press(&mut app, Key::Down, 10.0), Effect::Redraw);
        assert!(!app.waiting_for_choice);
        assert_eq!(app.selected_item(), Some(Item::PrevSystem));
        assert_eq!(
            app.deadline(),
            None,
            "손으로 들어온 뒤 사람이 있으면 저절로 끄지 않는다"
        );
        assert_eq!(app.handle(Input::Tick, s(600.0)), Effect::None);
        // 전원 키를 처음 눌렀으면 실행하지 않고 시계만 멈춘다(띠를 읽는 중일 수 있다)
        let mut app = App::new(full(), Entry::Manual, s(0.0));
        assert_eq!(press(&mut app, Key::Power, 1.0), Effect::Redraw);
        assert_eq!(app.selected_item(), Some(Item::Retry));
    }

    #[test]
    fn idle_auto_menu_powers_off_after_ten_minutes() {
        let mut app = App::new(full(), Entry::Auto, s(0.0));
        assert_eq!(app.handle(Input::Tick, s(599.0)), Effect::None);
        press(&mut app, Key::Down, 300.0);
        assert_eq!(
            app.handle(Input::Tick, s(899.0)),
            Effect::None,
            "키를 누르면 다시 센다"
        );
        assert_eq!(
            app.handle(Input::Tick, s(900.0)),
            Effect::Exit(Exit::PowerOff)
        );
    }

    #[test]
    fn no_idle_poweroff_while_holding_or_working() {
        let mut app = App::new(full(), Entry::Auto, s(0.0));
        press(&mut app, Key::Down, 1.0); // 이전 커널
        press(&mut app, Key::Down, 1.0); // 파일 꺼내기
        assert_eq!(press(&mut app, Key::Power, 2.0), Effect::Run(Item::Export));
        assert_eq!(app.handle(Input::Tick, s(5000.0)), Effect::None);
        assert_eq!(
            app.finished(Item::Export, false, Outcome::Hold, s(5001.0)),
            Effect::Redraw
        );
        assert_eq!(app.screen, Screen::Hold { item: Item::Export });
        assert_eq!(app.handle(Input::Tick, s(99999.0)), Effect::None);
        // 전원 키로 끈다
        assert_eq!(
            press(&mut app, Key::Power, 100000.0),
            Effect::Stop(Item::Export)
        );
        assert_eq!(
            app.finished(Item::Export, true, Outcome::Menu, s(100001.0)),
            Effect::Reprobe
        );
        assert_eq!(app.selected_item(), Some(Item::Export));
    }

    #[test]
    fn factory_entry_resumes_without_asking() {
        let facts = Facts::parse("factory=1\n");
        let mut app = App::new(facts, Entry::Factory, s(0.0));
        assert_eq!(
            app.screen,
            Screen::Working {
                item: Item::Factory
            }
        );
        assert_eq!(app.deadline(), None, "진행 중에는 끄지 않는다");
        // 실패하면 까닭을 보이고, 전원 키로 메뉴에 돌아간다
        let e = app.finished(
            Item::Factory,
            false,
            Outcome::Failed {
                detail: "x".into(),
                changed: true,
            },
            s(5.0),
        );
        assert_eq!(e, Effect::Redraw);
        assert_eq!(
            app.handle(Input::Press(Key::Power), s(6.0)),
            Effect::Reprobe
        );
        assert!(matches!(app.screen, Screen::Menu { .. }));
        // 끝나면 다시 켠다
        let mut app = App::new(Facts::default(), Entry::Factory, s(0.0));
        assert_eq!(
            app.finished(Item::Factory, false, Outcome::Reboot, s(9.0)),
            Effect::Exit(Exit::Reboot)
        );
    }

    #[test]
    fn factory_reset_needs_a_three_second_hold() {
        let mut app = App::new(full(), Entry::Bootloader, s(0.0));
        while app.selected_item() != Some(Item::Factory) {
            press(&mut app, Key::Down, 1.0);
        }
        assert_eq!(press(&mut app, Key::Power, 2.0), Effect::Redraw);
        assert_eq!(app.screen, Screen::Confirm { held_since: None });
        // 2초 누르고 떼면 처음부터
        press(&mut app, Key::Power, 10.0);
        assert!((app.hold_progress(s(11.0)) - 1.0 / 3.0).abs() < 0.01);
        assert_eq!(app.handle(Input::Tick, s(12.0)), Effect::None);
        app.handle(Input::Release(Key::Power), s(12.0));
        assert_eq!(app.hold_progress(s(12.5)), 0.0);
        assert_eq!(app.handle(Input::Tick, s(20.0)), Effect::None);
        // 3초를 채우면 지운다
        press(&mut app, Key::Power, 30.0);
        assert_eq!(app.deadline(), Some(s(33.0)));
        assert_eq!(app.handle(Input::Tick, s(32.99)), Effect::None);
        assert_eq!(app.handle(Input::Tick, s(33.0)), Effect::Run(Item::Factory));
        assert_eq!(app.hold_progress(s(40.0)), 0.0);
    }

    #[test]
    fn volume_key_cancels_the_factory_reset() {
        let mut app = App::new(full(), Entry::Bootloader, s(0.0));
        while app.selected_item() != Some(Item::Factory) {
            press(&mut app, Key::Down, 1.0);
        }
        press(&mut app, Key::Power, 2.0);
        press(&mut app, Key::Power, 3.0);
        assert_eq!(press(&mut app, Key::Up, 4.0), Effect::Redraw);
        assert_eq!(
            app.selected_item(),
            Some(Item::Factory),
            "메뉴로 돌아가 같은 줄을 고른다"
        );
        // 취소한 뒤 남은 누름으로 지우지 않는다
        assert_eq!(app.handle(Input::Tick, s(10.0)), Effect::None);
    }

    #[test]
    fn idle_poweroff_does_not_fire_mid_hold() {
        let mut app = App::new(full(), Entry::Auto, s(0.0));
        while app.selected_item() != Some(Item::Factory) {
            press(&mut app, Key::Down, 1.0);
        }
        press(&mut app, Key::Power, 2.0);
        press(&mut app, Key::Power, 601.5);
        // 마지막 키에서 10분이 지나지 않았고, 누르는 중이다
        assert_eq!(app.handle(Input::Tick, s(603.0)), Effect::None);
        assert_eq!(
            app.handle(Input::Tick, s(604.5)),
            Effect::Run(Item::Factory)
        );
    }

    #[test]
    fn failure_shows_the_error_and_power_returns() {
        let mut app = App::new(full(), Entry::Auto, s(0.0));
        press(&mut app, Key::Power, 1.0);
        let e = app.finished(
            Item::PrevSystem,
            false,
            Outcome::Failed {
                detail: "no space".into(),
                changed: false,
            },
            s(2.0),
        );
        assert_eq!(e, Effect::Redraw);
        assert!(matches!(
            app.screen,
            Screen::Error {
                item: Item::PrevSystem,
                changed: false,
                ..
            }
        ));
        assert_eq!(
            press(&mut app, Key::Down, 3.0),
            Effect::None,
            "음량 키로는 넘어가지 않는다"
        );
        assert_eq!(press(&mut app, Key::Power, 3.0), Effect::Reprobe);
        assert_eq!(app.selected_item(), Some(Item::PrevSystem));
    }

    #[test]
    fn reprobe_keeps_the_selection_or_falls_back() {
        let mut app = App::new(full(), Entry::Auto, s(0.0));
        press(&mut app, Key::Down, 1.0);
        assert_eq!(app.selected_item(), Some(Item::PrevKernel));
        app.set_facts(Facts::parse("prev_kernel=370\nterminal=1"));
        assert_eq!(app.selected_item(), Some(Item::PrevKernel));
        app.set_facts(Facts::parse("terminal=1"));
        assert_eq!(app.selected_item(), Some(Item::Retry));
    }

    #[test]
    fn only_retry_is_enough_to_work() {
        let mut app = App::new(Facts::default(), Entry::Auto, s(0.0));
        press(&mut app, Key::Up, 1.0);
        press(&mut app, Key::Down, 1.0);
        assert_eq!(app.selected_item(), Some(Item::Retry));
        assert_eq!(press(&mut app, Key::Power, 2.0), Effect::Run(Item::Retry));
    }

    #[test]
    fn a_menu_outcome_from_a_start_goes_back_to_the_menu() {
        let mut app = App::new(full(), Entry::Auto, s(0.0));
        press(&mut app, Key::Power, 1.0);
        assert_eq!(
            app.finished(Item::PrevSystem, false, Outcome::Menu, s(2.0)),
            Effect::Reprobe
        );
        assert_eq!(app.selected_item(), Some(Item::PrevSystem));
    }

    #[test]
    fn exit_words() {
        assert_eq!(Exit::Boot.word(), "boot");
        assert_eq!(Exit::Reboot.word(), "reboot");
        assert_eq!(Exit::PowerOff.word(), "poweroff");
    }
}

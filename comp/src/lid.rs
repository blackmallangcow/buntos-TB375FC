// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 덮개와 클램쉘 모드 (macOS의 클램쉘). 덮개(키보드 커버)를 닫으면 내장 화면을 끈다.
//! - 바깥 화면과 바깥 입력 장치(덮개 키보드·트랙패드가 아닌 키보드, 마우스, 트랙패드)가 있고 클램쉘을 켜 두었으면
//!   클램쉘이다: 내장 화면만 끄고 바깥 화면으로 계속 쓴다. 잠그지 않는다(macOS와 같다)
//! - 그 밖에 덮개를 닫으면 잠그고 내장 화면을 끈다. 잠들지는 않는다: 잠자기와 깨기는 전원 키로만 한다(사용자 결정,
//!   2026-11-19. logind는 덮개를 무시한다). 바깥 화면이 있으면 그 화면에 잠금 화면이 보인다
//! - 덮개를 열면 내장 화면을 다시 켠다. 저장된 배치와 주 디스플레이로 돌아온다
//! - 덮개가 닫힌 동안 내장 터치와 덮개 키보드·트랙패드의 입력은 버린다. 닫힌 덮개 밑에서 눌린 것이 바깥 화면을
//!   누르거나, 에이전트가 사람의 입력으로 보고 멈추지 않게 사람 입력을 세기(agent_guard) 전에 거른다
//!
//! 덮개 상태는 libinput의 스위치 이벤트로 받는다. 기기의 BSP가 덮개 스위치를 믿을 만하다고 알리면(libinput
//! quirks의 `AttrLidSwitchReliability`) libinput이 시작할 때의 닫힌 상태도 알린다. 내장 입력 장치는 BSP가
//! udev 속성 [`INTERNAL_PROPERTY`]로 단다.
//!
//! 이 파일은 정하는 규칙만 가진다. 화면을 끄고 켜는 것은 udev.rs가, 입력을 거르는 것은 udev.rs의 입력 소스가 한다
//!
//! 세션이 뜰 때 libinput은 장치를 하나씩 알린다. 덮개 스위치의 닫힌 상태가 바깥 키보드·마우스보다 먼저 오면, 그
//! 순간에는 바깥 입력이 없어 클램쉘 대신 잠금으로 정했다(TB375FC, 2026-12-09: 19ms 뒤 키보드가 붙었지만 로그인
//! 직후 잠금 화면이 떴다). 그래서 덮개 스위치가 붙은 뒤 [`SETTLE`] 동안은 잠그는 결정을 미뤘다가 다시 정한다
//! ([`Lid::defer`]). 바깥 입력이 정말 없으면 그때 잠근다

use std::time::{Duration, Instant};

/// 기기에 붙은 입력 장치(덮개 키보드·트랙패드, 내장 터치)를 알리는 udev 속성. 값이 `1`이면 내장이다
pub const INTERNAL_PROPERTY: &str = "BUNTOS_INPUT_INTERNAL";

/// 덮개 스위치가 붙은 뒤 다른 입력 장치가 다 붙기를 기다리는 시간. 그동안은 잠그지 않는다. libinput은 세션이 뜰 때와
/// 세션이 돌아올 때 장치를 한꺼번에 알리므로 넉넉하다(TB375FC에서 마지막 장치까지 20ms 안팎)
pub const SETTLE: Duration = Duration::from_secs(1);

/// 정할 때 보는 것
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    /// 덮개가 닫혔다
    pub closed: bool,
    /// 켤 수 있는 바깥 화면이 있다 (내장이 아닌 화면. 미러 복제본도 센다)
    pub external_display: bool,
    /// 바깥 입력 장치가 있다
    pub external_input: bool,
    /// 시스템 설정의 클램쉘 모드
    pub clamshell: bool,
}

/// 정한 것
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// 내장 화면을 켠다
    pub builtin_on: bool,
    /// 잠근다 (덮개를 닫은 순간에만 쓴다: 닫힌 채 화면이 빠져도 다시 잠그지 않는다)
    pub lock: bool,
}

impl Outcome {
    /// 클램쉘로 쓰는 중이다: 내장 화면은 꺼졌고 잠그지 않았다
    pub fn is_clamshell(&self) -> bool {
        !self.builtin_on && !self.lock
    }
}

/// 덮개, 화면, 입력 장치, 설정으로 내장 화면과 잠금을 정한다 (위 모듈 설명의 표)
pub fn decide(inputs: Inputs) -> Outcome {
    if !inputs.closed {
        return Outcome {
            builtin_on: true,
            lock: false,
        };
    }
    let clamshell = inputs.clamshell && inputs.external_display && inputs.external_input;
    Outcome {
        builtin_on: false,
        lock: !clamshell,
    }
}

/// 덮개 상태 (BuntState::lid)
#[derive(Debug, Default)]
pub struct Lid {
    /// 덮개가 닫혔다. 덮개 스위치가 없거나 아직 모르면 열린 것으로 본다
    pub closed: bool,
    /// 덮개 스위치가 있다 (시스템 설정이 클램쉘 스위치를 보인다)
    pub present: bool,
    /// 마지막으로 정해 적용한 것. 같은 것을 다시 적용하지 않는다
    pub applied: Option<Outcome>,
    /// 붙은 입력 장치 가운데 내장이 아닌 키보드와 포인터 (libinput 이름, 예: event9)
    pub external_devices: Vec<String>,
    /// 붙은 내장 입력 장치 (INTERNAL_PROPERTY)
    pub internal_devices: Vec<String>,
    /// 이때까지는 잠그는 결정을 미룬다: 덮개 스위치가 막 붙어 다른 입력 장치가 아직 붙는 중이다 (SETTLE)
    pub settle_until: Option<Instant>,
    /// 미룬 결정을 다시 정할 타이머를 걸어 두었다
    pub recheck_pending: bool,
}

impl Lid {
    /// 새로 정한 것을 적용해야 하는지와, 잠가야 하는지. 잠금은 클램쉘이 아니게 된 순간(닫을 때, 클램쉘 조건이
    /// 깨질 때) 한 번만 건다: 잠금을 푼 뒤 같은 상태로 다시 정해도 또 잠그지 않는다
    pub fn update(&mut self, outcome: Outcome) -> Option<Change> {
        let before = self.applied;
        if before == Some(outcome) {
            return None;
        }
        self.applied = Some(outcome);
        let lock = outcome.lock && before.is_none_or(|before| !before.lock);
        Some(Change {
            builtin_on: outcome.builtin_on,
            lock,
        })
    }

    /// 덮개 스위치가 붙었다: SETTLE 동안 잠그는 결정을 미룬다
    pub fn switch_added(&mut self, now: Instant) {
        self.settle_until = Some(now + SETTLE);
    }

    /// `outcome`을 지금 적용하지 않고 미뤄야 하면 다시 정할 때. 장치가 붙는 중에 정한 잠금만 미룬다: 그 잠금은 아직
    /// 붙지 않은 바깥 키보드·마우스 때문일 수 있다. 화면을 켜고 끄는 것(잠그지 않는 결정)은 곧바로 한다
    pub fn defer(&self, outcome: Outcome, now: Instant) -> Option<Instant> {
        let until = self.settle_until?;
        (outcome.lock && now < until && self.applied != Some(outcome)).then_some(until)
    }

    /// 덮개가 닫혀 내장 입력을 버려야 한다
    pub fn blocks_internal_input(&self) -> bool {
        self.closed
    }
}

/// 적용할 것
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub builtin_on: bool,
    pub lock: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(closed: bool, display: bool, input: bool, clamshell: bool) -> Inputs {
        Inputs {
            closed,
            external_display: display,
            external_input: input,
            clamshell,
        }
    }

    const ON: Outcome = Outcome {
        builtin_on: true,
        lock: false,
    };
    const CLAMSHELL: Outcome = Outcome {
        builtin_on: false,
        lock: false,
    };
    const LOCKED_OFF: Outcome = Outcome {
        builtin_on: false,
        lock: true,
    };

    /// 설계의 표 (외장 디스플레이 2차 2.1절, 잠자기 대신 잠그기)
    #[test]
    fn every_row_of_the_table() {
        // 열림: 나머지와 상관없이 지금 그대로
        for display in [false, true] {
            for input in [false, true] {
                for clamshell in [false, true] {
                    assert_eq!(decide(inputs(false, display, input, clamshell)), ON);
                }
            }
        }
        // 닫힘 + 바깥 화면 + 바깥 입력 + 클램쉘 켬 → 클램쉘
        assert_eq!(decide(inputs(true, true, true, true)), CLAMSHELL);
        assert!(decide(inputs(true, true, true, true)).is_clamshell());
        // 닫힘 + 바깥 화면 없음 → 잠그고 내장 화면만 끈다
        assert_eq!(decide(inputs(true, false, true, true)), LOCKED_OFF);
        // 닫힘 + 바깥 입력 없음 → 쓸 입력이 없다
        assert_eq!(decide(inputs(true, true, false, true)), LOCKED_OFF);
        // 닫힘 + 클램쉘 끔
        assert_eq!(decide(inputs(true, true, true, false)), LOCKED_OFF);
        assert_eq!(decide(inputs(true, false, false, false)), LOCKED_OFF);
    }

    #[test]
    fn the_same_outcome_is_applied_once() {
        let mut lid = Lid::default();
        assert_eq!(
            lid.update(ON),
            Some(Change {
                builtin_on: true,
                lock: false
            })
        );
        assert_eq!(lid.update(ON), None);
    }

    /// 클램쉘 중 바깥 화면을 뽑으면 잠그고, 다시 꽂아도 잠금은 그대로다(풀 때까지)
    #[test]
    fn unplugging_the_monitor_while_closed_locks_once() {
        let mut lid = Lid::default();
        lid.update(ON);
        assert_eq!(
            lid.update(CLAMSHELL),
            Some(Change {
                builtin_on: false,
                lock: false
            })
        );
        assert_eq!(
            lid.update(LOCKED_OFF),
            Some(Change {
                builtin_on: false,
                lock: true
            })
        );
        // 다시 꽂으면 클램쉘로 돌아가지만 잠그지는 않는다
        assert_eq!(
            lid.update(CLAMSHELL),
            Some(Change {
                builtin_on: false,
                lock: false
            })
        );
        // 열면 내장 화면을 켠다
        assert_eq!(
            lid.update(ON),
            Some(Change {
                builtin_on: true,
                lock: false
            })
        );
    }

    /// 덮개를 닫아 잠근 뒤 사람이 바깥 화면에서 잠금을 풀었다. 닫힌 채 다른 것이 바뀌어도(입력 장치가 붙고 떨어짐)
    /// 다시 잠그지 않는다
    #[test]
    fn a_closed_lid_does_not_lock_again_after_unlocking() {
        let mut lid = Lid::default();
        lid.update(ON);
        assert_eq!(lid.update(LOCKED_OFF).map(|change| change.lock), Some(true));
        assert_eq!(lid.update(LOCKED_OFF), None);
    }

    /// 덮개가 닫힌 채 컴포지터가 뜬다(닫힌 채 부팅, 로그인). 처음 정한 것이 잠금이면 잠근다
    #[test]
    fn starting_with_the_lid_closed() {
        let mut lid = Lid::default();
        assert_eq!(
            lid.update(LOCKED_OFF),
            Some(Change {
                builtin_on: false,
                lock: true
            })
        );
        let mut lid = Lid::default();
        assert_eq!(
            lid.update(CLAMSHELL),
            Some(Change {
                builtin_on: false,
                lock: false
            })
        );
    }

    /// 로그인 직후 덮개 스위치(닫힘)가 바깥 키보드보다 먼저 왔다. 붙는 중에 정한 잠금은 미루고, 다 붙은 뒤 클램쉘로
    /// 정하면 잠그지 않는다 (TB375FC, 2026-12-09)
    #[test]
    fn a_lock_decided_while_devices_are_still_arriving_waits() {
        let start = Instant::now();
        let mut lid = Lid::default();
        assert_eq!(lid.defer(LOCKED_OFF, start), None, "no lid switch yet");
        lid.update(ON);
        lid.switch_added(start);
        // 19ms 뒤 덮개가 닫혀 있다고 왔지만 바깥 키보드는 아직이다: 잠금을 미룬다
        let early = start + Duration::from_millis(19);
        assert_eq!(lid.defer(LOCKED_OFF, early), Some(start + SETTLE));
        // 잠그지 않는 결정(클램쉘, 열림)은 곧바로 한다
        assert_eq!(lid.defer(CLAMSHELL, early), None);
        assert_eq!(lid.defer(ON, early), None);
        // 다 붙은 뒤 클램쉘로 정하면 잠그지 않는다
        assert_eq!(
            lid.update(CLAMSHELL),
            Some(Change {
                builtin_on: false,
                lock: false
            })
        );
        // 기다린 뒤에도 바깥 입력이 없으면(정말 잠글 때) 그때 잠근다: 닫힌 채 켜면 잠그는 설계 그대로다
        let mut lid = Lid::default();
        lid.update(ON);
        lid.switch_added(start);
        assert_eq!(lid.defer(LOCKED_OFF, start + SETTLE), None);
        assert_eq!(lid.update(LOCKED_OFF).map(|change| change.lock), Some(true));
        // 이미 적용한 잠금은 다시 미루지 않는다(아무것도 바뀌지 않는다)
        assert_eq!(
            lid.defer(LOCKED_OFF, start + Duration::from_millis(1)),
            None
        );
    }

    #[test]
    fn a_closed_lid_blocks_the_internal_input() {
        let mut lid = Lid::default();
        assert!(!lid.blocks_internal_input());
        lid.closed = true;
        assert!(lid.blocks_internal_input());
    }
}

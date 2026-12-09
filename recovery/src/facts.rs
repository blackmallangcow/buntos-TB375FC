// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 메뉴를 그릴 사실들. `recovery-action probe`가 한 줄에 하나씩 `열쇠=값`으로 낸다(README.md).
//! 사실은 셸이 디스크를 보고 정한다. 이 프로그램은 디스크를 읽지 않고 보여 주기만 한다.

/// 메뉴 항목. 차례는 화면 시안과 같다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Retry,
    PrevSystem,
    PrevKernel,
    Export,
    Android,
    Factory,
    Terminal,
}

impl Item {
    /// `recovery-action`에 넘기는 이름
    pub fn action(self) -> &'static str {
        match self {
            Item::Retry => "retry",
            Item::PrevSystem => "prev-system",
            Item::PrevKernel => "prev-kernel",
            Item::Export => "export",
            Item::Android => "android",
            Item::Factory => "factory",
            Item::Terminal => "terminal",
        }
    }

    /// 켜 둔 것을 끄는 동작이 있는 항목(파일 꺼내기, 터미널)
    pub fn stop_action(self) -> Option<&'static str> {
        match self {
            Item::Export => Some("export-stop"),
            Item::Terminal => Some("terminal-stop"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub model: String,
    pub slot: String,
    /// 지금 시스템의 날짜(YYYY-MM-DD)
    pub system_date: Option<String>,
    /// 지금 커널의 빌드 번호
    pub kernel: Option<String>,
    /// 이전 시스템(가장 새 스냅숏)의 날짜. 없으면 항목을 숨긴다
    pub prev_system: Option<String>,
    /// 이전 시스템으로 돌아가도 /home이 그대로인가(/home이 루트 밖에 있는 배치)
    pub prev_system_keeps_home: bool,
    /// 이전 커널의 빌드 번호. 없으면 항목을 숨긴다
    pub prev_kernel: Option<String>,
    pub export: bool,
    pub android: bool,
    pub factory: bool,
    pub terminal: bool,
}

impl Default for Facts {
    fn default() -> Self {
        Self {
            model: "TB375FC".into(),
            slot: "b".into(),
            system_date: None,
            kernel: None,
            prev_system: None,
            prev_system_keeps_home: false,
            prev_kernel: None,
            export: false,
            android: false,
            factory: false,
            terminal: false,
        }
    }
}

/// 셸이 준 값을 화면에 그릴 수 있게 다듬는다. 글꼴에는 ASCII와 정해 둔 한글만 있어 ASCII 인쇄 문자만 남기고 길이를 자른다
pub fn clean(v: &str, max: usize) -> String {
    v.chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

impl Facts {
    pub fn parse(s: &str) -> Self {
        let mut f = Facts::default();
        let some = |v: &str| {
            let v = clean(v, 32);
            (!v.is_empty()).then_some(v)
        };
        for line in s.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let on = v.trim() == "1";
            match k.trim() {
                "model" => f.model = some(v).unwrap_or(f.model),
                "slot" => f.slot = some(v).unwrap_or(f.slot),
                "system_date" => f.system_date = some(v),
                "kernel" => f.kernel = some(v),
                "prev_system" => f.prev_system = some(v),
                "prev_system_home" => f.prev_system_keeps_home = v.trim() == "keep",
                "prev_kernel" => f.prev_kernel = some(v),
                "export" => f.export = on,
                "android" => f.android = on,
                "factory" => f.factory = on,
                "terminal" => f.terminal = on,
                // 모르는 열쇠는 버린다(셸이 먼저 새 사실을 더해도 된다)
                _ => {}
            }
        }
        f
    }

    /// 보일 항목. 다시 시도하기는 늘 있다
    pub fn items(&self) -> Vec<Item> {
        let mut v = vec![Item::Retry];
        if self.prev_system.is_some() {
            v.push(Item::PrevSystem);
        }
        if self.prev_kernel.is_some() {
            v.push(Item::PrevKernel);
        }
        if self.export {
            v.push(Item::Export);
        }
        if self.android {
            v.push(Item::Android);
        }
        if self.factory {
            v.push(Item::Factory);
        }
        if self.terminal {
            v.push(Item::Terminal);
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_keys() {
        let f = Facts::parse(
            "model=TB375FC\nslot=b\nsystem_date=2026-12-08\nkernel=372\nprev_system=2026-12-01\n\
             prev_system_home=revert\nprev_kernel=371\nexport=1\nandroid=1\nfactory=0\nterminal=1\n",
        );
        assert_eq!(f.system_date.as_deref(), Some("2026-12-08"));
        assert_eq!(f.kernel.as_deref(), Some("372"));
        assert_eq!(f.prev_kernel.as_deref(), Some("371"));
        assert!(!f.prev_system_keeps_home);
        assert_eq!(
            f.items(),
            [
                Item::Retry,
                Item::PrevSystem,
                Item::PrevKernel,
                Item::Export,
                Item::Android,
                Item::Terminal
            ]
        );
    }

    #[test]
    fn empty_input_shows_only_retry() {
        let f = Facts::parse("");
        assert_eq!(f.items(), [Item::Retry]);
        assert_eq!(f.model, "TB375FC");
    }

    #[test]
    fn junk_lines_and_values_are_cleaned() {
        let f = Facts::parse(
            "garbage\n=1\nkernel=37\u{1b}[2J2\nmodel=\nprev_system= \nexport=yes\nslot=b\0\n",
        );
        assert_eq!(f.kernel.as_deref(), Some("37[2J2"), "제어 문자는 버린다");
        assert_eq!(f.model, "TB375FC", "빈 값이면 기본값을 둔다");
        assert_eq!(f.prev_system, None);
        assert!(!f.export, "1만 켠다");
        assert_eq!(f.slot, "b");
    }

    #[test]
    fn long_and_non_ascii_values_are_cut() {
        let f = Facts::parse(&format!("kernel={}\nsystem_date=이천\n", "9".repeat(100)));
        assert_eq!(f.kernel.unwrap().len(), 32);
        assert_eq!(f.system_date, None);
    }

    #[test]
    fn keep_home_only_on_keep() {
        assert!(Facts::parse("prev_system_home=keep").prev_system_keeps_home);
        assert!(!Facts::parse("prev_system_home=KEEP").prev_system_keeps_home);
    }

    #[test]
    fn stop_actions() {
        assert_eq!(Item::Export.stop_action(), Some("export-stop"));
        assert_eq!(Item::Terminal.stop_action(), Some("terminal-stop"));
        assert_eq!(Item::Retry.stop_action(), None);
    }
}

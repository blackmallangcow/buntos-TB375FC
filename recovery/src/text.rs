// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 화면에 나오는 모든 글. 화면 시안(설치기·복구 설계안 5.3절)의 문구와 같다.
//!
//! 글꼴은 이 파일에 나오는 글자만 담은 부분 글꼴이다(`fonts/mkfont.py`가 이 파일을 읽는다). 여기에 새 글자를 쓰면
//! `fonts/mkfont.py`를 다시 돌린다. 빠뜨리면 `font::tests::every_text_glyph_is_in_the_fonts`가 실패한다.
//! 바뀌는 값(날짜, 번호, 서브볼륨 이름, 기기가 낸 까닭)은 ASCII라 글꼴에 ASCII를 모두 넣는다.

pub const TITLE: &str = "buntOS 복구";
/// 머리줄 오른쪽: 모델과 지금 슬롯
pub fn header(model: &str, slot: &str) -> String {
    format!("{model} · 슬롯 {slot}")
}
/// 손으로 들어왔을 때만 보인다(자동으로 들어왔을 때의 까닭은 보이지 않는다, 사용자 의견 2026-12-09)
pub const MANUAL_BANNER: &str = "아무것도 고르지 않으면 60초 뒤 buntOS를 켭니다.";
pub const RUN_HINT: &str = "전원 키로 실행";

pub const RETRY: &str = "다시 시도하기";
pub const PREV_SYSTEM: &str = "이전 시스템으로 켜기";
/// /home이 루트와 따로 있는 배치(새 설치)
pub const PREV_SYSTEM_KEEPS_HOME: &str = "내 파일과 계정은 그대로입니다";
/// /home이 루트 서브볼륨 안에 있는 배치(지금 기기). 시안과 다르다: 사실대로 쓴다
pub const PREV_SYSTEM_REVERTS_HOME: &str = "내 파일과 계정도 그날로 돌아갑니다";
pub const PREV_KERNEL: &str = "이전 커널로 켜기";
pub fn kernel_no(n: &str) -> String {
    format!("커널 #{n}")
}
pub const EXPORT: &str = "파일 꺼내기";
pub const EXPORT_SUB: &str = "USB 케이블로 연결한 맥이나 PC의 브라우저에서 엽니다";
pub const ANDROID: &str = "안드로이드로 돌아가기";
pub const ANDROID_SUB: &str = "슬롯 a · buntOS는 지우지 않습니다";
pub const FACTORY: &str = "공장 초기화";
pub const FACTORY_SUB: &str = "계정과 내 파일을 모두 지웁니다";
pub const TERMINAL: &str = "터미널 (개발자용)";
pub const TERMINAL_SUB: &str = "USB로 셸을 엽니다";

pub const KEY_VOLUME_UP: &str = "음량 +";
pub const KEY_VOLUME_DOWN: &str = "음량 −";
pub const KEY_POWER: &str = "전원";
pub const UP: &str = "위";
pub const DOWN: &str = "아래";
pub const RUN: &str = "실행";
/// 아래줄 오른쪽. 날짜나 번호를 모르면 그 조각을 뺀다
pub fn system_line(date: Option<&str>, kernel: Option<&str>) -> String {
    match (date, kernel) {
        (Some(d), Some(k)) => format!("지금 시스템 {d} · 커널 #{k}"),
        (Some(d), None) => format!("지금 시스템 {d}"),
        (None, Some(k)) => format!("지금 커널 #{k}"),
        (None, None) => String::new(),
    }
}

// 공장 초기화 확인
pub const FACTORY_BODY_1: &str =
    "계정과 내 파일을 모두 지웁니다. 되살릴 수 없으니 필요한 파일은 먼저 ";
pub const FACTORY_BODY_BOLD: &str = "파일 꺼내기";
pub const FACTORY_BODY_2: &str = "로 옮기십시오.";
pub const ERASES: &str = "지우는 것";
// 바뀐 곳(2026-12-12, 설치기·복구 설계안 4.1b절, 사용자 승인한 시안 v2): 공장 초기화는 시스템을 마지막으로 설치한 판으로
// 돌리고 옛 시스템과 되돌리기 지점까지 지운다. 그래서 지우는 것의 넷째 줄(설치한 앱의 설정)을 바꾸고, 남기는 것에서
// 시스템과 커널 줄을 설치한 판 줄로 바꾸고 이전 시스템 줄을 뺐다. (mkfont.py가 큰따옴표 사이 글자를 글꼴에 넣으므로
// 주석에는 큰따옴표를 쓰지 않는다)
pub const ERASES_LIST: &[&str] = &[
    "사용자 계정과 암호",
    "홈 폴더의 모든 파일",
    "Wi-Fi 암호, 얼굴 정보",
    "설치한 앱과 받은 업데이트",
];
pub const KEEPS: &str = "남기는 것";
pub const KEEPS_LIST: &[&str] = &[
    "buntOS(마지막으로 설치한 판)",
    "펌웨어",
    "안드로이드(슬롯 a)",
];
pub const HOLD_CAPTION: [&str; 2] = ["전원 키를 3초 동안", "누르고 있으면 지웁니다"];
pub const HOLD_TO_ERASE: &str = "3초 누름: 지우기";
pub const CANCEL: &str = "취소";

// 진행 중, 파일 꺼내기, 터미널, 실패 (시안 Recovery-States)
pub const EXPORT_BODY: &str = "USB 케이블로 맥이나 PC에 연결하고 브라우저에서 이 주소를 엽니다.";
pub const EXPORT_URL: &str = "http://172.16.42.1";
pub const TERMINAL_BODY: &str = "USB 케이블로 맥에 연결하고 터미널에서 이 명령으로 들어갑니다.";
pub const TERMINAL_COMMAND: &str = "screen /dev/cu.usbmodem*";
pub const LINK_UP: &str = "연결됨";
pub const LINK_WAITING: &str = "컴퓨터를 기다리는 중";
pub const FINISH: &str = "끝내기";
pub const CLOSE: &str = "닫기";
pub const FAILED: &str = "하지 못했습니다";
pub const NOTHING_CHANGED: &str = "아무것도 바꾸지 않았습니다.";
pub const TO_MENU: &str = "메뉴로";

// 설치 모드 (시안 Install-Wait·Confirm·Progress·Paused·Error, 사용자 승인 2026-12-25). 시안의 PC 명령 자리는 최종
// 설계안에서 설치 페이지로 바뀌었다
pub const INSTALL_TITLE: &str = "buntOS 설치";
pub const INSTALL_START: &str = "컴퓨터에서 시작하기";
pub const INSTALL_START_BODY: &str =
    "USB 케이블로 맥이나 PC에 연결하고 설치 페이지에서 태블릿을 연결합니다.";
pub fn install_version(v: &str) -> String {
    format!("buntOS {v} 설치")
}
pub const INSTALL_WARNING: &str = "지운 앱과 파일은 되살릴 수 없습니다.";
pub const INSTALL_ERASES: &[&str] = &["안드로이드의 앱과 파일", "안드로이드의 계정과 설정"];
pub const INSTALL_KEEPS: &[&str] = &["안드로이드 시스템(슬롯 a)", "펌웨어와 보정값"];
pub const SPACE_NOW: &str = "지금";
pub const SPACE_AFTER: &str = "설치 뒤";
pub fn android_space(gb: u64) -> String {
    format!("안드로이드 {gb} GB")
}
pub fn buntos_space(gb: u64) -> String {
    format!("buntOS {gb} GB")
}
pub const INSTALL_HOLD_CAPTION: [&str; 2] = ["전원 키를 3초 동안", "누르고 있으면 설치합니다"];
pub const HOLD_TO_INSTALL: &str = "3초 누름: 설치";
pub const INSTALLING: &str = "설치하는 중";
pub const STEP_SPLIT: &str = "저장 공간 나누기";
pub const STEP_RECEIVE: &str = "시스템 받기";
pub const STEP_UNPACK: &str = "시스템 풀기";
pub const STEP_FIRMWARE: &str = "펌웨어 가져오기";
pub const STEP_FINISH: &str = "마무리";
pub fn received(done: u64, total: u64) -> String {
    format!("{:.2} / {:.2} GB", done as f64 / 1e9, total as f64 / 1e9)
}
pub const LINK_LOST: &str = "컴퓨터와 연결이 끊겼습니다";
pub const LINK_LOST_BODY: &str =
    "케이블을 꽂고 설치 페이지에서 태블릿을 다시 연결하면 이어서 받습니다.";
pub const INSTALL_FAILED: &str = "설치하지 못했습니다";
pub const RETRY_SKIPS_DONE: &str = "다시 시도하면 끝난 단계는 건너뜁니다.";
pub const TRY_AGAIN: &str = "다시 시도";

/// 글꼴에 넣는 글자 말고도 그리는 기호. 화살표, 갈매기표, 전원 기호는 글자가 아니라 선으로 그린다.
/// 코드에서는 쓰지 않는다. mkfont.py가 이 파일의 문자열을 모아 부분 글꼴을 만들 때 이 글자들도 넣게 한다
#[allow(dead_code)]
pub const EXTRA_GLYPHS: &str = "·−›…";

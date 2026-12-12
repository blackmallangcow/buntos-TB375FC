// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 언어: 그래픽 세션의 표시 언어. 기본 이미지에 들어 있는 로캘만 고를 수 있다

use std::rc::Rc;

// 바뀐 곳(2026-12-12): 고를 수 있는 언어를 이 파일의 목록 대신 처음 켜기(로그인 화면)와 같은 bunt_i18n::LANGUAGES에서
// 가져온다. 简体中文이 더해졌다
use bunt_i18n::{FluentArgs, LANGUAGES};
use gtk4::{self as gtk, prelude::*};

use super::Context;
use crate::{
    system,
    widgets::{group, page, row},
};

pub fn build(context: &Rc<Context>) -> gtk::Widget {
    let tr = &context.tr;
    let (scroller, column) = page();
    let list = group(&column, None, Some(&tr.get("language-description")));

    let dropdown = gtk::DropDown::from_strings(&LANGUAGES.map(|language| language.name));
    // 고른 적이 없으면 지금 세션의 언어를 보여 준다
    let current = system::session_language().unwrap_or_else(bunt_i18n::current_language);
    if let Some(index) = LANGUAGES
        .iter()
        .position(|language| same_language(language.locale, &current))
    {
        dropdown.set_selected(index as u32);
    }

    let context = context.clone();
    dropdown.connect_selected_notify(move |dropdown| {
        let Some(language) = LANGUAGES.get(dropdown.selected() as usize) else {
            return;
        };
        match system::set_session_language(language.locale) {
            Ok(()) => {
                let mut args = FluentArgs::new();
                args.set("language", language.name);
                context.notify(&context.tr.get_with("language-saved", &args));
            }
            Err(err) => context.notify_error("language-error", err),
        }
    });
    list.append(&row(&tr.get("language-display"), &dropdown));
    scroller.upcast()
}

/// 로캘 이름(ko_KR.UTF-8)이나 언어 코드(ko)가 같은 언어를 가리키는지.
/// 바뀐 곳(2026-12-12): 중국어는 글자체까지 본다(zh_CN과 zh_TW는 다른 언어다). bunt_i18n::language_code를 쓴다
fn same_language(locale: &str, other: &str) -> bool {
    bunt_i18n::language_code(locale) == bunt_i18n::language_code(other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_match_by_code() {
        assert!(same_language("ko_KR.UTF-8", "ko"));
        assert!(same_language("en_US.UTF-8", "en_GB.UTF-8"));
        assert!(!same_language("ko_KR.UTF-8", "en_US.UTF-8"));
        // 지금 세션 언어(bunt_i18n::current_language)는 zh-Hans처럼 글자체가 붙은 코드로 온다
        assert!(same_language("zh_CN.UTF-8", "zh-Hans"));
        assert!(!same_language("zh_CN.UTF-8", "zh_TW.UTF-8"));
    }
}

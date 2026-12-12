// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 사용자에게 보이는 문자열은 Fluent 리소스(i18n/<언어>/<컴포넌트>.ftl)에서 가져온다 (ARCHITECTURE 7장).
//! 각 컴포넌트는 자기 리소스를 `include_str!`로 넣어 [`Translations::load`]에 넘긴다.

use std::collections::BTreeSet;

pub use fluent_bundle::FluentArgs;
use fluent_bundle::{FluentBundle, FluentResource};
use fluent_syntax::ast::Entry;
use unic_langid::LanguageIdentifier;

/// 대체 언어. 모든 컴포넌트가 이 언어의 리소스를 가진다
const FALLBACK: &str = "en";

/// (언어 코드, Fluent 원문) 목록
pub type Sources = [(&'static str, &'static str)];

pub struct Translations {
    bundle: FluentBundle<FluentResource>,
}

impl Translations {
    /// 현재 언어([`current_language`])의 리소스를 쓰고, 없으면 영어를 쓴다.
    pub fn load(sources: &Sources) -> Self {
        Self::for_language(sources, &current_language())
    }

    /// `language`의 리소스를 쓰고, 없으면 영어를 쓴다. 바뀐 곳: 처음 켜기에서 고른 언어로 그 자리에서 글자를
    /// 바꾸려고 [`Translations::load`]에서 나눴다
    pub fn for_language(sources: &Sources, language: &str) -> Self {
        let (language, source) = sources
            .iter()
            .find(|(code, _)| *code == language)
            .or_else(|| sources.iter().find(|(code, _)| *code == FALLBACK))
            .copied()
            .expect("an English Fluent resource");
        Self::from_source(language, source)
    }

    /// 실제로 읽은 리소스의 언어 코드 (없는 언어를 달라고 했으면 대체 언어)
    pub fn language(&self) -> String {
        self.bundle
            .locales
            .first()
            .map(ToString::to_string)
            .unwrap_or_else(|| FALLBACK.to_owned())
    }

    pub fn from_source(language: &str, source: &str) -> Self {
        let language: LanguageIdentifier = language.parse().expect("valid language identifier");
        let resource = FluentResource::try_new(source.to_owned()).expect("valid Fluent resource");
        let mut bundle = FluentBundle::new(vec![language]);
        // GTK 레이블에 유니코드 방향 격리 문자가 끼지 않게 한다
        bundle.set_use_isolating(false);
        bundle
            .add_resource(resource)
            .expect("no duplicate Fluent messages");
        Self { bundle }
    }

    /// 메시지가 없으면 ID를 그대로 돌려준다.
    pub fn get(&self, id: &str) -> String {
        self.format(id, None)
    }

    pub fn get_with(&self, id: &str, args: &FluentArgs) -> String {
        self.format(id, Some(args))
    }

    fn format(&self, id: &str, args: Option<&FluentArgs>) -> String {
        let Some(pattern) = self
            .bundle
            .get_message(id)
            .and_then(|message| message.value())
        else {
            return id.to_owned();
        };
        let mut errors = Vec::new();
        self.bundle
            .format_pattern(pattern, args, &mut errors)
            .into_owned()
    }
}

/// 고를 수 있는 표시 언어 하나
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    /// 번역 폴더 이름(i18n/<code>/)이자 [`Sources`]의 언어 코드
    pub code: &'static str,
    /// 세션의 LANG 값. 이미지가 만드는 로캘이어야 한다(image/mkosi.postinst.chroot의 locale.gen)
    pub locale: &'static str,
    /// 그 언어로 쓴 언어 이름
    pub name: &'static str,
}

/// 처음 켜기와 시스템 설정에서 고를 수 있는 표시 언어. 로그인 화면(bunt-greeter)이 번역을 가진 언어만 둔다.
/// 계정 만들기 서비스(buntd-setup)도 이 목록에 있는 로캘만 시스템 언어로 받는다.
///
/// 첫째 언어는 시스템 언어를 정하지 않았을 때 뜨는 언어다([`language_index`], 로그인 화면 세션 greeter-session,
/// 사용자 세션 session). 바뀐 곳(2026-12-12 사용자 요청): 처음 켜는 사람이 한국어를 모를 수 있어 English를 맨 앞이자
/// 기본으로 두고 한국어, 简体中文 차례로 바꿨다. 전에는 한국어가 맨 앞이자 기본이었다
pub const LANGUAGES: [Language; 3] = [
    Language {
        code: "en",
        locale: "en_US.UTF-8",
        name: "English",
    },
    Language {
        code: "ko",
        locale: "ko_KR.UTF-8",
        name: "한국어",
    },
    Language {
        code: "zh-Hans",
        locale: "zh_CN.UTF-8",
        name: "简体中文",
    },
];

/// LC_ALL, LC_MESSAGES, LANG 순으로 찾은 로캘의 언어 코드 (예: "ko_KR.UTF-8" → "ko")
pub fn current_language() -> String {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    language_code(&locale)
}

/// 로캘 이름(또는 언어 코드)을 번역 폴더의 언어 코드로 바꾼다. 중국어는 글자체로 나눈다.
///
/// 바뀐 곳(2026-12-12, 처음 켜기에 简体中文을 넣음): 전에는 로캘의 앞 조각만 써서 zh_CN이 "zh"가 되어
/// i18n/zh-Hans/를 찾지 못했다. 간체(zh_CN·zh_SG)는 "zh-Hans", 번체(zh_TW·zh_HK·zh_MO)는 "zh-Hant"다
pub fn language_code(locale: &str) -> String {
    let language = locale.split(['_', '.', '@']).next().unwrap_or_default();
    if language != "zh" && !language.starts_with("zh-") {
        return language.to_owned();
    }
    // 이미 언어 코드(zh-Hans, zh-Hant)면 그대로 둔다
    if let Some(script) = language.strip_prefix("zh-") {
        return format!("zh-{script}");
    }
    let territory = locale
        .strip_prefix("zh_")
        .and_then(|rest| rest.split(['.', '@']).next())
        .unwrap_or_default();
    match territory {
        "TW" | "HK" | "MO" => "zh-Hant".to_owned(),
        _ => "zh-Hans".to_owned(),
    }
}

/// 언어 코드로 [`LANGUAGES`]에서 찾는다
pub fn language(code: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|language| language.code == code)
}

/// 언어 코드의 [`LANGUAGES`] 차례. 목록에 없는 언어(정하지 않은 C 로캘 포함)는 첫째(English)다
pub fn language_index(code: &str) -> usize {
    LANGUAGES
        .iter()
        .position(|language| language.code == code)
        .unwrap_or(0)
}

/// 모든 언어의 리소스가 같은 메시지를 가지는지 확인한다. 컴포넌트의 테스트에서 쓴다.
pub fn check_same_messages(sources: &Sources) -> Result<(), String> {
    let mut languages = sources
        .iter()
        .map(|(code, source)| (code, message_ids(source)));
    let Some((first_code, first_ids)) = languages.next() else {
        return Ok(());
    };
    for (code, ids) in languages {
        if ids != first_ids {
            let only_first: Vec<_> = first_ids.difference(&ids).collect();
            let only_other: Vec<_> = ids.difference(&first_ids).collect();
            return Err(format!(
                "only in {first_code}: {only_first:?}, only in {code}: {only_other:?}"
            ));
        }
    }
    Ok(())
}

fn message_ids(source: &str) -> BTreeSet<String> {
    let resource = FluentResource::try_new(source.to_owned()).expect("valid Fluent resource");
    resource
        .entries()
        .filter_map(|entry| match entry {
            Entry::Message(message) => Some(message.id.name.to_owned()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: &str = "hello = Hello\ngreet = Hello, { $name }\n";
    const KO: &str = "hello = 안녕하세요\ngreet = { $name }님, 안녕하세요\n";

    #[test]
    fn language_comes_from_the_locale_name() {
        assert_eq!(language_code("ko_KR.UTF-8"), "ko");
        assert_eq!(language_code("en_US"), "en");
        assert_eq!(language_code("C.UTF-8"), "C");
        assert_eq!(language_code(""), "");
    }

    #[test]
    fn chinese_is_split_by_script() {
        assert_eq!(language_code("zh_CN.UTF-8"), "zh-Hans");
        assert_eq!(language_code("zh_SG.UTF-8"), "zh-Hans");
        assert_eq!(language_code("zh"), "zh-Hans");
        assert_eq!(language_code("zh_TW.UTF-8"), "zh-Hant");
        assert_eq!(language_code("zh_HK"), "zh-Hant");
        assert_eq!(language_code("zh_MO.UTF-8@stroke"), "zh-Hant");
        assert_eq!(language_code("zh-Hans"), "zh-Hans");
        assert_eq!(language_code("zh-Hant"), "zh-Hant");
        // 비슷하게 시작하는 다른 언어는 그대로다
        assert_eq!(language_code("zu_ZA.UTF-8"), "zu");
    }

    #[test]
    fn every_listed_language_maps_back_to_its_code() {
        for language in LANGUAGES {
            assert_eq!(language_code(language.locale), language.code);
            assert_eq!(super::language(language.code), Some(&language));
            assert!(language.locale.ends_with(".UTF-8"), "{}", language.locale);
        }
        assert_eq!(super::language("fr"), None);
    }

    /// 정하지 않은 시스템은 목록의 첫째 언어로 뜨고, 번역이 없는 글도 같은 언어로 물러나야 한 화면에 두 언어가 섞이지 않는다
    #[test]
    fn the_first_listed_language_is_english_and_the_fallback() {
        assert_eq!(LANGUAGES[0].code, FALLBACK);
        assert_eq!(LANGUAGES[0].locale, "en_US.UTF-8");
        let codes: Vec<&str> = LANGUAGES.iter().map(|language| language.code).collect();
        assert_eq!(codes, ["en", "ko", "zh-Hans"]);
    }

    #[test]
    fn unknown_languages_pick_the_first_listed_one() {
        for (index, language) in LANGUAGES.iter().enumerate() {
            assert_eq!(language_index(language.code), index);
        }
        assert_eq!(language_index(&language_code("C.UTF-8")), 0);
        assert_eq!(language_index(&language_code("")), 0);
        assert_eq!(language_index(&language_code("fr_FR.UTF-8")), 0);
        // 번체는 목록의 简体中文이 아니다
        assert_eq!(language_index(&language_code("zh_TW.UTF-8")), 0);
        assert_eq!(language_index(&language_code("ko_KR.UTF-8")), 1);
        assert_eq!(language_index(&language_code("zh_CN.UTF-8")), 2);
    }

    /// 고를 수 있는 언어의 로캘을 이미지가 만들지 않으면 그 언어를 골라도 C 로캘로 뜬다
    #[test]
    fn the_image_generates_every_listed_locale() {
        let script = include_str!("../../image/mkosi.postinst.chroot");
        let line = script
            .lines()
            .find(|line| line.contains("/etc/locale.gen") && line.starts_with("sed "))
            .expect("the locale.gen line");
        for language in LANGUAGES {
            let pattern = format!("({} UTF-8)", language.locale.replace('.', "\\."));
            assert!(
                line.contains(&pattern),
                "{} is not generated",
                language.locale
            );
        }
    }

    #[test]
    fn missing_message_falls_back_to_id() {
        let tr = Translations::from_source("en", EN);
        assert_eq!(tr.get("hello"), "Hello");
        assert_eq!(tr.get("no-such-message"), "no-such-message");
    }

    #[test]
    fn arguments_are_substituted() {
        let tr = Translations::from_source("ko", KO);
        let mut args = FluentArgs::new();
        args.set("name", "buntOS");
        assert_eq!(tr.get_with("greet", &args), "buntOS님, 안녕하세요");
    }

    #[test]
    fn differing_messages_are_reported() {
        assert!(check_same_messages(&[("ko", KO), ("en", EN)]).is_ok());
        assert!(check_same_messages(&[("ko", "hello = 안녕\n"), ("en", EN)]).is_err());
    }
}

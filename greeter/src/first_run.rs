// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 처음 켜기 설정 지원 (macOS 설정 지원, 설치기·복구 설계안 6.6절): ① 언어와 지역 ② Wi-Fi(장치가 있을 때)
//! ③ 컴퓨터 계정 생성(create.rs). 정규 계정이 없으면 로그인 화면 대신 뜬다. 공장 초기화 뒤에도 이 길로 온다.
//!
//! - 언어를 고르면 그 자리에서 카드 글자가 바뀐다: 그 언어의 번역을 읽어 단계 카드를 다시 만든다
//! - 시스템에 쓰는 일(언어, 시간대, Wi-Fi, 계정)은 모두 buntd-setup(org.buntos.Setup1)이 root로 하고, 정규 계정이
//!   없을 때만 받는다. 로그인 화면 사용자(_greetd)에게 polkit 권한을 더 주지 않는다
//! - 얼굴 등록은 계정을 만들어 로그인한 뒤 세션에서 한다(/usr/libexec/buntos/first-run). 얼굴 서비스는 부른 사람
//!   자신의 얼굴만 그 사람의 암호를 확인하고 등록하므로, 로그인 화면이 남의 얼굴을 등록하는 길을 새로 열지 않는다

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use bunt_greeter::setup::{self, InputSource};
use bunt_i18n::{FluentArgs, LANGUAGES, Translations};
use gtk4::{self as gtk, gio, glib, prelude::*};

use crate::{Shared, create, wifi};

/// 시간대를 읽고 바꾸는 timedated (목록과 지금 값은 로그인 화면 사용자도 읽을 수 있다)
const TIMEDATE: &str = "org.freedesktop.timedate1";
const TIMEDATE_PATH: &str = "/org/freedesktop/timedate1";
/// 언어·시간대를 바꾸는 데 기다리는 시간 (로캘 파일 쓰기·timedatectl)
const APPLY_TIMEOUT_MS: i32 = 30_000;
/// 단계 카드의 너비(시안 580px)와 둘레 여백
const CARD_WIDTH: i32 = 580;
const CARD_MARGIN: i32 = 32;

/// 단계
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Language,
    Wifi,
    Account,
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Self::Language => "language",
            Self::Wifi => "wifi",
            Self::Account => "account",
        }
    }
}

/// 보일 단계들. Wi-Fi 장치가 없으면 Wi-Fi 단계를 건너뛴다
pub fn steps(has_wifi: bool) -> Vec<Step> {
    if has_wifi {
        vec![Step::Language, Step::Wifi, Step::Account]
    } else {
        vec![Step::Language, Step::Account]
    }
}

/// 계정 카드(create.rs)가 처음 켜기에 묻는 것
pub trait Flow {
    /// 앞 단계로 돌아간다
    fn back(&self);
    /// 고른 입력 소스 (fcitx5 이름, ABC가 맨 앞)
    fn input_sources(&self) -> Vec<String>;
}

pub struct FirstRun {
    shared: Rc<Shared>,
    /// 단계 카드가 드는 자리
    stack: gtk::Stack,
    /// 카드 아래의 단계 점
    dots: gtk::Box,
    /// 고른 표시 언어 (LANGUAGES의 차례)
    language: Cell<usize>,
    /// 켠 입력 소스 (ABC는 늘 켠다)
    sources: RefCell<Vec<InputSource>>,
    /// 시간대 목록과 고른 시간대, 시스템의 지금 시간대 (timedated)
    zones: RefCell<Vec<String>>,
    zone: RefCell<Option<String>>,
    system_zone: RefCell<Option<String>>,
    /// 시스템 언어로 이미 정한 로캘 (같으면 다시 바꾸지 않는다)
    applied_locale: RefCell<Option<String>>,
    /// Wi-Fi 장치의 NetworkManager 경로. 없으면 Wi-Fi 단계를 건너뛴다
    wifi_device: RefCell<Option<String>>,
    /// Wi-Fi 단계에서 이은 네트워크의 SSID (언어를 바꿔 카드를 다시 만들어도 남긴다)
    joined: RefCell<Option<Vec<u8>>>,
    step: Cell<Step>,
}

pub fn build(shared: &Rc<Shared>) -> gtk::Widget {
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(200)
        .hhomogeneous(false)
        .vhomogeneous(false)
        .interpolate_size(true)
        .build();
    // 바뀐 곳(2026-12-12 맥 VM 시험): GTK 4.20부터 스택은 넘기는 동안 overflow를 hidden으로 두고, 넘김이 끝까지
    // 가면 되돌리지 않는다(gtk_stack_transition_cb). 그래서 넘겨 온 카드(Wi-Fi, 계정)의 그림자가 스택 가장자리에서
    // 잘려 카드 뒤로 옅은 사각형이 남았다. 넘김이 끝나면 되돌린다
    stack.connect_transition_running_notify(|stack| {
        if !stack.is_transition_running() {
            stack.set_overflow(gtk::Overflow::Visible);
        }
    });
    let dots = gtk::Box::builder()
        .spacing(10)
        .halign(gtk::Align::Center)
        .css_classes(["setup-dots"])
        .build();
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(20)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    column.append(&stack);
    column.append(&dots);

    // 바뀐 곳(2026-12-12): 정하지 않은 시스템(C 로캘)은 목록의 첫째인 English를 고른 채로 연다(전에는 한국어)
    let language = bunt_i18n::language_index(&bunt_i18n::current_language());
    let system_zone = setup::system_timezone();
    let flow = Rc::new(FirstRun {
        shared: shared.clone(),
        stack,
        dots,
        language: Cell::new(language),
        sources: RefCell::new(InputSource::defaults_for(LANGUAGES[language].code)),
        zones: RefCell::default(),
        // 바뀐 곳(2026-12-12 맥 VM 시험): timedated를 기다리는 몇 초 동안 시간대가 "—"였다. /etc/localtime으로 바로 보인다
        zone: RefCell::new(system_zone.clone()),
        system_zone: RefCell::new(system_zone),
        // 이미 시스템 언어가 그 값이면 다시 쓰지 않는다
        applied_locale: RefCell::new(setup::system_lang()),
        wifi_device: RefCell::default(),
        joined: RefCell::default(),
        step: Cell::new(Step::Language),
    });
    flow.shared.set_language(LANGUAGES[language].code);
    flow.rebuild();

    // 시간대 목록과 Wi-Fi 장치는 읽는 대로 채운다
    let weak = Rc::downgrade(&flow);
    let preview = shared.preview;
    glib::spawn_future_local(async move {
        let zones = load_zones().await;
        // 미리 보기에서 Wi-Fi 장치가 없으면 예시 목록으로 Wi-Fi 단계를 보인다
        let device = wifi::wifi_device()
            .await
            .or_else(|| preview.then(|| wifi::PREVIEW_DEVICE.to_owned()));
        let Some(flow) = weak.upgrade() else {
            return;
        };
        if let Some((zones, current)) = zones {
            // timedated가 지금 시간대를 알려 주지 못하면 /etc/localtime에서 읽은 것을 그대로 둔다
            if let Some(current) = current {
                flow.zone.replace(Some(current.clone()));
                flow.system_zone.replace(Some(current));
            }
            flow.zones.replace(zones);
        }
        flow.wifi_device.replace(device);
        // 그 사이 다음 단계로 갔으면 치던 칸을 지우지 않게 보이는 카드는 두고 나머지만 다시 만든다
        flow.rebuild_cards(flow.step.get() != Step::Language);
    });

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&column)
        .build();
    // 처음 켜기 화면이 사는 동안 흐름도 산다
    scroller.connect_destroy(move |_| {
        let _ = &flow;
    });
    scroller.upcast()
}

/// timedated의 시간대 목록과 지금 시간대
async fn load_zones() -> Option<(Vec<String>, Option<String>)> {
    let bus = gio::bus_get_future(gio::BusType::System).await.ok()?;
    let zones = bus
        .call_future(
            Some(TIMEDATE),
            TIMEDATE_PATH,
            TIMEDATE,
            "ListTimezones",
            None,
            Some(glib::VariantTy::new("(as)").expect("valid D-Bus type")),
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await
        .ok()?
        .child_value(0)
        .get::<Vec<String>>()?;
    let current = bus
        .call_future(
            Some(TIMEDATE),
            TIMEDATE_PATH,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&(TIMEDATE, "Timezone").to_variant()),
            Some(glib::VariantTy::new("(v)").expect("valid D-Bus type")),
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await
        .ok()
        .and_then(|reply| reply.child_value(0).as_variant())
        .and_then(|value| value.get::<String>());
    Some((zones, current))
}

impl FirstRun {
    fn tr(&self) -> Rc<Translations> {
        self.shared.tr()
    }

    fn language_code(&self) -> &'static str {
        LANGUAGES[self.language.get()].code
    }

    fn has_wifi(&self) -> bool {
        self.wifi_device.borrow().is_some()
    }

    /// 단계 카드를 모두 지금 언어로 다시 만들고 지금 단계를 보인다
    fn rebuild(self: &Rc<Self>) {
        self.rebuild_cards(false);
    }

    /// 단계 카드를 다시 만든다. `keep_current`면 지금 보이는 카드는 그대로 둔다
    fn rebuild_cards(self: &Rc<Self>, keep_current: bool) {
        let steps = steps(self.has_wifi());
        // 장치가 사라졌으면(드묾) 다음 단계로
        if !steps.contains(&self.step.get()) {
            self.step.set(Step::Account);
        }
        let current = self.step.get();
        let transition = self.stack.transition_type();
        self.stack
            .set_transition_type(gtk::StackTransitionType::None);
        for step in [Step::Language, Step::Wifi, Step::Account] {
            let old = self.stack.child_by_name(step.name());
            if keep_current && step == current && old.is_some() {
                continue;
            }
            if let Some(old) = old {
                self.stack.remove(&old);
            }
            if !steps.contains(&step) {
                continue;
            }
            let view = match step {
                Step::Language => self.language_view(),
                Step::Wifi => {
                    let device = self.wifi_device.borrow().clone().unwrap_or_default();
                    wifi::view(&self.shared, self, device)
                }
                Step::Account => {
                    let flow: Rc<dyn Flow> = self.clone();
                    create::build(&self.shared, Rc::downgrade(&flow))
                }
            };
            self.stack.add_named(&view, Some(step.name()));
        }
        self.stack.set_visible_child_name(current.name());
        self.stack.set_transition_type(transition);
        self.update_dots();
    }

    fn update_dots(&self) {
        while let Some(child) = self.dots.first_child() {
            self.dots.remove(&child);
        }
        let steps = steps(self.has_wifi());
        let current = steps
            .iter()
            .position(|step| *step == self.step.get())
            .unwrap_or(0);
        for index in 0..steps.len() {
            let dot = gtk::Box::builder()
                .width_request(8)
                .height_request(8)
                .valign(gtk::Align::Center)
                .css_classes(["setup-dot"])
                .build();
            if index == current {
                dot.add_css_class("current");
            }
            self.dots.append(&dot);
        }
        let mut args = FluentArgs::new();
        args.set("step", current + 1);
        args.set("total", steps.len());
        self.dots
            .update_property(&[gtk::accessible::Property::Label(
                &self.tr().get_with("setup-step", &args),
            )]);
    }

    /// 다른 단계로 간다
    pub fn go(&self, step: Step) {
        self.step.set(step);
        self.stack.set_visible_child_name(step.name());
        self.update_dots();
    }

    /// 다음 단계
    pub fn forward(&self) {
        let steps = steps(self.has_wifi());
        if let Some(index) = steps.iter().position(|step| *step == self.step.get())
            && let Some(next) = steps.get(index + 1)
        {
            self.go(*next);
        }
    }

    /// 앞 단계
    fn backward(&self) {
        let steps = steps(self.has_wifi());
        if let Some(index) = steps.iter().position(|step| *step == self.step.get())
            && index > 0
        {
            self.go(steps[index - 1]);
        }
    }

    pub fn joined(&self) -> Option<Vec<u8>> {
        self.joined.borrow().clone()
    }

    pub fn set_joined(&self, ssid: Option<Vec<u8>>) {
        self.joined.replace(ssid);
    }

    /// 표시 언어를 바꾼다: 번역을 다시 읽고 카드를 다시 만든다. 입력 소스는 그 언어의 기본으로 돌린다
    fn pick_language(self: &Rc<Self>, index: usize) {
        if index == self.language.get() || index >= LANGUAGES.len() {
            return;
        }
        self.language.set(index);
        self.sources
            .replace(InputSource::defaults_for(self.language_code()));
        self.shared.set_language(self.language_code());
        self.rebuild();
    }

    fn input_source_names(&self, tr: &Translations) -> String {
        let names: Vec<String> = self
            .sources
            .borrow()
            .iter()
            .map(|source| tr.get(source_message(*source)))
            .collect();
        names.join(", ")
    }

    /// 입력 소스 하나를 켜고 끈다. 차례는 고르는 목록과 같다
    fn set_source(&self, source: InputSource, on: bool) {
        let mut sources = InputSource::choices_for(self.language_code());
        sources.retain(|item| {
            if *item == source {
                on
            } else {
                self.sources.borrow().contains(item)
            }
        });
        self.sources.replace(sources);
    }

    fn language_view(self: &Rc<Self>) -> gtk::Widget {
        let tr = self.tr();
        let card = card_box();
        card.append(&badge(
            "preferences-desktop-locale-symbolic",
            "setup-badge-language",
        ));
        card.append(&title(&tr.get("setup-language-title")));

        card.append(&section_label(&tr.get("setup-language-display")));
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["setup-list"])
            .build();
        for (index, language) in LANGUAGES.iter().enumerate() {
            let line = gtk::Box::builder()
                .spacing(12)
                .css_classes(["setup-language"])
                .build();
            let name = gtk::Label::builder()
                .label(language.name)
                .xalign(0.0)
                .hexpand(true)
                .build();
            // 한자를 그 언어의 글자 모양으로 그린다(간체는 SC 글꼴, style.css)
            name.add_css_class(&format!("setup-lang-{}", language.code.to_lowercase()));
            line.append(&name);
            let check = gtk::Image::from_icon_name("object-select-symbolic");
            check.set_visible(index == self.language.get());
            line.append(&check);
            if index == self.language.get() {
                line.add_css_class("picked");
            }
            list.append(&gtk::ListBoxRow::builder().child(&line).build());
        }
        let weak = Rc::downgrade(self);
        list.connect_row_activated(move |_, row| {
            if let Some(flow) = weak.upgrade() {
                flow.pick_language(row.index().max(0) as usize);
            }
        });
        card.append(&list);

        let region = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["setup-list", "setup-settings"])
            .margin_top(8)
            .build();
        region.append(&setting_row(&tr.get("setup-timezone"), &self.zone_choice()));
        region.append(&setting_row(
            &tr.get("setup-input-sources"),
            &self.input_choice(&tr),
        ));
        card.append(&region);

        let error = error_label();
        card.append(&error);
        let spinner = gtk::Spinner::builder().visible(false).build();
        let proceed = suggested(&tr.get("setup-continue"));
        let buttons = actions();
        buttons.append(&gtk::Box::builder().hexpand(true).build());
        buttons.append(&spinner);
        buttons.append(&proceed);
        card.append(&buttons);
        let weak = Rc::downgrade(self);
        proceed.connect_clicked(move |button| {
            if let Some(flow) = weak.upgrade() {
                flow.apply_language(button, &spinner, &error);
            }
        });
        card.upcast()
    }

    /// 시간대 고르기 (시스템 설정의 날짜와 시간처럼 이름으로 찾는다). 목록을 못 읽으면 지금 값만 보인다
    fn zone_choice(self: &Rc<Self>) -> gtk::Widget {
        let zones = self.zones.borrow();
        let zone = self.zone.borrow();
        if zones.is_empty() {
            return gtk::Label::builder()
                .label(zone.as_deref().unwrap_or("—"))
                .css_classes(["setup-value"])
                .build()
                .upcast();
        }
        let expression = gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            None::<gtk::Expression>,
            "string",
        );
        let names: Vec<&str> = zones.iter().map(String::as_str).collect();
        let dropdown = gtk::DropDown::builder()
            .model(&gtk::StringList::new(&names))
            .expression(&expression)
            .enable_search(true)
            .search_match_mode(gtk::StringFilterMatchMode::Substring)
            .valign(gtk::Align::Center)
            .build();
        if let Some(index) = zones.iter().position(|name| Some(name) == zone.as_ref()) {
            dropdown.set_selected(index as u32);
        }
        // 고른 값은 [계속]을 누를 때 시스템에 쓴다
        let weak = Rc::downgrade(self);
        dropdown.connect_selected_notify(move |dropdown| {
            let Some(flow) = weak.upgrade() else {
                return;
            };
            if let Some(item) = dropdown.selected_item().and_downcast::<gtk::StringObject>() {
                flow.zone.replace(Some(item.string().to_string()));
            }
        });
        dropdown.upcast()
    }

    /// 입력 소스: ABC는 늘 켜고, 두벌식과 병음을 켜고 끈다. 표시 언어의 입력 소스가 ABC 바로 다음이다
    fn input_choice(self: &Rc<Self>, tr: &Rc<Translations>) -> gtk::Widget {
        let options = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .build();
        let popover = gtk::Popover::builder().child(&options).build();
        let button = gtk::MenuButton::builder()
            .label(self.input_source_names(tr))
            .popover(&popover)
            .valign(gtk::Align::Center)
            .css_classes(["setup-value-button"])
            .build();
        for source in InputSource::choices_for(self.language_code()) {
            let check = gtk::CheckButton::builder()
                .label(tr.get(source_message(source)))
                .active(self.sources.borrow().contains(&source))
                .sensitive(source != InputSource::Abc)
                .build();
            let weak = Rc::downgrade(self);
            let tr = tr.clone();
            check.connect_toggled(glib::clone!(
                #[weak]
                button,
                move |check| {
                    if let Some(flow) = weak.upgrade() {
                        flow.set_source(source, check.is_active());
                        button.set_label(&flow.input_source_names(&tr));
                    }
                }
            ));
            options.append(&check);
        }
        button.upcast()
    }

    /// [계속]: 고른 언어와 시간대를 시스템에 쓰고 다음 단계로 간다
    fn apply_language(
        self: &Rc<Self>,
        button: &gtk::Button,
        spinner: &gtk::Spinner,
        error: &gtk::Label,
    ) {
        if self.shared.preview {
            self.forward();
            return;
        }
        let locale = LANGUAGES[self.language.get()].locale.to_owned();
        let zone = self.zone.borrow().clone();
        let set_locale = self.applied_locale.borrow().as_deref() != Some(locale.as_str());
        let set_zone = zone.is_some() && zone != *self.system_zone.borrow();
        if !set_locale && !set_zone {
            self.forward();
            return;
        }
        error.set_visible(false);
        button.set_sensitive(false);
        spinner.set_visible(true);
        spinner.set_spinning(true);
        let weak = Rc::downgrade(self);
        let (button, spinner, error) = (button.clone(), spinner.clone(), error.clone());
        glib::spawn_future_local(async move {
            let mut failure = None;
            if set_locale
                && let Err(err) = setup_call("SetLanguage", &(locale.as_str(),).to_variant()).await
            {
                failure = Some(("setup-language-error", err));
            }
            if failure.is_none()
                && set_zone
                && let Some(zone) = &zone
                && let Err(err) = setup_call("SetTimezone", &(zone.as_str(),).to_variant()).await
            {
                failure = Some(("setup-timezone-error", err));
            }
            let Some(flow) = weak.upgrade() else {
                return;
            };
            button.set_sensitive(true);
            spinner.set_spinning(false);
            spinner.set_visible(false);
            match failure {
                None => {
                    if set_locale {
                        flow.applied_locale.replace(Some(locale));
                    }
                    if set_zone {
                        flow.system_zone.replace(zone);
                    }
                    flow.forward();
                }
                Some((_, err)) if is_setup_error(&err, setup::ERROR_ACCOUNT_EXISTS) => {
                    // 그 사이에 다른 곳에서 계정이 생겼다
                    flow.shared.show_login();
                }
                Some((id, mut err)) => {
                    gio::DBusError::strip_remote_error(&mut err);
                    eprintln!("bunt-greeter: {id}: {}", err.message());
                    let mut args = FluentArgs::new();
                    args.set("error", err.message().to_owned());
                    error.set_text(&flow.tr().get_with(id, &args));
                    error.set_visible(true);
                }
            }
        });
    }
}

impl Flow for FirstRun {
    fn back(&self) {
        self.backward();
    }

    fn input_sources(&self) -> Vec<String> {
        self.sources
            .borrow()
            .iter()
            .map(|source| source.fcitx_name().to_owned())
            .collect()
    }
}

/// 입력 소스의 이름 (i18n/<언어>/bunt-greeter.ftl)
fn source_message(source: InputSource) -> &'static str {
    match source {
        InputSource::Abc => "setup-input-abc",
        InputSource::Hangul => "setup-input-hangul",
        InputSource::Pinyin => "setup-input-pinyin",
    }
}

/// buntd-setup의 메서드를 부른다 (답이 없는 것)
pub async fn setup_call(method: &str, args: &glib::Variant) -> Result<glib::Variant, glib::Error> {
    setup_call_with_timeout(method, args, APPLY_TIMEOUT_MS).await
}

pub async fn setup_call_with_timeout(
    method: &str,
    args: &glib::Variant,
    timeout_ms: i32,
) -> Result<glib::Variant, glib::Error> {
    let bus = gio::bus_get_future(gio::BusType::System).await?;
    bus.call_future(
        Some(setup::BUS_NAME),
        setup::OBJECT_PATH,
        setup::INTERFACE,
        method,
        Some(args),
        None,
        gio::DBusCallFlags::NONE,
        timeout_ms,
    )
    .await
}

/// buntd-setup이 돌려준 오류의 이름이 `name`(org.buntos.Setup1.Error.<name>)인지
pub fn is_setup_error(err: &glib::Error, name: &str) -> bool {
    setup_error_name(err).as_deref() == Some(name)
}

/// buntd-setup 오류의 끝 이름 (org.buntos.Setup1.Error 다음)
pub fn setup_error_name(err: &glib::Error) -> Option<String> {
    gio::DBusError::remote_error(err).and_then(|name| {
        name.strip_prefix(setup::ERROR_PREFIX)
            .and_then(|rest| rest.strip_prefix('.'))
            .map(str::to_owned)
    })
}

/// 단계 카드 (style.css의 setup-card). 너비는 시안과 같고 둘레에 여백을 둔다
pub fn card_box() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .width_request(CARD_WIDTH)
        .margin_top(CARD_MARGIN)
        .margin_bottom(CARD_MARGIN)
        .margin_start(CARD_MARGIN)
        .margin_end(CARD_MARGIN)
        .css_classes(["setup-card"])
        .build()
}

/// 카드 맨 위의 둥근 그림. `class`가 바탕색을 정한다
pub fn badge(icon: &str, class: &str) -> gtk::Widget {
    let badge = gtk::Box::builder()
        .width_request(60)
        .height_request(60)
        .halign(gtk::Align::Center)
        .css_classes(["setup-badge", class])
        .build();
    let image = gtk::Image::from_icon_name(icon);
    image.set_pixel_size(32);
    image.set_hexpand(true);
    badge.append(&image);
    badge.upcast()
}

pub fn title(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["setup-title"])
        .build()
}

fn section_label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .margin_top(14)
        .css_classes(["setup-section"])
        .build()
}

/// 이름과 값(고르는 단추)이 한 줄인 목록 행
fn setting_row(label: &str, value: &impl IsA<gtk::Widget>) -> gtk::ListBoxRow {
    let line = gtk::Box::builder().spacing(12).build();
    line.append(
        &gtk::Label::builder()
            .label(label)
            .xalign(0.0)
            .hexpand(true)
            .build(),
    );
    line.append(value);
    value
        .upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(label)]);
    gtk::ListBoxRow::builder()
        .child(&line)
        .activatable(false)
        .css_classes(["setup-setting"])
        .build()
}

/// 카드 맨 아래의 단추 줄 (뒤로는 왼쪽, 나아가는 단추는 오른쪽)
pub fn actions() -> gtk::Box {
    gtk::Box::builder()
        .spacing(10)
        .margin_top(18)
        .css_classes(["setup-actions"])
        .build()
}

/// 오류 문구. 받은 너비에서 줄을 바꾸고, 길어도 카드를 넓히지 않게 요구하는 너비는 작게 둔다
pub fn error_label() -> gtk::Label {
    gtk::Label::builder()
        .wrap(true)
        .max_width_chars(30)
        .xalign(0.0)
        .visible(false)
        .css_classes(["setup-error"])
        .build()
}

pub fn suggested(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .css_classes(["suggested-action"])
        .build()
}

/// 글자만 있는 단추 (뒤로)
pub fn plain(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .css_classes(["setup-link"])
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wifi_step_is_skipped_without_a_device() {
        assert_eq!(steps(true), vec![Step::Language, Step::Wifi, Step::Account]);
        assert_eq!(steps(false), vec![Step::Language, Step::Account]);
    }

    #[test]
    fn step_names_are_distinct() {
        let names: Vec<&str> = [Step::Language, Step::Wifi, Step::Account]
            .into_iter()
            .map(Step::name)
            .collect();
        for (index, name) in names.iter().enumerate() {
            assert!(!names[..index].contains(name));
        }
    }
}

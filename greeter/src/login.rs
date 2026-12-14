// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 로그인 화면 (macOS 26 로그인 창): 위에 날짜와 큰 시각, 아래에 사진, 이름, 암호 칸, 맨 아래에
//! 다시 시작·시스템 종료. 계정이 여럿이면 사진을 늘어놓고 고른다. 암호가 틀리면 칸이 흔들린다.
//! 암호가 맞으면 암호 칸과 단추가 사라지고 칸 자리에 로딩 막대가 나온다

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
    time::Duration,
};

use bunt_greeter::{
    account::User,
    greetd::{self, LoginError},
};
use bunt_i18n::FluentArgs;
use gtk4::{self as gtk, gio, glib, prelude::*};

// 날짜·시각과 AccountsService 읽기는 잠금 화면(bunt-lock)과 함께 쓰려고 clock.rs, accounts.rs로 옮겼다
use crate::{Shared, accounts::account_details, avatar, clock::clock};

const AVATAR_SIZE: i32 = 96;
/// 계정이 여럿일 때 늘어놓는 사진
const TILE_AVATAR_SIZE: i32 = 72;
/// 흔들기 애니메이션 길이 (data/style.css의 @keyframes shake와 같다)
const SHAKE: Duration = Duration::from_millis(450);
/// 로딩 막대의 너비 (macOS처럼 사진보다 조금 넓다)
const LOADING_WIDTH: i32 = 150;

struct Login {
    shared: Rc<Shared>,
    users: Vec<User>,
    selected: Cell<usize>,
    /// 사용자마다 (사진 틀, 이름 표, 고르는 단추)
    tiles: RefCell<Vec<(gtk::Box, gtk::Label, Option<gtk::Button>)>>,
    /// AccountsService에서 읽은 사용자마다의 (별칭, 사진)
    details: RefCell<Vec<(String, Option<PathBuf>)>>,
    entry: gtk::PasswordEntry,
    field: gtk::Box,
    /// 암호 칸과 로딩 막대가 번갈아 드는 자리
    slot: gtk::Stack,
    loading: gtk::ProgressBar,
    power: gtk::Box,
    go: gtk::Button,
    spinner: gtk::Spinner,
    message: gtk::Label,
}

pub fn build(shared: &Rc<Shared>, users: Vec<User>) -> gtk::Widget {
    let tr = &shared.tr();
    let view = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["greeter-login"])
        .build();
    view.append(&clock(tr));
    view.append(&gtk::Box::builder().vexpand(true).build());

    let entry = gtk::PasswordEntry::builder()
        .placeholder_text(tr.get("login-password-placeholder"))
        .show_peek_icon(false)
        .hexpand(true)
        .css_classes(["greeter-password"])
        .build();
    let go = gtk::Button::builder()
        .icon_name("go-next-symbolic")
        .tooltip_text(tr.get("login-submit"))
        .halign(gtk::Align::End)
        .valign(gtk::Align::Center)
        .visible(false)
        .css_classes(["greeter-go"])
        .build();
    let spinner = gtk::Spinner::builder()
        .halign(gtk::Align::End)
        .valign(gtk::Align::Center)
        .visible(false)
        .css_classes(["greeter-spinner"])
        .build();
    let field_overlay = gtk::Overlay::builder().child(&entry).build();
    field_overlay.add_overlay(&go);
    field_overlay.add_overlay(&spinner);
    let field = gtk::Box::builder()
        .halign(gtk::Align::Center)
        .width_request(220)
        .css_classes(["greeter-field"])
        .build();
    field.append(&field_overlay);
    let loading = loading_bar(shared);
    // 칸과 막대를 같은 자리에 둔다. 막대로 바뀌어도 사진과 이름이 움직이지 않는다
    let slot = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(150)
        .halign(gtk::Align::Center)
        .build();
    slot.add_child(&field);
    slot.add_child(&loading);
    let power = power_buttons(shared);
    // 안내가 나타나도 사진과 암호 칸이 움직이지 않게 빈 글로 자리를 잡아 둔다 (macOS)
    let message = gtk::Label::builder()
        .wrap(true)
        .justify(gtk::Justification::Center)
        .max_width_chars(48)
        .css_classes(["greeter-message"])
        .build();

    let count = users.len();
    let login = Rc::new(Login {
        shared: shared.clone(),
        details: RefCell::new(
            users
                .iter()
                .map(|user| (user.display_name().to_owned(), None))
                .collect(),
        ),
        users,
        selected: Cell::new(0),
        tiles: RefCell::default(),
        entry,
        field,
        slot,
        loading,
        power,
        go,
        spinner,
        message,
    });

    let account = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .css_classes(["greeter-account"])
        .build();
    if count == 0 {
        login.show_message(&tr.get("login-no-accounts"));
        login.slot.set_visible(false);
    } else {
        account.append(&login.user_tiles());
    }
    account.append(&login.slot);
    account.append(&login.message);
    view.append(&account);
    view.append(&login.power);

    login.connect();
    login.load_details();
    let weak = Rc::downgrade(&login);
    view.connect_map(move |_| {
        if let Some(login) = weak.upgrade() {
            login.entry.grab_focus();
        }
    });
    // 화면이 남아 있는 동안 상태를 붙든다
    view.connect_destroy(move |_| {
        let _ = &login;
    });
    view.upcast()
}

impl Login {
    /// 사진과 이름. 계정이 여럿이면 누를 수 있게 늘어놓는다
    fn user_tiles(self: &Rc<Self>) -> gtk::Box {
        let row = gtk::Box::builder()
            .spacing(28)
            .halign(gtk::Align::Center)
            .css_classes(["greeter-users"])
            .build();
        let several = self.users.len() > 1;
        let size = if several {
            TILE_AVATAR_SIZE
        } else {
            AVATAR_SIZE
        };
        for (index, user) in self.users.iter().enumerate() {
            let picture = avatar::avatar(user.display_name(), None, size);
            let name = gtk::Label::builder()
                .label(user.display_name())
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(18)
                .css_classes(["greeter-user-name"])
                .build();
            let tile = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(10)
                .build();
            tile.append(&picture);
            tile.append(&name);
            let button = several.then(|| {
                let button = gtk::Button::builder()
                    .child(&tile)
                    .css_classes(["greeter-user"])
                    .build();
                button.update_property(&[gtk::accessible::Property::Label(user.display_name())]);
                let weak = Rc::downgrade(self);
                button.connect_clicked(move |_| {
                    if let Some(login) = weak.upgrade() {
                        login.select(index);
                    }
                });
                row.append(&button);
                button
            });
            if button.is_none() {
                row.append(&tile);
            }
            self.tiles.borrow_mut().push((picture, name, button));
        }
        self.select(0);
        row
    }

    fn select(&self, index: usize) {
        self.selected.set(index);
        for (position, (_, _, button)) in self.tiles.borrow().iter().enumerate() {
            if let Some(button) = button {
                if position == index {
                    button.add_css_class("selected");
                } else {
                    button.remove_css_class("selected");
                }
            }
        }
        if let Some((name, _)) = self.details.borrow().get(index) {
            let mut args = FluentArgs::new();
            args.set("name", name.clone());
            self.entry
                .update_property(&[gtk::accessible::Property::Label(
                    &self.shared.tr().get_with("login-password-for", &args),
                )]);
        }
        self.entry.set_text("");
        self.hide_message();
        self.entry.grab_focus();
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.entry.connect_activate(move |_| {
            if let Some(login) = weak.upgrade() {
                login.submit();
            }
        });
        let weak = Rc::downgrade(self);
        self.go.connect_clicked(move |_| {
            if let Some(login) = weak.upgrade() {
                login.submit();
            }
        });
        let weak = Rc::downgrade(self);
        self.entry.connect_changed(move |entry| {
            if let Some(login) = weak.upgrade() {
                login
                    .go
                    .set_visible(!entry.text().is_empty() && !login.spinner.is_visible());
            }
        });
        // Esc는 친 암호를 지운다
        let escape = gtk::ShortcutController::new();
        let weak = Rc::downgrade(self);
        escape.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Escape"),
            Some(gtk::CallbackAction::new(move |_, _| {
                if let Some(login) = weak.upgrade() {
                    login.entry.set_text("");
                    login.hide_message();
                }
                glib::Propagation::Stop
            })),
        ));
        self.entry.add_controller(escape);
    }

    fn submit(self: &Rc<Self>) {
        let password = self.entry.text().to_string();
        let Some(user) = self.users.get(self.selected.get()) else {
            return;
        };
        if password.is_empty() || self.spinner.is_visible() {
            return;
        }
        self.set_busy(true);
        self.hide_message();
        let user = user.name.clone();
        let weak = Rc::downgrade(self);
        if self.shared.preview {
            // greetd 없이 화면만 볼 때는 늘 틀린 암호로 본다
            glib::timeout_add_local_once(Duration::from_millis(600), move || {
                if let Some(login) = weak.upgrade() {
                    login.failed(LoginError::Auth);
                }
            });
            return;
        }
        let (cmd, env) = crate::session();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || {
                let mut client = greetd::Client::from_env()?;
                greetd::login(&mut client, &user, &password, &cmd, &env)
            })
            .await
            .unwrap_or_else(|_| Err(LoginError::Failed("login thread panicked".into())));
            if let Some(login) = weak.upgrade() {
                match result {
                    Ok(()) => login.signed_in(),
                    Err(err) => login.failed(err),
                }
            }
        });
    }

    /// 암호가 맞았다. 암호 칸과 단추를 치우고 칸 자리에 로딩 막대를 띄운 뒤 끝난다
    fn signed_in(&self) {
        self.spinner.set_spinning(false);
        self.slot.set_visible_child(&self.loading);
        self.power.set_opacity(0.0);
        self.power.set_can_target(false);
        let selected = self.selected.get();
        for (index, (_, _, button)) in self.tiles.borrow().iter().enumerate() {
            // 다른 계정의 사진을 치워, 고른 사진이 막대 위 가운데에 온다
            if let Some(button) = button.as_ref().filter(|_| index != selected) {
                button.set_visible(false);
            }
        }
        self.shared.finish(&self.loading);
    }

    fn failed(&self, err: LoginError) {
        self.set_busy(false);
        self.entry.set_text("");
        self.entry.grab_focus();
        match err {
            LoginError::Auth => {
                eprintln!("bunt-greeter: authentication failed");
                self.shake();
                self.show_message(&self.shared.tr().get("login-wrong-password"));
            }
            LoginError::Failed(description) => {
                eprintln!("bunt-greeter: login failed: {description}");
                let mut args = FluentArgs::new();
                args.set("error", description);
                self.show_message(&self.shared.tr().get_with("login-failed", &args));
            }
        }
    }

    fn set_busy(&self, busy: bool) {
        self.entry.set_sensitive(!busy);
        self.spinner.set_visible(busy);
        self.spinner.set_spinning(busy);
        self.go.set_visible(!busy && !self.entry.text().is_empty());
        for (_, _, button) in self.tiles.borrow().iter() {
            if let Some(button) = button {
                button.set_sensitive(!busy);
            }
        }
    }

    fn shake(&self) {
        self.field.remove_css_class("shake");
        self.field.add_css_class("shake");
        let field = self.field.downgrade();
        glib::timeout_add_local_once(SHAKE, move || {
            if let Some(field) = field.upgrade() {
                field.remove_css_class("shake");
            }
        });
    }

    fn show_message(&self, text: &str) {
        self.message.set_text(text);
    }

    fn hide_message(&self) {
        self.message.set_text("");
    }

    /// 별칭과 사진을 AccountsService에서 읽어 바꾼다. 서비스가 없으면 /etc/passwd의 이름을 둔다
    fn load_details(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let names: Vec<String> = self.users.iter().map(|user| user.name.clone()).collect();
        glib::spawn_future_local(async move {
            let Ok(bus) = gio::bus_get_future(gio::BusType::System).await else {
                return;
            };
            for (index, name) in names.iter().enumerate() {
                let Some((real_name, icon)) = account_details(&bus, name).await else {
                    continue;
                };
                let Some(login) = weak.upgrade() else {
                    return;
                };
                login.update_user(index, real_name, icon);
            }
        });
    }

    fn update_user(&self, index: usize, real_name: String, icon: Option<PathBuf>) {
        let size = if self.users.len() > 1 {
            TILE_AVATAR_SIZE
        } else {
            AVATAR_SIZE
        };
        let fallback = self.users[index].display_name().to_owned();
        let name = if real_name.trim().is_empty() {
            fallback
        } else {
            real_name
        };
        if let Some((picture, label, button)) = self.tiles.borrow().get(index) {
            avatar::set_avatar(picture, &name, icon.as_deref(), size);
            label.set_text(&name);
            if let Some(button) = button {
                button.update_property(&[gtk::accessible::Property::Label(&name)]);
            }
        }
        if let Some(details) = self.details.borrow_mut().get_mut(index) {
            *details = (name, icon);
        }
        if index == self.selected.get() {
            let selected = self.selected.get();
            if let Some((name, _)) = self.details.borrow().get(selected) {
                let mut args = FluentArgs::new();
                args.set("name", name.clone());
                self.entry
                    .update_property(&[gtk::accessible::Property::Label(
                        &self.shared.tr().get_with("login-password-for", &args),
                    )]);
            }
        }
    }
}

/// 로그인에 성공한 뒤 암호 칸 자리에 나오는 로딩 막대
fn loading_bar(shared: &Shared) -> gtk::ProgressBar {
    let bar = gtk::ProgressBar::builder()
        .width_request(LOADING_WIDTH)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .css_classes(["greeter-loading"])
        .build();
    bar.update_property(&[gtk::accessible::Property::Label(
        &shared.tr().get("setup-signing-in"),
    )]);
    bar
}

/// 계정을 만들고 로그인한 뒤의 화면: 로그인 화면과 같은 자리에 사진, 이름, 로딩 막대를 띄우고 끝난다
pub fn show_signing_in(shared: &Rc<Shared>, name: &str) {
    let view = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["greeter-login"])
        .build();
    view.append(&clock(&shared.tr()));
    view.append(&gtk::Box::builder().vexpand(true).build());
    let account = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .css_classes(["greeter-account"])
        .build();
    let tile = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .halign(gtk::Align::Center)
        .build();
    tile.append(&avatar::avatar(name, None, AVATAR_SIZE));
    tile.append(
        &gtk::Label::builder()
            .label(name)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(18)
            .css_classes(["greeter-user-name"])
            .build(),
    );
    account.append(&tile);
    let loading = loading_bar(shared);
    let slot = gtk::Box::builder()
        .halign(gtk::Align::Center)
        .css_classes(["greeter-loading-slot"])
        .build();
    slot.append(&loading);
    account.append(&slot);
    view.append(&account);
    // 맨 아래 단추 줄은 보이지 않지만 자리를 차지해, 사진과 이름이 로그인 화면과 같은 자리에 온다
    let power = power_buttons(shared);
    power.set_opacity(0.0);
    power.set_can_target(false);
    view.append(&power);
    shared.show_view(&view);
    shared.finish(&loading);
}

/// 맨 아래의 다시 시작·시스템 종료 (logind. 로그인 화면은 활성 세션이라 polkit이 허락한다)
fn power_buttons(shared: &Rc<Shared>) -> gtk::Box {
    let row = gtk::Box::builder()
        .spacing(40)
        .halign(gtk::Align::Center)
        .css_classes(["greeter-power-row"])
        .build();
    for (icon, label, method) in [
        ("system-reboot-symbolic", "power-restart", "Reboot"),
        ("system-shutdown-symbolic", "power-off", "PowerOff"),
    ] {
        let text = shared.tr().get(label);
        let button = gtk::Button::builder()
            .icon_name(icon)
            .halign(gtk::Align::Center)
            .css_classes(["greeter-power"])
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&text)]);
        let weak: Weak<Shared> = Rc::downgrade(shared);
        button.connect_clicked(move |_| {
            let Some(shared) = weak.upgrade() else {
                return;
            };
            if shared.preview {
                eprintln!("bunt-greeter: preview: {method}");
                return;
            }
            glib::spawn_future_local(async move {
                let result = async {
                    let bus = gio::bus_get_future(gio::BusType::System).await?;
                    bus.call_future(
                        Some("org.freedesktop.login1"),
                        "/org/freedesktop/login1",
                        "org.freedesktop.login1.Manager",
                        method,
                        Some(&(false,).to_variant()),
                        None,
                        gio::DBusCallFlags::NONE,
                        -1,
                    )
                    .await
                }
                .await;
                if let Err(err) = result {
                    eprintln!("bunt-greeter: {method}: {}", err.message());
                }
            });
        });
        let item = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        item.append(&button);
        item.append(
            &gtk::Label::builder()
                .label(text)
                .css_classes(["greeter-power-label"])
                .build(),
        );
        row.append(&item);
    }
    row
}

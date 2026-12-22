// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 깨어 있기. 켜 두면 저절로 화면이 꺼지거나 잠들지 않고 전원 버튼은 화면만 끈다. 상태는 컴포지터 하나에
//! 있고(GetStayAwake, SetStayAwake) 제어 센터의 단추, 메뉴 막대의 잔, 시스템 설정의 배터리가 같은 스위치다.
//! 켜 둔 채 잊으면 배터리가 닳으므로 켜진 동안 메뉴 막대에 잔 아이콘이 보인다.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use bunt_i18n::Translations;
use gtk4::{self as gtk, gio, glib, prelude::*};

use crate::{
    extras::{self, Listeners, Menu},
    menubar::open_settings,
};

const NAME: &str = "org.buntos.Compositor";
const PATH: &str = "/org/buntos/Compositor";
const INTERFACE: &str = "org.buntos.Compositor1";
/// 켬: 김이 나는 잔. 끔: 빈 잔
pub const ON_ICON: &str = "org.buntos.StayAwake-symbolic";
pub const OFF_ICON: &str = "org.buntos.StayAwakeOff-symbolic";

/// 깨어 있기의 상태. 복제해도 같은 상태를 가리킨다
#[derive(Clone)]
pub struct StayAwake(Rc<Inner>);

struct Inner {
    /// 컴포지터가 GetStayAwake를 모르거나(예전 컴포지터) 아직 답하지 않았으면 None
    on: Cell<Option<bool>>,
    proxy: RefCell<Option<gio::DBusProxy>>,
    /// StayAwakeChanged 구독. 셸이 끝날 때까지 둔다
    subscription: RefCell<Option<gio::SignalSubscription>>,
    listeners: Listeners<StayAwake>,
}

impl StayAwake {
    pub fn start() -> Self {
        let state = Self(Rc::new(Inner {
            on: Cell::new(None),
            proxy: RefCell::default(),
            subscription: RefCell::default(),
            listeners: Listeners::default(),
        }));
        let this = state.clone();
        gio::DBusProxy::for_bus(
            gio::BusType::Session,
            gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES
                | gio::DBusProxyFlags::DO_NOT_CONNECT_SIGNALS,
            None,
            NAME,
            PATH,
            INTERFACE,
            gio::Cancellable::NONE,
            move |result| match result {
                Ok(proxy) => this.follow(proxy),
                Err(err) => eprintln!("bunt-shell: {NAME}: {err}"),
            },
        );
        state
    }

    /// 켜져 있는지. 컴포지터가 깨어 있기를 모르면 None
    pub fn current(&self) -> Option<bool> {
        self.0.on.get()
    }

    /// 켜고 끈다. 바뀐 상태는 컴포지터가 알린다(StayAwakeChanged)
    pub fn set(&self, on: bool) {
        let Some(proxy) = self.0.proxy.borrow().clone() else {
            return;
        };
        let this = self.clone();
        glib::spawn_future_local(async move {
            let args = (on,).to_variant();
            let reply = proxy
                .call_future(
                    "SetStayAwake",
                    Some(&args),
                    gio::DBusCallFlags::NO_AUTO_START,
                    2000,
                )
                .await;
            if let Err(err) = reply {
                eprintln!("bunt-shell: SetStayAwake: {err}");
                // 눌러 바뀐 단추를 실제 상태로 되돌린다
                this.notify();
            }
        });
    }

    pub fn subscribe(&self, listener: impl Fn(&StayAwake) + 'static) {
        listener(self);
        self.0.listeners.borrow_mut().push(Box::new(listener));
    }

    fn follow(&self, proxy: gio::DBusProxy) {
        let weak = Rc::downgrade(&self.0);
        // 프록시의 g-signal로는 컴포지터의 신호가 오지 않아(menubar.rs) 연결에 직접 구독한다
        let subscription = proxy.connection().subscribe_to_signal(
            Some(NAME),
            Some(INTERFACE),
            Some("StayAwakeChanged"),
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if let (Some((on,)), Some(inner)) =
                    (signal.parameters.get::<(bool,)>(), weak.upgrade())
                {
                    StayAwake(inner).update(Some(on));
                }
            },
        );
        self.0.subscription.replace(Some(subscription));
        // 컴포지터가 (다시) 뜨면 다시 읽는다
        let weak = Rc::downgrade(&self.0);
        proxy.connect_notify_local(Some("g-name-owner"), move |_, _| {
            if let Some(inner) = weak.upgrade() {
                StayAwake(inner).read();
            }
        });
        self.0.proxy.replace(Some(proxy));
        self.read();
    }

    fn read(&self) {
        let Some(proxy) = self.0.proxy.borrow().clone() else {
            return;
        };
        let this = self.clone();
        glib::spawn_future_local(async move {
            let reply = proxy
                .call_future(
                    "GetStayAwake",
                    None,
                    gio::DBusCallFlags::NO_AUTO_START,
                    2000,
                )
                .await;
            this.update(reply.ok().and_then(|reply| Some(reply.get::<(bool,)>()?.0)));
        });
    }

    fn update(&self, on: Option<bool>) {
        if self.0.on.replace(on) != on {
            self.notify();
        }
    }

    fn notify(&self) {
        for listener in self.0.listeners.borrow().iter() {
            listener(self);
        }
    }
}

/// 깨어 있기를 켜 둔 동안만 보이는 잔 아이콘. 누르면 끌 수 있다
pub fn extra(tr: &Rc<Translations>, stay_awake: &StayAwake) -> gtk::MenuButton {
    let image = gtk::Image::from_icon_name(ON_ICON);
    let menu = Menu::new();
    let button = extras::button(&image, &menu, &tr.get("cc-stay-awake"));
    let weak = button.downgrade();
    stay_awake.subscribe(move |stay_awake| {
        if let Some(button) = weak.upgrade() {
            button.set_visible(stay_awake.current() == Some(true));
        }
    });
    let (tr, stay_awake) = (tr.clone(), stay_awake.clone());
    menu.on_show(move |menu| {
        let setter = stay_awake.clone();
        menu.title_switch(
            &tr.get("cc-stay-awake"),
            stay_awake.current() == Some(true),
            move |on| setter.set(on),
        );
        menu.separator();
        menu.action(&tr.get("power-settings"), || open_settings(Some("battery")));
    });
    button
}

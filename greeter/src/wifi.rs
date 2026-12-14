// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 처음 켜기의 Wi-Fi 단계: 둘레의 네트워크를 NetworkManager에서 읽어 보이고(읽기는 누구나 된다), 고른 네트워크에
//! 잇는 일은 buntd-setup(JoinWifi)이 root로 시스템 연결을 만들어 한다. 그래서 새 계정이 로그인해도 이어진다.
//! 잇지 않고 [나중에]로 넘어갈 수 있다. 회사·학교용(802.1X)과 숨은 네트워크는 아직 받지 않는다

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::{Rc, Weak},
    time::Duration,
};

use bunt_greeter::setup::{self, Security};
use bunt_i18n::FluentArgs;
use gtk4::{self as gtk, gio, glib, prelude::*};

use crate::{
    Shared,
    first_run::{self, FirstRun, Step},
};

const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// NMDeviceType의 Wi-Fi, NMDeviceState의 이어짐
const DEVICE_WIFI: u32 = 2;
const DEVICE_ACTIVATED: u32 = 100;
/// 목록을 다시 읽는 간격 (보는 동안만)
const REFRESH: Duration = Duration::from_secs(8);
/// buntd-setup이 연결을 기다리는 시간(90초)보다 조금 길게 기다린다
const JOIN_TIMEOUT_MS: i32 = 120_000;
/// 미리 보기(--preview)에서 Wi-Fi 장치가 없을 때 쓰는 가짜 장치. 이 장치는 예시 목록을 보인다
pub const PREVIEW_DEVICE: &str = "preview";

/// 둘레의 Wi-Fi 네트워크 하나 (같은 이름은 가장 센 것 하나)
#[derive(Debug, Clone, PartialEq)]
pub struct Network {
    pub path: String,
    pub ssid: Vec<u8>,
    /// 신호 세기 0~100
    pub strength: u8,
    pub security: Security,
}

impl Network {
    pub fn name(&self) -> String {
        String::from_utf8_lossy(&self.ssid).into_owned()
    }
}

/// 이름이 같은 액세스 포인트는 가장 센 것만 남기고, 이은 것을 맨 앞에, 나머지는 센 차례로 놓는다.
/// 이름이 없는 것(숨은 네트워크)은 뺀다
pub fn arrange(points: Vec<Network>, joined: Option<&[u8]>) -> Vec<Network> {
    let mut best: Vec<Network> = Vec::new();
    for point in points.into_iter().filter(|point| !point.ssid.is_empty()) {
        match best.iter_mut().find(|known| known.ssid == point.ssid) {
            Some(known) if known.strength >= point.strength => {}
            Some(known) => *known = point,
            None => best.push(point),
        }
    }
    best.sort_by(|a, b| {
        let joined_a = Some(a.ssid.as_slice()) == joined;
        let joined_b = Some(b.ssid.as_slice()) == joined;
        joined_b
            .cmp(&joined_a)
            .then(b.strength.cmp(&a.strength))
            .then(a.name().cmp(&b.name()))
    });
    best
}

/// 미리 보기의 예시 네트워크
fn preview_networks() -> Vec<Network> {
    [
        ("buntOS", 90, Security::Personal),
        ("Cafe Guest", 60, Security::Open),
        ("Office", 45, Security::Enterprise),
        ("Neighbor 5G", 20, Security::Personal),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (name, strength, security))| Network {
        path: format!("/org/freedesktop/NetworkManager/AccessPoint/{index}"),
        ssid: name.as_bytes().to_vec(),
        strength,
        security,
    })
    .collect()
}

/// GNOME과 같은 구간으로 Wi-Fi 신호 아이콘을 고른다 (settings/src/network_manager.rs의 signal_icon과 같다)
fn signal_icon(strength: u8) -> &'static str {
    match strength {
        81.. => "network-wireless-signal-excellent-symbolic",
        56.. => "network-wireless-signal-good-symbolic",
        31.. => "network-wireless-signal-ok-symbolic",
        6.. => "network-wireless-signal-weak-symbolic",
        _ => "network-wireless-signal-none-symbolic",
    }
}

async fn system_bus() -> Option<gio::DBusConnection> {
    gio::bus_get_future(gio::BusType::System).await.ok()
}

async fn call(
    bus: &gio::DBusConnection,
    path: &str,
    interface: &str,
    method: &str,
    args: Option<&glib::Variant>,
    reply: &str,
) -> Option<glib::Variant> {
    bus.call_future(
        Some(NM),
        path,
        interface,
        method,
        args,
        Some(glib::VariantTy::new(reply).expect("valid D-Bus type")),
        gio::DBusCallFlags::NONE,
        -1,
    )
    .await
    .ok()
}

async fn property(
    bus: &gio::DBusConnection,
    path: &str,
    interface: &str,
    name: &str,
) -> Option<glib::Variant> {
    call(
        bus,
        path,
        PROPERTIES,
        "Get",
        Some(&(interface, name).to_variant()),
        "(v)",
    )
    .await?
    .child_value(0)
    .as_variant()
}

/// 첫 Wi-Fi 장치의 경로. NetworkManager가 없거나 Wi-Fi 장치가 없으면 None
pub async fn wifi_device() -> Option<String> {
    let bus = system_bus().await?;
    let devices = call(&bus, NM_PATH, NM, "GetDevices", None, "(ao)")
        .await?
        .child_value(0)
        .get::<Vec<glib::variant::ObjectPath>>()?;
    for device in devices {
        let kind = property(&bus, &device, DEVICE, "DeviceType")
            .await
            .and_then(|value| value.get::<u32>());
        if kind == Some(DEVICE_WIFI) {
            return Some(device.to_string());
        }
    }
    None
}

/// 장치가 지금 이어진 네트워크의 SSID
async fn connected_ssid(bus: &gio::DBusConnection, device: &str) -> Option<Vec<u8>> {
    let state = property(bus, device, DEVICE, "State").await?.get::<u32>()?;
    if state != DEVICE_ACTIVATED {
        return None;
    }
    let point = property(bus, device, WIRELESS, "ActiveAccessPoint")
        .await?
        .get::<glib::variant::ObjectPath>()?;
    if point.as_str() == "/" {
        return None;
    }
    property(bus, &point, ACCESS_POINT, "Ssid")
        .await?
        .get::<Vec<u8>>()
        .filter(|ssid| !ssid.is_empty())
}

async fn access_points(bus: &gio::DBusConnection, device: &str) -> Vec<Network> {
    let Some(paths) = call(bus, device, WIRELESS, "GetAllAccessPoints", None, "(ao)")
        .await
        .and_then(|reply| reply.child_value(0).get::<Vec<glib::variant::ObjectPath>>())
    else {
        return Vec::new();
    };
    let mut points = Vec::new();
    for path in paths {
        let Some(all) = call(
            bus,
            &path,
            PROPERTIES,
            "GetAll",
            Some(&(ACCESS_POINT,).to_variant()),
            "(a{sv})",
        )
        .await
        else {
            continue;
        };
        let dict = glib::VariantDict::new(Some(&all.child_value(0)));
        let number = |name: &str| dict.lookup::<u32>(name).ok().flatten().unwrap_or(0);
        points.push(Network {
            path: path.to_string(),
            ssid: dict
                .lookup::<Vec<u8>>("Ssid")
                .ok()
                .flatten()
                .unwrap_or_default(),
            strength: dict.lookup::<u8>("Strength").ok().flatten().unwrap_or(0),
            security: Security::from_flags(number("Flags"), number("WpaFlags"), number("RsnFlags")),
        });
    }
    points
}

/// 둘레를 다시 찾아 달라고 한다 (그 사이 목록은 그대로다). 막혀도 NetworkManager가 스스로 찾는다
async fn request_scan(bus: &gio::DBusConnection, device: &str) {
    let options: HashMap<String, glib::Variant> = HashMap::new();
    let _ = call(
        bus,
        device,
        WIRELESS,
        "RequestScan",
        Some(&(options,).to_variant()),
        "()",
    )
    .await;
}

struct WifiView {
    shared: Rc<Shared>,
    flow: Weak<FirstRun>,
    device: String,
    list: gtk::ListBox,
    error: gtk::Label,
    /// 잇지 않고 넘어가기. 이으면 숨기고 [계속]만 남긴다(시안)
    later: gtk::Button,
    proceed: gtk::Button,
    /// 목록에 보인 차례 그대로의 네트워크 (행의 차례로 찾는다)
    networks: RefCell<Vec<Network>>,
    /// 암호 칸을 연 네트워크
    open: RefCell<Option<Vec<u8>>>,
    /// 잇는 중인 네트워크
    joining: RefCell<Option<Vec<u8>>>,
    refresh: RefCell<Option<glib::SourceId>>,
}

pub fn view(shared: &Rc<Shared>, flow: &Rc<FirstRun>, device: String) -> gtk::Widget {
    let tr = shared.tr();
    let card = first_run::card_box();
    card.append(&first_run::badge(
        "network-wireless-symbolic",
        "setup-badge-wifi",
    ));
    card.append(&first_run::title(&tr.get("setup-wifi-title")));

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["setup-list"])
        .margin_top(14)
        .build();
    let searching = gtk::Label::builder()
        .label(tr.get("setup-wifi-searching"))
        .css_classes(["setup-status"])
        .margin_top(8)
        .margin_bottom(8)
        .build();
    list.set_placeholder(Some(&searching));
    // 목록이 길면 카드 안에서 움직인다
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(320)
        .child(&list)
        .build();
    card.append(&scroller);
    let error = first_run::error_label();
    card.append(&error);

    let back = first_run::plain(&tr.get("setup-back"));
    let later = gtk::Button::builder().label(tr.get("setup-later")).build();
    let proceed = first_run::suggested(&tr.get("setup-continue"));
    proceed.set_sensitive(flow.joined().is_some());
    later.set_visible(flow.joined().is_none());
    let buttons = first_run::actions();
    buttons.append(&back);
    buttons.append(&gtk::Box::builder().hexpand(true).build());
    buttons.append(&later);
    buttons.append(&proceed);
    card.append(&buttons);

    let view = Rc::new(WifiView {
        shared: shared.clone(),
        flow: Rc::downgrade(flow),
        device,
        list: list.clone(),
        error,
        later: later.clone(),
        proceed: proceed.clone(),
        networks: RefCell::default(),
        open: RefCell::default(),
        joining: RefCell::default(),
        refresh: RefCell::default(),
    });
    // 행을 누르거나 Enter를 치면 그 네트워크를 고른다
    let weak = Rc::downgrade(&view);
    list.connect_row_activated(move |_, row| {
        let Some(view) = weak.upgrade() else {
            return;
        };
        let picked = usize::try_from(row.index())
            .ok()
            .and_then(|index| view.networks.borrow().get(index).cloned());
        if let Some(network) = picked {
            view.pick(&network);
        }
    });
    let weak = Rc::downgrade(&view);
    back.connect_clicked(move |_| {
        if let Some(flow) = weak.upgrade().and_then(|view| view.flow.upgrade()) {
            flow.go(Step::Language);
        }
    });
    let weak = Rc::downgrade(&view);
    let next = move || {
        if let Some(flow) = weak.upgrade().and_then(|view| view.flow.upgrade()) {
            flow.forward();
        }
    };
    let skip = next.clone();
    later.connect_clicked(move |_| skip());
    proceed.connect_clicked(move |_| next());

    // 보는 동안만 목록을 읽는다
    let weak = Rc::downgrade(&view);
    card.connect_map(move |_| {
        if let Some(view) = weak.upgrade() {
            view.start();
        }
    });
    let weak = Rc::downgrade(&view);
    card.connect_unmap(move |_| {
        if let Some(view) = weak.upgrade()
            && let Some(source) = view.refresh.take()
        {
            source.remove();
        }
    });
    card.connect_destroy(move |_| {
        let _ = &view;
    });
    card.upcast()
}

impl WifiView {
    fn start(self: &Rc<Self>) {
        if self.device == PREVIEW_DEVICE {
            let joined = self.flow.upgrade().and_then(|flow| flow.joined());
            self.networks
                .replace(arrange(preview_networks(), joined.as_deref()));
            self.render();
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(bus) = system_bus().await else {
                return;
            };
            let Some(view) = weak.upgrade() else {
                return;
            };
            let device = view.device.clone();
            drop(view);
            request_scan(&bus, &device).await;
            if let Some(view) = weak.upgrade() {
                view.reload().await;
            }
        });
        let weak = Rc::downgrade(self);
        let source = glib::timeout_add_local(REFRESH, move || {
            let Some(view) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            // 암호를 치거나 잇는 동안에는 목록을 흔들지 않는다
            if view.open.borrow().is_none() && view.joining.borrow().is_none() {
                glib::spawn_future_local(async move { view.reload().await });
            }
            glib::ControlFlow::Continue
        });
        if let Some(old) = self.refresh.replace(Some(source)) {
            old.remove();
        }
    }

    async fn reload(self: Rc<Self>) {
        let Some(bus) = system_bus().await else {
            return;
        };
        let points = access_points(&bus, &self.device).await;
        let connected = connected_ssid(&bus, &self.device).await;
        let Some(flow) = self.flow.upgrade() else {
            return;
        };
        // 이미 이어져 있으면(전에 이은 네트워크 등) 그대로 [계속]할 수 있다
        if connected.is_some() {
            flow.set_joined(connected);
        }
        let joined = flow.joined();
        self.networks.replace(arrange(points, joined.as_deref()));
        self.render();
    }

    fn render(self: &Rc<Self>) {
        let tr = self.shared.tr();
        while let Some(row) = self.list.first_child() {
            self.list.remove(&row);
        }
        let joined = self.flow.upgrade().and_then(|flow| flow.joined());
        self.proceed.set_sensitive(joined.is_some());
        self.later.set_visible(joined.is_none());
        for network in self.networks.borrow().iter() {
            let is_joined = joined.as_deref() == Some(network.ssid.as_slice());
            let is_open = self.open.borrow().as_deref() == Some(network.ssid.as_slice());
            let is_joining = self.joining.borrow().as_deref() == Some(network.ssid.as_slice());
            let column = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .build();
            let line = gtk::Box::builder()
                .spacing(12)
                .css_classes(["setup-network"])
                .build();
            line.append(&gtk::Image::from_icon_name(signal_icon(network.strength)));
            line.append(
                &gtk::Label::builder()
                    .label(network.name())
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .build(),
            );
            if is_joining {
                let spinner = gtk::Spinner::builder().spinning(true).build();
                spinner.update_property(&[gtk::accessible::Property::Label(
                    &tr.get("setup-wifi-joining"),
                )]);
                line.append(&spinner);
            } else if is_joined {
                line.append(
                    &gtk::Label::builder()
                        .label(tr.get("setup-wifi-connected"))
                        .css_classes(["setup-value"])
                        .build(),
                );
            }
            if network.security.is_secured() {
                let lock = gtk::Image::from_icon_name("system-lock-screen-symbolic");
                lock.update_property(&[gtk::accessible::Property::Label(
                    &tr.get("setup-wifi-secured"),
                )]);
                line.append(&lock);
            }
            column.append(&line);
            if is_open && !is_joined {
                column.append(&self.password_box(network, is_joining));
            }
            let row = gtk::ListBoxRow::builder()
                .child(&column)
                .activatable(!is_open)
                .build();
            // 고른 줄만 파랗게 칠한다 (암호 칸은 목록 바탕 그대로, 시안)
            if is_open || is_joined {
                line.add_css_class("picked");
            }
            self.list.append(&row);
        }
    }

    /// 고른 네트워크 아래의 암호 칸과 [연결]
    fn password_box(self: &Rc<Self>, network: &Network, joining: bool) -> gtk::Widget {
        let tr = self.shared.tr();
        let line = gtk::Box::builder()
            .spacing(10)
            .css_classes(["setup-network-password"])
            .build();
        let label = gtk::Label::builder()
            .label(tr.get("setup-wifi-password"))
            .build();
        let entry = gtk::PasswordEntry::builder()
            .show_peek_icon(true)
            .hexpand(true)
            .sensitive(!joining)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label(
            &tr.get("setup-wifi-password"),
        )]);
        let join = gtk::Button::builder()
            .label(tr.get("setup-wifi-join"))
            .sensitive(!joining)
            .build();
        line.append(&label);
        line.append(&entry);
        line.append(&join);
        let weak = Rc::downgrade(self);
        let target = network.clone();
        let submit = glib::clone!(
            #[weak]
            entry,
            move || {
                if let Some(view) = weak.upgrade() {
                    view.join(&target, entry.text().to_string());
                }
            }
        );
        let on_enter = submit.clone();
        entry.connect_activate(move |_| on_enter());
        join.connect_clicked(move |_| submit());
        // 다시 그린 뒤에도 칠 수 있게 칸에 초점을 준다
        glib::idle_add_local_once(glib::clone!(
            #[weak]
            entry,
            move || {
                entry.grab_focus();
            }
        ));
        line.upcast()
    }

    fn pick(self: &Rc<Self>, network: &Network) {
        if self.joining.borrow().is_some() {
            return;
        }
        self.error.set_visible(false);
        let joined = self.flow.upgrade().and_then(|flow| flow.joined());
        if joined.as_deref() == Some(network.ssid.as_slice()) {
            return;
        }
        match network.security {
            Security::Enterprise => {
                self.fail(&self.shared.tr().get("setup-wifi-enterprise"));
            }
            Security::Open => self.join(network, String::new()),
            _ => {
                self.open.replace(Some(network.ssid.clone()));
                self.render();
            }
        }
    }

    fn fail(&self, message: &str) {
        self.error.set_text(message);
        self.error.set_visible(true);
    }

    fn join(self: &Rc<Self>, network: &Network, password: String) {
        if self.joining.borrow().is_some() {
            return;
        }
        // 암호 규칙은 buntd-setup이 한 번 더 본다
        if !setup::check_wifi_password(network.security, &password) {
            self.fail(&self.wrong_password(network));
            return;
        }
        self.error.set_visible(false);
        self.joining.replace(Some(network.ssid.clone()));
        self.render();
        let weak = Rc::downgrade(self);
        let network = network.clone();
        let device = self.device.clone();
        let preview = self.shared.preview;
        glib::spawn_future_local(async move {
            let result = if preview {
                glib::timeout_future(Duration::from_millis(800)).await;
                Ok(())
            } else {
                join_wifi(&device, &network.path, &password).await
            };
            let Some(view) = weak.upgrade() else {
                return;
            };
            view.joining.replace(None);
            match result {
                Ok(()) => {
                    view.open.replace(None);
                    if let Some(flow) = view.flow.upgrade() {
                        flow.set_joined(Some(network.ssid.clone()));
                    }
                }
                Err(err) => view.join_failed(&network, err),
            }
            view.render();
        });
    }

    fn wrong_password(&self, network: &Network) -> String {
        let mut args = FluentArgs::new();
        args.set("name", network.name());
        self.shared
            .tr()
            .get_with("setup-wifi-wrong-password", &args)
    }

    fn join_failed(&self, network: &Network, mut err: glib::Error) {
        let name = first_run::setup_error_name(&err).unwrap_or_default();
        gio::DBusError::strip_remote_error(&mut err);
        eprintln!("bunt-greeter: JoinWifi failed: {name} {}", err.message());
        let tr = self.shared.tr();
        match name.as_str() {
            setup::ERROR_ACCOUNT_EXISTS => self.shared.show_login(),
            setup::ERROR_UNSUPPORTED => self.fail(&tr.get("setup-wifi-enterprise")),
            setup::ERROR_WIFI_FAILED | setup::ERROR_INVALID_ARGUMENT
                if network.security.is_secured() =>
            {
                self.fail(&self.wrong_password(network));
            }
            _ => {
                let mut args = FluentArgs::new();
                args.set("error", err.message().to_owned());
                self.fail(&tr.get_with("setup-wifi-error", &args));
            }
        }
    }
}

async fn join_wifi(device: &str, access_point: &str, password: &str) -> Result<(), glib::Error> {
    let path = |value: &str| {
        glib::variant::ObjectPath::try_from(value)
            .map_err(|_| glib::Error::new(gio::IOErrorEnum::InvalidArgument, "not an object path"))
    };
    let args = (path(device)?, path(access_point)?, password).to_variant();
    first_run::setup_call_with_timeout("JoinWifi", &args, JOIN_TIMEOUT_MS)
        .await
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(ssid: &str, strength: u8) -> Network {
        Network {
            path: format!("/org/freedesktop/NetworkManager/AccessPoint/{strength}"),
            ssid: ssid.as_bytes().to_vec(),
            strength,
            security: Security::Personal,
        }
    }

    #[test]
    fn the_strongest_of_each_name_is_kept_and_hidden_ones_dropped() {
        let arranged = arrange(
            vec![
                network("home", 40),
                network("home", 80),
                network("", 99),
                network("cafe", 60),
            ],
            None,
        );
        let names: Vec<String> = arranged.iter().map(Network::name).collect();
        assert_eq!(names, ["home", "cafe"]);
        assert_eq!(arranged[0].strength, 80);
    }

    #[test]
    fn the_joined_network_comes_first() {
        let arranged = arrange(
            vec![network("strong", 90), network("mine", 20)],
            Some(b"mine".as_slice()),
        );
        assert_eq!(arranged[0].name(), "mine");
    }

    #[test]
    fn signal_icons_follow_the_strength() {
        assert_eq!(
            signal_icon(100),
            "network-wireless-signal-excellent-symbolic"
        );
        assert_eq!(signal_icon(56), "network-wireless-signal-good-symbolic");
        assert_eq!(signal_icon(0), "network-wireless-signal-none-symbolic");
    }
}

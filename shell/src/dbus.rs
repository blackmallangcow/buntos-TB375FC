// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! D-Bus 도우미. 메뉴 막대 항목이 시스템 서비스(UPower, BlueZ, NetworkManager)와 세션
//! 서비스(fcitx5)의 속성을 지켜보고 바꾸는 데 쓴다.

use std::{cell::Cell, rc::Rc};

use gtk4::{gio, glib, prelude::*};

/// 서비스의 객체 하나를 지켜본다. 처음 연결되면 한 번, 그 뒤로는 속성이 바뀌거나 서비스가
/// 켜지고 꺼질 때마다 changed를 부른다. 서비스가 꺼져 있으면 띄우고(D-Bus 활성화), 뜨지 않으면
/// 프록시의 name_owner()가 None이다. 프록시는 셸이 끝날 때까지 산다.
pub fn watch(
    bus: gio::BusType,
    name: &str,
    path: &str,
    interface: &str,
    changed: impl Fn(&gio::DBusProxy) + 'static,
) {
    let (name, path, interface) = (name.to_owned(), path.to_owned(), interface.to_owned());
    glib::spawn_future_local(async move {
        match gio::bus_get_future(bus).await {
            Ok(connection) => watch_on(&connection, &name, &path, &interface, changed).await,
            Err(err) => eprintln!("bunt-shell: {name}: {err}"),
        }
    });
}

/// watch와 같되 버스 연결을 받는다. 시험은 개인 버스의 연결을 준다
async fn watch_on(
    connection: &gio::DBusConnection,
    name: &str,
    path: &str,
    interface: &str,
    changed: impl Fn(&gio::DBusProxy) + 'static,
) {
    let proxy =
        |flags| gio::DBusProxy::new_future(connection, flags, None, Some(name), path, interface);
    let proxy = match proxy(gio::DBusProxyFlags::NONE).await {
        Ok(proxy) => Ok(proxy),
        // 띄우기가 제때 끝나지 않으면 GLib은 프록시도 만들지 않는다. 시동이 덜 끝났을 때 로그인하면 그렇다:
        // power-profiles-daemon은 multi-user.target 뒤에 떠서 버스가 기다리는 25초를 넘긴다. 띄우지 않는
        // 프록시로 다시 만들어, 나중에 뜨면 g-name-owner로 받는다
        Err(err) => {
            eprintln!("bunt-shell: {name}: {err}; waiting for it to appear");
            proxy(gio::DBusProxyFlags::DO_NOT_AUTO_START_AT_CONSTRUCTION).await
        }
    };
    let proxy = match proxy {
        Ok(proxy) => proxy,
        Err(err) => {
            eprintln!("bunt-shell: {name}: {err}");
            return;
        }
    };
    let changed = Rc::new(changed);
    let on_change = changed.clone();
    // 처리기가 프록시를 붙들어 프록시가 사라지지 않게 한다
    let keep = proxy.clone();
    proxy.connect_local("g-properties-changed", false, move |_| {
        on_change(&keep);
        None
    });
    let on_owner = changed.clone();
    proxy.connect_notify_local(Some("g-name-owner"), move |proxy, _| on_owner(proxy));
    changed(&proxy);
}

/// 버스 연결에서 서비스 이름을 셸이 끝날 때까지 지켜본다. 서비스가 (다시) 뜨면 appeared를, 꺼지거나
/// 연결이 닫히면 vanished를 부른다. 연결은 부르는 쪽이 gio::bus_get_future로 먼저 얻는다.
///
/// gio-rs의 이름 감시는 GLib이 사라짐 처리기에 연결 대신 NULL을 주면 unwrap에서 셸을 죽인다(gio 0.22의
/// vanished_closure). GLib은 버스에 붙지 못했을 때(gio::bus_watch_name)와 지켜보던 연결이 닫혔을 때
/// (버스 데몬이 끝나거나 다시 시작할 때) NULL을 준다. 앞의 것은 연결을 먼저 얻어 피하고, 뒤의 것은
/// 연결이 닫히면 GLib보다 먼저 감시를 멈춰 피한다. 공유 버스 연결은 닫히면 GLib이 셸을 SIGTERM으로
/// 끝낸다(exit-on-close). 셸에서는 gio-rs의 이름 감시를 직접 쓰지 않고 이것이나 watch_name_owner를 쓴다.
/// 돌려준 감시는 놓아도 멈추지 않는다(stop으로 멈춘다)
pub fn watch_name(
    bus: &gio::DBusConnection,
    name: &str,
    appeared: impl Fn(gio::DBusConnection) + 'static,
    vanished: impl Fn() + 'static,
) -> NameWatch {
    // 시스템 서비스 에이전트가 쓰도록 감시 방식과 이름 주인을 받는 watch_name_owner로 옮겼다
    watch_name_owner(
        bus,
        name,
        gio::BusNameWatcherFlags::NONE,
        move |connection, _| appeared(connection),
        vanished,
    )
}

/// watch_name과 같되 감시 방식(AUTO_START 등)을 고르고, appeared에 이름을 가진 연결의 고유 이름(owner)도
/// 준다. 시스템 서비스 에이전트(polkit, NetworkManager, BlueZ)는 이 이름으로 부른 쪽을 확인한다
pub fn watch_name_owner(
    bus: &gio::DBusConnection,
    name: &str,
    flags: gio::BusNameWatcherFlags,
    appeared: impl Fn(gio::DBusConnection, &str) + 'static,
    vanished: impl Fn() + 'static,
) -> NameWatch {
    let vanished = Rc::new(vanished);
    let unwatch: Rc<Unwatch> = Rc::default();
    let (stop, on_close) = (unwatch.clone(), vanished.clone());
    // 신호 처리기는 단 순서대로 불리므로, GLib이 감시를 시작하며 다는 closed 처리기보다 먼저 단다
    let closed = bus.connect_local("closed", false, move |_| {
        if let Some(unwatch) = stop.take() {
            unwatch();
            on_close();
        }
        None
    });
    let id = gio::bus_watch_name_on_connection(
        bus,
        name,
        flags,
        move |connection, _, owner| appeared(connection, owner),
        move |_, _| vanished(),
    );
    unwatch.set(Some(Box::new(move || gio::bus_unwatch_name(id))));
    NameWatch {
        bus: bus.clone(),
        unwatch,
        closed: Cell::new(Some(closed)),
    }
}

/// 이름 감시를 멈추는 일. 멈췄으면 None이다. gio의 이름 감시 번호(gio::dbus::WatcherId)는 밖에서 형
/// 이름으로 쓸 수 없어(gio::WatcherId는 다른 형이다) 그 번호를 쥔 닫힘으로 갖고 있는다
type Unwatch = Cell<Option<Box<dyn FnOnce()>>>;

/// watch_name, watch_name_owner의 감시
pub struct NameWatch {
    bus: gio::DBusConnection,
    unwatch: Rc<Unwatch>,
    /// 연결이 닫힐 때 감시를 멈추는 처리기
    closed: Cell<Option<glib::SignalHandlerId>>,
}

impl NameWatch {
    /// 감시를 멈춘다. 그 뒤로는 appeared도 vanished도 부르지 않는다. 여러 번 불러도 된다
    pub fn stop(&self) {
        if let Some(unwatch) = self.unwatch.take() {
            unwatch();
        }
        if let Some(handler) = self.closed.take() {
            self.bus.disconnect(handler);
        }
    }
}

/// 캐시된 속성 값
pub fn property<T: glib::variant::FromVariant>(proxy: &gio::DBusProxy, name: &str) -> Option<T> {
    proxy.cached_property(name)?.get()
}

/// 서비스가 떠 있는지
pub fn is_running(proxy: &gio::DBusProxy) -> bool {
    proxy.name_owner().is_some()
}

/// 속성을 바꾼다 (org.freedesktop.DBus.Properties.Set). 바뀐 값은 속성 변경 알림으로 돌아온다
pub fn set_property(proxy: &gio::DBusProxy, name: &str, value: glib::Variant) {
    let args = set_property_args(proxy.interface_name().as_str(), name, value);
    call(proxy, "org.freedesktop.DBus.Properties.Set", Some(&args));
}

/// Properties.Set의 인자 (ssv). 튜플의 to_variant가 값을 v로 한 번 감싼다. 예전에는 값을 미리
/// Variant::from_variant로 감싸 v 안에 v가 들어갔고, 서비스가 "Expected type 'b' but got 'v'"로
/// 거절했다(Bluetooth 켜기, Wi-Fi 켜기, 전원 모드)
fn set_property_args(interface: &str, name: &str, value: glib::Variant) -> glib::Variant {
    (interface, name, value).to_variant()
}

/// 메서드를 부르고 결과는 기다리지 않는다. 실패하면 기록만 남긴다
pub fn call(proxy: &gio::DBusProxy, method: &str, args: Option<&glib::Variant>) {
    let label = format!("{}.{method}", proxy.interface_name());
    proxy.call(
        method,
        args,
        gio::DBusCallFlags::NONE,
        -1,
        gio::Cancellable::NONE,
        move |result| {
            if let Err(err) = result {
                eprintln!("bunt-shell: {label}: {err}");
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        io::{BufRead, BufReader},
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
        sync::atomic::{AtomicUsize, Ordering},
        time::{Duration, Instant},
    };

    use super::*;

    const NAME: &str = "org.buntos.test.WatchName";
    /// 버스 데몬마다 소켓 폴더를 따로 둔다 (Drop이 폴더를 지운다)
    static NEXT_BUS: AtomicUsize = AtomicUsize::new(0);

    /// 시험 하나가 쓰는 버스 데몬. dbus-daemon이 설치되지 않았으면 None이다
    struct Bus {
        daemon: Child,
        dir: PathBuf,
        address: String,
    }

    impl Bus {
        fn start() -> Option<Self> {
            Self::start_with(|_| vec!["--session".into()])
        }

        /// NAME을 띄우려 하면 0.3초 뒤에 실패하는 버스. 띄운 프로그램이 이름을 얻지 않는다
        fn start_with_a_service_that_never_answers() -> Option<Self> {
            Self::start_with(|dir| {
                std::fs::write(
                    dir.join("late.service"),
                    format!("[D-BUS Service]\nName={NAME}\nExec=/bin/sleep 10\n"),
                )
                .unwrap();
                let config = dir.join("bus.conf");
                std::fs::write(
                    &config,
                    format!(
                        r#"<busconfig>
  <type>session</type>
  <listen>unix:dir={0}</listen>
  <servicedir>{0}</servicedir>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
  <limit name="service_start_timeout">300</limit>
</busconfig>"#,
                        dir.display()
                    ),
                )
                .unwrap();
                vec![format!("--config-file={}", config.display())]
            })
        }

        /// config는 소켓 폴더를 받아 버스 설정을 고르는 인자를 준다
        fn start_with(config: impl FnOnce(&Path) -> Vec<String>) -> Option<Self> {
            let dir = std::env::temp_dir().join(format!(
                "bunt-shell-test-{}-{}",
                std::process::id(),
                NEXT_BUS.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let spawned = Command::new("dbus-daemon")
                .args(config(&dir))
                .args(["--nofork", "--print-address"])
                .arg(format!("--address=unix:dir={}", dir.display()))
                .stdout(Stdio::piped())
                .spawn();
            let mut daemon = match spawned {
                Ok(daemon) => daemon,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    let _ = std::fs::remove_dir_all(&dir);
                    return None;
                }
                Err(err) => panic!("dbus-daemon: {err}"),
            };
            let mut address = String::new();
            if let Some(stdout) = daemon.stdout.take() {
                let _ = BufReader::new(stdout).read_line(&mut address);
            }
            let bus = Self {
                daemon,
                dir,
                address: address.trim().to_owned(),
            };
            assert!(!bus.address.is_empty(), "dbus-daemon did not start");
            Some(bus)
        }

        /// 연결은 이것을 부른 스레드의 기본 컨텍스트로 알림(닫힘 포함)을 보낸다
        fn connect(&self) -> gio::DBusConnection {
            gio::DBusConnection::for_address_sync(
                &self.address,
                gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                    | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
                None,
                gio::Cancellable::NONE,
            )
            .unwrap()
        }

        /// 데몬을 SIGKILL로 끝낸다. 이름 주인이 바뀐 것을 알리지 못한 채 연결이 닫힌다
        fn kill(&mut self) {
            self.daemon.kill().unwrap();
            self.daemon.wait().unwrap();
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// org.freedesktop.DBus의 메서드 (RequestName, ReleaseName)
    fn call_bus(connection: &gio::DBusConnection, method: &str, args: glib::Variant) {
        connection
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                method,
                Some(&args),
                None,
                gio::DBusCallFlags::NONE,
                -1,
                gio::Cancellable::NONE,
            )
            .unwrap();
    }

    #[test]
    fn watch_name_follows_restarts_and_survives_losing_the_bus() {
        let Some(mut bus) = Bus::start() else {
            eprintln!("dbus-daemon is not installed; skipping the name watch test");
            return;
        };
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let (watcher, service) = (bus.connect(), bus.connect());
                let events = Rc::new(RefCell::new(Vec::new()));
                let (appeared, vanished) = (events.clone(), events.clone());
                watch_name(
                    &watcher,
                    NAME,
                    move |_| appeared.borrow_mut().push("appeared"),
                    move || vanished.borrow_mut().push("vanished"),
                );
                let wait_for = |expected: &[&str]| {
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while events.borrow().as_slice() != expected {
                        assert!(
                            Instant::now() < deadline,
                            "{:?} != {expected:?}",
                            events.borrow()
                        );
                        if !context.iteration(false) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    }
                };
                // 처음에는 서비스가 없다
                wait_for(&["vanished"]);
                call_bus(&service, "RequestName", (NAME, 0u32).to_variant());
                wait_for(&["vanished", "appeared"]);
                // 서비스가 다시 시작한다
                call_bus(&service, "ReleaseName", (NAME,).to_variant());
                wait_for(&["vanished", "appeared", "vanished"]);
                call_bus(&service, "RequestName", (NAME, 0u32).to_variant());
                wait_for(&["vanished", "appeared", "vanished", "appeared"]);
                // 서비스가 떠 있는 채로 버스 데몬이 갑자기 끝난다. GLib이 사라짐 처리기에 NULL을 주는
                // 때라, 감시를 먼저 멈추지 않으면 gio-rs의 unwrap이 시험 프로세스를 죽인다
                bus.kill();
                let all = ["vanished", "appeared", "vanished", "appeared", "vanished"];
                wait_for(&all);
                assert!(watcher.is_closed());
                while context.iteration(false) {}
                assert_eq!(events.borrow().as_slice(), all);
            })
            .unwrap();
    }

    #[test]
    fn name_watches_give_the_owner_and_stop_when_asked() {
        let Some(mut bus) = Bus::start() else {
            eprintln!("dbus-daemon is not installed; skipping the name watch test");
            return;
        };
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let (watcher, service) = (bus.connect(), bus.connect());
                let owner = service.unique_name().expect("a unique name").to_string();
                let events = Rc::new(RefCell::new(Vec::<String>::new()));
                let (appeared, vanished) = (events.clone(), events.clone());
                let watch = watch_name_owner(
                    &watcher,
                    NAME,
                    gio::BusNameWatcherFlags::NONE,
                    move |_, owner| appeared.borrow_mut().push(format!("appeared {owner}")),
                    move || vanished.borrow_mut().push("vanished".into()),
                );
                let pump_until = |done: &dyn Fn() -> bool| {
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while !done() {
                        assert!(Instant::now() < deadline, "{:?}", events.borrow());
                        if !context.iteration(false) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    }
                };
                pump_until(&|| events.borrow().len() == 1);
                call_bus(&service, "RequestName", (NAME, 0u32).to_variant());
                pump_until(&|| events.borrow().len() == 2);
                let expected = ["vanished".to_owned(), format!("appeared {owner}")];
                assert_eq!(events.borrow().as_slice(), expected);
                // 앱 항목이 사라지면 감시를 멈춘다. 그 뒤로는 서비스가 끝나도, 버스 데몬이 끝나도 부르지 않는다
                watch.stop();
                watch.stop();
                call_bus(&service, "ReleaseName", (NAME,).to_variant());
                bus.kill();
                pump_until(&|| watcher.is_closed());
                while context.iteration(false) {}
                assert_eq!(events.borrow().as_slice(), expected);
            })
            .unwrap();
    }

    #[test]
    fn watch_follows_a_service_that_starts_after_the_bus_gave_up() {
        let Some(bus) = Bus::start_with_a_service_that_never_answers() else {
            eprintln!("dbus-daemon is not installed; skipping the late service test");
            return;
        };
        const PATH: &str = "/org/buntos/test";
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let (watcher, service) = (bus.connect(), bus.connect());
                let seen = Rc::new(RefCell::new(Vec::new()));
                let record = seen.clone();
                context.spawn_local(async move {
                    watch_on(&watcher, NAME, PATH, NAME, move |proxy| {
                        let mode = property::<String>(proxy, "Mode");
                        record.borrow_mut().push((is_running(proxy), mode));
                    })
                    .await;
                });
                let wait_for = |expected: (bool, Option<&str>)| {
                    let deadline = Instant::now() + Duration::from_secs(5);
                    let last = || seen.borrow().last().cloned();
                    while last()
                        .as_ref()
                        .map(|(running, mode)| (*running, mode.as_deref()))
                        != Some(expected)
                    {
                        assert!(Instant::now() < deadline, "{:?}", seen.borrow());
                        if !context.iteration(false) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    }
                };
                // 버스가 띄우기를 포기해도 지켜보기는 이어진다
                wait_for((false, None));
                // 서비스가 그 뒤에 뜬다. 속성도 읽힌다
                let node = gio::DBusNodeInfo::for_xml(&format!(
                    r#"<node><interface name="{NAME}">
                        <property name="Mode" type="s" access="read"/>
                    </interface></node>"#
                ))
                .unwrap();
                let interface = node.lookup_interface(NAME).unwrap();
                let _registration = service
                    .register_object(PATH, &interface)
                    .property(|_, _, _, _, _| "balanced".to_variant())
                    .build()
                    .unwrap();
                call_bus(&service, "RequestName", (NAME, 0u32).to_variant());
                wait_for((true, Some("balanced")));
                // 다시 꺼지면 그것도 안다
                call_bus(&service, "ReleaseName", (NAME,).to_variant());
                wait_for((false, None));
            })
            .unwrap();
    }

    #[test]
    fn property_values_are_wrapped_once() {
        let args = set_property_args("org.bluez.Adapter1", "Powered", true.to_variant());
        assert_eq!(args.type_().as_str(), "(ssv)");
        assert_eq!(
            args.print(true),
            "('org.bluez.Adapter1', 'Powered', <true>)"
        );
    }
}

// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! power-profiles-daemon의 저전력 모드. ActiveProfile이 power-saver인지를 따라간다. 프레임 바닥
//! (frame_floor.rs)이 그동안 GPU 클럭을 올리지 않는다.
//!
//! 이름은 시스템 설정처럼 org.freedesktop.UPower.PowerProfiles를 먼저, 답이 없으면 net.hadess.PowerProfiles를
//! 본다. 시작할 때와 ppd가 다시 뜰 때(NameOwnerChanged) 지금 값을 읽고, 그 뒤로는 PropertiesChanged를 따라간다.
//! 버스 일은 따로 도는 스레드가 맡고, 이벤트 루프는 원자 값만 읽는다. ppd가 없으면 늘 꺼져 있다.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use zbus::{MatchRule, blocking, message::Type as MessageType, zvariant::OwnedValue};

/// power-profiles-daemon의 (이름, 경로, 인터페이스). 새 이름을 먼저, 없으면 옛 이름을 쓴다
const PROFILES: [(&str, &str, &str); 2] = [
    (
        "org.freedesktop.UPower.PowerProfiles",
        "/org/freedesktop/UPower/PowerProfiles",
        "org.freedesktop.UPower.PowerProfiles",
    ),
    (
        "net.hadess.PowerProfiles",
        "/net/hadess/PowerProfiles",
        "net.hadess.PowerProfiles",
    ),
];

/// 저전력 모드의 프로필 이름인가
fn is_saver(profile: &str) -> bool {
    profile == "power-saver"
}

/// ppd의 저전력 모드를 따라가는 값
#[derive(Clone)]
pub struct PowerSaver(Arc<AtomicBool>);

impl PowerSaver {
    /// 시스템 버스에 붙어 따라가기 시작한다
    pub fn start() -> Self {
        let on = Arc::new(AtomicBool::new(false));
        let flag = on.clone();
        if let Err(err) = thread::Builder::new()
            .name("bunt-comp-power-saver".into())
            .spawn(move || run(flag))
        {
            tracing::warn!("failed to follow the power profile: {err}");
        }
        Self(on)
    }

    /// ppd가 저전력 모드다
    pub fn on(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// 버스 없이 정한 값으로 (시험)
    #[cfg(test)]
    pub fn fixed(on: bool) -> Self {
        Self(Arc::new(AtomicBool::new(on)))
    }

    /// 저전력 모드를 바꾼다 (시험)
    #[cfg(test)]
    pub fn set(&self, on: bool) {
        self.0.store(on, Ordering::Relaxed);
    }
}

/// 지금 프로필. ppd가 답하지 않으면 None
fn active_profile(
    connection: &blocking::Connection,
    (name, path, iface): (&str, &str, &str),
) -> Option<String> {
    let reply = connection
        .call_method(
            Some(name),
            path,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(iface, "ActiveProfile"),
        )
        .ok()?;
    let value: OwnedValue = reply.body().deserialize().ok()?;
    String::try_from(value).ok()
}

fn run(on: Arc<AtomicBool>) {
    let connection = match blocking::Connection::system() {
        Ok(connection) => connection,
        Err(err) => {
            tracing::warn!("no system bus; the power profile is not followed: {err}");
            return;
        }
    };
    let entry = PROFILES
        .into_iter()
        .find(|&entry| active_profile(&connection, entry).is_some())
        .unwrap_or(PROFILES[0]);
    let (name, path, iface) = entry;
    let refresh = {
        let connection = connection.clone();
        let on = on.clone();
        move || {
            let saver = active_profile(&connection, entry).is_some_and(|p| is_saver(&p));
            if on.swap(saver, Ordering::Relaxed) != saver {
                tracing::info!("power saver {}", if saver { "on" } else { "off" });
            }
        }
    };
    // 구독을 먼저 걸고 지금 값을 읽는다. 읽은 뒤에 걸면 그 사이에 바뀐 프로필을 다음 변경까지 놓친다
    // ppd가 다시 뜨면 지금 값을 읽는다
    let owner = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .and_then(|b| b.interface("org.freedesktop.DBus"))
        .and_then(|b| b.member("NameOwnerChanged"))
        .and_then(|b| b.arg(0, name))
        .map(|b| b.build())
        .and_then(|rule| blocking::MessageIterator::for_match_rule(rule, &connection, None));
    let changed = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(name)
        .and_then(|b| b.path(path))
        .and_then(|b| b.interface("org.freedesktop.DBus.Properties"))
        .and_then(|b| b.member("PropertiesChanged"))
        .and_then(|b| b.arg(0, iface))
        .map(|b| b.build())
        .and_then(|rule| blocking::MessageIterator::for_match_rule(rule, &connection, None));
    refresh();

    match owner {
        Ok(messages) => {
            let refresh = refresh.clone();
            let spawned = thread::Builder::new()
                .name("bunt-comp-power-saver-owner".into())
                .spawn(move || {
                    for _ in messages.flatten() {
                        refresh();
                    }
                });
            if let Err(err) = spawned {
                tracing::warn!("cannot follow {name} restarting: {err}");
            }
        }
        Err(err) => tracing::warn!("cannot follow {name} restarting: {err}"),
    }
    match changed {
        Ok(messages) => {
            for _ in messages.flatten() {
                refresh();
            }
        }
        Err(err) => tracing::warn!("cannot follow the power profile: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_power_saver_is_saving() {
        assert!(is_saver("power-saver"));
        assert!(!is_saver("balanced"));
        assert!(!is_saver("performance"));
        assert!(!is_saver(""));
    }
}

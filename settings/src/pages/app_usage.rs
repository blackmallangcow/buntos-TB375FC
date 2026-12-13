// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 배터리 화면의 "앱별 사용": 지금 CPU를 쓰는 앱과 끄기 단추.
//!
//! 따로 도는 수집기가 없다. 배터리 화면이 보이는 동안에만 3초마다 /proc를 한 번 읽고, 화면이 가려지거나 닫히면 멈춘다.
//! 프로세스는 앱 단위로 묶는다: Firefox의 "Web Content" 같은 자식 프로세스는 Firefox에 센다. 셸, 컴포지터, 입력기,
//! 사용자 서비스(소리, 열쇠 모음)는 "시스템"으로 보이고 끄기 단추가 없다. GPU 시간은 넣지 않았다: panthor는 프로세스별
//! GPU 시간을 profiling을 켤 때만 세는데, 켜 두면 전력을 더 쓴다.

use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Instant};

use gtk4::{self as gtk, gio, glib, prelude::*};

use super::Context;
use crate::widgets;

/// 화면에 보이는 앱 수
const SHOWN: usize = 8;
/// 다시 읽는 간격 (화면이 보이는 동안만)
const EVERY_SECS: u32 = 3;
/// /proc의 utime·stime 단위 (리눅스 arm64의 USER_HZ)
const TICKS_PER_SEC: f64 = 100.0;
/// 끄면 세션이 깨지는 것: 컴포지터, 셸, 입력기, 이 설정 앱, 세션 관리자
const SYSTEM: &[&str] = &[
    "bunt-comp",
    "bunt-shell",
    "bunt-settings",
    "bunt-lock",
    "fcitx5",
    "systemd",
    "(sd-pam)",
    "dbus-daemon",
    "greetd",
];
/// 앱을 띄우는 쪽. 이것들의 자식이 앱 하나의 뿌리다
const LAUNCHERS: &[&str] = &["systemd", "bunt-comp", "bunt-shell"];

/// /proc에서 읽은 프로세스 하나
#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    pub comm: String,
    /// 실행 파일 이름 (/proc/PID/exe의 끝)
    pub exe: Option<String>,
    /// 켜진 뒤 쓴 CPU 시간 (utime + stime, USER_HZ)
    pub ticks: u64,
}

/// 앱 하나로 묶은 프로세스들
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// 뿌리 프로세스
    pub root: i32,
    /// 뿌리의 실행 파일 이름(없으면 comm). 앱 목록에서 이름과 아이콘을 찾는 데 쓴다
    pub program: String,
    pub pids: Vec<i32>,
    pub ticks: u64,
    /// 사람이 끌 수 있는 앱이다 (시스템이 아니다)
    pub quittable: bool,
}

/// stat 한 줄에서 (ppid, comm, ticks)
fn parse_stat(stat: &str) -> Option<(i32, String, u64)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let comm = stat[open + 1..close].to_owned();
    let fields: Vec<&str> = stat.get(close + 2..)?.split(' ').collect();
    // 괄호 뒤: state(0) ppid(1) ... utime(11) stime(12)
    let ppid = fields.get(1)?.parse().ok()?;
    let ticks = fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?;
    Some((ppid, comm, ticks))
}

/// 이 사용자의 프로세스를 읽는다
pub fn read_procs() -> Vec<Proc> {
    use std::os::unix::fs::MetadataExt;
    let Ok(uid) = std::fs::metadata("/proc/self").map(|meta| meta.uid()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut procs = Vec::new();
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
            continue;
        };
        let path = entry.path();
        if std::fs::metadata(&path).map(|meta| meta.uid()).ok() != Some(uid) {
            continue;
        }
        let Some((ppid, comm, ticks)) = std::fs::read_to_string(path.join("stat"))
            .ok()
            .as_deref()
            .and_then(parse_stat)
        else {
            continue;
        };
        let exe = std::fs::read_link(path.join("exe")).ok().and_then(|exe| {
            exe.file_name().map(|name| {
                name.to_string_lossy()
                    .trim_end_matches(" (deleted)")
                    .to_owned()
            })
        });
        procs.push(Proc {
            pid,
            ppid,
            comm,
            exe,
            ticks,
        });
    }
    procs
}

/// 프로세스를 앱으로 묶는다. 뿌리는 부모가 이 사용자의 것이 아니거나(Firefox처럼 init에 맡겨진 것) 앱을 띄우는
/// 쪽(LAUNCHERS)인 가장 높은 조상이다. `me`는 이 설정 앱의 pid다
pub fn group(procs: &[Proc], me: i32) -> Vec<App> {
    let by_pid: HashMap<i32, &Proc> = procs.iter().map(|proc| (proc.pid, proc)).collect();
    let mut apps: HashMap<i32, App> = HashMap::new();
    for proc in procs {
        let mut root = proc;
        // 고리가 있어도 끝나게 깊이를 묶는다
        for _ in 0..64 {
            match by_pid.get(&root.ppid) {
                Some(parent) if !LAUNCHERS.contains(&parent.comm.as_str()) => root = parent,
                _ => break,
            }
        }
        let parent = by_pid.get(&root.ppid).map(|parent| parent.comm.as_str());
        // 사용자 서비스(systemd --user의 자식)와 컴포지터가 띄운 세션 부품(셸, 입력기)은 시스템이다
        let quittable = !SYSTEM.contains(&root.comm.as_str())
            && !matches!(parent, Some("systemd" | "bunt-comp"))
            && root.pid != me;
        let app = apps.entry(root.pid).or_insert_with(|| App {
            root: root.pid,
            program: root.exe.clone().unwrap_or_else(|| root.comm.clone()),
            pids: Vec::new(),
            ticks: 0,
            quittable,
        });
        app.pids.push(proc.pid);
        app.ticks += proc.ticks;
    }
    apps.into_values().collect()
}

/// 앞서 읽은 CPU 시간(`before`, pid별)과 견준 지금 CPU 사용(코어 하나 = 100%)
pub fn percent(app: &App, procs: &[Proc], before: &HashMap<i32, u64>, seconds: f64) -> f64 {
    if seconds <= 0.0 {
        return 0.0;
    }
    let used: u64 = procs
        .iter()
        .filter(|proc| app.pids.contains(&proc.pid))
        // 새로 뜬 프로세스는 이번 간격에 쓴 만큼만 셀 수 없으니 넣지 않는다
        .filter_map(|proc| {
            before
                .get(&proc.pid)
                .map(|old| proc.ticks.saturating_sub(*old))
        })
        .sum();
    used as f64 / TICKS_PER_SEC / seconds * 100.0
}

/// 앱 목록(.desktop)에서 실행 파일 이름으로 이름과 아이콘을 찾는다
fn app_info(program: &str) -> Option<gio::AppInfo> {
    gio::AppInfo::all().into_iter().find(|info| {
        info.executable()
            .file_name()
            .is_some_and(|name| name.to_string_lossy() == program)
    })
}

struct Shown {
    key: i32,
    row: gtk::ListBoxRow,
    value: gtk::Label,
}

struct State {
    rows: Vec<Shown>,
    before: HashMap<i32, u64>,
    at: Option<Instant>,
    source: Option<glib::SourceId>,
    names: HashMap<String, (String, Option<gio::Icon>)>,
}

/// "앱별 사용" 묶음을 만든다
pub fn group_widget(context: &Rc<Context>, column: &gtk::Box) {
    let tr = &context.tr;
    let list = widgets::group(
        column,
        Some(&tr.get("battery-apps")),
        Some(&tr.get("battery-apps-description")),
    );
    let state = Rc::new(RefCell::new(State {
        rows: Vec::new(),
        before: HashMap::new(),
        at: None,
        source: None,
        names: HashMap::new(),
    }));
    let context = context.clone();
    // 보이는 동안만 읽는다
    list.connect_map({
        let state = state.clone();
        let context = context.clone();
        move |list| {
            refresh(&context, list, &state);
            let weak = list.downgrade();
            let state2 = state.clone();
            let context = context.clone();
            let source = glib::timeout_add_seconds_local(EVERY_SECS, move || {
                let Some(list) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                refresh(&context, &list, &state2);
                glib::ControlFlow::Continue
            });
            if let Some(old) = state.borrow_mut().source.replace(source) {
                old.remove();
            }
        }
    });
    list.connect_unmap({
        let state = state.clone();
        move |_| {
            let mut state = state.borrow_mut();
            if let Some(source) = state.source.take() {
                source.remove();
            }
            // 다시 보이면 새로 견준다 (가려진 동안의 사용이 한꺼번에 잡히지 않게)
            state.before.clear();
            state.at = None;
        }
    });
}

fn refresh(context: &Rc<Context>, list: &gtk::ListBox, state: &Rc<RefCell<State>>) {
    let tr = &context.tr;
    let procs = read_procs();
    let now = Instant::now();
    let me = std::process::id() as i32;
    let mut apps = group(&procs, me);
    let (seconds, before) = {
        let state = state.borrow();
        (
            state.at.map(|at| now.duration_since(at).as_secs_f64()),
            state.before.clone(),
        )
    };
    // 처음 읽을 때는 견줄 것이 없어 켜진 뒤 쓴 시간으로 줄을 세운다
    let mut ranked: Vec<(App, Option<f64>)> = apps
        .drain(..)
        .map(|app| {
            let now_percent = seconds.map(|s| percent(&app, &procs, &before, s));
            (app, now_percent)
        })
        .collect();
    ranked.sort_by(|a, b| match (a.1, b.1) {
        (Some(x), Some(y)) => y.total_cmp(&x).then(b.0.ticks.cmp(&a.0.ticks)),
        _ => b.0.ticks.cmp(&a.0.ticks),
    });
    ranked.truncate(SHOWN);
    {
        let mut state = state.borrow_mut();
        state.before = procs.iter().map(|proc| (proc.pid, proc.ticks)).collect();
        state.at = Some(now);
    }
    let keys: Vec<i32> = ranked.iter().map(|(app, _)| app.root).collect();
    let same = state
        .borrow()
        .rows
        .iter()
        .map(|shown| shown.key)
        .eq(keys.iter().copied());
    if !same {
        let mut state_mut = state.borrow_mut();
        for shown in state_mut.rows.drain(..) {
            list.remove(&shown.row);
        }
        drop(state_mut);
        for (app, _) in &ranked {
            let shown = app_row(context, list, state, app);
            list.append(&shown.row);
            state.borrow_mut().rows.push(shown);
        }
    }
    let state = state.borrow();
    for ((app, now_percent), shown) in ranked.iter().zip(state.rows.iter()) {
        let total = super::battery::duration_text(tr, (app.ticks as f64 / TICKS_PER_SEC) as i64);
        let mut args = bunt_i18n::FluentArgs::new();
        args.set("total", total);
        let text = match now_percent {
            Some(p) => {
                args.set("percent", format!("{p:.0}"));
                tr.get_with("battery-apps-now", &args)
            }
            None => tr.get_with("battery-apps-total", &args),
        };
        shown.value.set_label(&text);
    }
}

fn app_row(
    context: &Rc<Context>,
    list: &gtk::ListBox,
    state: &Rc<RefCell<State>>,
    app: &App,
) -> Shown {
    let tr = &context.tr;
    let (name, icon) = state
        .borrow_mut()
        .names
        .entry(app.program.clone())
        .or_insert_with(|| match app_info(&app.program) {
            Some(info) => (info.display_name().to_string(), info.icon()),
            None => (app.program.clone(), None),
        })
        .clone();
    let content = gtk::Box::builder()
        .spacing(12)
        .valign(gtk::Align::Center)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(12)
        .margin_end(12)
        .build();
    let image = match &icon {
        Some(icon) => gtk::Image::from_gicon(icon),
        None => gtk::Image::from_icon_name("application-x-executable-symbolic"),
    };
    image.set_pixel_size(24);
    content.append(&image);
    let title = if app.quittable {
        name
    } else {
        let mut args = bunt_i18n::FluentArgs::new();
        args.set("name", name);
        tr.get_with("battery-apps-system", &args)
    };
    content.append(
        &gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["row-title"])
            .build(),
    );
    let value = gtk::Label::builder()
        .xalign(1.0)
        .css_classes(["row-value"])
        .build();
    content.append(&value);
    if app.quittable {
        let quit = gtk::Button::builder()
            .label(tr.get("battery-apps-quit"))
            .valign(gtk::Align::Center)
            .css_classes(["destructive-action"])
            .build();
        let pids = app.pids.clone();
        let root = app.root;
        let list = list.downgrade();
        let state = state.clone();
        let context = context.clone();
        quit.connect_clicked(move |button| {
            button.set_sensitive(false);
            quit_app(root, &pids);
            // 앱이 저장하고 닫을 틈을 두고 다시 읽는다
            let list = list.clone();
            let state = state.clone();
            let context = context.clone();
            glib::timeout_add_seconds_local_once(1, move || {
                if let Some(list) = list.upgrade() {
                    refresh(&context, &list, &state);
                }
            });
        });
        content.append(&quit);
    }
    let row = gtk::ListBoxRow::builder()
        .child(&content)
        .activatable(false)
        .selectable(false)
        .build();
    Shown {
        key: app.root,
        row,
        value,
    }
}

/// 앱을 끈다: 뿌리에 SIGTERM을 보낸다(Firefox는 세션을 저장하고 닫는다). 뿌리가 이미 없으면 남은 프로세스에 보낸다
fn quit_app(root: i32, pids: &[i32]) {
    let targets: Vec<String> = if std::path::Path::new(&format!("/proc/{root}")).exists() {
        vec![root.to_string()]
    } else {
        pids.iter().map(i32::to_string).collect()
    };
    let _ = std::process::Command::new("/usr/bin/kill")
        .arg("-TERM")
        .arg("--")
        .args(&targets)
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: i32, ppid: i32, comm: &str, ticks: u64) -> Proc {
        Proc {
            pid,
            ppid,
            comm: comm.into(),
            exe: None,
            ticks,
        }
    }

    #[test]
    fn stat_lines_with_spaces_and_parens_in_the_name_parse() {
        let stat = "2133649 (Isolated Web Co) S 2133246 2133163 2133163 0 -1 4194560 1 0 0 0 150 30 0 0 20 0 1";
        assert_eq!(
            parse_stat(stat),
            Some((2133246, "Isolated Web Co".into(), 180))
        );
        let odd = "7 (a) b (c)) R 1 7 7 0 -1 0 0 0 0 0 5 6 0 0";
        assert_eq!(parse_stat(odd), Some((1, "a) b (c)".into(), 11)));
    }

    #[test]
    fn child_processes_count_toward_their_app_and_session_parts_are_system() {
        // 101 systemd --user, 200 bunt-comp(부모는 greetd, 이 사용자 것이 아니다)
        let procs = [
            proc(101, 1, "systemd", 1),
            proc(110, 101, "pipewire", 50),
            proc(200, 90, "bunt-comp", 900),
            proc(201, 200, "bunt-shell", 300),
            proc(202, 200, "fcitx5", 20),
            // Firefox는 init에 맡겨졌다
            proc(300, 1, "firefox-esr", 400),
            proc(301, 300, "forkserver", 0),
            proc(302, 301, "Web Content", 600),
            // 셸이 띄운 앱
            proc(400, 201, "foot", 10),
            proc(500, 201, "bunt-settings", 5),
        ];
        let mut apps = group(&procs, 500);
        apps.sort_by_key(|app| app.root);
        let find = |root| apps.iter().find(|app| app.root == root).unwrap();
        let firefox = find(300);
        assert_eq!(firefox.ticks, 1000);
        assert_eq!(firefox.pids.len(), 3);
        assert!(firefox.quittable);
        assert!(find(400).quittable);
        // 시스템: 사용자 서비스, 컴포지터, 셸, 입력기, 이 설정 앱
        for root in [110, 200, 201, 202, 500] {
            assert!(!find(root).quittable, "{root}");
        }
    }

    #[test]
    fn now_counts_only_what_was_used_since_the_last_reading() {
        let procs = [
            proc(300, 1, "firefox-esr", 400),
            proc(302, 300, "Web Content", 650),
            proc(303, 300, "Web Content", 999),
        ];
        let apps = group(&procs, 1);
        let before = HashMap::from([(300, 380), (302, 600)]);
        // 3초에 70틱 = 코어 하나의 23%, 새로 뜬 303은 세지 않는다
        let p = percent(&apps[0], &procs, &before, 3.0);
        assert!((p - 70.0 / 3.0).abs() < 0.01, "{p}");
    }
}

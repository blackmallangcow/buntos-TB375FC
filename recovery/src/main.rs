// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! buntos-recovery: initramfs의 복구 화면과 그것이 쓰는 작은 도구들.
//!
//! - `menu`: 화면(DRM)과 키(evdev)를 잡고 메뉴를 띄운다. 디스크 일은 recovery-action(셸)에 맡긴다.
//!   끝나면 init이 할 일을 표준 출력 한 낱말(boot, reboot, poweroff)로 알린다. 화면이나 키를 열지 못하면
//!   1로 끝나고, init은 예전 셸 복구로 넘어간다.
//! - `keys-held`, `snapshot`, `slot`, `slot-keep`, `clear-recovery`, `share`: recovery-action이 부르는 도구.
//!   initramfs에는 btrfs-progs도, HTTP 서버도 없다.
//! - `install`: 설치 모드의 화면과 USB(fastboot 규약). 디스크 일은 install-action(셸)에 맡긴다. 끝나는 약속은 `menu`와 같다
//! - `gpt`, `feed`: install-action이 부르는 도구. 파티션 표를 고치고, 파일을 진행을 적어 가며 흘린다
//! - `preview`: 화면을 PNG로 그린다(문서, 시안 맞대기, QEMU 화면과 맞대기). `--facts`는 probe와 같은 꼴의 사실 파일이다

mod app;
mod canvas;
mod disk;
mod display;
mod facts;
mod fastboot;
mod ffs;
mod font;
mod gpt;
mod input;
mod install;
mod link;
mod lp;
mod png;
mod runner;
mod share;
mod text;
mod ui;

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use app::{App, Effect, Entry, Exit, Input, Screen};
use facts::{Facts, Item};

const USAGE: &str = "\
usage: buntos-recovery menu --entry auto|manual|bootloader|factory [--action PATH]
       buntos-recovery keys-held
       buntos-recovery snapshot SRC DSTDIR NAME [--rw]
       buntos-recovery subvol-create DIR NAME
       buntos-recovery subvol-delete PATH
       buntos-recovery subvol-ro PATH
       buntos-recovery purge PATH
       buntos-recovery trim MOUNT
       buntos-recovery slot MISC a|b
       buntos-recovery slot-keep MISC a|b
       buntos-recovery clear-recovery MISC
       buntos-recovery share DIR [--listen ADDR] [--model NAME]
       buntos-recovery install [--action PATH]
       buntos-recovery gpt status|apply DISK --from NAME --new NAME --gib N [--sector BYTES]
       buntos-recovery gpt save DISK FRONT BACK [--sector BYTES]
       buntos-recovery volume DEVICE
       buntos-recovery logical map SUPER PARTITION NAME
       buntos-recovery logical unmap NAME
       buntos-recovery feed FILE PROGRESS [--sha256 HEX]
       buntos-recovery preview SCREEN OUT.png [WxH] [--facts FILE]";

const DEFAULT_ACTION: &str = "/usr/libexec/buntos/recovery-action";
const DEFAULT_INSTALL_ACTION: &str = "/usr/libexec/buntos/install-action";
/// install-action이 오래 걸리는 일의 진행을 "<한 만큼> <전체>"로 적는 곳
const INSTALL_PROGRESS: &str = "/run/buntos/install/progress";
/// 사실 읽기가 이보다 오래 걸리면 아는 것 없이(다시 시도하기만) 띄운다
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
/// 움직이는 그림의 가장 짧은 틈(20fps). 한 장 그리는 데 오래 걸리면 그 두 배로 늘린다
const FRAME: Duration = Duration::from_millis(50);
/// 파일 꺼내기·터미널에서 USB 연결을 다시 보는 틈
const LINK_POLL: Duration = Duration::from_millis(500);
/// 설치 모드에서 움직이는 것이 없을 때 컴퓨터의 말을 살피는 틈
const NAP: Duration = Duration::from_millis(100);
/// 도는 고리가 한 바퀴 도는 시간
const SPIN_PERIOD: f32 = 1.2;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = match args.as_slice() {
        ["menu", rest @ ..] => menu(rest),
        ["keys-held"] => {
            return if input::held(input::KEY_VOLUMEDOWN) {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            };
        }
        ["snapshot", src, dst, name, rest @ ..] if rest.is_empty() || rest == ["--rw"] => {
            disk::snapshot(Path::new(src), Path::new(dst), name, rest.is_empty())
                .map_err(|e| format!("snapshot: {e}"))
        }
        // 바뀐 곳(2026-12-12, 설치기·복구 설계안 4.1b절): 공장 초기화의 서브볼륨 만들기·지우기·읽기 전용 보기와 fstrim
        ["subvol-create", dir, name] => {
            disk::create_subvolume(Path::new(dir), name).map_err(|e| format!("subvol-create: {e}"))
        }
        ["subvol-delete", path] => {
            disk::delete_subvolume(Path::new(path)).map_err(|e| format!("subvol-delete: {e}"))
        }
        ["subvol-ro", path] => disk::is_readonly(Path::new(path))
            .map(|ro| println!("ro={}", u8::from(ro)))
            .map_err(|e| format!("subvol-ro: {e}")),
        ["purge", path] => disk::purge(Path::new(path)).map_err(|e| format!("purge: {e}")),
        ["trim", mount] => disk::trim(Path::new(mount))
            .map(|n| println!("trimmed={n}"))
            .map_err(|e| format!("trim: {e}")),
        ["slot", misc, which] => set_slot(misc, which),
        ["slot-keep", misc, which] => keep_slot(misc, which),
        ["clear-recovery", misc] => disk::clear_recovery_command(Path::new(misc)).map(|cleared| {
            if cleared {
                println!("cleared");
            }
        }),
        ["share", dir, rest @ ..] => share(dir, rest),
        ["install", rest @ ..] => install(rest),
        ["gpt", what, disk, rest @ ..] => gpt_tool(what, disk, rest),
        ["volume", dev] => disk::volume(Path::new(dev))
            .map(|v| println!("kind={}\nlabel={}", v.kind, v.label))
            .map_err(|e| format!("{dev}: {e}")),
        ["logical", "map", disk, part, name] => {
            lp::map(Path::new(disk), part, name).map(|p| println!("{}", p.display()))
        }
        ["logical", "unmap", name] => lp::unmap(name),
        ["feed", file, progress, rest @ ..] => feed(file, progress, rest),
        ["preview", screen, out, rest @ ..] => {
            let (size, opts) = match rest {
                [s, o @ ..] if !s.starts_with("--") => (Some(*s), o),
                o => (None, o),
            };
            opt(opts, "--facts").and_then(|facts| preview(screen, out, size, facts))
        }
        _ => Err(USAGE.to_string()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("buntos-recovery: {e}");
            ExitCode::from(1)
        }
    }
}

/// `--key value` 꼴 인자 하나
fn opt<'a>(args: &[&'a str], key: &str) -> Result<Option<&'a str>, String> {
    let mut found = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == key {
            found = Some(
                *args
                    .get(i + 1)
                    .ok_or_else(|| format!("{key} needs a value"))?,
            );
            i += 2;
        } else if args[i].starts_with("--") && args.get(i + 1).is_some_and(|v| !v.starts_with("--"))
        {
            i += 2;
        } else {
            return Err(format!("unexpected argument {:?}\n{USAGE}", args[i]));
        }
    }
    Ok(found)
}

fn slot_arg(slot: &str) -> Result<usize, String> {
    disk::slot_index(slot).ok_or_else(|| format!("slot must be a or b, not {slot:?}"))
}

fn set_slot(misc: &str, slot: &str) -> Result<(), String> {
    let s = slot_arg(slot)?;
    let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let before = disk::set_slot(Path::new(misc), s, disk::booted_slot(&cmdline))?;
    println!("before={}", ["a", "b"][before]);
    Ok(())
}

/// slot(buntOS의 슬롯)이 활성이면 남은 횟수를 7로 되돌린다. 되돌렸으면 "before=<횟수>"를 낸다
fn keep_slot(misc: &str, slot: &str) -> Result<(), String> {
    if let Some(old) = disk::keep_slot(Path::new(misc), slot_arg(slot)?)? {
        println!("before={old}");
    }
    Ok(())
}

fn share(dir: &str, rest: &[&str]) -> Result<(), String> {
    let listen = opt(rest, "--listen")?.unwrap_or(share::DEFAULT_LISTEN);
    let model = facts::clean(opt(rest, "--model")?.unwrap_or("buntOS"), 32);
    let addr = listen
        .parse()
        .map_err(|e| format!("--listen {listen}: {e}"))?;
    share::serve(Path::new(dir), addr, &model).map_err(|e| format!("share {listen}: {e}"))
}

// --- 메뉴 ---------------------------------------------------------------------------------------------------------

fn menu(rest: &[&str]) -> Result<(), String> {
    let entry = match opt(rest, "--entry")? {
        Some("auto") => Entry::Auto,
        Some("manual") => Entry::Manual,
        Some("bootloader") => Entry::Bootloader,
        Some("factory") => Entry::Factory,
        other => {
            return Err(format!(
                "--entry auto|manual|bootloader|factory, not {other:?}"
            ));
        }
    };
    let action = opt(rest, "--action")?.unwrap_or(DEFAULT_ACTION).to_string();
    let entry_word = match entry {
        Entry::Auto => "auto",
        Entry::Manual => "manual",
        Entry::Bootloader => "bootloader",
        Entry::Factory => "factory",
    };
    // 화면, 키, 글꼴 가운데 하나라도 없으면 init이 셸 복구로 넘어간다
    let mut fonts = font::Fonts::load()?;
    let mut disp = display::Display::open().map_err(|e| format!("display: {e}"))?;
    let mut keys = input::Keys::open().map_err(|e| format!("keys: {e}"))?;
    eprintln!(
        "buntos-recovery: {} {}x{}",
        disp.name, disp.width, disp.height
    );

    let mut ui = Frames {
        canvas: canvas::Canvas::new(disp.width, disp.height),
        prev: Vec::new(),
        draw_cost: FRAME,
    };
    let actions = Actions {
        program: action,
        env: vec![("BUNTOS_RECOVERY_ENTRY", entry_word)],
    };
    let start = Instant::now();
    let facts = actions.probe();
    let mut app = App::new(facts, entry, start.elapsed());
    let mut job: Option<(runner::Job, Item, bool)> = None;
    // 바뀐 곳(2026-12-12): 이어 하는 공장 초기화는 진행 화면으로 시작해 곧바로 돌린다
    if entry == Entry::Factory {
        let _ = apply(Effect::Run(Item::Factory), &mut app, &mut job, &actions);
    }
    let mut link_up = usb_link_up();
    let mut next_link_poll = start.elapsed();
    let mut dirty = true;

    let exit = 'run: loop {
        let now = start.elapsed();
        let mut effects = Vec::new();
        if let Some((j, item, stopping)) = &job
            && let Some(done) = j.poll()
        {
            eprintln!(
                "buntos-recovery: {} finished ({:?}); {}{}",
                if *stopping {
                    item.stop_action().unwrap_or("?")
                } else {
                    item.action()
                },
                done.status,
                done.stdout.trim(),
                if done.stderr.trim().is_empty() {
                    String::new()
                } else {
                    format!(" / {}", done.stderr.trim())
                }
            );
            effects.push(app.finished(*item, *stopping, runner::outcome(&done), now));
            job = None;
        }
        if matches!(app.screen, Screen::Hold { .. }) && now >= next_link_poll {
            let up = usb_link_up();
            dirty |= up != link_up;
            link_up = up;
            next_link_poll = now + LINK_POLL;
        }
        effects.push(app.handle(Input::Tick, now));
        for e in effects {
            match apply(e, &mut app, &mut job, &actions) {
                Ok(d) => dirty |= d,
                Err(x) => break 'run x,
            }
        }

        let animating = matches!(
            app.screen,
            Screen::Working { .. }
                | Screen::Confirm {
                    held_since: Some(_)
                }
        );
        if dirty || animating {
            let anim = ui::Anim {
                spin: (start.elapsed().as_secs_f32() / SPIN_PERIOD).fract() * std::f32::consts::TAU,
                hold: app.hold_progress(start.elapsed()),
                link_up,
            };
            ui.show(&mut disp, |c| ui::draw(c, &mut fonts, &app, anim));
            dirty = false;
        }

        // 다음에 깨어날 때까지 키를 기다린다
        let now = start.elapsed();
        let mut wake: Option<Duration> = app.deadline();
        if animating || job.is_some() {
            wake = Some(wake.map_or(now + ui.frame(), |w| w.min(now + ui.frame())));
        }
        if matches!(app.screen, Screen::Hold { .. }) {
            wake = Some(wake.map_or(next_link_poll, |w| w.min(next_link_poll)));
        }
        let timeout = wake.map(|w| w.saturating_sub(now));
        let inputs = match keys.wait(timeout) {
            Ok(i) => i,
            Err(e) => {
                eprintln!("buntos-recovery: keys: {e}");
                std::thread::sleep(FRAME);
                Vec::new()
            }
        };
        let now = start.elapsed();
        for i in inputs {
            let e = app.handle(i, now);
            match apply(e, &mut app, &mut job, &actions) {
                Ok(d) => dirty |= d,
                Err(x) => break 'run x,
            }
        }
    };
    drop(keys);
    println!("{}", exit.word());
    Ok(())
}

struct Actions {
    program: String,
    env: Vec<(&'static str, &'static str)>,
}

impl Actions {
    fn start(&self, name: &str) -> runner::Job {
        eprintln!("buntos-recovery: running {} {name}", self.program);
        runner::Job::start(&self.program, &[name], &self.env)
    }

    /// 사실을 읽는다. 실패하거나 너무 오래 걸리면 아는 것 없이
    fn probe(&self) -> Facts {
        match self.start("probe").wait_for(PROBE_TIMEOUT) {
            Some(f) if f.ok() => Facts::parse(&f.stdout),
            Some(f) => {
                eprintln!(
                    "buntos-recovery: probe failed: {:?} {}",
                    f.status,
                    f.stderr.trim()
                );
                Facts::default()
            }
            None => {
                eprintln!("buntos-recovery: probe timed out");
                Facts::default()
            }
        }
    }
}

/// 할 일을 한다. 다시 그려야 하면 Ok(true), 끝내야 하면 Err(어떻게)
fn apply(
    e: Effect,
    app: &mut App,
    job: &mut Option<(runner::Job, Item, bool)>,
    actions: &Actions,
) -> Result<bool, Exit> {
    match e {
        Effect::None => Ok(false),
        Effect::Redraw => Ok(true),
        Effect::Run(item) => {
            *job = Some((actions.start(item.action()), item, false));
            Ok(true)
        }
        Effect::Stop(item) => {
            if let Some(stop) = item.stop_action() {
                *job = Some((actions.start(stop), item, true));
            }
            Ok(true)
        }
        Effect::Reprobe => {
            app.set_facts(actions.probe());
            Ok(true)
        }
        Effect::Exit(x) => Err(x),
    }
}

/// 그림판과 화면 사이: 바뀐 곳만 옮기고, 한 장 그리는 데 든 시간으로 움직임 틈을 정한다
struct Frames {
    canvas: canvas::Canvas,
    prev: Vec<u32>,
    draw_cost: Duration,
}

impl Frames {
    fn show(&mut self, disp: &mut display::Display, draw: impl FnOnce(&mut canvas::Canvas)) {
        let t = Instant::now();
        draw(&mut self.canvas);
        let damage = display::damage(&self.prev, &self.canvas);
        if let Err(e) = disp.present(&self.canvas, damage) {
            eprintln!("buntos-recovery: present: {e}");
        }
        self.prev.clone_from(&self.canvas.pixels);
        self.draw_cost = t.elapsed();
    }

    fn frame(&self) -> Duration {
        FRAME.max(self.draw_cost * 2)
    }
}

// --- 설치 모드 ------------------------------------------------------------------------------------------------------

/// 컴퓨터 쪽 스레드: 가젯을 띄우고 말마다 답한다
fn serve_usb(mut link: link::Link) {
    let slow = link.clone();
    let mut usb = match ffs::Usb::start("buntOS installer", |why| slow.usb_failed(why)) {
        Ok(u) => u,
        Err(e) => return link.usb_failed(&e),
    };
    let mut session = fastboot::Session::new();
    loop {
        if let Err(e) = session.step(&mut usb, &mut link) {
            eprintln!("buntos-recovery: usb: {e}");
        }
    }
}

fn install(rest: &[&str]) -> Result<(), String> {
    use install::{Act, Effect, Installer};

    let action = opt(rest, "--action")?.unwrap_or(DEFAULT_INSTALL_ACTION);
    let mut fonts = font::Fonts::load()?;
    let mut disp = display::Display::open().map_err(|e| format!("display: {e}"))?;
    let mut keys = input::Keys::open().map_err(|e| format!("keys: {e}"))?;
    let mut ui = Frames {
        canvas: canvas::Canvas::new(disp.width, disp.height),
        prev: Vec::new(),
        draw_cost: FRAME,
    };
    let link = link::Link::new();
    let to_computer = link.clone();
    std::thread::spawn(move || serve_usb(to_computer));

    let start = Instant::now();
    let (mut app, mut todo) = Installer::new(Duration::ZERO);
    let mut job: Option<runner::Job> = None;
    let mut drawn = None;
    let exit = 'run: loop {
        let mut queue: std::collections::VecDeque<Effect> = todo.drain(..).collect();
        while let Some(e) = queue.pop_front() {
            match e {
                Effect::Run(act) => {
                    eprintln!("buntos-recovery: running {action} {}", act.word());
                    let _ = std::fs::remove_file(INSTALL_PROGRESS);
                    let size = app.request.as_ref().map(|r| r.size.to_string());
                    let mut env = vec![("INSTALL_PROGRESS", INSTALL_PROGRESS)];
                    if let (Act::Prepare, Some(r), Some(size)) = (act, &app.request, &size) {
                        env.extend([
                            ("INSTALL_VERSION", r.version.as_str()),
                            ("INSTALL_SIZE", size.as_str()),
                            ("INSTALL_SHA256", r.sha256.as_str()),
                        ]);
                    }
                    job = Some(runner::Job::start(action, &[act.word()], &env));
                }
                Effect::Tell(state, detail) => link.set(state, &detail),
                Effect::Open => {
                    let f = &app.facts;
                    if let (Some(path), Some(r)) = (&f.image, &f.request)
                        && let Err(e) = link.receive(path, r.clone(), f.offset)
                    {
                        queue.extend(app.open_failed(format!("{}: {e}", path.display())));
                    }
                }
                Effect::Exit(x) => break 'run x,
            }
        }

        let now = start.elapsed();
        if let Some(done) = job.as_ref().and_then(runner::Job::poll) {
            eprintln!(
                "buntos-recovery: install step finished ({:?}); {} / {}",
                done.status,
                done.stdout.trim().replace('\n', " "),
                done.stderr.trim()
            );
            job = None;
            let e = app.finished(runner::outcome(&done), &done.stdout, now);
            link.set_board(&app.facts.board, app.facts.disk.as_deref());
            todo.extend(e);
            continue;
        }
        if job.is_some() {
            app.part = read_progress(INSTALL_PROGRESS);
        }
        todo.extend(app.tick(&link.look(), now));
        if !todo.is_empty() {
            continue;
        }

        let anim = ui::Anim {
            spin: (now.as_secs_f32() / SPIN_PERIOD).fract() * std::f32::consts::TAU,
            hold: app.hold_progress(now),
            link_up: usb_link_up(),
        };
        let shown = (app.screen.clone(), anim.link_up, app.facts.clone());
        if app.animating() || drawn.as_ref() != Some(&shown) {
            ui.show(&mut disp, |c| ui::draw_install(c, &mut fonts, &app, anim));
            drawn = Some(shown);
        }
        // 컴퓨터의 말은 키처럼 깨워 주지 않으므로 짧게 자며 살핀다
        let nap = if app.animating() { ui.frame() } else { NAP };
        match keys.wait(Some(nap)) {
            Ok(inputs) => {
                let now = start.elapsed();
                for i in inputs {
                    todo.extend(app.key(i, now));
                }
            }
            Err(e) => {
                eprintln!("buntos-recovery: keys: {e}");
                std::thread::sleep(FRAME);
            }
        }
    };
    println!("{}", exit.word());
    Ok(())
}

fn read_progress(path: &str) -> f32 {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut n = text.split_whitespace().map(str::parse::<f64>);
    match (n.next(), n.next()) {
        (Some(Ok(done)), Some(Ok(all))) if all > 0.0 => (done / all) as f32,
        _ => 0.0,
    }
}

fn gpt_tool(what: &str, disk: &str, rest: &[&str]) -> Result<(), String> {
    let (files, opts) = match (what, rest) {
        ("save", [front, back, o @ ..]) => (Some((front, back)), o),
        ("status" | "apply", o) => (None, o),
        _ => return Err(USAGE.into()),
    };
    let number = |key: &str, default: Option<u64>| match opt(opts, key)? {
        Some(v) => v
            .parse::<u64>()
            .map_err(|_| format!("{key} {v}: not a number")),
        None => default.ok_or_else(|| format!("{key} is missing")),
    };
    let write = what == "apply";
    let d = gpt::FileDisk::open(Path::new(disk), number("--sector", Some(512))?, write)
        .map_err(|e| format!("{disk}: {e}"))?;
    if let Some((front, back)) = files {
        let (f, b) = gpt::save(&d)?;
        return [(front, f), (back, b)]
            .into_iter()
            .try_for_each(|(p, data)| std::fs::write(p, data).map_err(|e| format!("{p}: {e}")));
    }
    let want = gpt::Want {
        from: opt(opts, "--from")?.ok_or("--from is missing")?,
        new: opt(opts, "--new")?.ok_or("--new is missing")?,
        bytes: number("--gib", None)?
            .checked_mul(1 << 30)
            .ok_or("--gib is too large")?,
    };
    let guid = gpt::random_guid().map_err(|e| format!("urandom: {e}"))?;
    let state = gpt::assess(&d, want, guid)?;
    if write {
        gpt::apply(&d, &state)?;
        d.reread()
            .map_err(|e| format!("{disk}: reread partitions: {e}"))?;
    }
    let s = gpt::Disk::sector(&d);
    let new = state.new_range();
    println!("state={}", state.word());
    println!(
        "new_first={}\nnew_bytes={}",
        new.first * s,
        new.sectors() * s
    );
    if let Some(c) = state.change() {
        println!("from_bytes={}", c.before.sectors() * s);
        println!("from_bytes_after={}", c.after.sectors() * s);
    }
    Ok(())
}

/// 파일을 표준 출력으로 흘리며 진행을 적는다. --sha256이면 흘리면서 해시도 맞춰 본다. 읽는 쪽이 먼저 끝나도 해시는 끝까지
/// 세어, 받은 파일이 틀린 것인지 푸는 쪽이 멈춘 것인지 가른다
fn feed(file: &str, progress: &str, rest: &[&str]) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};

    let want = opt(rest, "--sha256")?;
    let mut f = std::fs::File::open(file).map_err(|e| format!("{file}: {e}"))?;
    let total = f.metadata().map_err(|e| format!("{file}: {e}"))?.len();
    let mut out = std::io::stdout().lock();
    let mut hash = Sha256::new();
    let mut stopped = None;
    let mut buf = vec![0; 1 << 20];
    let mut done = 0u64;
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("{file}: {e}"))?;
        if n == 0 {
            break;
        }
        if stopped.is_none() {
            stopped = out.write_all(&buf[..n]).err();
        }
        match want {
            Some(_) => hash.update(&buf[..n]),
            None if stopped.is_some() => break,
            None => {}
        }
        done += n as u64;
        if done.is_multiple_of(16 << 20) || done == total {
            // 읽는 쪽이 반쯤 쓴 것을 보지 않게 이름을 바꿔 올린다
            let tmp = format!("{progress}.new");
            std::fs::write(&tmp, format!("{done} {total}\n"))
                .and_then(|()| std::fs::rename(&tmp, progress))
                .map_err(|e| format!("{progress}: {e}"))?;
        }
    }
    match want {
        Some(w) if link::hex(&hash.finalize()) != w => Err("image checksum mismatch".into()),
        _ => stopped
            .map_or_else(|| out.flush(), Err)
            .map_err(|e| format!("feed: {e}")),
    }
}

/// 컴퓨터가 USB 장치(가젯)를 잡았나
fn usb_link_up() -> bool {
    std::fs::read_dir("/sys/class/udc").is_ok_and(|d| {
        d.filter_map(|e| e.ok()).any(|e| {
            std::fs::read_to_string(e.path().join("state")).is_ok_and(|s| s.trim() == "configured")
        })
    })
}

// --- 미리 보기 ------------------------------------------------------------------------------------------------------

/// 설치 화면의 견본(시안의 값)
fn preview_install(screen: &str) -> Option<(install::Installer, ui::Anim)> {
    use install::{Screen as S, Step};
    const GIB: u64 = 1 << 30;
    let (mut i, _) = install::Installer::new(Duration::ZERO);
    i.facts = install::Facts {
        model: "TB375FC".into(),
        android: true,
        android_now: 116_190_576_640,
        android_after: 116_190_576_640 - 80 * GIB,
        root: 80 * GIB,
        ..install::Facts::default()
    };
    i.request = link::Request::parse("1.0.6", "1070000000", &"0".repeat(64)).ok();
    i.received = 640_000_000;
    let mut anim = ui::Anim::default();
    i.screen = match screen {
        "wait" => S::Wait,
        "confirm" => {
            anim.hold = 0.4;
            S::Confirm { held_since: None }
        }
        "progress" => S::Working {
            step: Step::Receive,
        },
        "paused" => S::Paused,
        "error" => S::Error {
            step: Some(Step::Unpack),
            detail: "btrfs receive: No space left on device".into(),
            changed: true,
        },
        _ => return None,
    };
    Some((i, anim))
}

/// 시안과 같은 견본 사실로 화면 하나를 그린다
fn preview(screen: &str, out: &str, size: Option<&str>, facts: Option<&str>) -> Result<(), String> {
    let (w, h) = match size {
        Some(s) => {
            let (w, h) = s.split_once('x').ok_or("size must be WxH")?;
            let w: usize = w.parse().map_err(|_| "bad width")?;
            let h: usize = h.parse().map_err(|_| "bad height")?;
            if !(64..=8192).contains(&w) || !(64..=8192).contains(&h) {
                return Err("size must be 64..8192".into());
            }
            (w, h)
        }
        None => (ui::DESIGN_W as usize, ui::DESIGN_H as usize),
    };
    if let Some(name) = screen.strip_prefix("install-") {
        let (i, anim) =
            preview_install(name).ok_or_else(|| format!("unknown screen {screen:?}"))?;
        let mut c = canvas::Canvas::new(w, h);
        ui::draw_install(&mut c, &mut font::Fonts::load()?, &i, anim);
        return std::fs::write(out, png::encode(&c)).map_err(|e| format!("{out}: {e}"));
    }
    // 바뀐 곳(2026-12-09): 사실 파일을 주면 그것으로(QEMU 시험이 기기 화면과 맞댄다), 아니면 시안의 견본
    let facts = match facts {
        Some(path) => {
            Facts::parse(&std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?)
        }
        None => Facts::parse(
            "system_date=2026-12-08\nkernel=372\nprev_system=2026-12-01\nprev_kernel=371\nexport=1\nandroid=1\nfactory=1\nterminal=1\n",
        ),
    };
    // menu-bootloader는 부트로더가 복구로 보냈을 때의 메뉴다(QEMU 시험이 이 그림과 맞댄다)
    let entry = match screen {
        "menu-manual" => Entry::Manual,
        "menu-bootloader" => Entry::Bootloader,
        _ => Entry::Auto,
    };
    let mut app = App::new(facts, entry, Duration::ZERO);
    let mut anim = ui::Anim::default();
    match screen {
        "menu" | "menu-manual" | "menu-bootloader" => {}
        "confirm" => {
            app.screen = Screen::Confirm { held_since: None };
            anim.hold = 0.4;
        }
        "working" => {
            app.screen = Screen::Working {
                item: Item::PrevSystem,
            }
        }
        "export" | "export-waiting" => {
            app.screen = Screen::Hold { item: Item::Export };
            anim.link_up = screen == "export";
        }
        "terminal" => {
            app.screen = Screen::Hold {
                item: Item::Terminal,
            };
            anim.link_up = true;
        }
        "error" => {
            app.screen = Screen::Error {
                item: Item::PrevSystem,
                detail: "snapshot apt-20261201-031500: No space left on device".into(),
                changed: false,
            }
        }
        _ => {
            return Err(format!(
                "unknown screen {screen:?}: menu menu-manual menu-bootloader confirm working export export-waiting terminal error install-wait install-confirm install-progress install-paused install-error"
            ));
        }
    }
    let mut c = canvas::Canvas::new(w, h);
    let mut f = font::Fonts::load()?;
    ui::draw(&mut c, &mut f, &app, anim);
    std::fs::write(out, png::encode(&c)).map_err(|e| format!("{out}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        assert_eq!(opt(&["--entry", "auto"], "--entry").unwrap(), Some("auto"));
        assert_eq!(
            opt(&["--action", "/x", "--entry", "manual"], "--entry").unwrap(),
            Some("manual")
        );
        assert_eq!(opt(&[], "--entry").unwrap(), None);
        assert!(opt(&["--entry"], "--entry").is_err());
        assert!(opt(&["stray"], "--entry").is_err());
    }

    #[test]
    fn preview_writes_every_screen() {
        let dir = std::env::temp_dir().join(format!("preview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for s in [
            "menu",
            "menu-manual",
            "menu-bootloader",
            "confirm",
            "working",
            "export",
            "export-waiting",
            "terminal",
            "error",
            "install-wait",
            "install-confirm",
            "install-progress",
            "install-paused",
            "install-error",
        ] {
            let out = dir.join(format!("{s}.png"));
            preview(s, out.to_str().unwrap(), Some("368x230"), None).unwrap();
            assert!(std::fs::read(&out).unwrap().starts_with(b"\x89PNG"));
        }
        assert!(preview("nope", "/dev/null", None, None).is_err());
        assert!(preview("install-nope", "/dev/null", None, None).is_err());
        assert!(preview("menu", "/dev/null", Some("10x10"), None).is_err());
        assert!(preview("menu", "/dev/null", None, Some("/nonexistent")).is_err());
        // 사실 파일: 항목이 줄면 그림이 다르다
        let facts = dir.join("facts");
        std::fs::write(&facts, "slot=b\nterminal=1\n").unwrap();
        let (a, b) = (dir.join("a.png"), dir.join("b.png"));
        preview(
            "menu",
            a.to_str().unwrap(),
            Some("368x230"),
            Some(facts.to_str().unwrap()),
        )
        .unwrap();
        preview("menu", b.to_str().unwrap(), Some("368x230"), None).unwrap();
        assert_ne!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 실제 데몬(`buntd-agent`)을 시험용 런타임 디렉터리에 띄우고 `bunt`로 붙어 본다. 데스크톱이 없는 곳에서 돈다:
//! 세션 버스가 없으면 데몬은 화면이 잠긴 것으로 보므로 데스크톱 호출은 ScreenLockedError다. JS와 사용 안내는
//! 데스크톱 없이도 된다. 세션 버스가 죽었다 다시 뜨는 시험은 시험 디렉터리에 진짜 버스(dbus-daemon)와 가짜
//! 데스크톱을 둔다.
//!
//! 데몬은 연결한 프로그램을 정책(/etc/buntos/agent-access.toml)으로 받는다. root로 돌리면 관리자라 늘 받고, 아니면
//! 이 시험 프로그램이 허용 목록에 없어 거절된다. 둘 다 본다. 거절 기록은 시험 디렉터리에 남는다(XDG_STATE_HOME).

use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

use bunt_agent::{atspi::ROOT, tree::role};
use zbus::{blocking, fdo, interface, zvariant::OwnedObjectPath};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Daemon {
    child: Child,
    dir: PathBuf,
}

impl Daemon {
    fn start() -> Daemon {
        let dir = std::env::temp_dir().join(format!(
            "bunt-daemon-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("state")).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_buntd-agent"));
        environment(&mut command, &dir);
        let child = command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let socket = dir.join("buntos/agent.sock");
        let started = Instant::now();
        while !socket.exists() {
            assert!(started.elapsed() < Duration::from_secs(10), "no socket");
            std::thread::sleep(Duration::from_millis(20));
        }
        Daemon { child, dir }
    }

    fn bunt(&self, args: &[&str], input: Option<&str>) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_bunt"));
        environment(&mut command, &self.dir);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        if let Some(input) = input {
            stdin.write_all(input.as_bytes()).unwrap();
        }
        drop(stdin);
        child.wait_with_output().unwrap()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// 세션 버스와 사용자 디렉터리 없이, 시험 디렉터리만 보는 환경
fn environment(command: &mut Command, dir: &Path) {
    command
        .env_clear()
        .env("XDG_RUNTIME_DIR", dir)
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("HOME", dir);
}

fn admin() -> bool {
    // 안전: 인자 없는 시스템 호출이다
    unsafe { libc::geteuid() == 0 }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn the_cli_repl_keeps_variables_between_calls() {
    let daemon = Daemon::start();
    let first = daemon.bunt(&["agent", "repl", "answer = 6 * 7"], None);
    if !admin() {
        // 허용 목록에 없는 프로그램: JS를 돌리지 않고, 사용자에게 할 일을 알린다
        assert!(!first.status.success());
        let error = text(&first.stderr);
        assert!(
            error.contains("is not allowed to control this computer"),
            "{error}"
        );
        return;
    }
    assert!(first.status.success(), "{}", text(&first.stderr));
    assert_eq!(text(&first.stdout), "42\n");
    // 다른 프로세스(다음 CLI 호출)에서도 변수가 남는다
    let second = daemon.bunt(&["agent", "repl", "answer", "+", "1"], None);
    assert_eq!(text(&second.stdout), "43\n");
    // 표준 입력의 코드
    let piped = daemon.bunt(
        &["agent", "repl"],
        Some("const twice = answer * 2\ntwice\n"),
    );
    assert_eq!(text(&piped.stdout), "84\n");
    // 다른 세션은 따로다
    let other = daemon.bunt(&["agent", "repl", "--session", "s2", "typeof answer"], None);
    assert_eq!(text(&other.stdout), "undefined\n");
    let reset = daemon.bunt(&["agent", "repl", "--reset", "typeof answer"], None);
    assert_eq!(text(&reset.stdout), "undefined\n");
    let json = daemon.bunt(&["agent", "repl", "--json", "[1, 'a']"], None);
    let reply: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(reply["value"], serde_json::json!([1, "a"]));
    assert_eq!(reply["fresh"], false);
}

#[test]
fn the_cli_repl_reports_errors_and_refusals() {
    if !admin() {
        return;
    }
    let daemon = Daemon::start();
    // 세션 버스가 없으면 데몬은 화면이 잠긴 것으로 보고 거절한다: REPL 안의 호출도 정책을 거친다
    let locked = daemon.bunt(
        &[
            "agent",
            "repl",
            "console.log('before'); await desktop.apps()",
        ],
        None,
    );
    assert!(!locked.status.success());
    assert_eq!(text(&locked.stdout), "before\n");
    let error = text(&locked.stderr);
    assert!(
        error.starts_with("bunt: ScreenLockedError: the screen is locked"),
        "{error}"
    );
    let thrown = daemon.bunt(&["agent", "repl", "throw new Error('boom')"], None);
    assert!(!thrown.status.success());
    assert!(text(&thrown.stderr).starts_with("bunt: Error: boom"));
    let slow = daemon.bunt(&["agent", "repl", "--timeout", "200", "for (;;) {}"], None);
    assert!(text(&slow.stderr).contains("time limit (200 ms)"));
    // 기다리기도 데몬에서 거절된다
    let wait = daemon.bunt(&["agent", "wait", "--text", "42", "--timeout", "0"], None);
    assert!(
        text(&wait.stderr).contains("the screen is locked"),
        "{}",
        text(&wait.stderr)
    );
}

#[test]
fn skills_come_from_the_daemon_and_help_is_local() {
    let daemon = Daemon::start();
    let help = daemon.bunt(&["agent", "repl", "--help"], None);
    assert!(help.status.success());
    let help = text(&help.stdout);
    assert!(help.starts_with("Usage: bunt agent repl"), "{help}");
    assert!(help.contains("# buntOS desktop REPL"));
    assert!(!help.contains("SPDX"));
    if !admin() {
        return;
    }
    let list = daemon.bunt(&["agent", "skills"], None);
    let list = text(&list.stdout);
    assert!(list.starts_with("repl  JavaScript REPL API"), "{list}");
    assert!(list.contains("\ndesktop  How AI control works"));
    let repl = daemon.bunt(&["agent", "skills", "repl"], None);
    assert!(text(&repl.stdout).starts_with("# buntOS desktop REPL\n"));
    let missing = daemon.bunt(&["agent", "skills", "nope"], None);
    assert!(text(&missing.stderr).contains("no skill named \"nope\""));
}

/// `bunt mcp`에 MCP 메시지를 차례로 보내고, 입력을 닫은 뒤 받은 답을 준다
fn mcp(daemon: &Daemon, messages: &[serde_json::Value]) -> Vec<serde_json::Value> {
    let input: String = messages
        .iter()
        .map(|message| format!("{message}\n"))
        .collect();
    let output = daemon.bunt(&["mcp"], Some(&input));
    assert!(output.status.success(), "{}", text(&output.stderr));
    text(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn an_mcp_client_runs_the_repl_through_the_same_daemon() {
    use serde_json::json;
    let daemon = Daemon::start();
    let call = |id: u64, name: &str, arguments: serde_json::Value| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
    let replies = mcp(
        &daemon,
        &[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            call(
                3,
                "repl",
                json!({ "code": "const product = 6 * 7; product" }),
            ),
            call(4, "repl", json!({ "code": "product + 1" })),
            call(5, "repl", json!({ "code": "await desktop.apps()" })),
            call(6, "skills", json!({ "name": "repl" })),
        ],
    );
    // 도구 호출은 스레드에서 도므로 답의 차례는 id로 찾는다
    let reply = |id: u64| {
        replies
            .iter()
            .find(|reply| reply["id"] == id)
            .unwrap_or_else(|| panic!("no reply {id} in {replies:?}"))
            .clone()
    };
    assert_eq!(replies.len(), 6, "{replies:?}");
    assert_eq!(reply(1)["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(reply(2)["result"]["tools"][0]["name"], "repl");
    let first = &reply(3)["result"];
    if !admin() {
        // 허용 목록에 없는 MCP 클라이언트: 모델이 읽을 거절
        assert_eq!(first["isError"], true);
        assert!(
            first["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("is not allowed to control this computer")
        );
        return;
    }
    assert_eq!(first["content"][0]["text"], "42", "{first}");
    assert_eq!(first["isError"], false);
    // 도구 호출은 들어온 차례로 돌아 앞 호출의 변수가 남는다
    assert_eq!(reply(4)["result"]["content"][0]["text"], "43");
    // 데몬의 정책(세션 버스가 없어 잠긴 것으로 본다)이 MCP의 REPL에도 걸린다
    let locked = &reply(5)["result"];
    assert_eq!(locked["isError"], true);
    assert!(
        locked["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("ScreenLockedError: the screen is locked")
    );
    let guide = &reply(6)["result"];
    assert!(
        guide["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("# buntOS desktop REPL")
    );
}

/// 시험 디렉터리의 세션 버스. 데몬은 주소가 없으면 $XDG_RUNTIME_DIR/bus를 쓴다. 놓으면 메모리가 모자랄 때의
/// 커널처럼 SIGKILL로 끝낸다
struct Bus(Child);

impl Bus {
    /// dbus-daemon이 없으면 None
    fn start(dir: &Path) -> Option<Bus> {
        let socket = dir.join("bus");
        // 죽은 버스가 남긴 소켓이면 치운다
        let _ = std::fs::remove_file(&socket);
        let spawned = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--nopidfile"])
            .arg(format!("--address=unix:path={}", socket.display()))
            .stderr(Stdio::null())
            .spawn();
        let bus = match spawned {
            Ok(child) => Bus(child),
            Err(err) => {
                eprintln!("skipped: cannot start dbus-daemon: {err}");
                return None;
            }
        };
        let started = Instant::now();
        while !socket.exists() {
            assert!(started.elapsed() < Duration::from_secs(10), "no bus");
            std::thread::sleep(Duration::from_millis(10));
        }
        Some(bus)
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

type Object = (String, OwnedObjectPath);

/// 버스 이름과 경로로 객체를 가리킨다
fn object(bus: &str, path: &str) -> Object {
    (bus.into(), OwnedObjectPath::try_from(path).unwrap())
}

/// 컴포지터의 API 가운데 읽기에 쓰는 것. 화면은 잠기지 않았다
struct Compositor;

#[interface(name = "org.buntos.Compositor1")]
impl Compositor {
    fn get_locked(&self) -> bool {
        false
    }
}

/// 접근성 버스의 주소를 알려 주는 at-spi-bus-launcher. 세션 버스를 접근성 버스로도 쓴다
struct Launcher(String);

#[interface(name = "org.a11y.Bus")]
impl Launcher {
    fn get_address(&self) -> &str {
        &self.0
    }
}

/// 접근성 객체 하나: 이름과 자식들
struct Accessible(&'static str, Vec<Object>);

#[interface(name = "org.a11y.atspi.Accessible")]
impl Accessible {
    #[zbus(property)]
    fn name(&self) -> &str {
        self.0
    }

    fn get_children(&self) -> Vec<Object> {
        self.1.clone()
    }

    fn get_state(&self) -> Vec<u32> {
        // ENABLED, SENSITIVE, SHOWING, VISIBLE
        vec![1 << 8 | 1 << 24 | 1 << 25 | 1 << 30, 0]
    }

    fn get_role(&self) -> u32 {
        if self.1.is_empty() {
            role::BUTTON
        } else {
            role::FRAME
        }
    }

    fn get_interfaces(&self) -> Vec<String> {
        vec!["org.a11y.atspi.Accessible".into()]
    }
}

/// 목록이 없는 앱(Firefox의 ATK 다리 등)처럼 답한다: 데몬은 트리를 직접 걷는다
struct NoCache;

#[interface(name = "org.a11y.atspi.Cache")]
impl NoCache {
    fn get_items(&self) -> fdo::Result<()> {
        Err(fdo::Error::UnknownMethod("no cache".into()))
    }
}

/// 가짜 데스크톱: 단추 하나가 든 창을 띄운 앱과, 컴포지터·at-spi-bus-launcher·접근성 레지스트리 노릇을 하는 연결.
/// 놓으면 버스에서 사라진다
fn desktop(dir: &Path) -> zbus::Result<[blocking::Connection; 2]> {
    let address = format!("unix:path={}", dir.join("bus").display());
    let connect = || blocking::connection::Builder::address(address.as_str())?.build();
    // 앱이 먼저 붙는다: 다시 뜬 버스에서도 같은 고유 이름을 받는다
    let app = connect()?;
    let name = app.unique_name().unwrap().to_string();
    let window = vec![object(&name, "/window")];
    let button = vec![object(&name, "/button")];
    let at = app.object_server();
    at.at(ROOT, Accessible("App", window))?;
    at.at("/window", Accessible("Window", button))?;
    at.at("/button", Accessible("Go", Vec::new()))?;
    at.at("/org/a11y/atspi/cache", NoCache)?;
    drop(at);

    let shell = connect()?;
    let at = shell.object_server();
    at.at(ROOT, Accessible("", vec![object(&name, ROOT)]))?;
    at.at("/org/a11y/bus", Launcher(address.clone()))?;
    at.at("/org/buntos/Compositor", Compositor)?;
    drop(at);
    shell.request_name("org.a11y.Bus")?;
    shell.request_name("org.a11y.atspi.Registry")?;
    shell.request_name("org.buntos.Compositor")?;
    Ok([app, shell])
}

/// 메모리가 모자라 세션 버스가 죽었다 다시 뜨면 데몬도 다시 붙는다. 그 사이에는 잠긴 것으로 보고 거절한다
#[test]
fn the_daemon_joins_a_restarted_session_bus() {
    if !admin() {
        return;
    }
    let daemon = Daemon::start();
    let Some(bus) = Bus::start(&daemon.dir) else {
        return;
    };
    let snapshot = |args: &[&str]| {
        let output = daemon.bunt(&[&["agent", "snapshot"], args].concat(), None);
        text(if output.status.success() {
            &output.stdout
        } else {
            &output.stderr
        })
    };
    let running = desktop(&daemon.dir).unwrap();
    let first = snapshot(&["--app", "App"]);
    assert!(first.contains("button \"Go\" [ref=e2]"), "{first}");

    drop(bus);
    let refused = snapshot(&["--app", "App"]);
    assert!(refused.contains("the screen is locked"), "{refused}");
    drop(running);

    // 새 버스에서는 이름을 처음부터 다시 나눠 준다. 옛 ref는 버리고, 같은 이름을 받은 앱의 요소에 새 번호를 준다
    let bus = Bus::start(&daemon.dir).unwrap();
    let running = desktop(&daemon.dir).unwrap();
    let stale = snapshot(&["--ref", "e2"]);
    assert!(stale.contains("unknown ref e2"), "{stale}");
    let again = snapshot(&["--app", "App"]);
    assert!(again.contains("button \"Go\" [ref=e4]"), "{again}");
    drop(bus);
    drop(running);

    // 컴포지터는 버스보다 조금 늦게 돌아온다. 그동안의 요청은 거절하지 않고 기다린다
    let _bus = Bus::start(&daemon.dir).unwrap();
    let dir = daemon.dir.clone();
    let late = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        desktop(&dir).unwrap()
    });
    let waited = snapshot(&["--app", "App"]);
    assert!(waited.contains("button \"Go\" [ref=e6]"), "{waited}");
    drop(late.join().unwrap());
}

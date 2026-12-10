// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! recovery-action 돌리기. 화면은 멈추지 않고 돌아야 하므로 자식은 스레드에서 기다리고, 메인 루프는 `poll`로 묻는다.
//!
//! 약속(recovery-action과 같다):
//! - 표준 출력의 `next=reboot|menu|hold` 줄이 다음 화면, `changed=1`은 디스크를 바꿨다는 뜻이다.
//!   `changed`는 마지막 줄이 이긴다(바꾼 뒤 되돌렸으면 `changed=0`을 다시 낸다). `next`가 없으면 메뉴로 돌아간다.
//! - 0이 아닌 종료는 실패다. 표준 에러의 마지막 줄이 화면에 나오는 까닭이다(영어, 글꼴에 한글이 일부만 있다).
//! - 켜 둔 채 두는 것(파일 꺼내기 서버 등)은 셸이 표준 입출력을 떼어 띄운다. 떼지 않아 파이프가 열려 있어도
//!   자식이 끝나면 잠깐만 더 기다리고 결과를 낸다.

use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::app::Outcome;
use crate::facts::clean;

/// 자식이 끝난 뒤 파이프의 남은 줄을 기다리는 시간
const DRAIN: Duration = Duration::from_millis(500);
/// 화면에 내는 까닭의 길이
const DETAIL_MAX: usize = 160;

#[derive(Debug)]
pub struct Finished {
    pub status: Result<ExitStatus, String>,
    pub stdout: String,
    pub stderr: String,
}

impl Finished {
    pub fn ok(&self) -> bool {
        self.status.as_ref().is_ok_and(|s| s.success())
    }
}

pub struct Job {
    rx: Receiver<Finished>,
}

impl Job {
    /// program args...를 띄운다. 띄우지 못해도 Job을 돌려주고, 첫 poll이 실패를 낸다
    pub fn start(program: &str, args: &[&str], env: &[(&str, &str)]) -> Self {
        let (tx, rx) = channel();
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in env {
            cmd.env(k, v);
        }
        match cmd.spawn() {
            Ok(child) => {
                std::thread::spawn(move || {
                    let _ = tx.send(wait(child));
                });
            }
            Err(e) => {
                let _ = tx.send(Finished {
                    status: Err(format!("{program}: {e}")),
                    stdout: String::new(),
                    stderr: String::new(),
                });
            }
        }
        Self { rx }
    }

    /// 끝났으면 결과
    pub fn poll(&self) -> Option<Finished> {
        match self.rx.try_recv() {
            Ok(f) => Some(f),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Finished {
                status: Err("action runner thread died".into()),
                stdout: String::new(),
                stderr: String::new(),
            }),
        }
    }

    /// timeout까지 기다린다. 넘으면 None(자식은 그대로 둔다)
    pub fn wait_for(&self, timeout: Duration) -> Option<Finished> {
        self.rx.recv_timeout(timeout).ok()
    }
}

fn wait(mut child: Child) -> Finished {
    let out = Arc::new(Mutex::new(Vec::new()));
    let err = Arc::new(Mutex::new(Vec::new()));
    let readers: Vec<_> = [
        child
            .stdout
            .take()
            .map(|p| (Box::new(p) as Box<dyn Read + Send>, Arc::clone(&out))),
        child
            .stderr
            .take()
            .map(|p| (Box::new(p) as Box<dyn Read + Send>, Arc::clone(&err))),
    ]
    .into_iter()
    .flatten()
    .map(|(mut pipe, buf)| {
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(n) = pipe.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                buf.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend_from_slice(&chunk[..n]);
            }
        })
    })
    .collect();
    let status = child.wait().map_err(|e| e.to_string());
    // 손자가 파이프를 쥐고 있으면 EOF가 오지 않는다. 잠깐만 기다린다(그 스레드는 버린다)
    let until = Instant::now() + DRAIN;
    while Instant::now() < until && readers.iter().any(|r| !r.is_finished()) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let take = |b: &Arc<Mutex<Vec<u8>>>| {
        String::from_utf8_lossy(&b.lock().unwrap_or_else(|e| e.into_inner())).into_owned()
    };
    Finished {
        status,
        stdout: take(&out),
        stderr: take(&err),
    }
}

/// 동작 결과를 화면의 결과로
pub fn outcome(f: &Finished) -> Outcome {
    let mut next = None;
    let mut changed = false;
    for line in f.stdout.lines() {
        match line.trim().split_once('=') {
            Some(("next", v)) => next = Some(v.trim().to_string()),
            Some(("changed", v)) => changed = v.trim() == "1",
            _ => {}
        }
    }
    match &f.status {
        Ok(s) if s.success() => match next.as_deref() {
            Some("reboot") => Outcome::Reboot,
            Some("hold") => Outcome::Hold,
            _ => Outcome::Menu,
        },
        Ok(s) => {
            let last = f
                .stderr
                .lines()
                .rev()
                .map(str::trim)
                .find(|l| !l.is_empty());
            let detail = match (last, s.code()) {
                (Some(l), _) => clean(l, DETAIL_MAX),
                (None, Some(c)) => format!("exit status {c}"),
                (None, None) => {
                    use std::os::unix::process::ExitStatusExt;
                    format!("killed by signal {}", s.signal().unwrap_or(0))
                }
            };
            Outcome::Failed { detail, changed }
        }
        Err(e) => Outcome::Failed {
            detail: clean(e, DETAIL_MAX),
            changed: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Finished {
        Job::start("/bin/sh", &["-c", script], &[("BUNTOS_TEST", "1")])
            .wait_for(Duration::from_secs(10))
            .unwrap()
    }

    #[test]
    fn next_and_changed_lines() {
        assert_eq!(outcome(&sh("echo next=reboot")), Outcome::Reboot);
        assert_eq!(
            outcome(&sh("echo 'log line'; echo next=hold")),
            Outcome::Hold
        );
        assert_eq!(outcome(&sh("true")), Outcome::Menu);
        assert_eq!(
            outcome(&sh("echo next=sideways")),
            Outcome::Menu,
            "모르는 값은 메뉴"
        );
    }

    #[test]
    fn failure_takes_the_last_stderr_line() {
        let f = sh(
            "echo changed=1; echo 'first' >&2; echo 'snapshot: No space left on device' >&2; echo >&2; exit 3",
        );
        assert!(!f.ok());
        assert_eq!(
            outcome(&f),
            Outcome::Failed {
                detail: "snapshot: No space left on device".into(),
                changed: true
            }
        );
        assert_eq!(
            outcome(&sh("exit 4")),
            Outcome::Failed {
                detail: "exit status 4".into(),
                changed: false
            }
        );
        // 바꾼 뒤 되돌렸다: 마지막 changed가 이긴다
        assert_eq!(
            outcome(&sh(
                "echo changed=1; echo changed=0; echo undone >&2; exit 1"
            )),
            Outcome::Failed {
                detail: "undone".into(),
                changed: false
            }
        );
        assert_eq!(
            outcome(&sh("kill -9 $$")),
            Outcome::Failed {
                detail: "killed by signal 9".into(),
                changed: false
            }
        );
        // 한글과 제어 문자는 화면 글꼴에 없어 걸러 낸다
        assert_eq!(
            outcome(&sh("printf '\\033[31m오류 bad\\n' >&2; exit 1")),
            Outcome::Failed {
                detail: "[31m bad".into(),
                changed: false
            }
        );
    }

    #[test]
    fn env_reaches_the_child() {
        assert_eq!(
            outcome(&sh("[ \"$BUNTOS_TEST\" = 1 ] && echo next=reboot")),
            Outcome::Reboot
        );
    }

    #[test]
    fn missing_program_is_a_failure() {
        let j = Job::start("/nonexistent/recovery-action", &["probe"], &[]);
        let f = j.wait_for(Duration::from_secs(5)).unwrap();
        match outcome(&f) {
            Outcome::Failed { detail, changed } => {
                assert!(
                    detail.starts_with("/nonexistent/recovery-action:"),
                    "{detail}"
                );
                assert!(!changed);
            }
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn background_grandchild_holding_the_pipe_does_not_block() {
        let t = Instant::now();
        let f = sh("sleep 5 & echo next=hold");
        assert_eq!(outcome(&f), Outcome::Hold);
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    }

    #[test]
    fn poll_is_non_blocking() {
        let j = Job::start("/bin/sh", &["-c", "sleep 0.3"], &[]);
        assert!(j.poll().is_none());
        std::thread::sleep(Duration::from_millis(1200));
        assert!(j.poll().is_some_and(|f| f.ok()));
    }

    #[test]
    fn large_output_does_not_deadlock() {
        let f = sh(
            "i=0; while [ $i -lt 3000 ]; do echo 'xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx'; i=$((i+1)); done; echo next=reboot",
        );
        assert!(f.stdout.len() > 100_000);
        assert_eq!(outcome(&f), Outcome::Reboot);
    }
}

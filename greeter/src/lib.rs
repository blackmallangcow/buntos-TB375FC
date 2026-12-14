// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 로그인 화면(bunt-greeter)과 계정 만들기 서비스(buntd-setup)가 함께 쓰는 것: 계정 규칙과
//! greetd IPC, 처음 켜기의 규칙(setup). GTK에 기대지 않으므로 root로 도는 buntd-setup에 GTK가 들어가지 않는다

pub mod account;
pub mod greetd;
// 바뀐 곳(2026-12-12): 상수만 있던 setup 모듈을 파일(setup.rs)로 옮기고 처음 켜기 앞 단계(언어·시간대·Wi-Fi)의
// 규칙을 더했다
pub mod setup;

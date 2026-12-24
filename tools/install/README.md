<!--
SPDX-FileCopyrightText: 2026 buntOS contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

# buntos-flash

TB375FC(와 같은 하드웨어인 TB373FU)를 맥이나 리눅스에서 fastboot로 다루는 명령이다. Python 표준 라이브러리만 쓰고(3.9부터, 맥의 기본 `python3`), fastboot는 [Android platform-tools](https://developer.android.com/tools/releases/platform-tools)의 것을 부른다. 찾는 차례는 `--fastboot`, `FASTBOOT`, `PATH`, `~/Library/Android/sdk/platform-tools/fastboot`다.

기기는 부트로더(LK)의 fastboot에 있어야 한다. 기기를 끄고 전원과 볼륨 올림을 함께 누르면 LK의 부팅 메뉴가 뜨고, 거기서 볼륨 내림으로 fastboot를 한 번 더 골라야 맥에 USB 장치로 잡힌다(2026-12-10 기기 확인). 안드로이드에서는 `adb reboot bootloader`로 들어간다.

파티션의 이름과 크기, buntOS와 안드로이드의 슬롯, 부트 이미지의 머리 판은 보드 설명([`bsp/README.md`](../../bsp/README.md)의 `board/<보드 이름>.conf`)에서 읽는다. 그래서 저장소를 클론해 그 안에서 돌린다. 도구만 따로 옮길 때는 보드 설명을 옆의 `boards/`에 둔다. 아래 표의 `_a`, `_b`, `boot_b`, 64MiB는 TB375FC의 값이다.

| 명령 | 하는 일 |
|---|---|
| `buntos-flash check [--stock DIR] [--backup DIR]` | 읽기만 한다. 모델(`product`), 언락, 슬롯 상태, `_b` 파티션 크기(아는 배치인지), 한 번에 받는 크기를 본다. `--stock`은 순정 묶음의 `vendor_boot.img`·`dtbo.img`가 아는 판(지금은 ZUI 16.0.20.091)인지, `--backup`은 SP Flash Tool 백업에 `nvram`, `nvdata`, `nvcfg`, `protect1`, `protect2`, `persist`가 있는지와 폴더의 `SHA256SUMS`에 맞는지 본다. 기기가 없어도 파일은 본다 |
| `buntos-flash switch a\|b [--no-reboot]` | 다음 부팅의 슬롯을 바꾸고 다시 켠다(a: 안드로이드, b: buntOS). 안드로이드로 가는 길은 잠긴 기기에서도 연다 |
| `buntos-flash repair --image boot.img [--yes] [--no-reboot]` | `boot_b`를 그 부트 이미지로 다시 굽고 `_b`로 켠다. 이미지가 판 4 부트 이미지이고 커널이 있고 64MiB 안인지 먼저 본다. `--yes`가 없으면 묻는다 |

`install`·`uninstall`은 아직 없다(설치기·복구 설계안 6절). 파티션 표를 고쳐 기기를 다 지우므로 예비 기기가 있어야 시험할 수 있다.

종료 코드는 0(막힌 것 없음, 했음), 1(멈춤, 아무것도 쓰지 않았거나 쓰기 실패), 2(인자 잘못)다. 말은 `LANG`이 `ko`로 시작하면 한국어, 아니면 영어다.

## 쓰기 안전

- 쓰는 길은 `Fastboot.flash` 하나이고 보드 설명의 `flash-partitions`(`boot_b`, `vendor_boot_b`, `dtbo_b`) 밖은 거기서 거부한다.
- 보드 설명에 잘못 적혀도 `boot`, `vendor_boot`, `dtbo`, `recovery`가 아닌 파티션과 안드로이드의 슬롯은 보드 설명을 읽을 때 거부한다. preloader, lk, nvram 계열, persist는 어느 보드에서도 쓸 수 없다.
- 판정에 쓰는 값만 `getvar`로 하나씩 묻는다. `getvar all`은 일련번호 같은 기기 식별 값을 내므로 쓰지 않는다.
- 이 기기의 LK fastboot에는 읽어 오는 명령이 없어 쓴 뒤 해시를 맞대지 못한다. 쓰기 전에 이미지의 꼴과 크기를 보고, 켜지지 못하면 LK가 `_b`의 재시도를 다 쓴 뒤 `_a`로 돌아가는 것에 기댄다.

## 시험

```bash
python3 -m unittest discover -s tools/install -v
```

가짜 fastboot(`fake_fastboot.py`)가 LK의 답(값 꼴, 모르는 이름의 실패, `--set-active`는 다시 켠 뒤에 바뀜)을 흉내 낸다. 단위 시험은 함수를 바로 부르고(쓰기 거부 목록, 순정 판 표, 백업 파일 찾기와 해시, 부트 이미지 머리, 64MiB 경계), 통합 시험은 명령을 따로 된 프로세스로 돌려 종료 코드와 기기 상태가 바뀌는 차례를 본다. 맥 기본 `python3`에 맞춰 Python 3.9에서도 돌린다(`uv python install 3.9`).

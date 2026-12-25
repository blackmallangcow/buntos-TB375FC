<!--
SPDX-FileCopyrightText: 2026 buntOS contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

# 설치기

- [설치 페이지](#설치-페이지)(`web/`): 컴퓨터의 Chrome이나 Edge에서 단추로 설치한다
- [buntos-flash](#buntos-flash): 맥이나 리눅스의 터미널에서 상태를 보고, 고치고, 설치한다

둘은 같은 차례를 밟는다. 부트로더(LK)의 fastboot로 순정 `vendor_boot`·`dtbo`와 설치 프로그램이 든 부트 이미지를 `_b`에 굽고 다시 켜면, 태블릿이 설치 모드([`recovery/README.md`](../../recovery/README.md))로 뜬다. 저장 공간을 나누고 지우는 것은 태블릿이 자기 화면에서 확인을 받은 뒤에 하고, 컴퓨터는 이미지를 보내기만 한다.

아직 실제 태블릿에서는 설치해 보지 않았다. 가상 태블릿(QEMU)의 진짜 설치 모드와는 끝까지 시험했다.

## 설치 페이지

꾸러미 없이 브라우저의 WebUSB로 fastboot를 말하는 정적 페이지다. 밖에서 아무것도 받지 않는다(콘텐츠 보안 정책으로 막는다).

| 파일 | 하는 일 |
|---|---|
| `flow.js` | 설치의 차례. 태블릿의 상태를 보고 다음 할 일을 정한다. 화면을 모른다 |
| `check.js` | 설치해도 되는 태블릿인지, 고른 파일이 맞는지 |
| `fastboot.js` | WebUSB로 하는 fastboot 말 |
| `page.js`, `text.js`, `style.css` | 화면, 화면의 글, 꼴 |
| `worker.js`, `sha256.js` | 해시와, 가려진 탭에서도 늦어지지 않는 타이머 |
| `fonts/` | 화면의 글에 나오는 글자만 담은 글꼴. `text.js`나 `index.html`의 글을 고치면 `recovery/fonts/mkfont.py`를 다시 돌린다 |

페이지는 옆에 있는 `release.json`과 부트 이미지를 읽는다. 둘을 넣어 한 폴더로 모으는 것이 `build-site.py`다.

```bash
tools/install/build-site.py --version 1.0.6 --boot boot-release.img --image root-<이름>.btrfs.zst --image-url <내려받을 주소> --out site
python3 -m http.server -d site 8000   # http://localhost:8000
```

- 부트 이미지는 커널 꾸러미의 `boot-release.img`, 루트 이미지는 `tools/image/factory-image.sh`가 만든 것이다.
- 루트 이미지는 폴더에 들어가지 않는다. GitHub Release의 파일은 다른 출처의 페이지가 읽지 못해(CORS) 사용자가 내려받아 고른다. 페이지는 크기와 해시를 본다.
- 순정 `vendor_boot.img`와 `dtbo.img`는 사용자가 판을 내릴 때 쓴 묶음에서 읽는다. 레노버의 파일이라 우리가 나눠 주지 않는다.
- WebUSB는 HTTPS나 localhost에서만 된다.
- 리눅스에서는 USB 장치를 쓸 권한이 있어야 한다. 배포판의 `android-udev-rules`는 부트로더만 알고 태블릿의 설치 모드(`1d6b:0104`)는 모르므로, 열지 못하면 페이지가 넣을 udev 규칙을 보여 준다.

## buntos-flash

TB375FC(와 같은 하드웨어인 TB373FU)를 맥이나 리눅스에서 fastboot로 다루는 명령이다. Python 표준 라이브러리만 쓰고(3.9부터, 맥의 기본 `python3`), fastboot는 [Android platform-tools](https://developer.android.com/tools/releases/platform-tools)의 것을 부른다. 찾는 차례는 `--fastboot`, `FASTBOOT`, `PATH`, `~/Library/Android/sdk/platform-tools/fastboot`다.

기기는 부트로더(LK)의 fastboot에 있어야 한다. 기기를 끄고 전원과 볼륨 올림을 함께 누르면 LK의 부팅 메뉴가 뜨고, 거기서 볼륨 내림으로 fastboot를 한 번 더 골라야 맥에 USB 장치로 잡힌다(2026-12-10 기기 확인). 안드로이드에서는 `adb reboot bootloader`로 들어간다.

파티션의 이름과 크기, buntOS와 안드로이드의 슬롯, 부트 이미지의 머리 판은 보드 설명([`bsp/README.md`](../../bsp/README.md)의 `board/<보드 이름>.conf`)에서 읽는다. 그래서 저장소를 클론해 그 안에서 돌린다. 도구만 따로 옮길 때는 보드 설명을 옆의 `boards/`에 둔다. 아래 표의 `_a`, `_b`, `boot_b`, 64MiB는 TB375FC의 값이다.

| 명령 | 하는 일 |
|---|---|
| `buntos-flash check [--stock DIR] [--backup DIR]` | 읽기만 한다. 모델(`product`), 언락, 슬롯 상태, `_b` 파티션 크기(아는 배치인지), 한 번에 받는 크기를 본다. `--stock`은 순정 묶음의 `vendor_boot.img`·`dtbo.img`가 아는 판(지금은 ZUI 16.0.20.091)인지, `--backup`은 SP Flash Tool 백업에 `nvram`, `nvdata`, `nvcfg`, `protect1`, `protect2`, `persist`가 있는지와 폴더의 `SHA256SUMS`에 맞는지 본다. 기기가 없어도 파일은 본다 |
| `buntos-flash switch a\|b [--no-reboot]` | 다음 부팅의 슬롯을 바꾸고 다시 켠다(a: 안드로이드, b: buntOS). 안드로이드로 가는 길은 잠긴 기기에서도 연다 |
| `buntos-flash repair --image boot.img [--yes] [--no-reboot]` | `boot_b`를 그 부트 이미지로 다시 굽고 `_b`로 켠다. 이미지가 판 4 부트 이미지이고 커널이 있고 64MiB 안인지 먼저 본다. `--yes`가 없으면 묻는다 |
| `buntos-flash install --site DIR --image FILE [--stock DIR] [--yes]` | 설치한다. `--site`는 `build-site.py`가 만든 폴더다. 태블릿이 이미 설치 모드에 있으면 굽는 일을 건너뛰고 받은 곳부터 잇는다. 그때는 `--stock`이 없어도 된다. `--yes`는 굽기 전에만 묻지 않고, 지우는 확인은 늘 태블릿에서 받는다 |

`install`은 원래 파티션 표를 지금 폴더에 `buntos-tb375fc-table.bin`으로 남긴다. 안드로이드에 저장 공간을 모두 돌려줄 때 필요하다. 중간에 끊기면 같은 명령을 다시 돌린다. `uninstall`은 아직 없다.

종료 코드는 0(막힌 것 없음, 했음), 1(멈춤, 아무것도 쓰지 않았거나 쓰기 실패), 2(인자 잘못)다. 말은 `LANG`이 `ko`로 시작하면 한국어, 아니면 영어다.

### 쓰기 안전

- 부트로더에 쓰는 길은 `Fastboot.flash` 하나이고 보드 설명의 `flash-partitions`(`boot_b`, `vendor_boot_b`, `dtbo_b`) 밖은 거기서 거부한다.
- 보드 설명에 잘못 적혀도 `boot`, `vendor_boot`, `dtbo`, `recovery`가 아닌 파티션과 안드로이드의 슬롯은 보드 설명을 읽을 때 거부한다. preloader, lk, nvram 계열, persist는 어느 보드에서도 쓸 수 없다.
- 판정에 쓰는 값만 `getvar`로 하나씩 묻는다. `getvar all`은 일련번호 같은 기기 식별 값을 내므로 쓰지 않는다.
- 이 기기의 LK fastboot에는 읽어 오는 명령이 없어 쓴 뒤 해시를 맞대지 못한다. 쓰기 전에 이미지의 꼴과 크기를 보고, 켜지지 못하면 LK가 `_b`의 재시도를 다 쓴 뒤 `_a`로 돌아가는 것에 기댄다.

## 시험

```bash
python3 -m unittest discover -s tools/install -v
```

가짜 fastboot(`fake_fastboot.py`)가 LK의 답(값 꼴, 모르는 이름의 실패, `--set-active`는 다시 켠 뒤에 바뀜)을 흉내 낸다. 단위 시험은 함수를 바로 부르고(쓰기 거부 목록, 순정 판 표, 백업 파일 찾기와 해시, 부트 이미지 머리, 64MiB 경계), 통합 시험은 명령을 따로 된 프로세스로 돌려 종료 코드와 기기 상태가 바뀌는 차례를 본다. 맥 기본 `python3`에 맞춰 Python 3.9에서도 돌린다(`uv python install 3.9`).

설치 페이지의 시험은 Node 22 이상에서 돈다. 꾸러미를 깔지 않는다.

```bash
node --test tools/install/web-test/*.test.mjs
```

`flow.test.mjs`는 가짜 태블릿(`tablet.mjs`, 부트로더와 설치 모드 두 얼굴)으로 끊김, 취소, 페이지를 다시 여는 것까지 설치의 차례를 본다. `page.test.mjs`는 같은 태블릿을 Chromium의 `navigator.usb` 자리에 이어 화면을 눌러 본다. Playwright가 없으면 건너뛴다. `SHOTS=<디렉터리>`를 주면 화면 그림을 남긴다.

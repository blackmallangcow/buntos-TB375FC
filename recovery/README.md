<!--
SPDX-FileCopyrightText: 2026 buntOS contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

# buntos-recovery

TB375FC initramfs의 복구 메뉴와 설치 모드, 그리고 그것들이 쓰는 작은 도구다(설치기·복구 설계안 5절. 설계안은 `.handoff/installer-recovery/DESIGN.md`에 두고 저장소에는 넣지 않는다). initramfs에는 화면 서버도 HTTP 서버도 없어서 한 프로그램에 모았고 정적으로 링크한다.

| 명령 | 하는 일 | 부르는 곳 |
|---|---|---|
| `menu --entry auto\|manual\|bootloader\|factory` | DRM 덤 버퍼에 메뉴를 그리고 evdev에서 음량·전원 키를 읽는다. 고른 일은 `recovery-action`(셸)에 맡기고, 끝나면 init이 할 일을 표준 출력 한 낱말(`boot`, `reboot`, `poweroff`)로 낸다. 화면이나 키를 열지 못하면 1로 끝나고 init은 셸로 남는다. 바뀐 곳(2026-12-12): `factory`는 끊긴 공장 초기화를 묻지 않고 진행 화면부터 마저 한다 | initramfs `/init` |
| `keys-held` | 음량 아래 키가 눌려 있으면 0. 키 드라이버가 뜨기 전부터 눌려 있던 키도 커널이 알아야 한다: TB375FC의 음량 아래 키는 `mt6779-keypad`이고, 이 드라이버는 상태가 바뀔 때만 알려 켤 때부터 누른 키를 놓쳤다(2026-12-10 기기에서 세 번 안 뜸). 커널 패치 0274가 뜰 때 한 번 읽는다 | `/init`(손으로 들어가기) |
| `snapshot SRC DSTDIR NAME [--rw]` | btrfs 스냅숏(`BTRFS_IOC_SNAP_CREATE_V2`). SRC가 서브볼륨이 아니면 멈춘다 | `recovery-action prev-system` |
| `subvol-create DIR NAME` | 빈 서브볼륨을 만든다(`BTRFS_IOC_SUBVOL_CREATE`). 이름에 `/`, `.`, `..`는 받지 않는다 | `recovery-action factory`(빈 `@home`) |
| `subvol-delete PATH` | 서브볼륨을 지운다(`BTRFS_IOC_SNAP_DESTROY`). 안의 서브볼륨을 먼저 지우고, 안에 서브볼륨이 있는 읽기 전용 서브볼륨은 쓰기 가능으로 바꾼 뒤 지운다. 서브볼륨이 아니면 멈춘다 | `purge` |
| `subvol-ro PATH` | 읽기 전용이면 `ro=1`, 아니면 `ro=0`을 낸다 | `recovery-action`(공장 초기화 이미지 확인) |
| `purge PATH` | 없으면 그대로 0, 파일은 지우고, 서브볼륨은 안쪽부터 지우고, 디렉터리는 그 안의 서브볼륨을 지운 뒤 `rm -r`처럼 지운다. 기호 링크는 따라가지 않고 마운트 지점을 만나면 멈춘다 | `recovery-action factory` |
| `trim MOUNT` | FITRIM으로 빈 블록을 장치에 돌려주고 `trimmed=<바이트>`를 낸다 | `recovery-action factory` |
| `slot MISC a\|b` | misc의 `bootloader_control`(AOSP 꼴, 오프셋 0x800)에서 슬롯을 활성으로 한다. 우선순위 15, 시도 6, `successful_boot`는 그대로, 다른 슬롯으로 갈 때만 verity 표시를 지운다(AOSP `SetActiveBootSlot`과 같다) | `recovery-action android` |
| `slot-keep MISC a\|b` | 그 슬롯이 활성이면 남은 횟수를 7로 되돌린다(`slot-keep`과 같은 일, 우선순위와 `successful_boot`는 그대로). 되돌렸으면 `before=<횟수>`를 낸다 | `recovery-action keep-slot`(init이 메뉴가 끝난 뒤) |
| `clear-recovery MISC` | misc 맨 앞의 `boot-recovery` 명령을 지운다. 보통으로 다시 켤 때마다 부른다 | `recovery-action` |
| `share DIR [--listen ADDR] [--model NAME]` | DIR을 읽기 전용 웹 목록으로 보인다(기본 `172.16.42.1:80`). 파일은 그대로, 폴더는 tar로 받는다 | `recovery-action export` |
| `install` | 설치 모드(아래 절). 화면과 키는 메뉴와 같고, USB에서 fastboot 규약으로 컴퓨터와 말하며 디스크 일은 `install-action`(셸)에 맡긴다. 내는 낱말도 메뉴와 같다 | initramfs `/init` |
| `volume DEV` | 파티션에 무엇이 있나: `kind=btrfs\|blank\|other`와 btrfs면 `label=` | `install-action` |
| `gpt status\|apply DISK --from 이름 --new 이름 --gib N` | GPT에서 `--from`을 줄이고 그 뒤에 새 파티션을 만든다. `status`는 지금 어디까지 됐는지와 나눈 뒤의 크기를 낸다. `apply`는 뒤쪽 표를 먼저 쓰고 앞쪽을 쓴다. 어느 쪽을 쓰다 끊겨도 다른 쪽이 온전하고, 다시 부르면 마저 한다 | `install-action` |
| `logical map SUPER PART NAME`, `logical unmap NAME` | 안드로이드 `super` 안의 논리 파티션을 읽기 전용 dm 장치로 낸다 | `install-action`(`vendor_a`의 펌웨어) |
| `feed FILE PROGRESS [--sha256 해시]` | 파일을 표준 출력으로 흘리며 진행을 적는다. 해시를 주면 흘리면서 맞춰 본다 | `install-action`(이미지 풀기) |
| `preview SCREEN OUT.png [WxH] [--facts FILE]` | 화면 하나를 PNG로 그린다. QEMU 시험이 이 그림과 화면을 픽셀까지 맞댄다 | 문서, `initramfs/test.sh` |

메뉴가 뜰 때 이미 눌려 있던 키는 뗄 때까지 받지 않는다. 켤 때 음량 아래 키를 누른 채 들어오면 그 키의 자동 반복이 줄을 내리거나 60초 시계를 멈추지 않게 한다.

`preview`의 화면은 `menu`, `menu-manual`, `menu-bootloader`, `confirm`, `working`, `export`, `export-waiting`, `terminal`, `error`와 설치 모드의 `install-wait`, `install-linked`(컴퓨터가 USB를 잡은 뒤), `install-confirm`, `install-progress`, `install-paused`, `install-error`다. `--facts`는 `recovery-action probe`(설치 모드는 `install-action probe`)가 내는 것과 같은 `key=value` 줄이다.

## 메뉴와 recovery-action의 약속

`recovery-action`은 `bsp/lenovo-tb375fc/mkosi.extra/usr/libexec/buntos/recovery-action`에 있고 initramfs에는 `/usr/libexec/buntos/recovery-action`으로 들어간다.

- 표준 출력의 `next=reboot|menu|hold`가 다음 화면이다. `hold`는 파일 꺼내기·터미널처럼 켜 둔 채 기다리는 화면이다.
- 디스크를 바꾸기 시작하면 `changed=1`을 먼저 낸다. 마지막 `changed=` 줄이 이긴다. 실패 화면이 "아무것도 바꾸지 않았다"고 잘못 말하지 않게 한다.
- 0이 아닌 종료가 실패이고, 표준 에러의 마지막 줄이 화면의 까닭이다(160자로 자른다).
- `probe`는 15초 안에 끝나야 한다. 넘으면 아는 것 없이(다시 시도하기만) 띄운다.
- 터미널은 USB 호스트가 가젯을 설정(`/sys/class/udc/*/state`가 `configured`)한 뒤에 `ttyGS0`을 연다. 바뀐 곳(2026-12-10): 가젯을 막 만든 순간 연 셸은 기기에서 글자가 오가지 않았다. 터미널·파일 꺼내기를 여러 번 열어도 `udhcpd`는 하나만 돈다(`usb-gadget`이 pid 파일을 본다).
- 켜 둔 파일 서버·터미널이 살아 있는지는 pid 파일과 `/proc/<pid>/status`의 상태로 본다. 바뀐 곳(2026-12-10): 끝났지만 거두지 않은 프로세스(좀비)도 `kill -0`에는 살아 있다고 나와, 메뉴가 도는 동안 끝난 서버를 다시 띄우지 못했다. 이제 좀비는 죽은 것으로 본다.

## 설치 모드(`install`)

루트 파티션이 아직 없거나 설치하다 만 디스크면 init이 루트로 넘어가지 않고 띄운다. 태블릿이 스스로 설치하고, 컴퓨터는 이 커널을 굽고 이미지를 보내기만 한다. 디스크 일은 모든 보드가 함께 쓰는 `install-action`(busybox sh)이 하고, 기기마다 다른 것은 보드 설명([bsp/README.md](../bsp/README.md))에서 읽는다. 상태에 따라 어느 화면으로 가는지는 `src/install.rs`, 컴퓨터가 무엇을 청할 수 있는지는 `src/link.rs`에 있다.

1. 살펴보기(`probe`): 저장 공간을 어떻게 나눌지 셈하고, 안드로이드 쪽 파티션에서 펌웨어를 실제로 꺼내 본다. 여기서 막히면 아무것도 바꾸지 않은 채 멈춘다.
2. 컴퓨터가 원래 파티션 표를 받아 가고 이미지의 판, 크기, 해시를 댄다. 태블릿 화면에서 전원 키를 3초 눌러야 다음으로 간다.
3. 나누기(`prepare`): `root-from`을 줄이고 `root-partition`을 만들어 btrfs로 채운다.
4. 받기: 이미지를 조각마다 디스크에 내린 뒤에 답한다. 다 받으면 선을 빼도 된다.
5. 풀기(`unpack`), 펌웨어(`firmware`), 마무리(`finish`): `images/<판>`과 `firmware/`를 만들고 공장 초기화와 같은 길(`recovery-action factory`)로 루트를 만든다.

어디까지 됐는지는 디스크에만 적는다. btrfs의 이름표가 `buntos-install`이면 설치하던 디스크이고 다 되면 `buntos`로 바꾼다. 그래서 어디서 꺼져도 다시 켜면 이어진다. 이름표가 `buntos`인 파티션과, `root-from`이 있는 보드에서 비어 있지도 btrfs도 아닌 파티션은 설치 모드가 건드리지 않고 복구 메뉴로 간다.

컴퓨터와는 fastboot 규약으로 말한다. 부트로더의 fastboot와는 `product`가 `buntos-install`인 것으로 가른다.

| 말 | 뜻 |
|---|---|
| `getvar:state`, `getvar:detail` | `starting`, `ready`, `confirm`, `preparing`, `receiving`, `installing`, `done`, `failed`와 까닭 한 줄 |
| `getvar:board` | 보드 이름(`tb375fc`). 어느 이미지를 보낼지 고른다 |
| `getvar:image-version`, `image-size`, `image-sha256`, `image-offset` | 받는 중인 이미지와 이어서 보낼 자리 |
| `oem tables` 다음 `upload` | 파티션 표의 앞뒤 구역 그대로 |
| `oem begin <판> <크기> <이미지 sha256> <표 sha256>` | 설치를 청한다. 표의 해시가 태블릿이 보낸 것과 다르면 받지 않는다. 받다 만 이미지와 다른 것을 청하면 다시 묻지 않고 처음부터 받는다 |
| `download:<크기>` 다음 `flash:image@<자리>` | 한 조각(64MiB까지)을 `image-offset`에 쓴다 |
| `oem cancel` | 태블릿에서 아직 확인하지 않은 청을 거둔다 |

`fastboot` 명령으로도 된다.

```bash
fastboot getvar state
fastboot oem tables && fastboot get_staged tables.bin
fastboot oem begin 1.0.6 "$(stat -c %s root.zst)" "$(sha256sum root.zst | cut -d' ' -f1)" "$(sha256sum tables.bin | cut -d' ' -f1)"
# 태블릿에서 전원 키를 3초 누른 뒤, image-offset이 크기와 같아질 때까지
fastboot flash image@0 piece
```

## 파일 꺼내기 서버(`share`)

USB 네트워크(맥에서 `http://172.16.42.1`)로만 듣는 작은 HTTP/1.1 서버다. 받는 쪽은 사람 하나이고 길은 USB 선이지만, 꽂힌 컴퓨터의 다른 프로그램이 부를 수 있다고 보고 만들었다.

- GET·HEAD만 받는다. 경로는 조각마다 본다: `..`, `.`, 빈 조각, NUL, 기호 링크는 404다. 기호 링크는 목록에도 보이지 않는다.
- `Host` 머리가 듣는 주소(포트 80이면 주소만 써도 된다)가 아니면 거절한다(DNS 리바인딩). `0.0.0.0`처럼 모든 주소에서 들을 때는 보지 않는다.
- 목록 HTML은 이름을 모두 이스케이프하고, CSP에 nonce를 단 스크립트 하나(시각을 맥의 시간대로 보이기)만 돈다.
- 연결은 16개까지, 머리는 8KiB까지, 읽기 10초·쓰기 120초 제한, 응답마다 연결을 닫는다.
- 폴더는 pax/ustar tar로 흘려 보낸다. 한글 이름, 100바이트를 넘는 이름, 8GiB를 넘는 파일은 PAX 기록으로 담고, 기호 링크는 링크로 담고, 장치 파일·FIFO는 뺀다. 읽다가 파일이 짧아지면 tar를 끝맺지 않고 끊어 깨진 것을 알게 한다.

## 빌드

개발할 때는 그냥 `cargo build -p buntos-recovery`다. initramfs에는 `initramfs/mkinitramfs.sh`가 정적으로 빌드해 넣는다(`--recovery 파일`로 다른 바이너리를 주거나 `--no-recovery`로 뺀다).

```bash
RUSTFLAGS='-C target-feature=+crt-static' CARGO_PROFILE_RELEASE_DEBUG=false CARGO_PROFILE_RELEASE_STRIP=symbols \
  cargo build --release --locked -p buntos-recovery --target "$(rustc -vV | sed -n 's/^host: //p')"
```

glibc 정적 링크로 약 2.1MB다. 2944x1840에서 한 장 그리는 데 메뉴 9ms, 진행 3ms, 확인 25ms가 든다(x86 릴리스, `cargo test -p buntos-recovery --release -- --ignored draw_speed`). 움직이는 그림은 바뀐 곳만 다시 보내고, 한 장이 오래 걸리면 틈을 그 두 배로 늘린다.

## 시험

```bash
cargo test -p buntos-recovery                                       # 단위 시험(서버 왕복, tar를 시스템 tar로 풀기 포함)
sudo bsp/lenovo-tb375fc/initramfs/recovery-action-test.sh           # recovery-action과 도구를 루프 btrfs에서
bsp/lenovo-tb375fc/initramfs/bootimg-test.sh                        # 이전 커널(prev.img)을 떠 두는 buntos-bootimg
tests/unit/accounts-test.sh                                         # 이전 시스템으로 켤 때 옮기는 계정 파일(@home 배치, 2026-12-12)
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'bsp/lenovo-tb375fc/initramfs/test.sh --only recovery'   # QEMU: 화면·키·init
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'bsp/lenovo-tb375fc/initramfs/install-test/run.py'         # QEMU: 설치 처음부터 끝까지
```

## 글꼴과 라이선스

화면 글꼴은 Pretendard(SIL OFL 1.1, 한글은 Source Han Sans, 라틴은 Inter에서 왔다)에서 메뉴에 쓰는 글자만 남긴 부분 글꼴이다(`fonts/mkfont.py`). 상업적 사용과 동봉 배포는 되고, 글꼴만 따로 파는 것은 안 된다. OFL의 예약 글꼴 이름 때문에 고친 글꼴은 이름을 "Bunt Recovery Sans"로 바꿨다. 라이선스 전문은 `LICENSES/OFL-1.1.txt`, 파일별 표시는 `REUSE.toml`에 있다. 화면 문구를 바꿔 새 글자가 들면 `fonts/mkfont.py`를 다시 돌린다(`src/text.rs`의 `EXTRA_GLYPHS`도 읽는다).

직접 의존성은 `drm`(MIT), `fontdue`(MIT OR Apache-2.0 OR Zlib), `libc`(MIT OR Apache-2.0), `sha2`(MIT OR Apache-2.0) 넷이다. 딸려 오는 크레이트도 MIT, Apache-2.0, Zlib, Unicode-3.0 같은 허용 라이선스뿐이라(`cargo metadata`로 봤다, 2026-12-09) GPL-3.0-or-later 프로그램에 정적으로 넣어 배포할 수 있다. 바이너리를 따로 배포할 때는 이들의 저작권 표시를 함께 낸다.

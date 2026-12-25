<!--
SPDX-FileCopyrightText: 2026 buntOS contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

# 보드 폴더

기기마다 다른 것은 `bsp/<보드>/`에만 둔다. 화면(`comp`, `shell`, `settings`, `greeter`)과 이미지 공통 레시피(`image/`)는 모든 기기에서 같은 것이고, 자체 컴포넌트 꾸러미도 아키텍처마다 하나다. 보드 이름은 폴더 이름과 별개로 커널 판에 적은 짧은 이름(`tb375fc`)을 쓴다.

## 소프트웨어 업데이트가 보드에 바라는 것

시스템 설정의 소프트웨어 업데이트는 아래 것이 있는 만큼만 보여 준다. 하나도 없어도 앱과 시스템 부품은 받는다.

| 무엇 | 보드가 두는 것 | 없으면 |
|---|---|---|
| buntOS의 새 판 | 아래의 보드 꾸러미. 저장소 원천 `/etc/apt/sources.list.d/buntos.sources`, 고정 `/etc/apt/preferences.d/buntos.pref`, 공개 키(틀은 `tools/repo/client/`) | Debian 꾸러미만 받는다 |
| 이전 상태로 되돌리기 | btrfs 서브볼륨인 루트. 보드가 고치거나 지켜야 할 파일은 `/etc/buntos/apt-guard.conf.d/<보드>.conf` | 되돌리기 줄이 없다 |
| 새 커널 | 커널 판 `<커널 판>-<보드>-<빌드 번호>`(예: `7.2.12-tb375fc-393`), 꾸러미 `buntos-<보드>-kernel-<빌드 번호>`, 아래의 `buntos-bootimg` | 커널 줄이 없다. Debian 커널을 쓰는 보드에서는 다른 부품과 함께 올라간다 |
| 켜지지 않을 때의 안내 | `board/<보드 이름>.conf`의 `recovery-key` | 안내를 하지 않는다 |

켜져 있는 커널의 보드 이름과 같은 커널만 권하므로, 저장소 하나에 여러 보드의 커널을 함께 두어도 다른 기기의 커널이 깔리지 않는다.

### `board/<보드 이름>.conf`

보드 이름은 커널 판에 적은 것이다(`bsp/lenovo-tb375fc/board/tb375fc.conf`). 꾸러미 `buntos-desktop`이 모든 보드의 것을 `/usr/lib/buntos/boards/`에 담아 업데이트로 보내고, 기기는 켜져 있는 커널의 보드 이름으로 자기 것만 읽는다. 그래서 여기에는 다른 기기에 함께 깔려도 되는 사실만 적는다.

`이름=값` 줄이다. `#`으로 시작하는 줄은 읽지 않는다. 값이 여럿이면 빈칸으로 나눈다. 파티션은 GPT의 이름을 슬롯까지(`boot_b`) 적는다.

| 이름 | 값 | 읽는 곳 |
|---|---|---|
| `recovery-key` | 켤 때 누르고 있으면 복구 메뉴(`recovery/`)가 뜨는 키: `volume-down`, `volume-up`. 복구 메뉴가 없는 기기는 적지 않는다 | 시스템 설정 |
| `kernel-partition` | buntOS의 부트 이미지를 굽는 파티션. 이름이 `_a`나 `_b`로 끝나면 그것이 buntOS의 슬롯이다. 커널을 루트 안에 두는 기기(PC)는 적지 않는다 | `buntos-bootimg`, `slot-keep`, 복구 메뉴, `buntos-flash` |
| `kernel-header` | 부트로더가 읽는 안드로이드 부트 이미지의 머리 판(`header_version`) | `buntos-bootimg`, `buntos-flash` |
| `android-partition` | 남겨 둔 안드로이드의 부트 이미지가 있는 파티션. 도구는 여기에 쓰지 않고, 복구 메뉴의 "안드로이드로 돌아가기"가 이 슬롯으로 켠다. 안드로이드를 남기지 않는 기기는 적지 않는다 | `buntos-bootimg`, 복구 메뉴, `buntos-flash` |
| `flash-partitions` | PC에서 fastboot로 쓸 수 있는 파티션과 그 크기(MiB), `<파티션>:<크기>`. 여기 없는 파티션은 쓰지 않고, 기기의 크기가 다르면 모르는 배치로 보고 멈춘다 | `buntos-flash` |
| `root-partition` | 루트(btrfs)를 두는 파티션 | 설치 모드(`recovery/install-action`) |
| `root-from` | `root-partition`을 새로 만들려고 줄이는 파티션. 적지 않으면 새로 만들지 않고 `root-partition`을 통째로 쓴다 | 설치 모드(`recovery/install-action`) |
| `root-gib` | `root-from`에서 떼어 낼 크기(GiB) | 설치 모드(`recovery/install-action`), 설치 페이지와 `buntos-flash install`(이미 나눴는지 본다) |
| `erase-partitions` | `root-from`을 줄일 때 앞을 비워 안드로이드가 새로 만들게 할 파티션. `userdata`, `metadata`, `cache`만 적을 수 있다 | 설치 모드(`recovery/install-action`) |
| `firmware-sources` | 펌웨어와 보정값을 읽어 올 안드로이드 파티션, `<원천>:<파티션>:<파일 시스템>`. 원천은 `firmware/manifest.tsv`의 경로 앞마디다. GPT에 없는 이름은 `super` 안의 논리 파티션이다 | 설치 모드(`recovery/install-action`) |

`tests/unit/board-conf-test.sh`가 모든 보드의 파일에서 모르는 이름, 틀린 꼴, 서로 맞지 않는 값을 찾는다.

### `/usr/sbin/buntos-bootimg`

커널을 루트 밖의 파티션에 굽는 보드만 둔다. 어느 파티션에 굽는지는 보드 설명의 `kernel-partition`에서 읽는다(TB375FC는 `boot_b`). 공통 프로그램은 아래만 쓴다.

| 쓰는 것 | 뜻 |
|---|---|
| `buntos-bootimg install <이미지> <정보>` | 이미지를 다음 부팅의 커널로 굽고, 굽기 전의 것을 이전 커널로 떠 둔다 |
| `/var/lib/buntos/boot/cur.info` | 지금 파티션에 구운 것. `release=<커널 판>` 줄이 있다 |
| `/var/lib/buntos/boot/prev.img`, `prev.info` | 떠 둔 이전 커널과 그 정보. 꼴이 `install`이 받는 것과 같다(`size=`만 부르는 쪽이 더한다) |
| `buntos-bootimg fit-root <루트>` | 되돌리기 앞에서 커널을 그 루트에 맞춘다. 보드의 apt-guard 설정이 `GUARD_ROLLBACK_HOOK`으로 부른다. 지금 커널의 모듈이 그 루트에 있으면 그대로 두고, 없으면 이전 커널로 바꾸고, 그것도 없으면 실패한다. 화면은 같은 규칙으로 되돌릴 수 있는 시점을 가린다 |

커널 꾸러미가 깔릴 때 새 커널을 굽는 것은 그 꾸러미의 일이다(TB375FC는 `kernel/tb375fc/package.sh`가 만든 postinst가 `buntos-bootimg kernel-installed`를 부른다).

## 보드 꾸러미

`bsp/<보드>/package/`가 있으면 `bsp/<보드>/mkosi.extra`의 파일이 모두 꾸러미 `buntos-<보드 이름>-board`에 담겨 업데이트로 간다. 이 꾸러미 없이 나온 이미지를 쓰는 기기에는 소프트웨어 업데이트가 켜져 있는 커널의 보드 이름으로 찾아 한 번 깐다. 폴더가 없으면 파일은 이미지에만 들어가고, 고치면 새 이미지를 굽거나 기기에 손으로 넣어야 한다.

| `package/`의 파일 | 내용 |
|---|---|
| `control` | 꾸러미의 머리글. 같은 판의 `buntos-desktop`에 기댄다(`= @VERSION@`). 이름, 판, 아키텍처는 빌드가 적는다 |
| `copyright` | 라이선스 고지 |
| `takeover` | 지금까지 이미지로 나간 /etc 설정 파일의 경로와 SHA-256. 기기의 것이 이 가운데 하나면 새 판으로 바꾸고, 아니면 사용자가 고친 것으로 보고 남긴다. 꾸러미로 처음 나갈 때의 이미지까지만 적으면 되고, 그 뒤는 dpkg가 안다 |

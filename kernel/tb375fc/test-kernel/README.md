# TB375FC 시험 커널

장치 트리와 initramfs를 커널 안에 넣어, LK가 넘기는 트리를 쓰지 않는 커널이다. 2026-11-03에 사용자 기기에서 BusyBox 셸과 화면 콘솔까지 갔다. 결과는 [실측 보고서](../../../docs/hw/lenovo-tb375fc.md) 7절의 "첫 리눅스 부팅"에 있다.

**왜 있나.** 이 기기의 LK에는 `fastboot boot`가 없고, 서명 없는 `dtbo`를 거부하며, 우리 트리에 펌웨어 적재가 찾는 벤더 노드가 없으면 `app_load_scp`에서 멈춘다. 그래서 `_b`에 순정 `vendor_boot`와 `dtbo`를 두어 LK를 통과하고, 커널은 자기 트리를 쓴다. 정식 길이 아니라 시험용이다.

**한계.** 2026-12-10까지는 LK가 더하는 값(메모리 크기, 예약 영역, 펌웨어 주소, 퓨즈 사본)을 받지 못해 8GiB 기기의 16.0.20.091 LK에서 읽은 값을 시험 dts에 박았고, 그 부트 이미지는 다른 기기에 맞지 않았다. 지금은 커널이 부팅 때 LK 트리에서 그 값을 옮겨 받고(아래 "LK 값 합치기"), 2026-12-11부터 시험 dts에는 어느 기기의 값도 없다. UART는 레지스터 접근에서 멈출 수 있어 꺼 두었다.

| 파일 | 내용 |
|---|---|
| `mt6897-lenovo-tb375fc-test.dts` | 커널에 넣는 트리. 보드 dts와 `test-stage.dtsi`를 포함하고 UART를 끈다. 명령줄은 2026-12-09부터 부트 프로필에서 온다. 2026-12-10까지 `gen_dts.py`가 적던 기준 기기 값(메모리, 예약 영역, 펌웨어 주소, 저장소 밖 `lk-private.dtsi`의 퓨즈 사본)은 2026-12-11에 뺐고 `gen_dts.py`도 없앴다 |
| `build-checks.sh` | `build-test.sh`의 검사(2026-12-11, 옛 이름 `device-values.sh`). 만든 트리에 기기 값이 남았거나(퓨즈 사본, `mblock-*`, 0이 아닌 `emi-addr`, wifi `memory-region`, `gpueb_mem_*`) 합치기가 값을 넣을 노드가 없으면 멈춘다. 오래 걸리는 단계는 `run_logged`로 돌려 실패를 덮지 않고, `image_has_build`로 Image에 이번 내장 트리·합치기 코드·판 이름이 있는지 본다 |
| `profiles/dev.cmdline`, `profiles/release.cmdline` | 부트 프로필(내장 명령줄). 개발용은 그 전까지 dts에 박혀 있던 명령줄에 `buntos.usbshell=1`(initramfs의 USB 직렬 셸)만 더했고, 출시용은 개발용 문(`buntos.usbdebug`, `buntos.usbshell`, `buntos.telnet`, `buntos.autoreboot`, `buntos.dump`, `ignore_loglevel`)을 뺐다. 바뀐 곳(2026-12-11): 두 프로필에 프로필 이름 낱말 `buntos.profile=<이름>`을 넣었다. 커널 꾸러미(`../package.sh`)가 이 낱말로 켜진 기기의 프로필을 안다. `profile.sh`는 이 낱말이 꼭 하나이고 파일 이름과 같은지도 본다 |
| `profile.sh` | 프로필을 한 줄로 낸다. 출시용에 개발용 낱말이 있거나, `root=PARTLABEL=buntos`가 없거나, 너무 길면 멈춘다 |
| `tests/run.sh` | 단위 시험: 프로필, `builtin-dtb.py`가 넣는 C 코드를 커널 함수 흉내(`tests/kshim.h`)와 함께 사용자 공간에서 돌린다. 빌드 번호(`../buildno.sh`)와, 가짜 make로 `build.sh`가 넘기는 판 이름도 본다. 합치기(`tests/lk-merge-test.c`), 굽기 전 확인 `tests/merge-check.sh`를 견본 트리로 끝까지 돌리는 통합 시험, `build-checks.sh`도 본다. 흉내가 대신 정의하는 커널 이름은 헤더가 빠져도 컴파일되므로, 넣은 코드가 쓰는 이름마다 그 헤더를 `setup.c`에 넣었는지 따로 본다 |
| `test-stage.dtsi` | 시험하는 단계까지 켤 노드(지금 핀, 클럭, SPMI, USB, UFS, 입력, connsys, RTC, 열, 게이지, GPU, 충전, 화면). 보드 dts는 그대로 두고 여기서만 `okay`로 바꾼다 |
| `builtin-dtb.py` | 작업 트리의 `setup_machine_fdt()`를 고쳐 커널에 넣은 트리를 쓰게 한다. LK의 부팅 모드와 켠 까닭을 명령줄로 넘기고, LK의 트리를 남겨 `/sys/firmware/buntos/lk_fdt`(root만 읽기)로 내놓는다 |
| `build-test.sh` | 빌드 VM에서 시험 커널과 `boot.img`를 만든다. `build.sh kernel`의 빌드 번호를 그대로 써서 판(`7.2.12-tb375fc-<번호>`)이 모듈과 같고, initramfs의 모듈이 다른 빌드 것이면 멈춘다. 단계마다 기록을 `~/buntos-build/tb375fc/test-kernel/<단계>.log`(prepare, olddefconfig, make-image, mkimages)에 남기고, 어느 단계든 실패하거나 Image가 이번 빌드의 것이 아니면 `boot.img`를 만들지 않고 멈춘다(바뀐 곳, 2026-12-11). `boot.img` 옆에 판 정보 `boot.info`(판 이름, 빌드 번호, 해시, 크기, 프로필, 커밋)를 낸다. 기기의 `buntos-bootimg install`이 읽는다(2026-12-11) |
| `flash-b-test.sh` | 맥에서 슬롯 `_b`에 굽는다 |
| `small-root/` | 2b 확인용 작은 Debian 루트. `build.sh <공개 키>`로 만들어 기기의 `buntos` 파티션에 굽는다 |

## 쓰는 법

빌드 VM에서 보통 커널과 initramfs를 만든 뒤 시험 커널을 만든다.

```bash
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'kernel/tb375fc/build.sh all && bsp/lenovo-tb375fc/initramfs/mkinitramfs.sh --modules ~/buntos-build/tb375fc/modules && kernel/tb375fc/test-kernel/build-test.sh'
```

출시용 부트 이미지는 `BUNTOS_BOOT_PROFILE=release`를 주고 만든다. 결과는 `boot-release.img`라 개발용 `boot.img`를 덮지 않는다. 출시용으로 켜면 SSH와 USB 셸이 없으니, 돌아올 길(fastboot, 개발용 `boot.img`)을 먼저 확인하고 굽는다.

```bash
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'BUNTOS_BOOT_PROFILE=release kernel/tb375fc/test-kernel/build-test.sh'
```

단위 시험은 빌드 VM에서 작업 트리를 되돌린 상태(`build.sh prepare` 뒤)로 돌린다.

```bash
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'kernel/tb375fc/test-kernel/tests/run.sh'
```

맥에서 fastboot로 들어가 굽는다. 슬롯은 스크립트가 바꾸지 않는다.

```bash
kernel/tb375fc/test-kernel/flash-b-test.sh <묶음의 image 디렉터리> .handoff/tb375fc-test-kernel/images/boot.img
```

```bash
fastboot --set-active=b && fastboot reboot
```

## UFS 루트

명령줄의 `root=PARTLABEL=buntos`로 initramfs가 넘어간다. `buntos` 파티션이 없거나 못 붙으면 패닉 없이 initramfs 셸에 남고, `buntos.autoreboot`가 그 뒤의 재부팅을 맡는다. 넘어간 뒤로는 맥에서 들어간다.

```bash
ssh root@172.16.42.1
```

커널을 바꿀 때는 fastboot가 없어도 된다. 모듈은 `~/buntos-build/tb375fc/modules/lib/modules/7.2.12-tb375fc-<번호>`를 기기의 `/usr/lib/modules/`에 그대로 넣고 `depmod -a 7.2.12-tb375fc-<번호>`를 돌린다. 그다음 `boot.img`와 `boot.info`를 기기로 보내 `buntos-bootimg install boot.img boot.info`로 굽고 재부팅한다(바뀐 곳, 2026-12-11: 예전에는 `boot_b`에 `dd`로 썼다. 도구는 굽기 전의 커널을 `/var/lib/buntos/boot/prev.img`로 떠 두어 복구 메뉴의 "이전 커널로 켜기"가 쓰게 하고, 쓴 뒤 다시 읽어 해시를 맞댄다. `bsp/lenovo-tb375fc/README.md`의 "루트에서 부트 이미지 굽기"). 빌드마다 판 이름이 달라(2026-12-09부터) 폴더 이름을 바꾸지 않고, 이전 판 폴더는 되돌릴 때를 위해 남겨 둔다. 모듈과 두 프로필의 부트 이미지를 한 꾸러미로 묶어 `apt install ./buntos-tb375fc-kernel-<번호>_….deb` 하나로 넣을 수도 있다(바뀐 곳, 2026-12-11: `kernel/tb375fc/README.md`의 "커널 꾸러미". 꾸러미가 depmod와 굽기를 대신한다). `_a`로 넘어간 뒤 돌아오려면 전원 + 볼륨 올림으로 fastboot에 들어가 `fastboot --set-active=b`를 한다. 그때 재시도도 새로 채워진다.

## LK 트리 보기

커널은 LK가 넘긴 트리를 그대로 남겨 `/sys/firmware/buntos/lk_fdt`로 내놓는다(root만 읽는다, 기기 식별자가 있다). 부팅 뒤에 그 자리가 덮어쓰였으면 CRC가 달라 파일을 만들지 않고 커널 기록에 `the bootloader's tree changed after boot`를 남긴다. 기기가 실제로 쓰는 트리(합친 트리)는 `/sys/firmware/fdt`다. 둘을 같은 부팅에서 떠 오면 굽기 전 확인(아래)에 쓴다. 둘 다 퓨즈 사본이 있어 저장소 밖(`.handoff/`)에 두고, 보통·복구·충전 부팅마다 따로 뜬다.

```bash
mkdir -p .handoff/lk-fdt-$(date +%Y%m%d) && cd .handoff/lk-fdt-$(date +%Y%m%d)
ssh root@172.16.42.1 cat /sys/firmware/buntos/lk_fdt >lk_fdt.dtb
ssh root@172.16.42.1 cat /sys/firmware/fdt >fdt.dtb
ssh root@172.16.42.1 cat /proc/cmdline | tr ' ' '\n' | grep lk_bootmode
```

2026-12-10까지는 `gen_dts.py`로 `lk_fdt`를 시험 dts 꼴로 풀어 맞댔다. 2026-12-11에 시험 dts에서 기기 값을 빼며 없앴다.

## LK 값 합치기

2026-12-10부터 커널은 내장 트리의 쓰기 가능한 사본에 LK 트리의 기기 값을 옮겨 그 사본으로 켠다(설치기·복구 설계안 3.1절 (2), `builtin-dtb.py`의 `tb375fc_merge_lk`). 옮기는 것은 2026-12-10까지 `gen_dts.py`가 기준 기기에서 읽어 시험 dts에 박던 값과 같다: 메모리(`device_type = "memory"`의 `reg`), `/reserved-memory`의 LK 예약 영역(보드 dts에 있는 `mblock-14-framebuffer`·`mblock-2-pstore`와 `reg`가 16바이트가 아닌 것은 빼고, 이름은 밑줄을 `-`로, 소문자로, 주소를 붙여 바꾼다), `/consys@18000000`의 `emi-addr`, `/soc/gpueb@13c00000`의 `gpueb_mem_addr`·`gpueb_mem_size`, `/chosen`의 `atag,devinfo`. wifi가 가리키는 자리에는 새 phandle을 준다(옛 내장 트리처럼 wifi에 phandle이 있으면 그것을 쓴다).

- 시험 dts에서 기기 값을 뺐다(바뀐 곳, 2026-12-11): 세 모드의 합치기를 기기에서 확인한 뒤(#382) 시험 dts의 메모리·예약 영역·펌웨어 주소와 저장소 밖 퓨즈 사본(`lk-private.dtsi`)을 뺐다. 그래서 부트 이미지 하나가 다른 기기(12GB, TB373FU, 다른 LK 판)에도 맞고, 빌드에 `.handoff`의 파일이 필요 없다. `build-test.sh`는 트리에 기기 값이 남았거나 합치기가 값을 넣을 노드가 없으면 멈춘다(`build-checks.sh`).
- 빌드 실패를 덮던 일(바뀐 곳, 2026-12-11): 이 바뀜의 첫 맥 빌드(#383, 912a2f2)는 `setup.c`가 컴파일되지 않았다(`PSCI_0_2_FN_SYSTEM_RESET`은 `uapi/linux/psci.h`에 있고 7.2의 `linux/psci.h`는 그것을 넣지 않는다). 그런데 `build-test.sh`가 make의 출력을 `| grep | tail`로 걸러 종료 코드가 tail의 것이 되었고, 지난 빌드의 Image로 `boot.img`를 쌌다. 헤더를 넣고, 빌드 단계를 `run_logged`로 돌리며, Image 검사를 더했다. 그 `boot.img`(298c651f…)는 맥에서 `boot.img.STALE-do-not-flash`로 이름을 바꿔 두었다.
- 꼭 있어야 하는 것(바뀐 곳, 2026-12-11): 메모리·예약 영역·퓨즈 사본. 값을 모두 먼저 읽고 맞는지 본 뒤에 사본을 고친다. 하나라도 없거나 길이가 틀리거나 사본(내장 트리 + 64 KiB)에 안 들어가면 켤 트리가 없다(내장 트리로 켜면 펌웨어 메모리를 쓰고, 퓨즈 사본이 없으면 efuse와 LVTS가 뜨지 않아 열 보호가 없다). 그때 커널은 PSCI `SYSTEM_RESET`으로 다시 켜고, LK가 슬롯 `_b` 재시도를 다 쓰면(7번) 안드로이드로 간다. 2026-12-10까지는 내장 트리를 그대로 썼다. 사용자 결정(2026-12-11)이다. 다시 켜기 전의 커널 기록은 남지 않으니, 안드로이드에서 root로 `/sys/firmware/fdt`(LK가 넘긴 트리)를 떠 와 굽기 전 확인을 `-`로 돌리면 까닭을 본다.
- 묶음(connsys, GPUEB): LK 트리 `/chosen`의 `atag,boot`(세 번째 32비트 칸)가 보통 부팅(0)이 아니면 LK가 펌웨어를 덜 올린다(바뀐 곳, 2026-12-11). 복구(2)와 꺼진 채 충전(8·9)은 connsys를 올리지 않고 그 값을 비우거나 0으로 두며 그 예약 영역도 넣지 않는다. 복구 모드의 실제 LK 트리(#381)는 `emi-addr`을 순정 트리의 4바이트 0으로 남기고 wifi `memory-region`은 없앴으며, GPUEB 값과 그 예약 영역은 채웠다. 그래서 없는 값, 8바이트 0, 4바이트 0을 모두 "비움"으로 본다. 빈 묶음과 틀린 묶음(반만 참: 주소만 있는 GPUEB, `emi-addr`만 있고 wifi 자리가 없는 connsys, 길이가 틀린 값)은 어느 모드든 그 묶음을 쓰는 노드만 끄고 합친다(connsys면 `consys`·`wifi`·`bluetooth`, GPUEB면 `gpueb`(gpufreq)·`gpu`). 예약 영역은 모두 LK 것이라 꺼도 안전하다. 꺼진 묶음의 값은 보드 dts의 것으로 돌린다(`emi-addr` 0, `gpueb_mem_*`와 wifi `memory-region` 없음). 보통 부팅이나 모드를 모를 때 빈 묶음, 그리고 어느 모드든 틀린 묶음은 까닭을 경고로 남긴다. 2026-12-10까지는 보통 부팅에서 그런 묶음이 있으면 합치기 전체가 내장 트리로 물러났다. LK가 채운 묶음은 맞춰 보고 옮긴다. 순정 복구 커널도 LK 트리를 그대로 받아 같은 예약 영역으로 켜진다. 기기 확인(#382, bbc21c3, 2026-12-11): 복구는 31개, 충전은 40개 예약 영역을 합쳤고, 두 모드 모두 기기가 쓰는 트리(`/sys/firmware/fdt`)가 같은 LK 트리로 돌린 `merge-check.sh`의 결과와 바이트까지 같았다. 복구 모드에서 LK가 VCP 영역을 다른 자리(0xbf600000)에 두는 것도 그대로 예약된다.
- 커널 기록: 합쳤으면 `buntos: the bootloader's memory, N carve-outs, connsys, GPUEB and fuse values are in the tree`, 묶음을 껐으면 `buntos: boot mode M: the bootloader's memory, N carve-outs and fuse values are in the tree; connsys off, GPUEB off`(LK가 채운 묶음은 `merged`, 모드를 모르면 `unknown`)와, 까닭을 남길 때 그 앞에 `buntos: connsys, Wi-Fi and Bluetooth are off: …` 또는 `buntos: GPUEB and the GPU are off: …`. 못 합쳤으면 `buntos: cannot boot: … restarting`(기록은 다시 켜지며 사라진다).
- 굽기 전 확인(바뀐 곳, 2026-12-11): 맥에서 `tests/merge-check.sh <새 test.dtb> <lk_fdt 사본> <같은 부팅의 fdt 사본>`으로 커널과 같은 코드를 돌린다. 지금 기기가 쓰는 트리와 맞대어, 다른 줄이 없으면 새 커널도 이 기기에서 지금과 같은 트리로 켜진다(0으로 끝난다). 빌드가 달라 dtc가 phandle 번호를 다르게 매긴 것은 같은 노드를 가리키면 같은 것으로 보고 그 수만 알린다. 퓨즈 사본은 값을 보이지 않고 같은지만 말한다. 보드 dts나 `test-stage.dtsi`를 바꿨으면 그만큼 다른 줄이 나오는 것이 맞다(3). 합치지 못하면 1이다(그 커널은 이 기기에서 다시 켜진다). 처음 보는 기기에서는 기대 트리 자리에 `-`를 주어 합쳐지는지만 보고, `-o <파일>`로 합친 트리를 써서 `dtc -I dtb -O dts -s`로 읽는다(퓨즈 사본이 있어 0600으로 쓴다). 복구·충전 모드는 그 모드에서 뜬 `lk_fdt`와 `fdt`로 따로 본다.
- 구운 뒤에는 기기의 `/sys/firmware/fdt`가 합친 트리다. 같은 방법으로 떠서 굽기 전 확인의 `-o` 결과와 맞댄다.

## 기록 읽기

명령줄의 `buntos.autoreboot=15`가 따뜻한 재부팅을 반복하게 한다. 재시도를 다 쓰면 LK가 `_a`로 돌아가고, 안드로이드에서 root로 `/sys/fs/pstore/console-ramoops-0`을 읽으면 마지막 부팅의 기록 전체가 나온다. 전원 + 볼륨 올림으로 리셋하면 pstore가 비어 있다. `expdb` 앞에 LK의 kedump가 남아 있으면 부팅마다 옛 기록을 되살리므로 지워야 한다(실측 보고서 7절).

명령줄의 `buntos.dump=1`은 재부팅 직전에 `devices_deferred`, `/proc/interrupts`, `clk_summary`, `regulator_summary`, `pinctrl-maps`, `/sys/class/udc`, 묶인 플랫폼 장치를 `dump: ` 줄로 커널 기록에 남긴다. pmsg는 안드로이드에서 보이지 않아 커널 기록에 쓴다.

USB 가젯이 켜진 뒤로는 맥에서 `/dev/cu.usbmodem*`(직렬 셸)나 `172.16.42.1`(telnet)로 들어간다. 부팅 때 프리로더도 약 3초 동안 같은 꼴의 포트를 내니, `ioreg -p IOUSB`에 `TB375FC`가 보일 때만 쓴다. 들어가서 `touch /run/buntos/no-autoreboot`를 하면 자동 재부팅이 멈춘다. 안드로이드로 돌아가려면 `reboot -f`로 재시도를 다 쓴다.

셸에 머물게 하려면 부트 프로필(`profiles/dev.cmdline`)에서 `buntos.autoreboot`를 빼고 다시 만든다. 빠져나오는 키는 전원 + 볼륨 올림이고, 그 뒤 `fastboot --set-active=a`로 안드로이드로 돌아간다.

# TB375FC 시험 커널

장치 트리와 initramfs를 커널 안에 넣어, LK가 넘기는 트리를 쓰지 않는 커널이다. 2026-11-03에 사용자 기기에서 BusyBox 셸과 화면 콘솔까지 갔다. 결과는 [실측 보고서](../../../docs/hw/lenovo-tb375fc.md) 7절의 "첫 리눅스 부팅"에 있다.

**왜 있나.** 이 기기의 LK에는 `fastboot boot`가 없고, 서명 없는 `dtbo`를 거부하며, 우리 트리에 펌웨어 적재가 찾는 벤더 노드가 없으면 `app_load_scp`에서 멈춘다. 그래서 `_b`에 순정 `vendor_boot`와 `dtbo`를 두어 LK를 통과하고, 커널은 자기 트리를 쓴다. 정식 길이 아니라 시험용이다.

**한계.** LK가 더하는 값(메모리 크기, 예약 영역)을 받지 못한다. [mt6897-lenovo-tb375fc-test.dts](mt6897-lenovo-tb375fc-test.dts)의 값은 8GiB 기기의 16.0.20.091 LK에서 읽은 것이다. 다른 기기나 다른 LK에서는 맞지 않을 수 있다. UART는 레지스터 접근에서 멈출 수 있어 꺼 두었다.

| 파일 | 내용 |
|---|---|
| `gen_dts.py` | 안드로이드의 `/sys/firmware/fdt`에서 예약 영역과 LK가 적는 값(`emi-addr`, `memory-region`, `gpueb_mem_*`)을 읽어 시험 dts를 만든다. 퓨즈 사본 `atag,devinfo`는 기기 값이라 셋째 인자의 `lk-private.dtsi`로 내고 저장소에 넣지 않는다(`.handoff/tb375fc-test-kernel/`). 원본 트리에는 식별자가 있어 저장소에 넣지 않는다 |
| `mt6897-lenovo-tb375fc-test.dts` | 위에서 만든 트리. 보드 dts를 포함하고 메모리, 예약 영역을 더한다. 명령줄은 2026-12-09부터 부트 프로필에서 온다 |
| `profiles/dev.cmdline`, `profiles/release.cmdline` | 부트 프로필(내장 명령줄). 개발용은 그 전까지 dts에 박혀 있던 명령줄에 `buntos.usbshell=1`(initramfs의 USB 직렬 셸)만 더했고, 출시용은 개발용 문(`buntos.usbdebug`, `buntos.usbshell`, `buntos.telnet`, `buntos.autoreboot`, `buntos.dump`, `ignore_loglevel`)을 뺐다 |
| `profile.sh` | 프로필을 한 줄로 낸다. 출시용에 개발용 낱말이 있거나, `root=PARTLABEL=buntos`가 없거나, 너무 길면 멈춘다 |
| `tests/run.sh` | 단위 시험: 프로필, `builtin-dtb.py`가 넣는 C 코드를 커널 함수 흉내(`tests/kshim.h`)와 함께 사용자 공간에서 돌린다. 빌드 번호(`../buildno.sh`)와, 가짜 make로 `build.sh`가 넘기는 판 이름도 본다 |
| `test-stage.dtsi` | 시험하는 단계까지 켤 노드(지금 핀, 클럭, SPMI, USB, UFS, 입력, connsys, RTC, 열, 게이지, GPU, 충전, 화면). 보드 dts는 그대로 두고 여기서만 `okay`로 바꾼다 |
| `builtin-dtb.py` | 작업 트리의 `setup_machine_fdt()`를 고쳐 커널에 넣은 트리를 쓰게 한다. LK의 부팅 모드와 켠 까닭을 명령줄로 넘기고, LK의 트리를 남겨 `/sys/firmware/buntos/lk_fdt`(root만 읽기)로 내놓는다 |
| `build-test.sh` | 빌드 VM에서 시험 커널과 `boot.img`를 만든다. `build.sh kernel`의 빌드 번호를 그대로 써서 판(`7.2.12-tb375fc-<번호>`)이 모듈과 같고, initramfs의 모듈이 다른 빌드 것이면 멈춘다 |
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

커널을 바꿀 때는 fastboot가 없어도 된다. 부트 이미지를 기기로 보내 `boot_b`에 `dd`로 쓰고 재부팅한다. 모듈은 `~/buntos-build/tb375fc/modules/lib/modules/7.2.12-tb375fc-<번호>`를 기기의 `/usr/lib/modules/`에 그대로 넣고 `depmod -a 7.2.12-tb375fc-<번호>`를 돌린다. 빌드마다 판 이름이 달라(2026-12-09부터) 폴더 이름을 바꾸지 않고, 이전 판 폴더는 되돌릴 때를 위해 남겨 둔다. `_a`로 넘어간 뒤 돌아오려면 전원 + 볼륨 올림으로 fastboot에 들어가 `fastboot --set-active=b`를 한다. 그때 재시도도 새로 채워진다.

## LK 트리 보기

커널은 LK가 넘긴 트리를 그대로 남겨 `/sys/firmware/buntos/lk_fdt`로 내놓는다(root만 읽는다, 기기 식별자가 있다). 부팅 뒤에 그 자리가 덮어쓰였으면 CRC가 달라 파일을 만들지 않고 커널 기록에 `the bootloader's tree changed after boot`를 남긴다. 안드로이드 없이 `gen_dts.py`를 돌려 지금 시험 트리와 맞댈 수 있다. 같으면 커널이 LK 값을 합쳐도 지금과 같은 트리가 된다(설치기·복구 설계안 3.1절).

```bash
scp kernel/tb375fc/test-kernel/gen_dts.py root@172.16.42.1:/tmp/
ssh root@172.16.42.1 'python3 -I /tmp/gen_dts.py /sys/firmware/buntos/lk_fdt /tmp/lk.dts /tmp/lk-private.dtsi'
ssh root@172.16.42.1 cat /tmp/lk.dts | diff kernel/tb375fc/test-kernel/mt6897-lenovo-tb375fc-test.dts -
ssh root@172.16.42.1 cat /tmp/lk-private.dtsi | diff .handoff/tb375fc-test-kernel/lk-private.dtsi -
```

`/tmp/lk-private.dtsi`에는 퓨즈 사본이 있으니 맞댄 뒤 기기에서 지운다.

## LK 값 합치기

2026-12-10부터 커널은 내장 트리의 쓰기 가능한 사본에 LK 트리의 기기 값을 옮겨 그 사본으로 켠다(설치기·복구 설계안 3.1절 (2), `builtin-dtb.py`의 `tb375fc_merge_lk`). 옮기는 것은 `gen_dts.py`가 기준 기기에서 읽어 시험 dts에 박은 값과 같다: 메모리(`device_type = "memory"`의 `reg`), `/reserved-memory`의 LK 예약 영역(보드 dts에 있는 `mblock-14-framebuffer`·`mblock-2-pstore`와 `reg`가 16바이트가 아닌 것은 빼고, 이름은 `gen_dts.py`처럼 바꾼다), `/consys@18000000`의 `emi-addr`, `/soc/gpueb@13c00000`의 `gpueb_mem_addr`·`gpueb_mem_size`, `/chosen`의 `atag,devinfo`. 내장 트리의 `mblock-*` 노드는 지우고 LK 것으로 바꾸며, wifi가 가리키는 자리는 내장 트리의 phandle을 그대로 쓴다.

- 모두 아니면 아무것도: 값을 모두 먼저 읽고 맞는지 본 뒤에 사본을 고친다. 하나라도 없거나 길이가 틀리거나 사본(내장 트리 + 64 KiB)에 안 들어가면 내장 트리를 그대로 쓴다. 지금까지와 같은 동작이다.
- 부팅 모드(바뀐 곳, 2026-12-11): LK 트리 `/chosen`의 `atag,boot`(세 번째 32비트 칸)가 보통 부팅(0)이 아니면 LK가 펌웨어를 덜 올린다. 복구(2)와 꺼진 채 충전(8·9)은 connsys를 올리지 않고 그 값을 비우거나 0으로 두며 그 예약 영역도 넣지 않는다. 복구 모드의 실제 LK 트리(#381, 2026-12-11)는 `emi-addr`을 순정 트리의 4바이트 0으로 남기고 wifi `memory-region`은 없앴으며, GPUEB 값과 그 예약 영역은 채웠다. 그래서 없는 값, 8바이트 0, 4바이트 0을 모두 "비움"으로 본다. 그런 모드에서는 LK가 비운 묶음만 빼고 합친다. 메모리·예약 영역·퓨즈 사본은 LK 것이 되고, 빈 묶음을 쓰는 노드는 끈다(connsys면 `consys`·`wifi`·`bluetooth`, GPUEB면 `gpueb`(gpufreq)·`gpu`). 내장 값이 더는 잡혀 있지 않은 메모리를 가리키기 때문이다. 꺼진 묶음의 값은 보드 dts의 것으로 돌린다(`emi-addr` 0, `gpueb_mem_*`와 wifi `memory-region` 없음). LK가 채운 묶음은 보통 부팅처럼 맞춰 보고 옮긴다. 반만 찬 묶음(주소만 있는 GPUEB, `emi-addr`만 있고 wifi 자리가 없는 connsys)과 길이가 틀린 값은 어느 모드든 실패다. 보통 부팅이나 모드를 모를 때는 예전처럼 모든 값이 있어야 한다. 순정 복구 커널도 LK 트리를 그대로 받아 같은 예약 영역으로 켜진다. 2026-12-10까지는 복구 모드에서 합치기가 실패해(`connsys emi-addr did not fit (-1)`, #380) 다른 기기에서도 이 기기의 메모리 배치로 켜졌다. 기기 확인(#382, bbc21c3, 2026-12-11): 복구는 31개, 충전은 40개 예약 영역을 합쳤고, 두 모드 모두 기기가 쓰는 트리(`/sys/firmware/fdt`)가 같은 LK 트리로 돌린 `merge-check.sh`의 결과와 바이트까지 같았다. 복구 모드에서 LK가 VCP 영역을 다른 자리(0xbf600000)에 두는 것도 이제 그대로 예약된다.
- 커널 기록: 합쳤으면 `buntos: the bootloader's memory, N carve-outs, connsys, GPUEB and fuse values are in the tree`, 보통이 아닌 모드에서 묶음을 껐으면 `buntos: boot mode M: the bootloader's memory, N carve-outs and fuse values are in the tree; connsys off, GPUEB off`(LK가 채운 묶음은 `merged`), 못 합쳤으면 `buntos: the built-in tree is used as it is: …`와 까닭.
- 기준 기기(지금 태블릿)에서는 합친 트리가 내장 트리와 같아야 한다. 굽기 전에 맥에서 `tests/merge-check.sh <test.dtb> <lk_fdt 사본>`으로 커널과 같은 코드를 돌려 본다. 다른 줄이 없으면 0으로 끝난다. 퓨즈 사본은 값을 보이지 않고 같은지만 말한다. 부팅 모드는 LK 트리에서 읽어 보이며, 복구나 충전 모드에서 뜬 사본이면 꺼진 노드와 빠진 예약 영역만큼 다른 줄이 나오는 것이 맞다(3으로 끝난다).
- 구운 뒤에는 기기의 `/sys/firmware/fdt`가 합친 트리다. `dtc -I dtb -O dts -s`로 풀어 `test.dtb`와 맞댄다.
- 시험 dts의 기기 값과 `lk-private.dtsi`는 아직 남긴다. 합치기가 실패할 때 지금처럼 켜지게 하는 예비다. 빼는 것은 기기에서 합치기를 확인한 뒤에 정한다.

## 기록 읽기

명령줄의 `buntos.autoreboot=15`가 따뜻한 재부팅을 반복하게 한다. 재시도를 다 쓰면 LK가 `_a`로 돌아가고, 안드로이드에서 root로 `/sys/fs/pstore/console-ramoops-0`을 읽으면 마지막 부팅의 기록 전체가 나온다. 전원 + 볼륨 올림으로 리셋하면 pstore가 비어 있다. `expdb` 앞에 LK의 kedump가 남아 있으면 부팅마다 옛 기록을 되살리므로 지워야 한다(실측 보고서 7절).

명령줄의 `buntos.dump=1`은 재부팅 직전에 `devices_deferred`, `/proc/interrupts`, `clk_summary`, `regulator_summary`, `pinctrl-maps`, `/sys/class/udc`, 묶인 플랫폼 장치를 `dump: ` 줄로 커널 기록에 남긴다. pmsg는 안드로이드에서 보이지 않아 커널 기록에 쓴다.

USB 가젯이 켜진 뒤로는 맥에서 `/dev/cu.usbmodem*`(직렬 셸)나 `172.16.42.1`(telnet)로 들어간다. 부팅 때 프리로더도 약 3초 동안 같은 꼴의 포트를 내니, `ioreg -p IOUSB`에 `TB375FC`가 보일 때만 쓴다. 들어가서 `touch /run/buntos/no-autoreboot`를 하면 자동 재부팅이 멈춘다. 안드로이드로 돌아가려면 `reboot -f`로 재시도를 다 쓴다.

셸에 머물게 하려면 시험 dts에서 `buntos.autoreboot`를 빼고 다시 만든다. 빠져나오는 키는 전원 + 볼륨 올림이고, 그 뒤 `fastboot --set-active=a`로 안드로이드로 돌아간다.

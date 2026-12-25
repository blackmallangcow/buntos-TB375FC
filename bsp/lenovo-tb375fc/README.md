# TB375FC BSP

TB375FC(와 같은 하드웨어인 TB373FU)의 LK가 읽는 부트 이미지와 첫 부팅용 initramfs를 만든다. 꼴은 [설계안](../../docs/tb375fc/DESIGN.md) 2.2절을 따르고, 원래 펌웨어(글로벌판 ZUI 17.0.04.266)에서 읽은 값은 [하드웨어 실측](../../docs/hw/lenovo-tb375fc.md) 2절에 있다.

| 곳 | 내용 |
|---|---|
| `boot/mkimages.sh` | boot·init_boot·vendor_boot·dtbo를 만든다. 헤더 v4, 커널은 LZ4 legacy, vendor_boot의 DTB 영역은 DT 표(`dt_table.py`), dtbo는 빈 오버레이 하나 |
| `boot/test.sh` | 넷을 만들어 다시 풀고 넣은 것과 바이트를 견준다. 원래 이미지가 있으면 머리 필드도 견준다(`check_images.py`) |
| `initramfs/` | busybox initramfs. 화면·UART에 셸을 띄우고, 직전 부팅의 pstore 기록을 떠 둔다. 명령줄에 `root=`가 있으면 그 파티션으로 넘어간다(`switch_root`). 못 넘어가면 까닭을 남기고 복구 메뉴(아래 절)를 띄운다. 메뉴가 뜨지 못하면 셸과 USB 가젯(ACM + NCM, 기기 172.16.42.1)으로 남아 nvdata·nvcfg·persist를 읽기 전용으로 붙인다 |
| `initramfs/test.sh` | 루트 전환을 QEMU virt에서 시험한다. 쪽 4096바이트 GPT 디스크, 넘어가지 못하는 경우 열아홉 가지, boot.conf, `@home` 붙이기(2026-12-12, 경우 이름 `home`), 복구 메뉴(화면을 `buntos-recovery preview`와 픽셀까지 맞대고 키를 넣는다. 2026-12-12부터 스냅숏에 지금 커널의 모듈이 없을 때 "이전 시스템으로 켜기"가 아무것도 바꾸지 않고 멈추는 길도 본다), 공장 초기화(2026-12-12, 경우 이름 `factory`: 메뉴에서 고르고 전원 키 3초, 끊긴 초기화를 루트로 넘어가지 않고 마저 하기, 메뉴 없이 마저 하기, 꺼진 채 충전에서는 손대지 않기. 다음 부팅에서 새 루트와 맨 위에 남은 것, boot_b를 본다. btrfs-progs 6.12 이상), `--root`를 주면 systemd·가젯·SSH까지 본다. 시험 이미지 설정은 `initramfs/test-image/` |
| `initramfs/recovery-action-test.sh` | 복구 메뉴의 디스크 일(`recovery-action`)과 `buntos-recovery`의 도구(스냅숏, 슬롯, 파일 꺼내기 서버)를 루프 장치의 진짜 btrfs에서 시험한다. 기기와 QEMU 없이 루트 권한만 있으면 busybox sh와 dash로 돈다. 2026-12-11부터 `buntos-bootimg install`로 구운 뒤 "이전 커널로 켜기"로 되돌리는 길과, "이전 시스템으로 켜기"가 커널도 그 스냅숏에 맞추는 길(맞는 이전 커널이 없으면 멈추는지, 루트를 돌리지 못하면 커널도 되돌리는지)을 본다. 2026-12-12부터 공장 초기화(보임 조건, 출시용·개발용, 부트 이미지 쓰기 실패, 차례마다 끊은 뒤 이어 하기)도 본다 |
| `initramfs/bootimg-test.sh` | 루트에서 부트 이미지를 굽는 `buntos-bootimg`의 단위 시험(2026-12-11). boot_b를 보통 파일로 두고 root 없이 dash와 busybox sh로 돈다. 다시 읽기가 틀리는 장치와 자리 모자람은 대역(`dd`, `df`)으로 흉내 낸다. 프로필, 꾸러미가 부르는 `kernel-installed`·`kernel-removable`, `apt-guard rollback`이 부르는 `fit-root`도 본다 |
| `initramfs/home-test.sh` | 홈을 서브볼륨 `@home`으로 옮기는 `buntos-home`(아래 "/home 분리" 절)의 시험(2026-12-12). 루프 장치의 진짜 btrfs에서 root로, 기기의 `/bin/sh`인 dash로 돈다. 거절할 때(로그인한 사용자, /home 아래를 연 프로세스·마운트·서브볼륨, 여유, 꺼진 서비스, `@home`을 모르는 initramfs, 함께 도는 `buntos-home`), 복사 중 바뀜과 실패, 옮긴 내용(도구와 따로 만든 목록: 내용 해시, 확장 속성, 하드 링크, 나노초 시각), `undo`·`finish`·`mount`를 본다 |
| `initramfs/factory-test.sh` | 공장 초기화를 마련하는 `buntos-factory`(아래 "공장 초기화" 절)의 시험(2026-12-12). 루프 장치의 진짜 btrfs에서 root로, dash로 돈다. 진짜 `btrfs send` 흐름을 받고(해시·크기 틀림, 잘린 흐름, 서브볼륨 둘, 쓸 수 없는 이미지, 옛 판 갈기, 멈춘 receive의 찌꺼기), 꾸러미에 없는 펌웨어만 모으는지, `try`가 한 번만 켜 보게 적는지 본다. `buntos-recovery`가 빌드돼 있으면 끝에 그 맨 위에서 `recovery-action factory`까지 돌린다 |
| `initramfs/install-test/` | 설치 모드(아래 "설치 모드" 절)를 QEMU에서 처음부터 끝까지 시험한다(2026-12-25). `run.py`가 이 기기 꼴의 디스크(`disk.py`)로 가상 태블릿을 띄우고, 그 안의 "컴퓨터"(`pc.sh`)가 진짜 `fastboot` 명령으로 설치한다. 끝난 디스크를 밖에서 확인하고 새 루트로 켜 본다. 취소, 끊긴 뒤 이어 받기, 틀린 이미지와 다른 기기의 이미지, 깨진 파티션 표, 아무 쓰기에서나 전원이 나간 디스크도 본다 |
| `board/tb375fc.conf` | 공통 프로그램이 알아야 하는 이 보드의 사실: 복구 메뉴의 키, 커널과 안드로이드의 자리, PC에서 구울 수 있는 파티션, 루트의 자리, 펌웨어의 출처. 꾸러미 `buntos-desktop`에 들어 업데이트로 가고, initramfs에는 `/usr/lib/buntos/board.conf`로 들어간다([보드 폴더](../README.md)) |
| `mkosi.extra/` | 진짜 루트에 넣는 것: 개발용 USB 길(가젯 스크립트, 서비스 셋), 프리셋, apt 보호와 buntOS apt 저장소의 공개 키·원천·고정(아래 절), 파일 시스템 늘리기 설정, UFS를 데스크톱에서 가리는 udev 규칙(`usr/lib/udev/rules.d/90-buntos-tb375fc-hide-ufs.rules`), UFS 부트 LU(프리로더)를 떼어 내는 udev 규칙(`usr/lib/udev/rules.d/60-buntos-tb375fc-ufs-boot-lu.rules`), 부팅 때 드라이버를 올리는 서비스(`buntos-display`, `buntos-gpu`, `buntos-wifi`, `buntos-charge`) |
| `video/test.sh` | `video-up`을 가짜 sysfs·modprobe·systemctl과 가짜 시계로 시험한다. 덮개를 닫고 켠 깜빡임, 3초 경계, 올리는 도중 꺼짐, 바깥 화면만 켜짐, `--late`에서 화면이 켜진 뒤 올리는지, 모듈이 실패할 때를 본다. 기기와 루트 권한이 필요 없다 |
| `wifi/test.sh` | `wifi-boot-kick`을 가짜 busybox·modprobe·systemctl·sleep으로 시험한다. 주소가 있을 때 손대지 않는지, 없을 때 내리고 올리는 차례, Bluetooth 서비스의 상태(돌았음·실패·돌지 않음)마다 주소를 넣는 길, 실패를 실패로 끝내는지 본다. 기기와 루트 권한이 필요 없다 |
| `udev/test.sh` | UFS 가리기 규칙을 시험한다. 인자 없이 돌면 몇 초 만에 `udevadm verify`와 규칙 검사(UDISKS_* 말고는 정하지 않는지, 규칙이 기대는 장치 트리 노드·드라이버 이름이 소스에 있는지)를 본다. `--root`를 주면 QEMU virt에서 UFS(LU 둘, 4096바이트 쪽 GPT에 안드로이드를 흉내 낸 파티션과 buntOS 루트)와 USB 메모리를 함께 달아 initramfs로 루트에 넘어간 뒤, 진짜 udev가 UFS에만 값을 붙이는지, `/dev/disk/by-partlabel`·nvdata `ro,noload` 붙이기·슬롯 굽기가 그대로인지, 이미지에 udisks2가 있으면 gvfs가 UFS 볼륨을 내놓지 않는지까지 본다 |
| `mkosi.postinst.chroot` | systemd-repart와 gpt-auto 생성기를 가리고, 파일 시스템 늘리기를 켠다. 이 기기에서는 GPT를 고치면 안 된다 |
| `firmware/` | 기기에서 받은 원천(파티션 백업, vendor 파일)에서 펌웨어와 보정값을 고른다(`manifest.tsv`). 뽑은 파일은 저장소에 넣지 않는다 |
| `mesa/build.sh` | Mesa 26.3을 이미지와 같은 Debian 스냅숏의 컨테이너에서 빌드해 꾸러미로 만든다 |
| `upower/` | 직충전 중에도 남은 시간이 나오도록 고친 UPower 데몬을 같은 방식으로 꾸러미로 만든다(패치와 `build.sh`) |
| `vaapi/` | 비디오 디코더(`mt6897-vdec`)를 VA-API로 내는 libva 드라이버(`mt6897_va.c`, VP9 Profile 0)와 시험 프로그램(`va-vp9-test.c`). `build.sh`가 꾸러미 `buntos-tb375fc-vaapi`로 만든다 |
| `libcamera/` | 앞 카메라를 아는 libcamera를 꾸러미 `buntos-libcamera`로 만든다(패치 둘과 `build.sh`). Debian의 libcamera 소스에 simple 파이프라인 항목(`mt6897-camsv`, 소프트 ISP)과 SC820CS 센서 도우미를 얹어 `/opt/libcamera`에 넣고, ld.so.conf로 Debian의 것보다 먼저 찾게 한다. 소프트 ISP의 출력 버퍼는 `modules-load.d`가 부팅 때 올리는 `system_heap`에서 받고, udev 규칙이 그 heap을 video 그룹에 연다 |
| `mkosi.conf` | mkosi 보드 프로필(`tools/image/build.sh lenovo-tb375fc`). Debian 커널 대신 `kernel/tb375fc/build.sh image`가 만든 커널 .deb를 넣고, 루트 파티션 파일과 UKI에서 꺼낸 커널·initrd를 따로 낸다 |


## 부팅 때 올리는 드라이버

명령줄의 `modprobe.blacklist`가 자동 적재를 막고 서비스가 차례를 정한다. 모두 프리셋으로 켜져 있다.

| 서비스 | 하는 일 | 차례 |
|---|---|---|
| `buntos-display.service` | PHY, mtk-mmsys, 패널, mediatek-drm을 올리고 DSI 커넥터를 기다린다. 화면 노드가 꺼진 커널이면 simple-framebuffer 그대로 둔다 | 로그인 화면 전 |
| `buntos-gpu.service` | panthor를 올리고 렌더 노드를 기다린다. 안 뜨면 CPU로 그린다 | 로그인 화면 전 |
| `buntos-wifi.service` | mt7921soc를 올린다. NetworkManager가 wlan0을 받는다 | 로그인 화면 뒤 |
| `buntos-wifi-boot-kick.service` | 부팅 75초 뒤에도 wlan0에 IPv4 주소가 없으면 `mt7921soc`와 `btmtkbeif`를 내렸다가 다시 올린다(`libexec/buntos/wifi-boot-kick`). Bluetooth는 `buntos-bluetooth.service`를 다시 시작해 주소까지 넣는다. 부팅 때 Wi-Fi가 인증 시간 초과로 붙지 못하는 일(2026-12-06~09 부팅 22번 가운데 3번)을 살린다. 끄지 않는다. 이것 때문에 `multi-user.target`은 75초 남짓에 닿는다(유닛의 주석 참고). 시험은 `wifi/test.sh` | 부팅 75초 뒤 |
| `buntos-bluetooth.service` | `btmtkbeif`를 올리고 `bluetooth-up`이 어댑터에 주소를 넣는다. 주소는 처음 켤 때 만들어 `/var/lib/buntos/bluetooth-address`에 둔다. 공장 주소를 쓰려면 이 파일을 바꾼다 | Wi-Fi 뒤 |
| `buntos-sound.service` | AFE, MT6368 코덱, 앰프, 카드를 올리고 `persist`의 앰프 보정값을 읽기 전용으로 읽어 넣는다. 못 읽으면 드라이버가 앰프를 -30 dB 아래로 묶는다 | 로그인 화면 뒤 |
| `buntos-charge.service` | 온도 감시(`charge-guard`: 배터리 40도, 커넥터 55도)를 먼저 걸고 충전 드라이버를 올린다. 끄려면 `systemctl stop`(이번 부팅), `systemctl disable`(다음 부팅부터) | 로그인 화면 뒤 |
| `buntos-charging.target`, `buntos-charging.service` | 충전기가 꺼진 태블릿을 켠 부팅(LK 부팅 모드 8·9)이면 `buntos-charging-generator`가 기본 목표로 고른다. 화면과 충전만 올리고 충전 화면(`libexec/buntos/charging-screen`)을 띄운다. 전원 키를 2초 잡으면 보통으로 다시 켜고, 충전기를 빼면 끈다([꺼진 채 충전](../../docs/tb375fc/offmode-charging.md)) | 꺼진 채 충전일 때만 |
| `buntos-sleep-keys.service` | logind가 잠자기를 시작할 때마다 전원 키의 누름 횟수를 적는다(`charge-sleep mark`). 잠자기 작업이 그 뒤의 누름에 잠들지 않고 끝난다 | D-Bus 뒤 |
| `buntos-power-profile.service` | power-profiles-daemon의 프로필을 따라 CPU 클럭 상한(`scaling_max_freq`)과 schedutil `rate_limit_us`를 건다(`libexec/buntos/power-profile`). 이 기기에서는 ppd가 클럭을 다룰 드라이버를 찾지 못해 프로필 이름만 바뀌기 때문이다. 저전력 모드는 큰 코어와 프라임 코어 2.4 GHz, 작은 코어 1.8 GHz에 3 ms, 자동(balanced)은 모든 클럭에 1.5 ms다. ppd가 다시 떠도 다시 건다 | D-Bus 뒤 |
| `buntos-video.service` | 디코더 쪽 버스와 IOMMU(`mtk-smi`, `mtk_iommu`), 전압 요청 블록(`mtk-dvfsrc`), 비디오 코프로세서(`mt6897-vcp`), 디코더(`mt6897-vdec`)를 차례대로 올리고, 그 뒤에 카메라 수신부(`mt6897-seninf`)와 캡처(`mt6897-camsv`)를 올린다(`libexec/buntos/video-up`). 카메라 둘도 코프로세서에 기대므로 그 뒤에 온다. 컴포지터가 화면을 처음 설정한 뒤까지 기다린다. 그 전에 올리면 부팅 화면이 깨진다. 바뀐 곳(2026-12-09): 내장 화면(DSI 커넥터)이 3초 동안 줄곧 `enabled`여야 올리고, 모듈마다 바로 앞에서 다시 본다. 화면이 꺼진 채 디코더 쪽 전원을 켜면 SSPM이 멈춰 기기가 다시 켜진다(덮개를 닫은 채 켤 때의 깜빡임). 60초 안에 화면이 켜지지 않으면 올리지 않고 `buntos-video-late.service`에 넘긴다. 디코더 노드가 꺼진 커널이면 아무것도 하지 않는다. 시험은 `video/test.sh`(가짜 sysfs) | 로그인 화면이 뜬 뒤 |
| `buntos-video-late.service` | 부팅 중에 내장 화면이 켜지지 않았을 때만 `buntos-video`가 띄운다(`video-up --late`). 덮개를 열어 화면이 3초 켜져 있으면 그때 올린다. 프리셋에 없다 | 덮개를 연 뒤 |

전원 키: `logind.conf.d/50-tb375fc.conf`가 누르면 잠들게 하고, 10초 잡기는 커널이 한다(패치 0186). 세션 동안은 컴포지터가 전원 키를 logind에게서 가져 짧은 누름에 같은 잠자기를 청하고, 0.8초 누르고 있으면 셸이 전원 메뉴(시스템 종료, 다시 시작, 잠자기)를 띄운다(`comp/src/idle.rs`). 그러려면 키가 누름과 뗌을 바로 알려야 해서 컴포지터가 키를 가진 동안만 `power_key_report`를 `press`로 두고 놓을 때 `click`으로 되돌린다(패치 0257. `usr/lib/udev/rules.d/70-buntos-tb375fc-power-key.rules`가 그 속성을 input 그룹에 연다). 컴퓨터에 꽂힌 USB 가젯은 컨트롤러가 잠들지 못하게 해서 `system-sleep/buntos-usb-gadget`가 잠든 동안 뗀다. 자세한 것은 [체크리스트 9.7절](../../docs/tb375fc/bringup-checklist.md)이다.

잠자기 도중의 전원 키: 잠자기 작업(`charge-sleep`, 충전기가 없어도 이것이다)은 잠들기 바로 앞에 `/sys/power/wakeup_count`를 되써서, 잠드는 도중의 누름에 커널이 잠자기를 그만두게 한다. 누름은 logind가 잠자기를 시작한 순간(PrepareForSleep(true))부터 센다. 그 순간의 전원 키 횟수는 `buntos-sleep-keys.service`(`charge-sleep mark`)가 `/run/buntos-sleep-keys/keys`에 적는다. logind는 지연 억제(잠금 화면, 네트워크)를 기다리는 동안 전원 키를 버리므로, 그때의 누름도 잠자기 작업이 보고 잠들지 않고 끝낸다. 깨어 있는 동안 누른 전원 키는 드라이버가 뗄 때 클릭으로 알리므로, 전원 키로 끝나는 잠자기 작업은 키를 뗄 때까지 기다린다. 작업이 끝난 뒤에 닿은 클릭을 logind가 새 잠자기로 받지 않게 한다. 잠자기는 `mem` 하나만 시도한다(`sleep.conf.d/50-buntos-tb375fc.conf`). systemd가 다음 상태 `freeze`로 다시 잠들어 누름을 잃지 않게 한다.

잠든 동안 충전: 충전기가 꽂혀 있으면 잠자기가 `libexec/buntos/charge-sleep`으로 간다(`systemd-suspend.service.d/50-buntos-charge-sleep.conf`). 순정처럼 RTC 알람으로 10초마다 화면 없이 깨어, 충전 드라이버가 온도와 전압을 다시 보고 깨어 있을 때와 같이 충전하게 한 뒤 다시 잠든다(패치 0205~0208). 차지 펌프가 도는 동안은 잠들지 않고 화면만 끈 채 깨어 있다. 키, 덮개, 충전기 뽑기에 끝나고, 기록은 `/var/log/buntos-charge/sleep.log`에 남는다. `charge-guard`의 30초 타이머는 잠든 시간을 세지 않으므로, `buntos-charge.service`가 도는 동안은 `charge-sleep`이 세 번 깰 때마다(30초) `charge-guard check`로 한 번 보게 한다. 충전기가 없으면 예전과 같은 잠자기다.

Wi-Fi, 소리, 충전, 비디오는 `multi-user.target` 앞이라, 적재에서 멈추면 슬롯의 재시도가 줄어 안드로이드로 돌아갈 길이 남는다(`buntos-slot-keep.service`). LK는 슬롯 b로 켤 때마다 재시도를 줄이므로(LK 부팅 메뉴와 fastboot로 들어갈 때도 준다), 꺼진 채 충전 부팅도 충전 화면을 띄운 뒤 `buntos-slot-keep.service`를 부르고, 복구 메뉴가 돌고 끝난 부팅은 initramfs가 `recovery-action keep-slot`으로 되돌린다. 바뀐 곳(2026-12-10): 전에는 이 두 부팅이 재시도를 줄이기만 해, 시험하며 충전·복구·fastboot를 이어서 거치자 `_b`가 1까지 내려갔다. 덮개를 닫은 채 켜 비디오를 `buntos-video-late`로 넘긴 부팅은 디코더 적재를 기다리지 않고 성공으로 표시된다.

LK의 덤프: 순정 LK는 패닉이나 워치독 뒤에 pstore 자리와 하드웨어 상태를 `expdb` 파티션 앞에 적고, 그 뒤의 모든 부팅에서 그 사본을 pstore 자리에 덮는다. 남겨 두면 직전 부팅의 커널 기록(`console-ramoops-0`)이 넘어오지 않으므로, `buntos-kedump-clear.service`(`libexec/buntos/kedump-clear`)가 부팅 때 덤프를 `/var/lib/buntos/kedump`에 gzip으로 보관하고(새것 둘, root만 읽는다) 머리를 0으로 한다. 덤프에는 장치 트리와 메모리 조각이 들어 있으니 밖에 올리지 않는다.

GPU의 클럭은 평소 542 MHz까지만 쓴다(`mkosi.extra/usr/lib/modprobe.d/90-buntos-tb375fc-gpu.conf`, 그 위에서는 전원부 소리가 난다). 스크롤처럼 다음 프레임을 곧바로 그리는 일은 프레임이 떨어져도 드라이버가 이 상한을 풀지 않으므로, 컴포지터의 프레임 바닥이 GPU의 최소 클럭을 올린다: 사람이 화면을 움직이는 동안 프레임이 초당 60 아래로 떨어지면 올리고, 지켜지거나 움직임이 멈추면 푼다(buntOS 설계안 8.2절). `mkosi.extra/usr/lib/udev/rules.d/90-buntos-tb375fc-gpu.rules`가 그 파일(devfreq `min_freq`)을 render 그룹에 연다. 올릴 수 있는 클럭을 묶으려면 `/etc/buntos/comp.toml`의 `[gpu] min-fps-max-mhz`를 쓴다. 저전력 모드(power-profiles-daemon의 `power-saver`)에서는 프레임 바닥이 클럭을 올리지 않는다.

GPU에는 Mesa 26.3이 있어야 한다(G615는 26.3부터 돈다. 이미지의 Debian 스냅숏은 26.1이다). `mesa/build.sh`가 꾸러미 `buntos-mesa`로 만들어 `/opt/mesa`에 넣고 `/etc/ld.so.conf.d/00-opt-mesa.conf`로 Debian의 Mesa보다 먼저 찾게 한다. GPU 펌웨어(`arm/mali/arch11.8/mali_csffw.bin`)는 Debian의 `firmware-misc-nonfree`에 있다.

비디오 디코더: 칩의 디코더는 순정 비디오 펌웨어가 돌리고, 커널 드라이버(패치 0222)가 V4L2 디코더로 낸다. `vaapi/build.sh`가 그것을 VA-API로 내는 드라이버를 꾸러미 `buntos-tb375fc-vaapi`로 만들어 libva의 드라이버 폴더에 넣는다. libva가 GPU 드라이버 이름(`panthor`)으로 찾으므로 그 이름으로도 둔다. Firefox(arm64)는 내장 VA-API가 없어 시스템 `libavcodec63`의 VA-API로 이 드라이버를 쓴다. 지금은 VP9뿐이고, YouTube가 VP9를 주려면 Firefox에서 AV1을 꺼야 한다(`media.av1.enabled`, 기본값은 건드리지 않는다). 전압 요청 블록을 켜 두는 동안 VCORE가 0.05 V 높다. 끄려면 `systemctl disable buntos-video.service` 뒤 재부팅한다([비디오 디코딩 조사](../../docs/tb375fc/video-decode.md) 7.4절).

UPower 1.91.5는 PPS 충전기를 쓰는 동안 USB 포트의 `online` 값 2를 받지 못해 충전 속도를 0으로 둔다. 그래서 직충전 중에는 남은 시간이 나오지 않는다. `upower/build.sh`가 고친 데몬을 꾸러미 `buntos-upower`로 만들어 `/opt/upower`에 넣고, systemd drop-in이 그 데몬을 띄운다. Debian의 `upower`는 그대로 둔다. 꾸러미를 지우면 Debian의 데몬으로 돌아가고, UPower에 이 고침이 들어오면 폴더와 `mkosi.conf`의 항목을 지운다.

레시피에 넣지 않은 것: 터치 펌웨어, Wi-Fi 보정 파일, 스피커 앰프의 튜닝 파일(`/usr/lib/firmware/lenovo/tb375fc/`). 제조사와 기기의 파일이라 저장소에 넣지 않는다. 이미지를 구운 뒤 따로 넣는다.

## 만들기

빌드 VM(`buntos-dev`)에서 한다. 커널 빌드 도구(`kernel/tb375fc/README.md`)에 더해 다음이 필요하다.

```bash
limactl shell buntos-dev -- sudo apt-get install -y busybox-static mkbootimg
```

명령은 맥에서 저장소 맨 위 폴더에서 실행한다(VM은 저장소를 같은 경로로 마운트한다).

1. 커널: `kernel/tb375fc/build.sh all`
2. initramfs: 커널 모듈을 함께 넣는다. 출력은 `~/buntos-build/tb375fc/images/initramfs.cpio.lz4`다.

```bash
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'bsp/lenovo-tb375fc/initramfs/mkinitramfs.sh --modules ~/buntos-build/tb375fc/modules'
```

3. 부트 이미지: 출력은 `~/buntos-build/tb375fc/images/`의 이미지 넷과 `images.txt`(입력, 명령줄, 해시)다.

```bash
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'K=~/buntos-build/tb375fc/out/arch/arm64/boot && bsp/lenovo-tb375fc/boot/mkimages.sh --kernel $K/Image --dtb $K/dts/mediatek/mt6897-lenovo-tb375fc.dtb --initramfs ~/buntos-build/tb375fc/images/initramfs.cpio.lz4'
```

4. 시험: 입력을 주지 않으면 가짜 커널·트리·cpio로 돈다. 원래 이미지는 `.handoff/tb375fc/stock/`에서 찾는다(레노버 파일이라 저장소에 넣지 않는다).

```bash
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'bsp/lenovo-tb375fc/boot/test.sh'
```

5. 맛보기: 기기 없이 같은 커널과 initramfs를 빌드 VM의 QEMU virt로 띄워 init이 끝까지 도는지 본다. 장치 트리는 QEMU 것이라 vendor_boot 표지, UDC, nvdata는 없다고 나온다. 셸에서 `poweroff -f`로 끝낸다.

```bash
limactl shell buntos-dev -- bash -lc 'B=~/buntos-build/tb375fc; qemu-system-aarch64 -M virt -cpu host -accel kvm -smp 2 -m 1024 -nographic -no-reboot -kernel $B/out/arch/arm64/boot/Image -initrd $B/images/initramfs.cpio.lz4 -append "console=ttyAMA0 buntos.wait=3"'
```

LK처럼 vendor_boot의 램디스크 조각을 initramfs 앞에 이어 붙여 `-initrd`로 주면 init이 표지를 알아본다(2026-11-01 확인).

6. 루트 전환 시험: QEMU virt(KVM)에서 명령줄을 바꿔 가며 띄운다. 빌드 디스크를 약 1GB 쓰고, 끝나면 기록(`log/`)만 남긴다. `--root`까지 주면 약 11분 걸린다.

```bash
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'bsp/lenovo-tb375fc/initramfs/test.sh'
```

systemd까지 보려면 작은 시험 이미지를 만들어 `--root`로 준다(`initramfs/test-image/mkosi.conf`, 루트 파일 약 1.3GB).

```bash
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'O=~/buntos-build/tb375fc/initramfs-verify/mkosi-out && mkosi -C bsp/lenovo-tb375fc/initramfs/test-image --include="$PWD/bsp/lenovo-tb375fc" --output-directory=$O -f build && bsp/lenovo-tb375fc/initramfs/test.sh --root $O/buntos.root-arm64.raw'
```

7. UFS 가리기 규칙 시험: 규칙 검사는 몇 초면 된다. `--root`를 주면 QEMU에서 UFS와 USB 메모리를 달아 본다(빌드 디스크를 1GB 안팎 쓰고, 끝나면 기록만 남긴다. 호스트가 한가하면 3~4분이다). 6번의 작은 시험 이미지나 전체 이미지의 루트 파티션 파일을 줄 수 있다. 보드 프로필(`--include`)로 만든 것이어야 규칙이 들어 있다. 이미지에 udisks2·gvfs·dbus가 있으면 gvfs와 udisksctl 시험도 한다.

   ```bash
   limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'bsp/lenovo-tb375fc/udev/test.sh'
   limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'bsp/lenovo-tb375fc/udev/test.sh --root <루트 파티션 파일>'
   ```

## 이미지

buntOS 이미지는 공통 레시피(`image/`)에 이 폴더의 `mkosi.conf`를 얹어 만든다.

1. 커널 꾸러미: `kernel/tb375fc/build.sh image`(출력 `~/buntos-build/tb375fc/deb/`)
2. Mesa 꾸러미: `bsp/lenovo-tb375fc/mesa/build.sh`(출력 `~/buntos-build/tb375fc/mesa-deb/`). 처음 약 20분, 디스크 약 5GB다. 판이 그대로면 다시 돌리지 않아도 된다
3. UPower 꾸러미: `bsp/lenovo-tb375fc/upower/build.sh`(출력 `~/buntos-build/tb375fc/upower-deb/`). 처음 몇 분 걸리고, 판이 그대로면 다시 돌리지 않아도 된다
4. VA-API 드라이버 꾸러미: `bsp/lenovo-tb375fc/vaapi/build.sh`(출력 `~/buntos-build/tb375fc/vaapi-deb/`)
5. libcamera 꾸러미: `bsp/lenovo-tb375fc/libcamera/build.sh`(출력 `~/buntos-build/tb375fc/libcamera-deb/`)
6. 이미지: `tools/image/build.sh lenovo-tb375fc`. 맥 여유가 30GB 이상일 때 한다(자체 컴포넌트를 cargo로 빌드하고 mkosi가 최대 약 14GB를 쓴다)

- 공통 레시피의 `Bootable=yes`, `Bootloader=systemd-boot`는 보드 프로필에서 바꿀 수 없다(mkosi가 보드 프로필을 먼저 읽는다). 그래서 이미지에는 ESP, systemd-boot, UKI가 그대로 생긴다. U-Boot로 EFI 부팅을 하게 되면(설계안 D3) 그대로 쓴다.
- 커널 꾸러미는 커널을 `/boot/vmlinuz-<판>`에 두고, mkosi가 그것을 `/usr/lib/modules/<판>/vmlinuz`로 복사해 UKI를 만든다.
- LK로 띄울 때는 루트 파티션(`buntos.root-arm64.raw`)만 기기에 굽는다. 부트 이미지는 같은 커널 꾸러미의 Image·장치 트리·모듈로 `boot/mkimages.sh`가 만든다(꾸러미를 `dpkg-deb -x`로 풀어 `--kernel`, `--dtb`, `mkinitramfs.sh --modules`에 준다).
- 이 기기의 UFS에는 안드로이드 파티션이 함께 있다. 공통 레시피는 처음 켤 때 `systemd-repart`로 GPT를 고쳐 루트를 늘리는데, 보드 프로필은 이것을 가린다(`mkosi.postinst.chroot`). GPT 형식 GUID로 파티션을 붙이는 `systemd-gpt-auto-generator`도 가린다. EFI가 아니어도 도는 생성기다. 작게 구운 btrfs는 `systemd-growfs-root.service`로 파일 시스템만 파티션 끝까지 늘린다. initramfs도 넘어가기 전에 `/run`에서 같은 것을 가리므로, 다른 보드의 이미지를 잘못 구워도 GPT를 고치지 않는다.
- 공통 레시피와 달리 `systemctl disable`은 듣지 않는다. mkosi가 설치 뒤 스크립트 다음에 `preset-all`을 돌려 되살린다. 그래서 켜고 끄는 것은 프리셋(`mkosi.extra/usr/lib/systemd/system-preset/`)으로 정한다.
- UFS의 안드로이드 파티션과 nvdata는 데스크톱에서 가린다. 전체 이미지에는 udisks2가 들어와(nautilus → gvfs) 가리지 않으면 파일 관리자에 볼륨으로 보인다. `mkosi.extra/usr/lib/udev/rules.d/90-buntos-tb375fc-hide-ufs.rules`가 UFS 호스트 아래의 모든 블록 장치(buntOS 루트 포함)에 `UDISKS_IGNORE=1`을 준다. 이름 목록이 아니라 장치로 고르므로 파티션 이름을 몰라도 빠지지 않고, USB 저장장치는 그대로 보인다. 숨김일 뿐이다: udisksctl로 직접 붙이는 일은 막지 않는다(polkit이 따로 필요). `/dev/disk/by-partlabel` 링크, nvdata를 `ro,noload`로 붙이는 길, 슬롯 굽기에는 영향이 없다.
- UFS의 부트 LU 둘(Boot LU A·B, 각 4MiB, 프리로더)은 리눅스에서 떼어 낸다(2026-12-09). 리눅스는 쓸 일이 없고 잘못 쓰면 기기가 켜지지 않는다. 위 숨김은 udisks를 거치는 파일 관리자에만 통해, sysfs를 직접 읽는 앱(Resources)과 `lsblk`에는 4MB 드라이브 둘로 보였다. `mkosi.extra/usr/lib/udev/rules.d/60-buntos-tb375fc-ufs-boot-lu.rules`가 `unit_descriptor/boot_lun_id`가 `0x01`·`0x02`인 SCSI 장치를 콜드플러그 때 `delete`로 뗀다. 루트가 있는 LU(`0x00`)와 UFS의 WLUN, USB 저장장치는 걸리지 않는다. initramfs에는 udev가 없어 루트로 넘어갈 때까지는 `sda`·`sdb`가 있고, 이름이 이미 정해져 있어 루트 LU의 이름(`sdc`)은 그대로다.

## 루트로 넘기기

`root=`는 `mkimages.sh` 기본값에 넣지 않는다. 파티션 이름은 기기에서 정하므로 `--cmdline`으로 준다. 기본값에 아래를 더한다.

```bash
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'x=$(mktemp -d) && dpkg-deb -x ~/buntos-build/tb375fc/deb/linux-image-7.2.12-tb375fc_*_arm64.deb $x && bsp/lenovo-tb375fc/initramfs/mkinitramfs.sh --modules $x && bsp/lenovo-tb375fc/boot/mkimages.sh --kernel $x/boot/vmlinuz-7.2.12-tb375fc --dtb $x/usr/lib/linux-image-7.2.12-tb375fc/mediatek/mt6897-lenovo-tb375fc.dtb --initramfs ~/buntos-build/tb375fc/images/initramfs.cpio.lz4 --cmdline "console=ttyS0,921600n8 console=tty0 earlycon clk_ignore_unused pd_ignore_unused regulator_ignore_unused root=PARTLABEL=<이름> rootfstype=btrfs rw systemd.firstboot=no buntos.usbdebug=1 systemd.set_credential_binary=ssh.authorized_keys.root:$(base64 -w0 <공개 키 파일>)"'
```

| 값 | 뜻 |
|---|---|
| `root=PARTLABEL=<이름>` | 넘어갈 파티션. `PARTUUID=`, `UUID=`, `/dev/…`도 받는다. 형식 GUID는 root-arm64다 |
| `rootfstype=btrfs`, `rw` | 없으면 mount가 형식을 찾고 읽기 전용으로 붙인다. LK가 `ro`를 덧붙여도 `rw`가 이긴다 |
| `systemd.firstboot=no` | 공통 레시피가 UKI에 넣는 값과 같다. 없으면 처음 켤 때 `systemd-firstboot`가 화면에서 입력을 기다린다 |
| `buntos.usbdebug=1` | 진짜 루트의 개발용 USB 길을 켠다. 출시 부트 이미지에는 넣지 않는다 |
| `buntos.usbshell=1` | initramfs에 머물 때 USB 직렬(ttyGS0)에 암호 없는 셸을 연다. 없으면 복구 메뉴의 "터미널"을 화면에서 골라야 열린다. 출시 부트 이미지에는 넣지 않는다 |
| `systemd.set_credential_binary=ssh.authorized_keys.root:…` | root의 SSH 공개 키. 한 번 들어가면 루트에 남는다. ed25519를 쓴다. RSA 4096은 명령줄 한도(boot v4 1536바이트)에 빠듯하다 |

LK가 자기 `root=`를 덧붙여도(순정 트리의 `/chosen`은 `root=/dev/ram`이다) 우리 값으로 넘어간다. `PARTLABEL=`, `PARTUUID=`, `UUID=`가 `/dev/` 경로보다 먼저이고, `/dev/ram*`, `/dev/dm-*`, `/dev/root`, `/dev/nfs`는 버린다. `init=/init`도 버린다.

못 넘어가면 패닉 없이 복구 메뉴가 뜨고, 메뉴에서 나오거나 메뉴가 뜨지 못하면 셸이 뜬다. 까닭은 dmesg, pstore, `/run/buntos/boot.log`에 남고, 셸을 열면 먼저 보인다. 찾지 못했으면 `/run/buntos/block.txt`에 장치와 GPT 이름 목록이 있다. 넘어간 뒤에도 `/run/buntos`의 기록은 남는다.

호스트에서 들어가기(`buntos.usbdebug=1`):

```bash
ssh root@172.16.42.1
```

공개 키가 아직 없거나 네트워크가 안 되면 직렬 포트의 암호 없는 root 셸을 쓴다. 호스트의 장치 이름은 macOS `/dev/cu.usbmodem*`, Linux `/dev/ttyACM0`이다.

```bash
screen /dev/ttyACM0 115200
```

셋 다 다른 서비스를 기다리지 않아, sysinit이 멈추거나 emergency.target으로 넘어가도 들어갈 수 있다. 호스트는 DHCP로 172.16.42.2를 받는다. 가젯은 진짜 루트에서 새로 띄운다. initramfs의 가젯은 실패 길에서만 돈다. 그래서 넘어가는 동안 USB가 잠깐 없다.

### 켤 루트 고르기와 부팅 횟수 (boot.conf)

2026-12-09부터 initramfs가 btrfs 루트(`rootfstype=btrfs`)의 맨 위(subvolid=5)에 `boot.conf`가 있으면 그것으로 켤 서브볼륨을 고른다(설치기·복구 설계안 4.2절. 설계안은 `.handoff/installer-recovery/DESIGN.md`에 두고 저장소에는 넣지 않는다). 없으면 이전처럼 명령줄의 `rootflags=subvol=…`로 켠다. 지금 기기는 `boot.conf`가 없으니 달라지는 것이 없다(만들려면 아래 `buntos-bootconf init`).

```
default=roots/2026.12.08
try=roots/2027.01
tries=2
pending=0
```

- 켜기마다 initramfs가 먼저 적고 넘어간다. `try`가 있고 `tries`가 남았으면 하나 줄이고 `try`로, 아니면 `try`를 지우고 `default`로 켜면서 `pending`을 하나 올린다. 그래서 패닉, 멈춤, 강제로 끈 부팅은 모두 실패로 남는다.
- 로그인 화면(greetd)이 뜨고 20초 동안 그대로면 `buntos-boot-check.service`가 `boot-complete.target`을 통과시키고, `buntos-boot-ok.service`가 `try`를 `default`로 올리거나 `pending`을 0으로 되돌린다(systemd의 자동 부팅 평가와 같은 꼴). 지금 `/`가 initramfs가 고른 서브볼륨이 아니면 적지 않는다.
- `default`도 세 번 이어서 잘 켜지지 않으면(`pending=3`) 복구 메뉴로 간다. LK가 복구 모드(부팅 모드 2)로 켰을 때도 같다.
- 꺼진 채 충전(부팅 모드 8·9)은 `default`로 켜되 세지 않는다.
- 바뀐 곳(2026-12-12): `try`와 함께 `trial=1`이 있으면 한 번 켜 보기다. 잘 켜져도 `boot-ok`가 `default`로 올리지 않고 `try`만 지워, 그다음 켜기는 원래 `default`다(`buntos-factory try`가 쓴다, 아래 "공장 초기화" 절). `trial`은 `try`가 있을 때만 쓰이고, `buntos-bootconf try`는 그것을 지운다. `trial`을 모르는 옛 `boot-ok`는 모르는 줄로 두고 `try`를 올리므로 켜 볼 루트에는 이 판의 것이 있어야 한다.
- 고른 것은 `/run/buntos/boot-choice`(`kind=try|default|charger|recovery|legacy`, `root=`)에 남는다. 바뀐 곳(2026-12-12): 홈을 붙였는지(`home=@home|none`, 아래 절)도 남는다. `boot.conf`가 이상하면(`default`가 서브볼륨이 아님, 이상한 글자, `..`) 믿지 않고 명령줄로 켠다. 모르는 줄은 남겨 쓴다.
- 읽고 쓰는 코드는 initramfs와 루트가 함께 쓰는 `mkosi.extra/usr/lib/buntos/bootconf.sh` 하나다. 쓰기는 새 파일에 쓰고 디스크에 내린 뒤 이름을 바꾼다.
- 루트에서 만들고 고치는 도구는 `buntos-bootconf`다(2026-12-10). `status`는 boot.conf와 이번 시동이 고른 것, `init`은 boot.conf가 없을 때 지금 `/`의 서브볼륨을 `default`로 만든다(손으로 옮겨 온 지금 기기용. 새 설치는 설치기가 만든다). `try <서브볼륨> [횟수]`는 새 루트를 1~9번(기본 3) 먼저 켜 보게 하고, `cancel`은 그것을 지운다. `init`은 initramfs가 `boot-choice`를 남기지 않거나(boot.conf를 읽지 못하는 부트 이미지) `buntos-boot-check`·`buntos-boot-ok.service`가 켜져 있지 않으면 만들지 않는다. 그러면 켜기마다 실패로 세어 넷째 켜기에서 복구 메뉴가 뜨기 때문이다.

시험은 `initramfs/bootconf-test.sh`(기기·QEMU 없이 busybox sh와 dash로, `boot-ok`·`buntos-bootconf`는 흉내 명령으로)와 `initramfs/test.sh`의 `bootconf` 경우(QEMU, 실제 btrfs 서브볼륨, btrfs-progs 6.11 이상)다.

```bash
bsp/lenovo-tb375fc/initramfs/bootconf-test.sh
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'bsp/lenovo-tb375fc/initramfs/test.sh --only bootconf'
```

### /home 분리(`@home`)

2026-12-12부터(설치기·복구 설계안 4.1a절) btrfs 맨 위에 서브볼륨 `@home`이 있으면 initramfs가 루트를 넘기기 전에 `/sysroot/home`에 붙인다. 옵션은 루트와 같고(읽기 전용·쓰기도 루트를 따른다) `subvol`만 `@home`이다. 어느 루트로 켜도(`try`, 되돌린 스냅숏, 꺼진 채 충전) 같은 홈이 붙으므로 `apt-guard rollback`과 복구 메뉴의 "이전 시스템으로 켜기"가 사용자 파일을 건드리지 않는다. fstab을 쓰지 않아 이미지에 기기 값(파일 시스템 UUID)이 들지 않는다.

- 결과는 `boot-choice`의 `home=@home` 또는 `home=none`이다. `@home`이 있는데 붙지 않으면 빈 홈으로 켜지 않고 복구 메뉴로 간다(`why=home`).
- `@home`을 모르는 옛 부트 이미지(예: "이전 커널로 켜기"의 `prev.img`)로 켰으면 `buntos-home.service`가 `local-fs.target` 전에 대신 붙인다. 붙지 못해도 부팅은 멈추지 않는다.
- 루트의 /etc에 있는 계정 파일과 암호는 되돌릴 때 그날로 돌아간다. 그래서 `@home`이 있으면 두 길 모두 지금 루트의 계정 파일(passwd, shadow, group, gshadow, 있으면 subuid·subgid)을 되돌린 루트로 옮긴다(`image/mkosi.extra/usr/lib/buntos/accounts.sh`, initramfs에도 들어간다). 넷이 모두 멀쩡할 때만(줄마다 필드 수, root 줄) 한꺼번에 옮기고, 아니면 그날 것을 둔다고 알린다. 한계: 스냅숏 뒤에 꾸러미가 지운 시스템 사용자는 돌아오지 않고, 얼굴 등록(`/var/lib/buntos-face`)은 시스템과 함께 그날로 돌아간다.
- /home이 루트 안의 보통 폴더인 기기(손으로 옮겨 온 지금 기기)는 `buntos-home`으로 옮긴다. 새 설치는 설치기가 빈 `@home`을 만든다(3단계, 아직).

```
buntos-home status   # @home이 있는지, /home이 무엇에서 붙었는지, 옮기기가 어디까지 됐는지
buntos-home move     # 로그아웃한 뒤. /home을 @home.new에 reflink로 복사하고 앞뒤 목록이 같으면 @home으로 바꿔 곧바로 붙인다
buntos-home finish   # 다시 켜서 initramfs가 @home을 붙인 것을 확인한 뒤, 루트 안에 가려진 옛 /home을 비운다
buntos-home undo     # finish 전에만. 그 뒤로 @home이 바뀌지 않았으면 떼고 지운다
```

- `move`는 다음이 모두 맞을 때만 돈다: 사람 사용자(UID 1000~59999)의 프로세스와 /home 아래를 연 프로세스가 없다, /home 아래에 붙은 것과 다른 서브볼륨이 없다, 이번 부팅의 initramfs가 `@home`을 안다(`boot-choice`에 `home=`), `buntos-home.service`가 켜져 있다, 맨 위에 1 GiB 넘게 남는다. 맞댄 목록(경로, 종류, 권한, 소유자, 크기, 수정 시각, 링크 대상)은 맨 위의 `home-move.list`에 남아 `finish`와 `undo`가 다시 맞댄다. 확장 속성(ACL 등)은 `cp -a`가 옮기지만 목록으로 맞대지는 않는다. `move`·`finish`·`undo`·`mount`는 한 번에 하나만 돈다.
- 공간: reflink라 메타데이터만 는다. 옛 /home의 데이터 블록은 그것을 담은 apt-guard 스냅숏이 갈릴 때까지 남는다.
- 시험: `sudo bsp/lenovo-tb375fc/initramfs/home-test.sh`(루프 장치의 진짜 btrfs), initramfs 쪽은 `initramfs/test.sh --only home`(QEMU), 계정 옮기기는 `tests/unit/accounts-test.sh`와 `apt-guard-test.sh`, `recovery-action-test.sh`.

### 복구 메뉴

2026-12-09부터 initramfs에 복구 메뉴(`buntos-recovery`, [README](../../recovery/README.md))가 들어간다(설치기·복구 설계안 5절). 화면에 직접 그리고 음량 위·아래 키로 고르고 전원 키로 정한다.

| 들어가는 길 | `--entry` | 처음 고른 줄 |
|---|---|---|
| 루트로 넘어가지 못했거나 boot.conf가 세 번 실패를 적었다 | `auto` | 이전 시스템이 있으면 그것, 없으면 다시 시도하기 |
| LK가 복구 모드로 켰다(부팅 모드 2) | `bootloader` | 다시 시도하기 |
| 켤 때 음량 아래 키를 누르고 있었다(꺼진 채 충전·LK 복구 모드 말고) | `manual` | 다시 시도하기. 60초 동안 아무것도 누르지 않으면 보통으로 켠다 |

| 줄 | 하는 일 |
|---|---|
| 다시 시도하기 | boot.conf의 실패 횟수를 0으로 하고 다시 켠다 |
| 이전 시스템으로 켜기 | 지금 루트를 `<이름>.before-rollback-<시각>`으로 남기고 가장 새 apt-guard 스냅숏을 쓰기 가능한 루트로 만든다(`apt-guard rollback`과 같다). 지금은 `/home`이 루트 안에 있어 홈도 그날로 돌아간다. 홈이 `@home`으로 떨어져 있으면 그대로 둔다. 바뀐 곳(2026-12-12): 홈이 `@home`이면 계정 파일도 지금 것을 옮긴다(위 "/home 분리" 절). 바뀐 곳(2026-12-11): 그 스냅숏에 켜져 있는 커널의 모듈이 없으면(커널 꾸러미를 깔기 전의 스냅숏) 먼저 "이전 커널로 켜기"처럼 `boot_b`를 `prev.img`로 바꾼다. 이전 커널의 모듈이 스냅숏에도 지금 루트에도 있어야 하고, 아니면 아무것도 바꾸지 않고 멈춘다. 루트를 돌리지 못하면 커널도 되돌린다. 처음에는 루트만 돌려 지금 커널이 모듈 없는 루트로 켜졌다 |
| 이전 커널로 켜기 | 루트의 `/var/lib/buntos/boot/prev.img`(이전 부트 이미지)를 커널 자리(보드 설명의 `kernel-partition`, `boot_b`)에 쓰고, 다시 읽어 해시를 맞댄다. 다르면 원래 것을 되써 둔다. `prev.img`는 루트에서 `buntos-bootimg install`로 구울 때 생긴다(아래) |
| 파일 꺼내기 | 루트를 읽기 전용으로 붙이고 USB 네트워크에 홈 폴더를 보인다. 맥 브라우저로 `http://172.16.42.1`을 연다. 폴더는 tar로 받는다 |
| 안드로이드로 돌아가기 | misc에서 안드로이드의 슬롯(보드 설명의 `android-partition`, a)을 활성으로 하고 다시 켠다(fastboot `--set-active=a`와 같은 값) |
| 공장 초기화 | 전원 키를 3초 잡아야 한다. 바뀐 곳(2026-12-12): 맨 위에 `images/<판>`과 `firmware/`가 있고 확인이 맞을 때만 보인다. 시스템을 그 판으로 되돌리고 사용자 것을 모두 지운다(아래 "공장 초기화" 절). 처음에는 `images/`가 없어 까닭을 보이고 아무것도 하지 않았다 |
| 터미널 (개발자용) | USB 직렬(ttyGS0)에 root 셸을 연다. 메뉴로 돌아가면 닫는다 |

- 디스크 일은 `mkosi.extra/usr/libexec/buntos/recovery-action`(busybox sh)이 한다. 실패 화면은 디스크를 바꾸기 전에 멈췄을 때만 "아무것도 바꾸지 않았습니다"라고 쓴다.
- initramfs의 PID 1은 메뉴를 배경으로 띄우고 `wait`로 기다린다(메뉴가 낸 낱말은 `/run/buntos/recovery.word`). 바뀐 곳(2026-12-10): 예전에는 `$(…)`로 메뉴의 출력을 읽는 동안 아무 자식도 거두지 않아, 메뉴에서 켰다가 끝난 파일 서버·터미널 셸이 메뉴가 끝날 때까지 좀비로 남았다.
- 자동·LK로 들어온 메뉴는 10분 동안 아무 키도 누르지 않으면 끈다(파일 꺼내기·터미널을 켜 둔 동안은 세지 않는다). 배터리가 다 닳지 않게 한다.
- 보통으로 다시 켤 때마다 misc의 `boot-recovery` 명령을 지운다. 바뀐 곳(2026-12-11): 이 기기의 LK는 misc 명령을 읽지 않는다(기기에서 적어 두고 다시 켜도 보통 모드로 켜졌고, 명령도 그대로 남았다). 그러니 지우는 것은 순정 쪽이 남긴 명령을 치우는 일일 뿐이다.
- 리눅스에서 복구 메뉴로 다시 켜려면 `systemctl reboot --reboot-argument=recovery`, LK fastboot로는 `--reboot-argument=bootloader`(2026-12-11, 이것이 든 부트 이미지부터). 커널의 `syscon-reboot-mode`가 워치독의 `NONRST_REG2`(0x1c00a000 + 0x24, 아래 4비트)에 2나 3을 쓰고, LK가 그 값으로 복구 모드(부팅 모드 2)나 fastboot로 켠다. 순정 안드로이드와 같은 길이다(장치 트리는 `kernel/tb375fc/dts/README.md`의 워치독 줄). 인자 없는 재부팅은 아무것도 쓰지 않는다. 데스크톱은 logind의 `SetRebootParameter`로 같은 인자를 줄 수 있다. LK가 읽은 값을 지우는지는 기기 확인 전이다.
- 메뉴를 쓰지 않으려면 명령줄에 `buntos.recovery=0`을 준다. 그러면 예전처럼 셸로 남는다.
- 메뉴가 쓰는 키 장치는 `evdev` 모듈이 만든다(`initramfs/modules.list`). 커널 설정에서 내장이면 넣지 않는다.

```bash
sudo bsp/lenovo-tb375fc/initramfs/recovery-action-test.sh
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'bsp/lenovo-tb375fc/initramfs/test.sh --only recovery'
```

### 설치 모드

2026-12-25부터 루트 파티션 `buntos`가 없거나 설치하다 만 디스크면 initramfs가 루트를 기다리지 않고 설치 모드([README](../../recovery/README.md#설치-모드install))를 띄운다. 언락한 순정 태블릿의 `boot_b`에 이 부트 이미지를 굽고 켜면 바로 이 화면이다. 이미 buntOS가 있는 태블릿에서는 달라지는 것이 없다.

- `userdata`를 줄여 80GiB짜리 `buntos`를 만들고 `userdata`와 `metadata`의 앞을 비운다. 안드로이드의 앱과 파일은 지워지고, 안드로이드는 다음에 켤 때 줄어든 `userdata`를 새로 만든다(기기 확인 전이다).
- 펌웨어는 `firmware/manifest.tsv`에서 목적지가 있는 파일을 `vendor_a`(`super` 안의 erofs)와 `nvdata`에서 꺼낸다. 하나라도 없으면 디스크를 바꾸기 전에 멈춘다.
- initramfs에 `mkfs.btrfs`, `btrfs`, `zstd`를 라이브러리와 함께 넣는다. 빌드 VM의 btrfs-progs와 zstd 꾸러미에서 가져온다.
- 커널에는 USB FunctionFS, device-mapper, erofs가 있어야 한다(`kernel/tb375fc/config/tb375fc.config`).
- 띄우지 않으려면 명령줄에 `buntos.recovery=0`을 준다(복구 메뉴도 뜨지 않는다).

```bash
limactl shell --workdir "$PWD" buntos-dev -- bash -lc 'bsp/lenovo-tb375fc/initramfs/install-test/run.py'
```

### 공장 초기화(`images/`, `buntos-factory`)

2026-12-12부터(설치기·복구 설계안 4.1b절) 복구 메뉴의 공장 초기화가 시스템을 btrfs 맨 위의 `images/<판>`(마지막으로 넣은 판)으로 되돌리고, 사용자 것은 모두 지운다.

```
<btrfs 맨 위>
├── boot.conf
├── images/<판>/      읽기 전용 서브볼륨. 받은 그대로의 루트이고, 그 판의 커널 꾸러미가 부트 이미지를
│                     /usr/lib/buntos/boot/<커널 판>/boot-dev.img·boot-release.img에, 판 정보를 /usr/lib/buntos/image.info에 둔다
├── firmware/         files/(새 루트의 /usr/lib/firmware에 넣을 것)과 SHA256SUMS. 기기에서 뽑은 레노버·MediaTek 파일
├── roots/<판>-<시각>/ 공장 초기화가 만든 루트
└── @home/
```

- 하는 일(`recovery-action factory`): `images/<판>`의 쓰기 가능한 스냅숏을 `roots/<판>-<시각>`으로 만들어 `firmware/files`를 넣고(개발용 프로필이면 root의 SSH 공개 키도. 바뀐 곳(2026-12-12): 이미지에 `/home`이 없으면 `@home`을 붙일 자리도 만든다. `try`도 같다), `boot.conf`의 `default`로 한다. 맨 위에서 `boot.conf`, `images/`의 그 판, `firmware/`, 새 루트 밖의 것(옛 루트, apt-guard 스냅숏, 옛 사본, `@home`)을 모두 지우고 빈 `@home`을 만든 뒤 FITRIM을 한다. 부트 이미지는 켜진 프로필의 그 판 것으로 맞춘다(같으면 쓰지 않는다. 다시 읽어 다르면 원래 것을 되쓰고, 그때는 새 루트에 옮겨 둔 지금 커널의 모듈로 켜진다).
- 끊겨도 이어 한다: 차례마다 맨 위의 `factory.pending`·`factory.kernel`에 적어 두고, initramfs가 그것을 보면 루트로 넘어가지 않고 복구 메뉴에서 묻지 않고 같은 이름으로 마저 한다(메뉴를 못 띄우면 `recovery-action factory`를 바로 부른다).
- 보이는 조건: 읽기 전용이고, `image.info`의 `kernel=` 판의 모듈과 켜진 프로필의 부트 이미지가 있는 판, 그리고 `firmware/`의 파일이 `SHA256SUMS`와 같을 때. 옛 루트를 지우면 펌웨어를 되찾을 곳이 없어 지우기 전에도 다시 본다.
- 잃는 것: 이미지에 없고 손으로 넣은 것(DisplayLink, `/usr/local/bin` 도구, Wi-Fi SSH 서비스 따위)은 초기화 뒤에 없다. 처음 켜면 계정 만들기 화면이 뜨고 Wi-Fi는 다시 잡아야 한다. SSH 호스트 키도 새로 생긴다.

맨 위를 마련하는 루트 도구는 `buntos-factory`다(root).

```
buntos-factory status                  # images/의 판과 확인, firmware/의 확인, 공장 초기화와 try가 되는지
buntos-factory receive <sha256> <바이트> # 표준 입력의 btrfs send 흐름을 받는다(맞으면 images/<판>, 다른 판은 지운다)
buntos-factory firmware                # /usr/lib/firmware에서 어느 꾸러미도 갖지 않은 파일을 firmware/로 모은다
buntos-factory try                     # images/<판>을 roots/<판>-try로 떠서 다음 켜기 한 번만 켜 본다(trial=1)
```

- `receive`는 `images/.incoming`에 `btrfs receive --chroot`로 받고, 다 받은 뒤 해시와 크기, 서브볼륨이 하나인지, 위의 조건(두 프로필의 부트 이미지와 `modules.dep`까지)을 본다. 하나라도 틀리면 받은 것을 지우고 있던 판은 그대로 둔다. 받은 읽기 전용 서브볼륨은 다른 디렉터리로 옮길 수 없어(그 안의 `..`를 고쳐야 한다) `images/`에 읽기 전용 스냅숏을 떠서 이름을 바꾼다. 흐름 크기의 1.2배보다 여유가 적으면 읽기 전에 멈춘다.
- `firmware`는 `dpkg-query`의 설치 파일 목록(옛 `/lib/firmware` 경로도 같이 본다)에 없는 파일만 reflink로 복사하고, 원본에서 센 해시로 복사본을 맞댄 뒤 바꿔 넣는다. 꾸러미의 파일과 같은 경로의 손으로 넣은 파일은 꾸러미 것으로 보아 옮기지 않는다. 역빗금이나 줄바꿈이 든 이름은 받지 않는다(복구 쪽 busybox가 목록을 읽어야 한다).
- `try`는 부트 이미지를 바꾸지 않으므로 그 판의 커널이 지금 켜진 커널과 같아야 하고, 그 판의 `bootconf.sh`가 `trial`을 알아야 한다. 켜 본 루트가 뜨든 안 뜨든 그다음 켜기는 지금 루트다. 다시 `try`하면 지난 try 루트를(처음 켤 때 생긴 `/swap` 서브볼륨까지) 지우고 새로 뜬다.

이미지는 빌드 VM에서 `tools/image/factory-image.sh`로 만든다. mkosi의 루트 파티션을 작업 사본으로 떠서 맨 위 스냅숏에 커널 꾸러미(`buntos-tb375fc-kernel-<n>`)를 `dpkg --root`로 더 깔고(지금 이미지의 `linux-image-7.2.12-tb375fc`는 판 이름에 빌드 번호가 없어 개발 부트 이미지와 모듈 판이 맞지 않는다), `image.info`를 적어 읽기 전용으로 바꾼 뒤 `btrfs send` 흐름을 zstd로 줄여 `.handoff/factory-image/<날짜>-<커밋>/`에 둔다. `SHA256SUMS`와 크기는 푼 흐름의 것이고 `receive.txt`에 넣는 명령이 있다.

```bash
# 빌드 VM(이미지와 커널 꾸러미를 빌드한 뒤)
sudo tools/image/factory-image.sh --kernel ~/buntos-build/tb375fc/kernel-deb/buntos-tb375fc-kernel-<n>_<판>_arm64.deb
# 맥에서(zstd가 없으면 brew install zstd). 해시와 크기는 receive.txt에 있다
zstd -dc root-<판>.btrfs.zst | ssh root@172.16.42.1 buntos-factory receive <sha256> <바이트>
ssh root@172.16.42.1 buntos-factory firmware
```

```bash
sudo bsp/lenovo-tb375fc/initramfs/factory-test.sh
sudo tools/image/factory-image-test.sh
sudo bsp/lenovo-tb375fc/initramfs/recovery-action-test.sh
```

### 루트에서 부트 이미지 굽기(`buntos-bootimg`)

2026-12-11부터 새 부트 이미지는 루트에서 `buntos-bootimg install <boot.img> <boot.info>`로 굽는다(설치기·복구 설계안 5.2절과 7.2절). 그래야 굽기 전의 커널이 `/var/lib/buntos/boot/prev.img`로 남아 복구 메뉴의 "이전 커널로 켜기"가 쓸 수 있다. 그 전에는 `dd`로 손으로 구워 `prev.img`가 생기지 않았고, 메뉴에 그 줄이 보이지 않았다. 4단계의 커널 꾸러미도 postinst에서 이것을 부르게 한다.

- `boot.info`는 `kernel/tb375fc/test-kernel/build-test.sh`가 `boot.img` 옆에 낸다(`release`, `build`, `sha256`, `size`, 프로필, 커밋). 도구는 이미지 해시·크기, 부트 이미지 머리(보드 설명의 `kernel-header`, v4), 판 이름 모양, 그 판의 모듈(`/usr/lib/modules/<판>/modules.dep`, 먼저 넣고 `depmod`)을 본 뒤에 쓴다.
- 차례: 지금 `boot_b`를 통째로(64 MiB) 떠 두고, 새 이미지를 쓰고 버퍼를 비운 뒤 다시 읽어 해시를 맞댄다. 다르면 떠 둔 것을 되써 원래대로 두고 실패한다. 맞으면 `prev.img`·`prev.info`(이전 커널)와 `cur.info`(지금 슬롯에 쓴 것)를 바꾼다. 바뀐 곳(2026-12-11): 다시 켜지 않고 또 구우면 `boot_b`의 커널은 한 번도 켜 보지 않은 것이라 이전 커널로 두지 않는다. 이전 커널이 켜져 있는 커널이고 쓸 수 있으면(모듈, 해시) 그대로 두고 `cur.info`만 바꾼다. 처음에는 켜 보지 않은 커널이 이전 커널이 되어, 새 커널이 켜지지 않으면 복구 메뉴도 검증되지 않은 커널로 돌아갔다.
- 떠 둔 커널의 판은 `cur.info`가 지금 `boot_b`와 맞으면 그것으로, 아니면(처음 쓰는 기기, 복구 메뉴에서 맞바꾼 뒤) 켜져 있는 커널(`uname -r`)로 안다. 그 판의 모듈이 없으면 떠 두어도 메뉴가 쓰지 못하므로 멈춘다.
- 보드 설명의 `kernel-partition`(`boot_b`)에만 쓴다(안드로이드의 `boot_a`는 건드리지 않는다). 이 기기의 LK는 buntOS 커널에 `androidboot.slot_suffix`를 넘기지 않으므로 그 낱말이 없으면 b로 보고, 있는데 b가 아니면 멈춘다(`recovery-action`과 같다. 바뀐 곳, 2026-12-11: 처음 판은 낱말이 없으면 멈춰 기기에서 쓰지 못했다). 같은 이미지를 다시 주면 아무것도 하지 않는다. 쓰는 도중 전원이 나가면 `boot_b`가 깨질 수 있고, 그때는 LK가 일곱 번 뒤 안드로이드로 가니 맥에서 fastboot로 굽는다(복구 메뉴도 `boot_b`에 있다).
- `buntos-bootimg status`는 지금 슬롯의 커널과 이전 커널을 메뉴가 쓸 수 있는지 보인다. 바뀐 곳(2026-12-11): 두 커널의 프로필과 꾸러미가 구울 프로필도 보인다.
- 프로필(바뀐 곳, 2026-12-11, 설계안 7.2a절): `cur.info`와 `prev.info`에 `profile=`(release, dev)을 적는다. 복구 메뉴의 "이전 커널로 켜기"도 적는다. 같은 판의 다른 프로필로 바꾸는 것은 받는다. 같은 빌드의 출시용과 개발용은 커널과 모듈이 같고 명령줄만 다르다. 출시용 기기 시험에서는 같은 번호의 두 프로필이 "판 이름이 같은 다른 이미지"로 서로 막혔다. 판 이름이 같고 프로필도 같은데 이미지만 다르면 지금처럼 막고, `boot_b`의 프로필을 모를 때(옛 `cur.info`)도 막는다.
- 커널 꾸러미(`kernel/tb375fc/package.sh`)는 두 하위 명령을 꾸러미 스크립트에서 부른다.
  - `kernel-installed <판>`(postinst): 꾸러미의 `/usr/lib/buntos/boot/<판>/boot-<프로필>.img`를 이 기기의 프로필로 고른다. 그 판 번호가 `boot_b`의 것보다 크면 `install`하고, 아니면 굽는 명령만 알린다.
    - 프로필은 `/etc/buntos/boot-profile`(`release`나 `dev` 한 낱말, `#` 줄은 설명)에서 읽는다. 그 파일이 없으면 켜진 커널의 프로필을 쓴다. 명령줄의 `buntos.profile=`을 보고, 그 낱말이 없던 #385까지는 `buntos.usbdebug=1`이면 dev로 본다.
    - 우리 커널로 켜진 기기가 아니면 굽지 않는다. 이미지 빌드, chroot, 컨테이너, 빌드 VM이 그렇다.
  - `kernel-removable <판>`(prerm): 다음 판이면 1로 끝나 꾸러미 지우기를 막는다.
    - 켜져 있는 커널
    - `boot_b`에 구운 커널
    - 복구 메뉴의 이전 커널(`prev.info`)
- `fit-root <루트>`(바뀐 곳, 2026-12-11): `apt-guard rollback`이 루트를 돌리기 전에 부른다(`apt-guard.conf.d/50-tb375fc.conf`의 `GUARD_ROLLBACK_HOOK`). 그 루트(스냅숏)에 `boot_b` 커널의 모듈이 있으면 아무것도 하지 않는다. 없으면 `prev.img`를 `install`과 같은 차례로 구워 이전 커널로 바꾼다. 이전 커널의 모듈이 그 루트와 지금 루트 모두에 있어야 하고, 아니면 1로 끝나 `rollback`이 아무것도 바꾸지 않는다. 지금 루트에도 모듈이 있어야 하는 것은, 그 뒤 루트 이름 바꾸기가 실패해도 지금 루트로 켜지게 하려는 것이다.

```bash
bsp/lenovo-tb375fc/initramfs/bootimg-test.sh
```

## 기기에서 띄우기 전에

- 언락과 굽기는 buntOS 설계안 4.2.3절의 go/no-go 넷을 통과한 뒤에 한다. 백업과 복구는 SP Flash Tool과 그 판의 순정 펌웨어 묶음(인증 DA·auth)으로 하고, 언락은 판에 묶인 커뮤니티의 길로 한다([TB375FC 설계안](../../docs/tb375fc/DESIGN.md) 2.1절). 파티션 이름과 슬롯은 기기에서 `fastboot getvar all`로 확인한다.
- **`fastboot boot`와 헤더 v4.** 이 기기의 LK에는 `fastboot boot`가 없다(기기가 `unknown command`로 거부, 명령 표에도 없다. 2026-11-03). 이미지는 비운 슬롯 `_b`에 굽는다. 아래는 다른 LK를 위한 설명이다. `fastboot boot`는 boot.img 하나만 RAM으로 보낸다. 헤더 v4에서 장치 트리는 vendor_boot에, initramfs는 init_boot에 있으므로, LK는 이 둘을 굽혀 있는 파티션(원래 것)에서 읽을 가능성이 높다. LK가 세 이미지의 머리를 모두 읽는 것은 LK 문자열로 확인했고, RAM으로 받은 boot.img와 어떻게 잇는지는 기기에서 본다.
  - 그러면 우리 커널이 원래 장치 트리로 뜬다. `--boot-ramdisk`로 만든 boot.img는 initramfs를 boot.img에도 넣어, LK가 그 램디스크를 쓰는지 보게 한다.
  - init은 vendor_boot 표지(`/etc/buntos/vendor_boot`)로 LK가 우리 vendor_boot를 읽었는지 알린다.
  - 우리 장치 트리로 띄우는 확실한 길은 비운 슬롯에 넷을 굽는 것이다(설계안 2.4절).
- 원래 이미지와 달리 AVB 꼬리, 파티션 크기 채움, dtbo 뒤의 MediaTek 서명 블록(cert1·cert2)이 없다. LK가 언락 상태에서 이것을 요구하는지는 기기에서 본다.
- 기본 커널 명령줄은 `console=ttyS0,921600n8 console=tty0 earlycon clk_ignore_unused pd_ignore_unused regulator_ignore_unused`다. 뒤의 셋은 소비자가 아직 없는 클럭·전원 도메인·레귤레이터를 늦은 정리에서 끄지 않게 한다(2b에서 PMIC 레일이 등록되면 소비자 없는 레일이 꺼질 수 있다). 다만 `pd_ignore_unused`는 늦은 정리(`genpd_power_off_unused`)만 막고 sync_state의 끄기는 막지 못한다(7.2.12). LK가 켠 도메인이 꺼지지 않는 것은 패치 0054의 표가 모두 기본 꺼짐이고 장치 트리에 conn만 있기 때문이다. MT6895 xaga 커뮤니티 포트는 LK가 boot·vendor_boot 이미지의 명령줄을 버린다고 적었다. 처음 띄우면 `/proc/cmdline`으로 들어왔는지 보고, 안 들어오면 커널 `CMDLINE`(+`CMDLINE_EXTEND`)로 준다. initramfs 옵션(`root=`와 그 짝, `buntos.wait`, `buntos.usbnet`, `buntos.telnet`, `buntos.debug`)은 `initramfs/init` 머리말에 있다.

## apt가 우리 것을 망가뜨리지 않게

기기와 이미지의 apt는 live forky를 보고 `apt upgrade`를 그대로 써도 된다. 바뀐 곳(2026-12-11): 새 이미지부터 자체 컴포넌트는 꾸러미(`buntos-desktop`, `buntos-agent`, `buntos-face`, `buntos-foot`, 설계안 ARCHITECTURE 10장의 패키지 형식)로, 이 폴더의 `mkosi.extra`는 `buntos-tb375fc-board`로(2026-12-25) 깔리고, 커널은 `buntos-tb375fc-kernel-<n>` 꾸러미다. 아래는 꾸러미 이전의 사정이고, 지금 기기의 루트(꾸러미 이전 이미지)에는 그대로 맞다. 그때 우리 바이너리와 모듈은 dpkg가 모르는 파일이라 apt에게 의존성이 없고, 그래서 위험은 덮어쓰기보다 **쓰는 줄 모르고 라이브러리를 지우는 것**이다. dpkg가 모르는 파일 2375개를 forky의 전체 파일 목록과 맞대 보니 경로가 겹치는 것은 설치되지 않은 꾸러미 하나(`sxmo-utils`의 `mimeapps.list`)뿐이었다(2026-11-05).

우리 꾸러미를 apt로 받는 길(바뀐 곳, 2026-12-11, 설치기·복구 설계안 7.1a절): 자체 컴포넌트 꾸러미와 보드 꾸러미, 커널 꾸러미는 이 포크의 GitHub Release에 둔 서명한 apt 저장소로 낸다(`tools/repo/`, 쓰는 법은 [apt 저장소 내기](../../docs/dev/apt-repo.md)). 2026-12-11에 사용자의 맥에서 서명 키를 만들어 공개 키(`/usr/share/keyrings/buntos-archive-keyring.pgp`, 지문은 안내 문서), 원천(`/etc/apt/sources.list.d/buntos.sources`), 고정(`/etc/apt/preferences.d/buntos.pref`, 이 저장소에서는 `buntos-*`만 받는다)을 이 보드의 `mkosi.extra`에 함께 넣었다. 첫 발행(색인 Release `apt`) 전에 이미지를 만들면 그 이미지의 `apt update`가 이 저장소에서 실패하므로 첫 발행을 먼저 한다. 지금 기기의 루트에는 아직 넣지 않았다. 기기에 처음 깔기 전에는 꾸러미를 아는 apt-guard(2026-12-11 판)를 먼저 넣는다. 옛 판은 꾸러미가 올린 파일을 바뀐 파일로 알리고 `restore`가 되돌린다.

도구와 공통 설정은 buntOS 공통 레시피(`image/`, 설계안 5.5절)에 있고, `image/mkosi.postinst.chroot`가 `/usr/libexec/buntos/apt-guard install`을 돌린다. 이 기기가 더 지키는 것은 `/etc/buntos/apt-guard.conf.d/50-tb375fc.conf`에 있다(커널 모듈, GPU와 패널 펌웨어, Mesa, 소리). 커널과 부트로더 차단(`preferences.d/70-buntos-tb375fc`)도 여기에만 있다.

| 무엇 | 어떻게 | 막는 것 |
|---|---|---|
| 꾸러미 `buntos-runtime` | 바이너리의 `DT_NEEDED`를 꾸러미 이름으로 바꿔 의존성으로 잡고 고정한다 | `autoremove`, `full-upgrade`가 라이브러리를 지우는 것 |
| 고정(hold) | 커널, `buntos-mesa`, `firmware-misc-nonfree`(GPU 펌웨어) | 올리거나 지우는 것. `dpkg -i`로 일부러 넣는 것은 된다. 그러면 고정이 풀리니 `apt-guard install`을 다시 돌린다 |
| `preferences.d/70-buntos-tb375fc` | Debian 커널과 다른 부트로더, initramfs 도구의 후보를 없앤다 | 부팅되지 않는 커널, 디스크를 건드리려는 도구 |
| `dpkg-divert` | `os-release`(`mimeapps.list`는 꾸러미 `buntos-desktop`이 돌린다) | 같은 경로의 꾸러미 파일은 `<경로>.dpkg-dist`로 받는다 |
| `/usr/sbin/policy-rc.d` | 로그인 화면, NetworkManager, `wpa_supplicant`, D-Bus, logind, polkit, UPower의 재시작과 멈춤을 막는다 | 쓰는 중에 화면이나 Wi-Fi가 끊겨 apt까지 함께 죽는 것. 새 판은 다음 부팅부터 돈다 |
| `Dpkg::Options` | `--force-confold` | 고친 설정 파일을 묻는 창에서 멈추는 것 |

그래도 일이 나면: apt가 dpkg를 부르기 전(`DPkg::Pre-Invoke`)에 btrfs 읽기 전용 스냅숏과 해시를 남기고, 끝나면(`DPkg::Post-Invoke`) 해시, 라이브러리, 서비스 켜짐 상태, Mesa가 읽히는 자리를 비교해 알린다. 패키지 매니저도 libapt를 쓰므로 함께 걸린다(PackageKit `InstallFiles`로 봤다). 기록은 `/var/log/buntos-apt-guard.log`다. 스냅숏은 맨 위 서브볼륨의 `snapshots/`에 3개까지 남고, 루트 여유가 3GB보다 적거나 스냅숏을 못 만들면 dpkg 앞에서 멈춘다.

```bash
apt-guard check                 # 지금 상태
apt-guard refresh               # 바이너리를 바꾼 뒤 의존성을 다시 계산
apt-guard restore               # post가 알린 파일을 가장 새 스냅숏에서 되돌림
apt-guard list                  # 스냅숏 목록
apt-guard rollback <스냅숏>      # 다음 부팅부터 루트 전체를 그때로. /home이 루트 안이면 /home도 돌아간다
```

`apt-guard`는 `/usr/libexec/buntos/`에 있다. `BUNTOS_APT_NO_SNAPSHOT=1`을 붙이면 스냅숏을 건너뛴다.

커널 꾸러미와 함께 쓰는 것(바뀐 곳, 2026-12-11, 설치기·복구 설계안 7.2a절):

- `GUARD_MANAGED+=('buntos-tb375fc-kernel-*=/usr/lib/modules/*')`: 커널 꾸러미가 가진 모듈 폴더(`/usr/lib/modules/<판>`)는 해시를 재지 않는다. 손으로 넣은 모듈 폴더(꾸러미 이전의 개발 커널)는 그대로 지켜 보아, Debian 커널 꾸러미가 덮으면 알린다. apt 앞뒤 어느 쪽에서든 꾸러미 것이던 폴더는 양쪽 목록에서 빼므로, 꾸러미를 지우거나 손으로 넣은 폴더를 꾸러미가 넘겨받아도 알리지 않는다. 처음에는 꾸러미를 깔면 "더한 파일", 지우면 "바꾼 파일"로 알렸고, 그 뒤 `restore`가 지운 꾸러미의 모듈을 주인 없는 파일로 되살렸다.
- `GUARD_ROLLBACK_HOOK=(/usr/sbin/buntos-bootimg fit-root)`: `rollback`이 루트를 돌리기 전에 `boot_b`를 그 스냅숏에 맞춘다(위 `buntos-bootimg` 절). 맞추지 못하면 루트도 그대로 둔다. 커널은 루트 밖의 `boot_b`에 있어서, 처음에는 루트만 돌려 커널 꾸러미를 깔기 전의 스냅숏으로 돌리면 지금 커널이 모듈 없는 루트로 켜졌다.
- 바뀐 곳(2026-12-12): /home이 `@home`으로 따로 붙었으면 `rollback`은 /home과 계정 파일을 지금 그대로 둔다(위 "/home 분리" 절). 계정 파일이 이상해 옮기지 못하면 계정과 암호는 그때로 돌아간다고 알린다.
- `rollback`은 `apt-guard`가 만든 이름(`apt-YYYYMMDD-HHMMSS`)만 받는다. 이름이 경로에 들어가므로 다른 서브볼륨을 고르지 못하게 한다.
- 시험: `sudo tests/unit/apt-guard-test.sh`. 가짜 dpkg 상태(`DPKG_ADMINDIR`)로 꾸러미 폴더 빼기를 보고, 루프 장치의 btrfs에서 진짜 `buntos-bootimg fit-root`를 훅으로 걸어 `rollback`을 끝까지 돌린다. 이 시험이 기존 비교 함수의 버그 둘도 찾았다. 앞 목록이 비면 비교하지 않았고(`[ -s ]`), awk가 빈 첫 파일을 가리지 못해(`NR == FNR`) 지켜 보는 파일이 모두 지워져도 알리지 않았다.

**기기에서 본 것(2026-11-05):** `apt-get upgrade`로 39개를 실제로 올렸다. 지켜 보는 파일 1718개의 해시가 그대로이고, `wpa_supplicant` 재시작이 막혀 Wi-Fi와 세션이 끊기지 않았고, 스냅숏이 올리기 전 판을 담고 있다. Debian 커널 설치와 `libseat1` 제거, 커널 제거는 거부되고 `autoremove`는 지우는 것이 없다. 일부러 우리 파일을 덮어쓰는 꾸러미를 넣으면 `post`가 알리고 `restore`가 되돌린다. 올린 뒤 재부팅하면 실패한 서비스 없이 로그인 화면까지 뜨고 새 `wpa_supplicant`가 돈다. **못 본 것:** `rollback` 뒤의 부팅(이름 바꾸기와 스냅숏 풀기까지만 봤다), mkosi 이미지 안에서 `apt-guard install`.

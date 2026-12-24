#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 복구 동작(../mkosi.extra/usr/libexec/buntos/recovery-action)과 buntos-recovery 도구(snapshot, slot, clear-recovery, share)를
# 진짜 btrfs(루프 장치) 위에서 시험한다. 2026-12-11부터 루트에서 굽는 buntos-bootimg와 "이전 커널로 켜기"를 이어 본다. 기기도 QEMU도 없이 루트 권한만 있으면 돈다(설치기·복구 설계안 5절, 2026-12-09).
# - initramfs와 같은 busybox 애플릿으로 한 번(busybox의 애플릿을 PATH 맨 앞에 둔다), dash와 coreutils로 한 번 돈다
# - misc와 boot_a·boot_b는 보통 파일로, USB 가젯은 아무것도 하지 않는 대역으로 바꾼다. 파일 서버는 127.0.0.1에서 듣는다
# - 경우마다 디스크를 새로 만든다: 루트 서브볼륨 buntos-full(dpkg 상태, /home, 모듈 둘, 이전 커널, 계정 파일), apt-guard 스냅숏 둘,
#   pending=3인 boot.conf. 계정 파일은 스냅숏 뒤에 암호를 바꾸고 계정 new를 더한 꼴이다(2026-12-12, 설계안 4.1a절의 계정 옮기기)
# - 바뀐 곳(2026-12-12, 설계안 4.1b절): 공장 초기화(factory). 맨 위에 images/<판>, firmware/, 지울 것들(홈, 옛 루트와 그 안의
#   서브볼륨, 읽기 전용 사본, 옛 평평한 트리, 지난 초기화의 루트)을 두고, 보임·감춤 조건, 출시용·개발용, 같은 커널, 부트 이미지
#   쓰기 실패와 되돌리기, 차례마다 끊은 뒤 이어 하기, 손상된 표시 파일을 본다
# 화면과 키, initramfs의 /init과의 연결은 test.sh(QEMU)가 본다.
# 사용법: recovery-action-test.sh [--bin buntos-recovery 경로]   (기본: 저장소의 target/debug/buntos-recovery)
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀고, out·err·file·page는 그 안에서 읽는다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../../.." && pwd)
action=$here/../mkosi.extra/usr/libexec/buntos/recovery-action
lib=$here/../mkosi.extra/usr/lib/buntos/bootconf.sh
accounts_lib=$repo/image/mkosi.extra/usr/lib/buntos/accounts.sh
bin=$repo/target/debug/buntos-recovery
while [[ $# -gt 0 ]]; do
	case $1 in
	--bin) bin=$2; shift 2 ;;
	*) echo "모르는 인자: $1" >&2; exit 2 ;;
	esac
done
[[ $(id -u) == 0 ]] || { echo "루트 권한이 필요하다(루프 장치와 mount)" >&2; exit 1; }
for tool in mkfs.btrfs btrfs losetup python3 curl tar; do
	command -v "$tool" >/dev/null || { echo "$tool이 없다" >&2; exit 1; }
done
[[ -x $bin ]] || { echo "$bin이 없다. cargo build -p buntos-recovery" >&2; exit 1; }
# 바뀐 곳(2026-12-12): 소스보다 오래된 빌드면 멈춘다. 맥 빌드 VM에서 12-10의 옛 바이너리로 돌아 PR 29의 새 명령이 없어
# 실패한 줄이 코드 문제처럼 보였다
stale=$(find "$repo/recovery/src" "$repo/recovery/fonts" "$repo/recovery/Cargo.toml" -type f -newer "$bin" -print -quit)
[[ -z $stale ]] || { echo "$bin이 소스보다 오래됐다($stale). cargo build -p buntos-recovery" >&2; exit 1; }

work=$(mktemp -d)
loop=''
cleanup() {
	set +e
	[[ -f $work/run/share.pid ]] && kill "$(cat "$work/run/share.pid")" 2>/dev/null
	for m in "$work/run/recovery-export" "$work/run/recovery-top" "$work/top"; do
		grep -q " $m " /proc/mounts && umount -l "$m"
	done
	[[ -n $loop ]] && losetup -d "$loop"
	[[ -n ${loop2:-} ]] && losetup -d "$loop2"
	rm -rf "$work"
}
trap cleanup EXIT

pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }
# 바뀐 곳(2026-12-09): 조건은 pipefail 없이 푼다. "목록 | grep -q"에서 grep이 먼저 끝나면 앞 명령이 SIGPIPE로 죽어 맞는
# 조건도 가끔 실패했다(맥 빌드 VM의 busybox 차례, 108개 가운데 하나). 판단은 마지막 명령(grep)이 한다
check() {
	local _ok=0
	set +o pipefail
	eval "$2" || _ok=1
	set -o pipefail
	if [ $_ok = 0 ]; then ok "$1"; else bad "$1 ($2)"; fi
}

truncate -s 400M "$work/disk.img"
loop=$(losetup -f --show "$work/disk.img")
port=$((20000 + RANDOM % 20000))

# misc: 맨 앞 boot-recovery, 0x800에 bootloader_control(_b 활성)
make_misc() {
	python3 -I - "$1" <<'EOF'
import sys, zlib
b = bytearray(0x1000)
b[:13] = b"boot-recovery"
bc = bytearray(32)
bc[0:3] = b"_b\0"
bc[4:8] = b"BCAB"
bc[8] = 1
bc[9] = 2
bc[12] = 14 | (7 << 4) | 0x80
bc[14] = 15 | (6 << 4)
bc[28:32] = zlib.crc32(bytes(bc[:28])).to_bytes(4, "little")
b[0x800:0x820] = bc
open(sys.argv[1], "wb").write(b)
EOF
}

# misc의 활성 슬롯(우선순위가 높은 쪽)과 명령 칸
misc_state() {
	python3 -I - "$1" <<'EOF'
import sys
b = open(sys.argv[1], "rb").read()
bc = b[0x800:0x820]
print(("a" if (bc[12] & 15) >= (bc[14] & 15) else "b") + " " + (b[:13].decode(errors="replace").strip("\0") or "-"))
EOF
}

# 슬롯 b의 남은 횟수(비트 4~6)
b_tries() {
	python3 -I -c 'import sys; print((open(sys.argv[1], "rb").read()[0x80e] >> 4) & 7)' "$1"
}

# 계정 파일 넷: acc_root <루트> <암호 표시> [더할 계정]
acc_root() {
	local e=$1/etc
	mkdir -p "$e"
	printf 'root:x:0:0:root:/root:/bin/bash\nuser:x:1000:1000::/home/user:/bin/bash\n' >"$e/passwd"
	printf 'root:x:0:\nuser:x:1000:\n' >"$e/group"
	printf 'root:*::0:99999:7:::\nuser:$y$%s:20000:0:99999:7:::\n' "$2" >"$e/shadow"
	printf 'root:*::\nuser:!::\n' >"$e/gshadow"
	if [ -n "${3:-}" ]; then
		printf '%s:x:1001:1001::/home/%s:/bin/bash\n' "$3" "$3" >>"$e/passwd"
		printf '%s:x:1001:\n' "$3" >>"$e/group"
		printf '%s:$y$N:20400:0:99999:7:::\n' "$3" >>"$e/shadow"
		printf '%s:!::\n' "$3" >>"$e/gshadow"
	fi
	chmod 640 "$e/shadow" "$e/gshadow"
}

# 경우마다 새 디스크
fresh() {
	local t=$work/top r
	grep -q " $t " /proc/mounts && umount "$t"
	mkfs.btrfs -q -f "$loop"
	mkdir -p "$t"
	mount -t btrfs "$loop" "$t"
	btrfs -q subvolume create "$t/buntos-full"
	r=$t/buntos-full
	mkdir -p "$r/var/lib/dpkg" "$r/home/user/문서" "$r/var/lib/buntos/boot" \
		"$r/usr/lib/modules/7.2.12-tb375fc-371" "$r/usr/lib/modules/7.2.12-tb375fc-375"
	echo status >"$r/var/lib/dpkg/status"
	touch -d '2026-12-08 12:00:00 UTC' "$r/var/lib/dpkg/status"
	echo "견적" >"$r/home/user/문서/견적서.txt"
	echo v2 >"$r/marker"
	head -c 300000 /dev/urandom >"$r/var/lib/buntos/boot/prev.img"
	printf 'build=371\nrelease=7.2.12-tb375fc-371\nsha256=%s\n' \
		"$(sha256sum <"$r/var/lib/buntos/boot/prev.img" | cut -d' ' -f1)" >"$r/var/lib/buntos/boot/prev.info"
	mkdir -p "$t/snapshots"
	acc_root "$r" OLD
	echo v0 >"$r/marker"
	btrfs -q subvolume snapshot -r "$r" "$t/snapshots/apt-20261130-010000"
	echo v1 >"$r/marker"
	btrfs -q subvolume snapshot -r "$r" "$t/snapshots/apt-20261201-031500"
	echo v2 >"$r/marker"
	acc_root "$r" NEW new
	printf 'default=buntos-full\npending=3\n' >"$t/boot.conf"
	umount "$t"
	make_misc "$work/misc"
	head -c 1048576 /dev/urandom >"$work/boot_b"
	: >"$work/boot_a"
	rm -rf "$work/run"
	mkdir -p "$work/run"
	printf 'root_dev=%s\nmodel=TB375FC\n' "$loop" >"$work/run/recovery.env"
}

# 맨 위를 잠깐 붙여 명령을 돌린다
on_top() {
	local t=$work/top rc=0
	mount -t btrfs -o subvolid=5 "$loop" "$t"
	(cd "$t" && eval "$1") || rc=$?
	umount "$t"
	return $rc
}

# 바뀐 곳(2026-12-11): 복구의 커널 판을 경우마다 바꿀 수 있게 했다(buntos-bootimg와 이은 경우). 기본은 375
act_release=7.2.12-tb375fc-375

# 동작 하나. out, err, rc에 담는다. boot_dev를 주면 boot_b 대신 그 장치를 쓴다(공장 초기화의 쓰기 실패 경우). board는 보드
# 설명(bsp/README.md)이다
boot_dev=''
board=$here/../board/tb375fc.conf
act() {
	set +e
	# shellcheck disable=SC2086 # $shell은 "busybox sh"처럼 낱말 둘일 수 있다
	out=$(env BUNTOS_RECOVERY_RUN="$work/run" BUNTOS_RECOVERY_BIN="$bin" BUNTOS_RECOVERY_GADGET="$work/gadget" \
		BUNTOS_RECOVERY_CMDLINE="$work/cmdline" BUNTOS_RECOVERY_BOOTCONF="$lib" BUNTOS_RECOVERY_KMSG=/dev/null \
		BUNTOS_RECOVERY_ACCOUNTS="$accounts_lib" \
		BUNTOS_RECOVERY_MISC="$work/misc" BUNTOS_RECOVERY_BOOT="${boot_dev:-$work/boot_b}" BUNTOS_RECOVERY_ANDROID_BOOT="$work/boot_a" \
		BUNTOS_RECOVERY_BOARD="$board" \
		BUNTOS_RECOVERY_LISTEN="127.0.0.1:$port" BUNTOS_RECOVERY_RELEASE="$act_release" \
		BUNTOS_RECOVERY_PATH="$path" $shell "$action" "$@" 2>"$work/err")
	rc=$?
	err=$(tail -n 1 "$work/err")
	set -e
}

# 바뀐 곳(2026-12-11): 루트에서 부트 이미지를 굽는 buntos-bootimg(../mkosi.extra/usr/sbin)를 맨 위를 붙인 채 루트
# (buntos-full)를 대상으로 돌린다. $1은 켜져 있는 커널의 판, 나머지는 도구의 인자. 루트의 sh인 dash로 돈다. out, err, rc에 담는다
bootimg_tool=$here/../mkosi.extra/usr/sbin/buntos-bootimg
bootimg() {
	local t=$work/top r=$work/top/buntos-full
	mount -t btrfs -o subvolid=5 "$loop" "$t"
	set +e
	out=$(env BUNTOS_BOOTIMG_CMDLINE="$work/cmdline" BUNTOS_BOOTIMG_DIR="$r/var/lib/buntos/boot" \
		BUNTOS_BOOTIMG_MODULES="$r/usr/lib/modules" BUNTOS_BOOTIMG_BOOT="$work/boot_b" BUNTOS_BOOTIMG_RELEASE="$1" \
		dash "$bootimg_tool" "${@:2}" 2>"$work/err")
	rc=$?
	err=$(tail -n 1 "$work/err")
	set -e
	umount "$t"
}
# 굽는 새 커널(376)의 부트 이미지: 머리 v4와 무작위 몸, build-test.sh가 내는 꼴의 boot.info
python3 -I - "$work/k376.img" <<'EOF'
import os, struct, sys
head = bytearray(4096)
head[0:8] = b'ANDROID!'
struct.pack_into('<I', head, 40, 4)
open(sys.argv[1], 'wb').write(bytes(head) + os.urandom(200000))
EOF
printf 'release=7.2.12-tb375fc-376\nbuild=376\nsha256=%s\nsize=%s\n' "$(sha256sum <"$work/k376.img" | cut -d' ' -f1)" \
	"$(stat -c %s "$work/k376.img")" >"$work/k376.info"

printf '#!/bin/sh\nexit 0\n' >"$work/gadget"
chmod +x "$work/gadget"
echo 'console=tty0 root=PARTLABEL=buntos rootflags=subvol=buntos-full rootfstype=btrfs rw androidboot.slot_suffix=_b' \
	>"$work/cmdline"
# 바뀐 곳(2026-12-12): 공장 초기화는 프로필에 따라 부트 이미지와 SSH 키 옮기기가 다르다
cp "$work/cmdline" "$work/cmdline.release"
sed 's/$/ buntos.profile=dev/' "$work/cmdline.release" >"$work/cmdline.dev"

# busybox 애플릿만 보이는 PATH: mount, umount, stat, date, dd, head, sha256sum, setsid 등이 initramfs와 같다
mkdir -p "$work/bb"
if command -v busybox >/dev/null; then
	for a in $(busybox --list); do ln -sf "$(command -v busybox)" "$work/bb/$a"; done
fi

# --- 공장 초기화 (설계안 4.1b절, 2026-12-12) ---------------------------------------------------------------------
# 맨 위에 images/<판>(읽기 전용, 커널 376의 모듈과 두 프로필의 부트 이미지), firmware/, 그리고 지워야 할 것들(홈, 옛 루트와
# 그 안의 서브볼륨, 읽기 전용 사본, 옛 평평한 트리와 그 안의 서브볼륨, 지난 초기화의 루트, 읽기 전용 서브볼륨 안의
# 서브볼륨, 맨 위 파일)을 둔다. 지금 커널은 375다(fresh)
fimg=20261213-4f7f90f
fkrel=7.2.12-tb375fc-376
head -c 300000 /dev/urandom >"$work/fdev.img"
head -c 300000 /dev/urandom >"$work/frel.img"
ffresh() {
	local t=$work/top i
	fresh
	mount -t btrfs -o subvolid=5 "$loop" "$t"
	mkdir -p "$t/images"
	btrfs -q subvolume create "$t/images/$fimg"
	i=$t/images/$fimg
	mkdir -p "$i/usr/lib/buntos/boot/$fkrel" "$i/usr/lib/modules/$fkrel" "$i/home" "$i/etc" "$i/root"
	echo image >"$i/marker"
	printf 'version=%s\ncommit=4f7f90f\nkernel=%s\n' "$fimg" "$fkrel" >"$i/usr/lib/buntos/image.info"
	echo mod >"$i/usr/lib/modules/$fkrel/modules.dep"
	cp "$work/fdev.img" "$i/usr/lib/buntos/boot/$fkrel/boot-dev.img"
	cp "$work/frel.img" "$i/usr/lib/buntos/boot/$fkrel/boot-release.img"
	printf 'root:x:0:0:root:/root:/bin/bash\n' >"$i/etc/passwd"
	btrfs property set -ts "$i" ro true
	btrfs -q subvolume create "$t/images/20261201-old"
	btrfs property set -ts "$t/images/20261201-old" ro true
	btrfs -q subvolume create "$t/images/.incoming"
	mkdir -p "$t/firmware/files/mediatek"
	echo fw >"$t/firmware/files/mediatek/WIFI_RAM_CODE_soc7_0.bin"
	(cd "$t/firmware/files" && find . -type f -exec sha256sum {} +) >"$t/firmware/SHA256SUMS"
	btrfs -q subvolume create "$t/@home"
	mkdir -p "$t/@home/user"
	echo secret >"$t/@home/user/secret.txt"
	btrfs -q subvolume create "$t/buntos-full-before-20261209b"
	btrfs -q subvolume create "$t/buntos-full-before-20261209b/swap"
	btrfs -q subvolume snapshot -r "$t/buntos-full" "$t/img-20261209-snap"
	mkdir -p "$t/usr/share/doc" "$t/var/lib"
	echo flat >"$t/usr/share/doc/x"
	btrfs -q subvolume create "$t/var/lib/machines"
	mkdir -p "$t/roots"
	btrfs -q subvolume create "$t/roots/20261101-old-20261101-000000"
	echo list >"$t/home-move.list"
	btrfs -q subvolume create "$t/rosub"
	btrfs -q subvolume create "$t/rosub/inner"
	btrfs property set -ts "$t/rosub" ro true
	mkdir -p "$t/buntos-full/root/.ssh"
	echo 'ssh-ed25519 AAAA test' >"$t/buntos-full/root/.ssh/authorized_keys"
	umount "$t"
	cp "$work/boot_b" "$work/boot_b.before"
	cp "$work/cmdline.release" "$work/cmdline"
	act_release=7.2.12-tb375fc-375
}
# 이미지를 잠깐 쓸 수 있게 하고 명령을 돌린 뒤 다시 읽기 전용으로(probe·factory 거부 경우)
img_edit() {
	on_top "btrfs property set -ts images/$fimg ro false && (cd images/$fimg && $1) && btrfs property set -ts images/$fimg ro true"
}
# 이름 차례로 본 맨 위(한 줄)
top_list() { on_top 'ls -A | LC_ALL=C sort | tr "\n" " "'; }
new_root() { on_top 'sed -n "s/^default=//p" boot.conf'; }
# $1 명령을 $2번째 부를 때 실패하는 buntos-recovery 대역
failbin() {
	rm -f "$work/failcount"
	printf '#!/bin/sh\nif [ "$1" = %s ]; then\n\tn=$(($(cat %s 2>/dev/null || echo 0) + 1))\n\techo $n >%s\n\t[ $n = %s ] && { echo "%s: fake failure" >&2; exit 1; }\nfi\nexec %s "$@"\n' \
		"$1" "$work/failcount" "$work/failcount" "$2" "$1" "$realbin" >"$work/failbin"
	chmod +x "$work/failbin"
	bin=$work/failbin
}
realbin=$bin
want_top="@home boot.conf firmware images roots "

# 끝난 초기화의 모습. $1 경우 이름, $2 boot_b가 될 이미지(check의 조건 안에서는 $2가 조건 글이라 변수로 받는다)
factory_done() {
	local root want_boot=$2
	root=$(new_root)
	check "factory($1): 다시 켠다" '[ $rc = 0 ] && printf "%s\n" "$out" | grep -qx next=reboot && printf "%s\n" "$out" | grep -qx changed=1'
	check "factory($1): boot.conf는 새 루트 roots/$fimg-<시각>, pending 0, try 없음" \
		'case $root in roots/$fimg-[0-9]*) true ;; *) false ;; esac && on_top "grep -qx pending=0 boot.conf && ! grep -q ^try boot.conf"'
	check "factory($1): 맨 위에는 남길 것만 있다" '[ "$(top_list)" = "$want_top" ]'
	check "factory($1): images에는 그 판만, roots에는 새 루트만" \
		'[ "$(on_top "ls -A images")" = "$fimg" ] && [ "$(on_top "ls -A roots")" = "${root#roots/}" ]'
	check "factory($1): @home은 비운 서브볼륨이다" 'on_top "[ \$(stat -c %i @home) = 256 ] && [ -z \"\$(ls -A @home)\" ]"'
	check "factory($1): 새 루트는 이미지에서 온 쓸 수 있는 서브볼륨이다" \
		'on_top "[ \$(stat -c %i $root) = 256 ] && [ \$(btrfs property get -ts $root ro) = ro=false ] && grep -qx image $root/marker && ! grep -q ^user: $root/etc/passwd"'
	check "factory($1): 펌웨어가 새 루트에 들어갔다" \
		'on_top "cmp -s firmware/files/mediatek/WIFI_RAM_CODE_soc7_0.bin $root/usr/lib/firmware/mediatek/WIFI_RAM_CODE_soc7_0.bin"'
	check "factory($1): boot_b는 이미지의 $1 부트 이미지다" 'cmp -s -n 300000 "$work/boot_b" "$want_boot"'
	check "factory($1): 옮겨 둔 지금 커널(375)의 모듈은 치웠고 이미지 커널(376)의 것은 있다" \
		'on_top "[ ! -e $root/usr/lib/modules/7.2.12-tb375fc-375 ] && [ -f $root/usr/lib/modules/$fkrel/modules.dep ]"'
	check "factory($1): 표시 파일이 남지 않는다" 'on_top "! ls -d factory.* 2>/dev/null"'
}

runs=()
command -v busybox >/dev/null && runs+=("busybox sh|$work/bb:/usr/sbin:/usr/bin:/sbin:/bin")
command -v dash >/dev/null && runs+=("dash|/usr/sbin:/usr/bin:/sbin:/bin")

for run in "${runs[@]}"; do
	shell=${run%%|*}
	path=${run#*|}
	echo "== $shell"

	fresh
	act probe
	check "probe는 0으로 끝난다" '[ $rc = 0 ]'
	for want in model=TB375FC slot=b kernel=375 terminal=1 android=1 system_date=2026-12-08 prev_system=2026-12-01 \
		prev_system_home=revert prev_kernel=371 export=1; do
		check "probe: $want" 'printf "%s\n" "$out" | grep -qx "$want"'
	done
	check "probe는 맨 위를 떼고 끝낸다" '! grep -q " $work/run/recovery-top " /proc/mounts'
	check "probe는 공장 초기화를 보이지 않는다(images/ 없음)" '! printf "%s\n" "$out" | grep -q factory'

	# 이전 커널의 모듈이 없으면 항목을 숨긴다
	on_top 'rm -r buntos-full/usr/lib/modules/7.2.12-tb375fc-371'
	act probe
	check "모듈이 없으면 이전 커널을 숨긴다" '! printf "%s\n" "$out" | grep -q prev_kernel'

	# 루트를 모르면(찾지 못했다) 디스크 없는 항목만
	printf 'model=TB375FC\n' >"$work/run/recovery.env"
	act probe
	check "루트를 모르면 디스크 항목이 없다" \
		'[ $rc = 0 ] && ! printf "%s\n" "$out" | grep -qE "prev_|export|system_date"'
	check "루트를 몰라도 안드로이드와 터미널은 있다" \
		'printf "%s\n" "$out" | grep -qx android=1 && printf "%s\n" "$out" | grep -qx terminal=1'

	fresh
	act retry
	check "retry: 다시 켠다" '[ $rc = 0 ] && printf "%s\n" "$out" | grep -qx next=reboot'
	check "retry: 바꿨다고 알린다" 'printf "%s\n" "$out" | grep -qx changed=1'
	check "retry: pending을 0으로" 'on_top "grep -qx pending=0 boot.conf"'
	check "retry: misc의 boot-recovery를 지운다" '[ "$(misc_state "$work/misc")" = "b -" ]'

	fresh
	act prev-system
	check "prev-system: 다시 켠다" '[ $rc = 0 ] && printf "%s\n" "$out" | grep -qx next=reboot'
	check "prev-system: 루트가 가장 새 스냅숏(v1)이 됐다" 'on_top "grep -qx v1 buntos-full/marker"'
	check "prev-system: 새 루트는 쓸 수 있는 서브볼륨이다" \
		'on_top "[ \$(stat -c %i buntos-full) = 256 ] && touch buntos-full/w && [ \$(btrfs property get -ts buntos-full ro) = ro=false ]"'
	check "prev-system: 옛 루트(v2)를 남긴다" 'on_top "grep -qx v2 buntos-full.before-rollback-*/marker"'
	check "prev-system: 스냅숏은 그대로" 'on_top "[ -d snapshots/apt-20261201-031500 ] && [ -d snapshots/apt-20261130-010000 ]"'
	check "prev-system: pending을 0으로" 'on_top "grep -qx pending=0 boot.conf"'

	# 바뀐 곳(2026-12-11, 커널 꾸러미): 스냅숏 뒤에 커널(376)을 깔았다. 스냅숏에는 376의 모듈이 없으니 이전 커널(371,
	# 스냅숏에도 모듈이 있다)로 함께 바꿔야 한다. 처음에는 루트만 돌려 376이 모듈 없는 루트로 켜졌다
	kfresh() { # 스냅숏 뒤에 깐 376으로 켜진 것처럼
		fresh
		on_top 'mkdir -p buntos-full/usr/lib/modules/7.2.12-tb375fc-376 && cp buntos-full/var/lib/buntos/boot/prev.img '"$work"'/prev371.img'
		cp "$work/boot_b" "$work/boot_b.before"
		act_release=7.2.12-tb375fc-376
	}
	last_changed() { printf "%s\n" "$out" | grep '^changed=' | tail -n 1; }
	kfresh
	act prev-system
	check "prev-system(스냅숏에 지금 커널 모듈 없음): 다시 켠다" \
		'[ $rc = 0 ] && printf "%s\n" "$out" | grep -qx next=reboot && [ "$(last_changed)" = changed=1 ]'
	check "그때 boot_b는 이전 커널(371)이다" 'cmp -s -n 300000 "$work/boot_b" "$work/prev371.img"'
	check "그때 루트는 스냅숏(v1)이다" 'on_top "grep -qx v1 buntos-full/marker"'
	check "옛 루트에는 376이 이전 커널로 남는다(boot_b 전체, prev.info 376)" \
		'on_top "cmp -s buntos-full.before-rollback-*/var/lib/buntos/boot/prev.img $work/boot_b.before &&
		 grep -qx release=7.2.12-tb375fc-376 buntos-full.before-rollback-*/var/lib/buntos/boot/prev.info"'
	check "새 루트의 이전 커널 기록은 스냅숏 그대로(371)" \
		'on_top "grep -qx release=7.2.12-tb375fc-371 buntos-full/var/lib/buntos/boot/prev.info"'

	# 맞는 이전 커널이 없으면 아무것도 바꾸지 않는다
	for spoil in 'rm buntos-full/var/lib/buntos/boot/prev.img' \
		'sed -i s/7.2.12-tb375fc-371/7.2.12-tb375fc-376/ buntos-full/var/lib/buntos/boot/prev.info' \
		'mkdir -p buntos-full/usr/lib/modules/7.2.12-tb375fc-380 && sed -i "s/371/380/g" buntos-full/var/lib/buntos/boot/prev.info' \
		'echo sha256=0000 >>buntos-full/var/lib/buntos/boot/prev.info'; do
		kfresh
		on_top "$spoil"
		act prev-system
		check "맞는 이전 커널이 없으면($spoil) 실패하고 아무것도 바꾸지 않는다" \
			'[ $rc != 0 ] && [ "$(last_changed)" != changed=1 ] && cmp -s "$work/boot_b" "$work/boot_b.before" &&
			 on_top "grep -qx v2 buntos-full/marker && ! ls -d buntos-full.before-* 2>/dev/null"'
	done
	kfresh
	on_top 'rm buntos-full/var/lib/buntos/boot/prev.img'
	act prev-system
	check "그때 까닭은 스냅숏과 커널 판을 말한다" \
		'[ "$err" = "apt-20261201-031500 has no modules for kernel 7.2.12-tb375fc-376 and no previous kernel fits it" ]'

	# 커널을 바꾼 뒤 스냅숏을 풀지 못하면 루트와 커널을 모두 되돌린다(아무것도 바꾸지 않았다)
	kfresh
	printf '#!/bin/sh\n[ "$1" = snapshot ] && { echo "snapshot: fake failure" >&2; exit 1; }\nexec %s "$@"\n' "$bin" >"$work/failbin"
	chmod +x "$work/failbin"
	realbin=$bin
	bin=$work/failbin
	act prev-system
	bin=$realbin
	check "스냅숏을 풀지 못하면 실패하고 바꾸지 않았다고 알린다" \
		'[ $rc != 0 ] && [ "$err" = "cannot restore apt-20261201-031500 as buntos-full" ] && [ "$(last_changed)" = changed=0 ]'
	check "그때 boot_b는 원래 것(376)으로 되돌린다" 'cmp -s "$work/boot_b" "$work/boot_b.before"'
	check "그때 루트와 이전 커널 기록도 그대로다" \
		'on_top "grep -qx v2 buntos-full/marker && cmp -s -n 300000 buntos-full/var/lib/buntos/boot/prev.img $work/prev371.img &&
		 grep -qx release=7.2.12-tb375fc-371 buntos-full/var/lib/buntos/boot/prev.info && ! ls -d buntos-full.before-* 2>/dev/null"'
	act_release=7.2.12-tb375fc-375

	fresh
	on_top 'btrfs -q subvolume delete snapshots/apt-*'
	act prev-system
	check "스냅숏이 없으면 실패하고 까닭을 낸다" '[ $rc != 0 ] && [ "$err" = "no apt-guard snapshot in /snapshots" ]'
	check "스냅숏이 없으면 아무것도 바꾸지 않는다" \
		'! printf "%s\n" "$out" | grep -qx changed=1 && on_top "grep -qx v2 buntos-full/marker && ! ls -d buntos-full.before-* 2>/dev/null"'

	fresh
	cp "$work/boot_b" "$work/boot_b.before"
	on_top 'cp buntos-full/var/lib/buntos/boot/prev.img '"$work/prev.before"
	act prev-kernel
	check "prev-kernel: 다시 켠다" '[ $rc = 0 ] && printf "%s\n" "$out" | grep -qx next=reboot'
	check "prev-kernel: boot_b 앞이 prev.img다" \
		'cmp -s -n "$(stat -c %s "$work/prev.before")" "$work/boot_b" "$work/prev.before"'
	check "prev-kernel: boot_b의 크기는 그대로" '[ "$(stat -c %s "$work/boot_b")" = 1048576 ]'
	check "prev-kernel: 옛 boot_b가 다음 prev.img다" \
		'on_top "cmp -s buntos-full/var/lib/buntos/boot/prev.img $work/boot_b.before"'
	check "prev-kernel: prev.info는 지금 커널(375)" \
		'on_top "grep -qx build=375 buntos-full/var/lib/buntos/boot/prev.info && grep -qx release=7.2.12-tb375fc-375 buntos-full/var/lib/buntos/boot/prev.info"'
	check "prev-kernel: prev.info에 지금 커널의 프로필(명령줄에 개발용 문이 없어 release)" \
		'on_top "grep -qx profile=release buntos-full/var/lib/buntos/boot/prev.info"'
	check "prev-kernel: 임시 파일을 남기지 않는다" 'on_top "! ls buntos-full/var/lib/buntos/boot/*.new 2>/dev/null"'
	# 다시 하면 돌아온다(맞바꾸기). 375의 모듈이 있어야 보인다
	act probe
	check "맞바꾼 뒤 이전 커널은 375" 'printf "%s\n" "$out" | grep -qx prev_kernel=375'
	act prev-kernel
	check "두 번 하면 처음 boot_b로 돌아온다" '[ $rc = 0 ] && cmp -s "$work/boot_b" "$work/boot_b.before"'

	# 바뀐 곳(2026-12-11): prev.info의 프로필. 명령줄의 buntos.profile=이 이기고, 그 낱말이 없던 빌드는 buntos.usbdebug=1이면 dev
	cp "$work/cmdline" "$work/cmdline.orig"
	for c in 'buntos.usbdebug=1|dev' 'buntos.usbdebug=1 buntos.profile=release|release' 'buntos.profile=dev|dev' \
		'buntos.profile=x buntos.usbdebug=1|dev'; do
		fresh
		echo "$(cat "$work/cmdline.orig") ${c%|*}" >"$work/cmdline"
		act prev-kernel
		check "prev-kernel: 명령줄 '${c%|*}'이면 prev.info의 프로필은 ${c#*|}" \
			'[ $rc = 0 ] && on_top "grep -qx profile=${c#*|} buntos-full/var/lib/buntos/boot/prev.info"'
	done
	cp "$work/cmdline.orig" "$work/cmdline"

	# 바뀐 곳(2026-12-11): 루트에서 buntos-bootimg install로 구운 뒤 복구 메뉴의 prev-kernel로 되돌리는 길(통합).
	# 켜져 있는 커널은 375. 376을 굽고, 다시 켰다고 치고(복구의 커널 376) 이전 커널로 바꾸면 처음 boot_b로 돌아와야 한다
	fresh
	cp "$work/boot_b" "$work/boot_b.before"
	on_top 'for v in 375 376; do mkdir -p buntos-full/usr/lib/modules/7.2.12-tb375fc-$v && echo x >buntos-full/usr/lib/modules/7.2.12-tb375fc-$v/modules.dep; done'
	bootimg 7.2.12-tb375fc-375 install "$work/k376.img" "$work/k376.info"
	check "bootimg: 376을 굽는다" '[ $rc = 0 ] && cmp -s -n 204096 "$work/boot_b" "$work/k376.img"'
	act_release=7.2.12-tb375fc-376
	act probe
	check "bootimg 뒤 복구 메뉴에 이전 커널 375가 보인다" 'printf "%s\n" "$out" | grep -qx prev_kernel=375'
	act prev-kernel
	check "bootimg 뒤 prev-kernel: 굽기 전 boot_b로 돌아온다" '[ $rc = 0 ] && cmp -s "$work/boot_b" "$work/boot_b.before"'
	act probe
	check "되돌린 뒤 이전 커널은 376" 'printf "%s\n" "$out" | grep -qx prev_kernel=376'
	act_release=7.2.12-tb375fc-375
	bootimg 7.2.12-tb375fc-375 status
	check "되돌린 뒤 bootimg status: boot_b는 켜져 있는 375로 보고, 이전 커널 376을 쓸 수 있다" \
		'[ $rc = 0 ] && printf "%s\n" "$out" | grep -q "^boot_b의 커널: 모름.*(7.2.12-tb375fc-375)" &&
		 printf "%s\n" "$out" | grep -q "^이전 커널: 7.2.12-tb375fc-376 (복구 메뉴" &&
		 printf "%s\n" "$out" | grep -qx "이전 커널의 프로필: release"'
	bootimg 7.2.12-tb375fc-375 install "$work/k376.img" "$work/k376.info"
	check "다시 376을 구우면 이전 커널은 375(복구에서 맞바꾼 뒤에도 판을 맞게 안다)" \
		'[ $rc = 0 ] && cmp -s -n 204096 "$work/boot_b" "$work/k376.img" &&
		 on_top "grep -qx release=7.2.12-tb375fc-375 buntos-full/var/lib/buntos/boot/prev.info && cmp -s buntos-full/var/lib/buntos/boot/prev.img $work/boot_b.before"'

	fresh
	on_top 'echo sha256=0000 >>buntos-full/var/lib/buntos/boot/prev.info'
	cp "$work/boot_b" "$work/boot_b.before"
	act prev-kernel
	check "prev.img의 해시가 다르면 쓰지 않는다" \
		'[ $rc != 0 ] && [ "$err" = "prev.img does not match the sha256 in prev.info" ] && cmp -s "$work/boot_b" "$work/boot_b.before"'

	fresh
	act android
	check "android: 다시 켠다" '[ $rc = 0 ] && printf "%s\n" "$out" | grep -qx next=reboot'
	check "android: 슬롯 a가 활성이고 boot-recovery를 지웠다" '[ "$(misc_state "$work/misc")" = "a -" ]'
	head -c 2048 /dev/zero >"$work/misc"
	act android
	check "bootloader_control이 없으면 실패한다" '[ $rc != 0 ] && [ "$err" = "cannot make slot a active" ]'

	# 바뀐 곳(2026-12-10): 메뉴를 띄우기 전에 슬롯 b의 남은 횟수를 되돌린다(make_misc의 _b는 6회)
	fresh
	act keep-slot
	check "keep-slot: 슬롯 b의 남은 횟수를 7로 되돌린다" '[ $rc = 0 ] && [ -z "$out" ] && [ "$(b_tries "$work/misc")" = 7 ]'
	check "keep-slot: 활성 슬롯과 맨 앞 명령 칸은 그대로" '[ "$(misc_state "$work/misc")" = "b boot-recovery" ]'
	act android
	act keep-slot
	check "keep-slot: 슬롯 a가 활성이면 건드리지 않는다" '[ $rc = 0 ] && [ "$(b_tries "$work/misc")" = 7 ] && [ "$(misc_state "$work/misc")" = "a -" ]'
	head -c 2048 /dev/zero >"$work/misc"
	act keep-slot
	check "keep-slot: bootloader_control이 없어도 메뉴를 막지 않는다" '[ $rc = 0 ] && [ -z "$out" ]'

	# 커널과 안드로이드의 자리는 보드 설명에서 온다
	fresh
	board=$work/board.conf
	printf 'kernel-partition=boot_a\nandroid-partition=boot_b\n' >"$board"
	cp "$work/cmdline" "$work/cmdline.keep"
	sed -i 's/slot_suffix=_b/slot_suffix=_a/' "$work/cmdline"
	act probe
	check "보드: buntOS가 _a, 안드로이드가 _b인 보드" \
		'printf "%s\n" "$out" | grep -qx slot=a && printf "%s\n" "$out" | grep -qx android=1 && printf "%s\n" "$out" | grep -qx prev_kernel=371'
	act keep-slot
	check "보드: 그 보드에서 keep-slot은 활성인 _b를 건드리지 않는다" '[ $rc = 0 ] && [ "$(b_tries "$work/misc")" = 6 ]'
	act android
	check "보드: 그 보드의 안드로이드는 슬롯 b다" '[ $rc = 0 ] && [ "$(misc_state "$work/misc")" = "b -" ]'
	fresh
	echo kernel-partition=recovery_a >"$board"
	act probe
	check "보드: 안드로이드를 남기지 않는 보드는 안드로이드로 돌아가기를 보이지 않는다" '! printf "%s\n" "$out" | grep -q android='
	act android
	check "보드: 불러도 슬롯을 바꾸지 않는다" '[ $rc != 0 ] && [ "$(misc_state "$work/misc")" = "b boot-recovery" ]'
	mv "$work/cmdline.keep" "$work/cmdline"
	fresh
	act probe
	check "보드: 켜진 슬롯(_b)이 커널 자리(recovery_a)의 것이 아니면 이전 커널로 켜기를 보이지 않는다" \
		'! printf "%s\n" "$out" | grep -q prev_kernel='
	cp "$work/boot_b" "$work/boot_b.keep"
	act prev-kernel
	check "보드: 불러도 부트 이미지를 쓰지 않는다" '[ $rc != 0 ] && cmp -s "$work/boot_b" "$work/boot_b.keep"'
	board=$here/../board/tb375fc.conf

	fresh
	act export
	check "export: 켜 둔다" '[ $rc = 0 ] && printf "%s\n" "$out" | grep -qx next=hold'
	page=$(curl -fsS -H "Host: 127.0.0.1:$port" "http://127.0.0.1:$port/user/" || true)
	check "export: 브라우저 목록에 폴더가 보인다" 'printf "%s" "$page" | grep -q "문서"'
	file=$(curl -fsS -H "Host: 127.0.0.1:$port" "http://127.0.0.1:$port/user/%EB%AC%B8%EC%84%9C/%EA%B2%AC%EC%A0%81%EC%84%9C.txt" || true)
	check "export: 파일을 받는다" '[ "$file" = "견적" ]'
	# 바뀐 곳(2026-12-09): 받기 실패를 숨기지 않는다. 실패하면 curl의 종료 코드와 tar 목록을 남긴다
	curl_rc=0
	curl -fsS -H "Host: 127.0.0.1:$port" "http://127.0.0.1:$port/user/?tar" -o "$work/home.tar" 2>"$work/curl.err" || curl_rc=$?
	check "export: 폴더를 tar로 받는다" '[ $curl_rc = 0 ] && tar -tf "$work/home.tar" | grep -q "user/"'
	if ! { [ $curl_rc = 0 ] && tar -tf "$work/home.tar" >/dev/null 2>&1; }; then
		echo "    curl $curl_rc $(head -c 200 "$work/curl.err"), $(stat -c %s "$work/home.tar" 2>/dev/null || echo 0)바이트, tar -tf: $(tar -tf "$work/home.tar" 2>&1 | head -n 5 | tr '\n' ' ')"
	fi
	check "export: 읽기 전용으로 붙였다" 'grep " $work/run/recovery-export " /proc/mounts | grep -q "[ ,]ro[ ,]"'
	act export
	check "export를 두 번 해도 하나만 띄운다" '[ $rc = 0 ] && [ "$(grep -c " $work/run/recovery-export " /proc/mounts)" = 1 ]'
	act export-stop
	check "export-stop: 메뉴로" '[ $rc = 0 ] && printf "%s\n" "$out" | grep -qx next=menu'
	check "export-stop: 떼었다" '! grep -q " $work/run/recovery-export " /proc/mounts'
	check "export-stop: 서버가 멈췄다" '! curl -fsS -m 2 "http://127.0.0.1:$port/" >/dev/null 2>&1'

	# 바뀐 곳(2026-12-10): share.pid가 좀비(끝났지만 아무도 거두지 않은 프로세스)를 가리키면 켜져 있다고 보지 않고 다시
	# 띄운다. 메뉴가 도는 동안 끝난 파일 서버가 PID 1의 좀비로 남으면 kill -0은 성공해 "켜져 있다"고 잘못 봤다
	fresh
	python3 -I -c 'import os, sys, time
pid = os.fork()
if pid == 0:
    os._exit(0)
open(sys.argv[1], "w").write(f"{pid}\n")
time.sleep(30)' "$work/run/share.pid" </dev/null >/dev/null 2>&1 &
	zparent=$!
	zombie=''
	for _ in 1 2 3 4 5 6 7 8 9 10; do
		zombie=$(cat "$work/run/share.pid" 2>/dev/null || true)
		[[ -n $zombie ]] && grep -q '^State:[[:space:]]*Z' "/proc/$zombie/status" 2>/dev/null && break
		sleep 0.2
	done
	check "export: (준비) share.pid가 좀비를 가리킨다" 'grep -q "^State:[[:space:]]*Z" "/proc/$zombie/status"'
	act export
	page=$(curl -fsS -m 5 -H "Host: 127.0.0.1:$port" "http://127.0.0.1:$port/user/" || true)
	check "export: 좀비는 죽은 것으로 보고 서버를 다시 띄운다" \
		'[ $rc = 0 ] && [ "$(cat "$work/run/share.pid")" != "$zombie" ] && printf "%s" "$page" | grep -q "문서"'
	act export-stop
	kill "$zparent" 2>/dev/null || true
	wait "$zparent" 2>/dev/null || true

	# 새 배치: /home이 @home 서브볼륨이면 그것을 보이고, 이전 시스템도 /home을 남긴다고 알린다
	fresh
	on_top 'btrfs -q subvolume create @home && mkdir -p @home/새사람 && echo n >@home/새사람/a.txt'
	act probe
	check "@home이 있으면 prev_system_home=keep" 'printf "%s\n" "$out" | grep -qx prev_system_home=keep'
	act export
	page=$(curl -fsS -H "Host: 127.0.0.1:$port" "http://127.0.0.1:$port/" || true)
	check "@home이 있으면 그것을 보인다" '[ $rc = 0 ] && printf "%s" "$page" | grep -q "새사람"'
	act export-stop

	# 바뀐 곳(2026-12-12, 설계안 4.1a절): @home 배치에서 "이전 시스템으로 켜기"는 계정 파일도 지금 것을 옮긴다
	fresh
	act prev-system
	check "@home이 없으면 계정 파일은 스냅숏의 것이다" \
		'[ $rc = 0 ] && on_top "grep -q OLD buntos-full/etc/shadow && ! grep -q ^new: buntos-full/etc/passwd"'
	check "그때 계정 기록이 없다" '! grep -q "accounts:" "$work/run/boot.log"'
	fresh
	on_top 'btrfs -q subvolume create @home'
	act prev-system
	check "@home이 있어도 이전 시스템으로 바꾼다" '[ $rc = 0 ] && printf "%s\n" "$out" | grep -qx next=reboot && on_top "grep -qx v1 buntos-full/marker"'
	check "@home이 있으면 계정 파일은 지금 것이다(바꾼 암호, 새 계정)" \
		'on_top "grep -q NEW buntos-full/etc/shadow && grep -q ^new: buntos-full/etc/passwd && grep -q ^new: buntos-full/etc/group"'
	check "옮긴 shadow의 권한은 640" 'on_top "[ \$(stat -c %a buntos-full/etc/shadow) = 640 ]"'
	check "옮겼다고 기록한다" 'grep -q "recovery: accounts: carried the current accounts to buntos-full" "$work/run/boot.log"'
	check "임시 파일을 남기지 않는다" 'on_top "! ls -A buntos-full/etc | grep -q buntos-carry"'
	fresh
	on_top 'btrfs -q subvolume create @home && printf "root:x:0:\n" >buntos-full/etc/shadow'
	act prev-system
	check "지금 계정 파일이 이상해도 이전 시스템으로 바꾼다" '[ $rc = 0 ] && on_top "grep -qx v1 buntos-full/marker"'
	check "그때 계정은 스냅숏의 것이고 그렇게 기록한다" \
		'on_top "grep -q OLD buntos-full/etc/shadow" && grep -q "shadow in .* is missing or malformed; the restored system keeps its own accounts" "$work/run/boot.log"'

	fresh
	act terminal
	check "ttyGS0이 없으면 실패한다" '[ $rc != 0 ] && [ "$err" = "no /dev/ttyGS0" ]'

	# 바뀐 곳(2026-12-10): 터미널은 호스트가 가젯을 설정(configured)한 뒤에 tty를 연다. ttyGS0 대신 pty를 쓴다
	fresh
	term=$(env BUNTOS_RECOVERY_RUN="$work/run" BUNTOS_RECOVERY_GADGET="$work/gadget" BUNTOS_RECOVERY_CMDLINE="$work/cmdline" \
		BUNTOS_RECOVERY_BOOTCONF="$lib" BUNTOS_RECOVERY_KMSG=/dev/null BUNTOS_RECOVERY_MISC="$work/misc" \
		BUNTOS_RECOVERY_PATH="$path" python3 -I - "$shell" "$action" "$work/udc-state" <<'EOF'
import glob, os, select, subprocess, sys, time
shell, action, state = sys.argv[1].split(), sys.argv[2], sys.argv[3]
master, slave = os.openpty()
tty = os.ttyname(slave)
os.close(slave)
# 바뀐 곳(2026-12-10): 셸이 환경 파일을 한 번만 읽는지 본다. 로그인 셸이면 $HOME/.profile도 읽어 표시가 두 번 나온다
home = os.path.join(os.path.dirname(state), "home")
os.makedirs(home, exist_ok=True)
for f in (os.path.join(home, ".profile"), os.path.join(home, "env")):
    open(f, "w").write("echo PROFILE-READ\n")
env = dict(os.environ, BUNTOS_RECOVERY_TTY=tty, BUNTOS_RECOVERY_UDC_STATE=state, HOME=home, ENV=os.path.join(home, "env"))
def holders():
    n = 0
    for fd in glob.glob("/proc/[0-9]*/fd/*"):
        try:
            n += os.readlink(fd) == tty and not fd.startswith(f"/proc/{os.getpid()}/")
        except OSError:
            pass
    return n
open(state, "w").write("not attached\n")
r = subprocess.run(shell + [action, "terminal"], env=env, capture_output=True, text=True)
print("start", r.returncode, r.stdout.strip())
time.sleep(2.5)
print("before", holders())
open(state, "w").write("configured\n")
time.sleep(2.5)
os.write(master, b"echo hi-$((40 + 2))\n")
out, end = b"", time.time() + 3
while time.time() < end and b"hi-42" not in out:
    if select.select([master], [], [], 0.3)[0]:
        out += os.read(master, 4096)
print("answer", int(b"hi-42" in out))
print("profiles", out.count(b"PROFILE-READ"))
subprocess.run(shell + [action, "terminal-stop"], env=env, capture_output=True)
time.sleep(1.5)
print("after", holders())
EOF
)
	check "terminal: 호스트가 붙기 전에는 tty를 열지 않는다" 'printf "%s\n" "$term" | grep -qx "start 0 next=hold" && printf "%s\n" "$term" | grep -qx "before 0"'
	check "terminal: 붙으면 셸이 답한다" 'printf "%s\n" "$term" | grep -qx "answer 1"'
	check "terminal: 환경 파일을 한 번만 읽는다" 'printf "%s\n" "$term" | grep -qx "profiles 1"'
	check "terminal-stop: 셸을 닫는다" 'printf "%s\n" "$term" | grep -qx "after 0"'
	# --- 공장 초기화 ---
	ffresh
	act probe
	check "probe: 이미지와 펌웨어가 있으면 공장 초기화를 보인다" 'printf "%s\n" "$out" | grep -qx factory=1'
	for spoil in 'rm -r firmware' "btrfs property set -ts images/$fimg ro false" \
		'img_edit "rm usr/lib/buntos/boot/'"$fkrel"'/boot-release.img"' 'img_edit "rm -r usr/lib/modules/'"$fkrel"'"' \
		'img_edit "echo kernel=../x >usr/lib/buntos/image.info"' 'echo bad >firmware/files/mediatek/WIFI_RAM_CODE_soc7_0.bin'; do
		ffresh
		case $spoil in img_edit*) eval "$spoil" ;; *) on_top "$spoil" ;; esac
		act probe
		check "probe: 쓸 수 없으면($spoil) 공장 초기화를 감춘다" '! printf "%s\n" "$out" | grep -q factory'
		act factory
		check "factory: 그때($spoil) 실패하고 아무것도 바꾸지 않는다" \
			'[ $rc != 0 ] && ! printf "%s\n" "$out" | grep -qx changed=1 && on_top "grep -qx v2 buntos-full/marker && ! ls -d factory.* 2>/dev/null && grep -qx default=buntos-full boot.conf && [ -f @home/user/secret.txt ]"'
	done
	ffresh
	on_top 'rm -r firmware'
	act factory
	check "factory: 펌웨어가 없을 때의 까닭" '[ "$err" = "no usable firmware/ for the new system (buntos-factory firmware)" ]'

	# 출시용: 지금 커널(375)과 이미지 커널(376)이 달라 부트 이미지를 바꾼다. SSH 키는 옮기지 않는다.
	# 바뀐 곳(2026-12-12): 이 이미지에는 /home이 없다. @home을 붙일 자리를 새 루트에 만들어야 켜진다
	ffresh
	img_edit "rmdir home"
	act factory
	factory_done release "$work/frel.img"
	check "factory(release): 이미지에 없던 /home을 새 루트에 만든다" 'on_top "[ -d $(new_root)/home ] && [ ! -e images/$fimg/home ]"'
	check "factory(release): SSH 키를 옮기지 않는다" 'on_top "[ ! -e $(new_root)/root/.ssh/authorized_keys ]"'
	check "factory: misc의 boot-recovery를 지운다" '[ "$(misc_state "$work/misc")" = "b -" ]'
	act probe
	check "초기화 뒤 probe는 그 이미지로 또 초기화할 수 있다고 본다" 'printf "%s\n" "$out" | grep -qx factory=1'

	# 개발용: 개발용 부트 이미지, root의 SSH 공개 키를 옮긴다
	ffresh
	cp "$work/cmdline.dev" "$work/cmdline"
	act factory
	factory_done dev "$work/fdev.img"
	check "factory(dev): root의 SSH 공개 키를 옮긴다(0600)" \
		'on_top "grep -qx \"ssh-ed25519 AAAA test\" $(new_root)/root/.ssh/authorized_keys && [ \$(stat -c %a $(new_root)/root/.ssh/authorized_keys) = 600 ]"'
	cp "$work/cmdline.release" "$work/cmdline"

	# 지금 커널이 이미지 커널이고 boot_b도 같으면 부트 이미지를 쓰지 않는다
	ffresh
	act_release=$fkrel
	{ cat "$work/frel.img"; head -c 748576 /dev/urandom; } >"$work/boot_b"
	cp "$work/boot_b" "$work/boot_b.before"
	act factory
	check "factory(같은 커널): 다시 켠다" '[ $rc = 0 ] && printf "%s\n" "$out" | grep -qx next=reboot'
	check "factory(같은 커널): boot_b를 건드리지 않는다" 'cmp -s "$work/boot_b" "$work/boot_b.before"'
	act_release=7.2.12-tb375fc-375

	# 부트 이미지를 다 쓰지 못하면(장치가 작다) 원래 것을 되쓰고 지금 커널(375)과 그 모듈로 켜지게 둔다
	ffresh
	head -c 204800 /dev/urandom >"$work/small.img"
	cp "$work/small.img" "$work/small.before"
	loop2=$(losetup -f --show "$work/small.img")
	boot_dev=$loop2
	act factory
	boot_dev=''
	check "factory(쓰기 실패): 초기화는 끝낸다" '[ $rc = 0 ] && printf "%s\n" "$out" | grep -qx next=reboot && [ "$(top_list)" = "$want_top" ]'
	check "factory(쓰기 실패): boot_b는 원래 것으로 되돌린다" 'cmp -s "$loop2" "$work/small.before"'
	check "factory(쓰기 실패): 새 루트에 지금 커널(375)의 모듈이 남는다" \
		'on_top "[ -d $(new_root)/usr/lib/modules/7.2.12-tb375fc-375 ] && ! ls -d factory.* 2>/dev/null"'
	losetup -d "$loop2"
	loop2=''

	# 중간에 꺼져도(실패해도) 같은 값으로 마저 한다: 루트 만들기, 지우기, @home 만들기에서 한 번씩 멈춘다
	for stop in 'snapshot 1' 'purge 3' 'subvol-create 1'; do
		ffresh
		failbin "${stop% *}" "${stop#* }"
		act factory
		bin=$realbin
		check "factory($stop에서 멈춤): 실패로 끝나고 표시 파일이 남는다" \
			'[ $rc != 0 ] && printf "%s\n" "$out" | grep -qx changed=1 && on_top "[ -f factory.pending ]"'
		first=$(on_top 'sed -n "s/^root=//p" factory.pending' || true)
		act factory
		factory_done "release, $stop 뒤 이어 하기" "$work/frel.img"
		check "factory($stop 뒤 이어 하기): 처음 정한 루트 이름을 쓴다" '[ "$(new_root)" = "$first" ]'
	done
	# fstrim을 장치가 몰라도 끝낸다
	ffresh
	failbin trim 1
	act factory
	bin=$realbin
	check "factory: fstrim이 실패해도 끝낸다" '[ $rc = 0 ] && [ "$(top_list)" = "$want_top" ]'
	# 지우기가 끝난 뒤 부트 이미지만 남았으면 그것만 한다
	ffresh
	act factory
	cp "$work/boot_b.before" "$work/boot_b"
	on_top 'printf "image=%s\nroot=%s\nprofile=release\nrelease=7.2.12-tb375fc-375\n" '"$fimg"' "$(sed -n "s/^default=//p" boot.conf)" >factory.kernel'
	act factory
	check "factory(부트 이미지만 남음): 그것만 하고 다시 켠다" \
		'[ $rc = 0 ] && cmp -s -n 300000 "$work/boot_b" "$work/frel.img" && [ "$(on_top "ls -A roots | wc -l")" = 1 ] && on_top "! ls -d factory.* 2>/dev/null"'
	# 망가진 표시 파일은 따로 두고 멈춘다(켤 때마다 되풀이하지 않는다)
	ffresh
	on_top 'printf "image=%s\nroot=../x\nprofile=release\nrelease=7.2.12-tb375fc-375\n" '"$fimg"' >factory.pending'
	act factory
	check "factory: 망가진 factory.pending은 .bad로 두고 실패한다" \
		'[ $rc != 0 ] && [ "$err" = "factory.pending is not usable (kept as factory.pending.bad)" ] && on_top "[ -f factory.pending.bad ] && [ ! -e factory.pending ] && grep -qx v2 buntos-full/marker"'
	act bogus
	check "모르는 일은 사용법" '[ $rc != 0 ] && [[ $err == usage:* ]]'
done

echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# update-control(settings/data/root/usr/libexec/buntos/update-control)의 시험. 기기 없이 돈다. 루프 장치의 btrfs에 루트
# 서브볼륨과 스냅숏 둘을 만들고, 진짜 apt-guard와 buntos-bootimg에 시험 경로를 주어 부른다.
# 1) status가 스냅숏, 그때의 커널, /home이 어디 있는지, 다음 부팅의 커널을 맞게 내고 맨 위 서브볼륨을 붙인 채 두지 않는지
# 2) 도는 프로그램이 지워진 옛 라이브러리를 쓰면 다시 시동하라고 하고, 앱이면 하지 않는지(가짜 /proc)
# 3) rollback과 previous-kernel이 되돌리고, 다른 설치가 도는 중이거나 이미 되돌렸거나 이름이 틀리면 아무것도 바꾸지 않는지
# 루트 권한이 필요하다(루프 장치와 mount). flock --fcntl이 있는 util-linux 2.41 이상에서 돈다(이미지의 Debian forky에 있다).
# 사용법: tests/unit/update-control-test.sh
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 푼다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
control=$here/../../settings/data/root/usr/libexec/buntos/update-control
guard=$here/../../image/mkosi.extra/usr/libexec/buntos/apt-guard
accounts=$here/../../image/mkosi.extra/usr/lib/buntos/accounts.sh
bootimg=$here/../../bsp/lenovo-tb375fc/mkosi.extra/usr/sbin/buntos-bootimg
boards=$here/../../bsp/lenovo-tb375fc/board
[[ $(id -u) == 0 ]] || { echo "루트 권한이 필요하다(루프 장치와 mount)" >&2; exit 1; }
for t in mkfs.btrfs btrfs losetup findmnt unshare python3 dash flock; do
	command -v "$t" >/dev/null || { echo "$t이 없다" >&2; exit 1; }
done
flock --help | grep -q -- --fcntl || { echo "flock에 --fcntl이 없다(util-linux 2.41 이상)" >&2; exit 1; }

w=$(mktemp -d)
loop='' holder=''
cleanup() {
	set +e
	[[ -n $holder ]] && kill "$holder" 2>/dev/null
	for m in "$w/root/home" "$w/root" "$w/run/top" "$w/top"; do
		grep -q " $m " /proc/mounts && umount -l "$m"
	done
	[[ -n $loop ]] && losetup -d "$loop"
	rm -rf "$w"
}
trap cleanup EXIT

pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }
check() {
	local _ok=0
	eval "$2" || _ok=1
	if [[ $_ok == 0 ]]; then ok "$1"; else bad "$1 ($2)"; fi
}

K384=7.2.12-tb375fc-384 K386=7.2.12-tb375fc-386
OLD=apt-20261211-192144 NEW=apt-20261212-093000
r=$w/root
proc=$w/proc
boot=$w/boot_b
mkdir -p "$w/top" "$r" "$w/etc/conf.d" "$w/bin"
echo 'GUARD_MIN_FREE_GB=2' >"$w/etc/apt-guard.conf"
echo "GUARD_ROLLBACK_HOOK=($w/bin/buntos-bootimg fit-root)" >"$w/etc/conf.d/50-board.conf"
printf '#!/bin/sh\nexec dash %s "$@"\n' "$bootimg" >"$w/bin/buntos-bootimg"
chmod +x "$w/bin/buntos-bootimg"
echo 'console=tty0 root=PARTLABEL=buntos buntos.profile=dev' >"$w/cmdline"
: >"$w/lock"
truncate -s 300M "$w/disk.img"
loop=$(losetup -f --show "$w/disk.img")

# control <인자...>: 표준 출력은 out, 표준 오류는 err, 끝 코드는 rc
control() {
	rc=0
	out=$(env BUNTOS_APT_GUARD_ROOT="$r" BUNTOS_APT_GUARD_CONF="$w/etc/apt-guard.conf" BUNTOS_APT_GUARD_CONF_D="$w/etc/conf.d" \
		BUNTOS_APT_GUARD_RUN="$w/run" BUNTOS_APT_GUARD_STATE="$w/state" BUNTOS_APT_GUARD_LOG="$w/log" \
		BUNTOS_APT_GUARD_ACCOUNTS="$accounts" BUNTOS_UPDATE_GUARD="$guard" BUNTOS_UPDATE_BOOTIMG="$w/bin/buntos-bootimg" \
		BUNTOS_UPDATE_BOARDS="$boards" \
		BUNTOS_UPDATE_DPKG_LOCK="$w/lock" BUNTOS_UPDATE_PROC="$proc" BUNTOS_BOOTIMG_CMDLINE="$w/cmdline" \
		BUNTOS_BOOTIMG_DIR="$r/var/lib/buntos/boot" BUNTOS_BOOTIMG_MODULES="$r/usr/lib/modules" BUNTOS_BOOTIMG_BOOT="$boot" \
		BUNTOS_BOOTIMG_RELEASE="$running" bash "$control" "$@" 2>"$w/err") || rc=$?
	err=$(cat "$w/err")
}
has() { grep -qxF -- "$1" <<<"$out"; }

# 부트 이미지 흉내(머리 v4, 무작위 몸)
mkimg() {
	python3 -I - "$1" <<'EOF'
import os, struct, sys
head = bytearray(4096)
head[0:8] = b'ANDROID!'
struct.pack_into('<I', head, 40, 4)
open(sys.argv[1], 'wb').write(bytes(head) + os.urandom(100000))
EOF
}
modules() {
	mkdir -p "$1/usr/lib/modules/$2"
	echo x >"$1/usr/lib/modules/$2/modules.dep"
}
sha() { sha256sum <"$1" | cut -d' ' -f1; }

# 루트를 새로 만든다. 스냅숏 $OLD에는 384의 모듈만, $NEW와 지금 루트에는 384와 386이 있다. boot_b는 386, 이전 커널은 384다
fresh() {
	running=$1
	grep -q " $r/home " /proc/mounts && umount "$r/home"
	grep -q " $r " /proc/mounts && umount "$r"
	mkfs.btrfs -q -f "$loop"
	mount -t btrfs "$loop" "$w/top"
	btrfs -q subvolume create "$w/top/buntos-full"
	local rr=$w/top/buntos-full
	mkdir -p "$rr/var/lib/buntos/boot" "$rr/home" "$rr/etc" "$w/top/snapshots"
	printf 'root:x:0:0:root:/root:/bin/bash\nuser:x:1000:1000::/home/user:/bin/bash\n' >"$rr/etc/passwd"
	printf 'root:x:0:\nuser:x:1000:\n' >"$rr/etc/group"
	printf 'root:*::0:99999:7:::\nuser:$y$A:20000:0:99999:7:::\n' >"$rr/etc/shadow"
	printf 'root:*::\nuser:!::\n' >"$rr/etc/gshadow"
	modules "$rr" $K384
	echo old >"$rr/marker"
	btrfs -q subvolume snapshot -r "$rr" "$w/top/snapshots/$OLD"
	modules "$rr" $K386
	btrfs -q subvolume snapshot -r "$rr" "$w/top/snapshots/$NEW"
	echo now >"$rr/marker"
	local b=$rr/var/lib/buntos/boot
	head -c 1048576 /dev/urandom >"$boot"
	mkimg "$w/k384.img"
	mkimg "$w/k386.img"
	cp "$boot" "$b/prev.img"
	dd if="$w/k384.img" of="$b/prev.img" conv=notrunc 2>/dev/null
	printf 'build=384\nrelease=%s\nsha256=%s\nprofile=dev\n' $K384 "$(sha "$b/prev.img")" >"$b/prev.info"
	dd if="$w/k386.img" of="$boot" conv=notrunc 2>/dev/null
	printf 'release=%s\nbuild=386\nsha256=%s\nsize=%s\nprofile=dev\n' $K386 "$(sha "$w/k386.img")" "$(stat -c %s "$w/k386.img")" >"$b/cur.info"
	umount "$w/top"
	mount -t btrfs -o subvol=buntos-full "$loop" "$r"
	cp "$boot" "$w/boot_b.before"
	# 가짜 /proc. 이번 부팅은 cur.info를 쓴 뒤에 시작했다
	rm -rf "$proc"
	mkdir -p "$proc"
	booted_at "$(($(date +%s) + 10))"
	process 100 0 systemd '/usr/lib/aarch64-linux-gnu/libc.so.6'
}
booted_at() { printf 'cpu 0 0\nbtime %s\n' "$1" >"$proc/stat"; }
# process <pid> <uid> <이름> <물고 있는 파일>
process() {
	mkdir -p "$proc/$1"
	echo "$3" >"$proc/$1/comm"
	echo "ffff0000-ffff1000 r-xp 00000000 00:1f 1234 $4" >"$proc/$1/maps"
	chown -R "$2" "$proc/$1"
}
on_top() {
	local rc=0
	mount -t btrfs -o subvolid=5 "$loop" "$w/top"
	(cd "$w/top" && eval "$1") || rc=$?
	umount "$w/top"
	return $rc
}
untouched='cmp -s "$boot" "$w/boot_b.before" && on_top "grep -qx now buntos-full/marker && ! ls -d buntos-full.before-* 2>/dev/null"'

echo "== status"
fresh $K386
control status
check "스냅숏을 옛것부터 그때의 커널과 함께 낸다" \
	'[[ $rc == 0 && -z $err ]] && has "snapshots yes" && [[ $(grep ^snapshot\  <<<"$out") == "snapshot $OLD previous"$'"'\n'"'"snapshot $NEW keep" ]]'
check "다음 부팅의 커널과 이전 커널" 'has "boot-kernel $K386" && has "previous-kernel $K384"'
check "보드가 적은 복구 메뉴의 키" 'has "recovery-key volume-down"'
was=$running
for running in 7.2.12-tb371fc-386 7.2.12-2-arm64 7.2.12-arm64-16k 7.2.12-tb375fc; do
	control status
	check "다른 보드의 키를 알려 주지 않는다: $running" '[[ $rc == 0 && -z $err ]] && ! grep -q ^recovery-key <<<"$out"'
done
running=$was
check "설정의 여유 공간과 루트 안의 /home" 'has "min-free-gb 2" && has "home inside"'
check "다시 시동할 까닭도 되돌린 흔적도 없다" '! grep -q "^restart\|^rollback" <<<"$out"'
check "맨 위 서브볼륨을 붙인 채 두지 않는다" '! grep -q " /mnt " /proc/mounts && ! grep -q "subvolid=5," /proc/mounts'

on_top 'btrfs -q subvolume create @home'
mount -t btrfs -o subvol=@home "$loop" "$r/home"
control status
check "/home이 따로 붙었으면 그렇게 낸다" 'has "home apart"'
umount "$r/home"

running=$K384
booted_at 1000
control status
check "새 커널을 굽고 아직 켜지 않았으면 다음 부팅의 커널은 구운 것이다" 'has "boot-kernel $K386" && has "previous-kernel $K384"'
booted_at "$(($(date +%s) + 10))"
control status
check "복구 메뉴에서 이전 커널로 켰으면(cur.info가 옛것) 켜져 있는 것이 다음 부팅의 커널이다" \
	'has "boot-kernel $K384" && ! grep -q ^previous-kernel <<<"$out" && has "snapshot $OLD keep"'

fresh $K386
rm "$r/var/lib/buntos/boot/prev.img"
control status
check "이전 커널이 없으면 그 커널이 필요한 스냅숏은 none이다" \
	'! grep -q ^previous-kernel <<<"$out" && has "snapshot $OLD none" && has "snapshot $NEW keep"'

echo "== 다시 시동해야 하나"
fresh $K386
process 200 1000 firefox '/usr/lib/aarch64-linux-gnu/libgtk-4.so.1 (deleted)'
process 201 1000 bunt-comp '/memfd:xkb (deleted)'
control status
check "앱이 옛 라이브러리를 쓰거나 지워진 것이 라이브러리가 아니면 아니다" '! has "restart yes"'
process 202 1000 bunt-shell '/usr/bin/bunt-shell (deleted)'
control status
check "셸이 옛 실행 파일로 돌면 그렇다" 'has "restart yes"'
rm -r "$proc/202"
process 203 101 dbus-daemon '/usr/lib/aarch64-linux-gnu/libexpat.so.1.10 (deleted)'
control status
check "시스템 서비스가 옛 라이브러리를 쓰면 그렇다" 'has "restart yes"'

echo "== rollback"
fresh $K386
for bad in "" ../buntos-full apt-2026121-010000 "$OLD/../x"; do
	control rollback "$bad"
	check "이름이 틀리면 멈춘다: '$bad'" '[[ $rc == 2 ]]'
done
control rollback
check "이름이 없어도 멈춘다" '[[ $rc == 2 ]]'
control rollback apt-20200101-000000
check "없는 스냅숏이면 실패한다" '[[ $rc == 1 && $err == *"없다"* ]]'
check "그동안 아무것도 바꾸지 않았다" "$untouched"

# apt처럼 fcntl로 잠근다
python3 -I -c '
import fcntl, sys, time
f = open(sys.argv[1], "r+")
fcntl.lockf(f, fcntl.LOCK_EX)
open(sys.argv[2], "w").close()
time.sleep(60)' "$w/lock" "$w/locked" &
holder=$!
until [[ -e $w/locked ]]; do sleep 0.05; done
control rollback $OLD
check "다른 설치가 도는 중이면 3이다" '[[ $rc == 3 ]]'
control previous-kernel 384
check "커널도 그렇다" '[[ $rc == 3 ]]'
kill "$holder"
wait "$holder" 2>/dev/null || true
holder=''
check "그동안 아무것도 바꾸지 않았다" "$untouched"

control rollback $OLD
check "되돌린다: 루트는 그 스냅숏, boot_b는 이전 커널 384, 지금 루트는 남는다" \
	'[[ $rc == 0 ]] && cmp -s -n 104096 "$boot" "$w/k384.img" &&
	 on_top "grep -qx old buntos-full/marker && grep -qx now buntos-full.before-rollback-*/marker"'
control status
check "다시 시동하기 전에는 되돌리는 중이라고 낸다" 'has "rollback pending"'
control rollback $NEW
check "그때 또 되돌리지 않는다" '[[ $rc == 4 ]] && on_top "grep -qx old buntos-full/marker"'
control previous-kernel 386
check "그때 커널도 바꾸지 않는다" '[[ $rc == 4 ]] && cmp -s -n 104096 "$boot" "$w/k384.img"'
umount "$r"
mount -t btrfs -o subvol=buntos-full "$loop" "$r"
running=$K384
control status
check "다시 켜면 표시가 없어진다" '[[ $rc == 0 ]] && ! has "rollback pending" && has "boot-kernel $K384"'

echo "== previous-kernel"
fresh $K386
for bad in "" 0 $K384 "384 " 0384; do
	control previous-kernel "$bad"
	check "빌드 번호가 아니면 멈춘다: '$bad'" '[[ $rc == 2 ]]'
done
control previous-kernel 383
check "화면이 보여 준 것과 이전 커널이 다르면 5다" '[[ $rc == 5 ]]'
check "그동안 아무것도 바꾸지 않았다" "$untouched"
control previous-kernel 384
check "이전 커널을 굽고 지금 것은 이전 커널로 남긴다" \
	'[[ $rc == 0 ]] && cmp -s -n 104096 "$boot" "$w/k384.img" && grep -qx "release=$K386" "$r/var/lib/buntos/boot/prev.info" &&
	 grep -qx now "$r/marker"'
check "임시 파일을 남기지 않는다" '[[ -z $(find /tmp -maxdepth 1 -name "tmp.*" -type f -newer "$w/err" 2>/dev/null) ]]'

echo "== 그 밖의 루트"
umount "$r"
control status
check "btrfs 서브볼륨이 아닌 루트에서는 스냅숏이 없다고만 한다" '[[ $rc == 0 ]] && has "snapshots no" && ! grep -q ^snapshot\  <<<"$out"'
fresh $K386
rm "$w/bin/buntos-bootimg"
boards=$w/none
control status
check "부트 이미지도 보드 파일도 없는 보드에서는 커널과 복구 메뉴 이야기를 하지 않는다" \
	'[[ $rc == 0 && -z $err ]] && ! grep -q "kernel\|recovery" <<<"$out" && has "snapshot $OLD" && has "snapshot $NEW"'
control previous-kernel 384
check "그런 보드에서 커널을 바꾸라면 실패한다" '[[ $rc == 1 ]]'
for args in "" "status x" "rollback $OLD x" "restore"; do
	# shellcheck disable=SC2086 # 낱말마다 인자다
	control $args
	check "모르는 인자는 사용법이다: '$args'" '[[ $rc == 2 && $err == usage:* ]]'
done

echo
echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

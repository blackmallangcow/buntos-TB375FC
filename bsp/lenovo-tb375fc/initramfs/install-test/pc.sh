#!/bin/sh
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 설치 모드 시험의 두 얼굴(run.py가 쓴다).
# - 인자 없이 PID 1로: 가상 태블릿의 /init. 명령줄에 pc=가 있으면 "컴퓨터"를 배경에 띄우고 진짜 init으로 넘어간다. 태블릿의 USB
#   장치 쪽(dummy_hcd)이 같은 커널의 호스트 쪽에 꽂혀 있으므로, 컴퓨터도 이 안에서 돈다
# - pc로: 컴퓨터. 진짜 fastboot 명령으로 설치를 몬다. 태블릿의 상태가 바뀔 때마다 콘솔에 한 줄씩 적는다
# 명령줄: pc=<판>[,<판>...]  보낼 이미지. 하나가 실패하면 다음 것을 보낸다. 판 뒤의 !는 틀린 해시로 청한다
#         pc.leave=idle|confirm|<n>|rest  손대지 않고 떠난다, 확인을 기다리는 중에 떠난다, 조각 n개를 보내고 떠난다, 첫 조각 뒤에
#                                         8초 쉰다
export PATH=/usr/sbin:/usr/bin:/sbin:/bin

if [ "$1" != pc ]; then
	[ "$1" = --late ] || setsid /bin/busybox sh "$0" pc </dev/null >/dev/null 2>&1 &
	exec /bin/busybox sh /init.real "$@"
fi

say() { echo "PC: $*" >/dev/console; }
fb() { timeout 60 chroot /pc /usr/bin/fastboot "$@" 2>&1; }
var() { fb getvar "$1" | sed -n "s/^$1: *//p" | head -n 1; }
option() { sed -n "s/.*[[:space:]]$1=\([^[:space:]]*\).*/\1/p" /proc/cmdline; }

# 보낼 다음 이미지: version, image, size, sha
next() {
	[ -n "$versions" ] || return 1
	version=${versions%%,*}
	case $versions in
	*,*) versions=${versions#*,} ;;
	*) versions= ;;
	esac
	image=/pc/images/${version%!}.zst
	size=$(stat -c %s "$image") sha=$(sha256sum "$image" | cut -d ' ' -f 1)
	case $version in
	*!) version=${version%!} sha=$(echo "$sha" | tr 0-9a-f 1-9a-f0) ;;
	esac
}

begin() {
	say "begin $version: $(fb oem begin "$version" "$size" "$sha" "${tables:-none}" | tr '\n' ' ')"
}

until [ -b /dev/vdb ] && [ -d /dev/bus/usb ] && [ -r /proc/cmdline ]; do sleep 0.3; done
versions=$(option pc) leave=$(option pc.leave)
[ -n "$versions" ] || exit
mkdir -p /pc
mount -t ext4 -o ro /dev/vdb /pc && mount -t tmpfs tmpfs /pc/tmp && mount --bind /dev /pc/dev &&
	mount -t sysfs sysfs /pc/sys && mount -t proc proc /pc/proc || say "cannot set up"
next
until fb devices | grep -q buntos-install; do sleep 0.3; done
say "found $(var product) $(var board)"

last='' asked='' sent=0
while :; do
	state=$(var state)
	[ "$state" = "$last" ] || say "state=$state detail=$(var detail) offset=$(var image-offset)"
	case $state in
	ready)
		# 태블릿에서 거뒀으면 그만둔다
		[ "$leave" != idle ] && [ -z "$asked" ] || break
		fb oem tables >/dev/null
		fb get_staged /tmp/tables >/dev/null
		tables=$(sha256sum /pc/tmp/tables | cut -d ' ' -f 1)
		say "tables=$tables"
		begin
		asked=1
		;;
	confirm) [ "$leave" != confirm ] || break ;;
	receiving)
		at=$(var image-offset)
		if [ "$(var image-sha256)" != "$sha" ]; then
			begin
		elif [ "$at" -lt "$size" ]; then
			dd if="$image" of=/pc/tmp/piece bs=1048576 skip=$((at / 1048576)) count=16 2>/dev/null
			fb flash "image@$at" /tmp/piece >/pc/tmp/out || say "flash image@$at: $(tail -n 2 /pc/tmp/out | tr '\n' ' ')"
			sent=$((sent + 1))
			say "sent=$sent"
			[ "$leave" != "$sent" ] || break
			[ "$leave" != rest ] || [ "$sent" != 1 ] || sleep 8
		fi
		;;
	failed) [ "$last" = failed ] || next || break ;;
	done) break ;;
	esac
	last=$state
	sleep 0.3
done
say left

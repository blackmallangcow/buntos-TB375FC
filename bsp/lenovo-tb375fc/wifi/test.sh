#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# wifi-boot-kick(../mkosi.extra/usr/libexec/buntos/wifi-boot-kick)을 가짜 busybox·modprobe·systemctl·sleep과
# 가짜 sysfs로 시험한다. 기기도 루트 권한도 필요 없다. 가짜 도구는 불린 차례대로 한 줄씩 calls에 적는다.
# 경우마다 정하는 것(FAKE 디렉터리의 파일):
# - ip: busybox ip가 낼 글. 파일이 없으면 wlan0이 없는 것으로 보고 실패한다
# - bt-state: systemctl is-active buntos-bluetooth.service가 낼 값(없으면 inactive)
# - fail: 실패할 호출을 한 줄에 하나씩("modprobe mt7921soc", "systemctl restart" 등 calls 줄의 앞부분)
# - sys/module/btmtkbeif: 있으면 Bluetooth 드라이버가 올라와 있던 것이다
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀고, expect·LOOK·calls·err는 그 안에서 읽는다
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
tool=$here/../mkosi.extra/usr/libexec/buntos/wifi-boot-kick
w=$(mktemp -d)
trap 'rm -rf "$w"' EXIT
pass=0 fail=0

mkdir -p "$w/bin"
# 가짜 도구가 함께 쓰는 것. 부른 것을 적고, fail에 적힌 호출이면 1로 끝난다
cat >"$w/bin/lib.sh" <<'EOF'
record() {
	local line="$*"
	echo "$line" >>"$FAKE/calls"
	[ -f "$FAKE/fail" ] || return 0
	local f
	while IFS= read -r f; do
		[ -n "$f" ] || continue
		case $line in "$f"*) return 1 ;; esac
	done <"$FAKE/fail"
	return 0
}
EOF
cat >"$w/bin/busybox" <<'EOF'
#!/bin/bash
. "$(dirname "$0")/lib.sh"
record busybox "$@" || exit 1
[ "$*" = "ip -4 addr show wlan0" ] || { echo "fake busybox: unexpected $*" >&2; exit 2; }
if [ -f "$FAKE/ip" ]; then cat "$FAKE/ip"; else echo "ip: can't find device 'wlan0'" >&2; exit 1; fi
EOF
cat >"$w/bin/modprobe" <<'EOF'
#!/bin/bash
. "$(dirname "$0")/lib.sh"
record modprobe "$@"
EOF
cat >"$w/bin/systemctl" <<'EOF'
#!/bin/bash
. "$(dirname "$0")/lib.sh"
record systemctl "$@" || exit 1
if [ "$1" = is-active ]; then
	state=inactive
	[ -f "$FAKE/bt-state" ] && state=$(cat "$FAKE/bt-state")
	echo "$state"
	[ "$state" = active ]
fi
EOF
cat >"$w/bin/sleep" <<'EOF'
#!/bin/bash
. "$(dirname "$0")/lib.sh"
record sleep "$@"
EOF
chmod +x "$w/bin/busybox" "$w/bin/modprobe" "$w/bin/systemctl" "$w/bin/sleep"

# 한 경우를 새 디렉터리에서 돌린다. 앞서 setup이 FAKE 안에 파일을 둔다
FAKE=
new_case() {
	FAKE=$w/case$((pass + fail))-$RANDOM
	mkdir -p "$FAKE/sys/module"
	: >"$FAKE/calls"
}
run() {
	rc=0
	export FAKE
	BUNTOS_WIFI_KICK_SYS=$FAKE/sys \
		BUNTOS_WIFI_KICK_BUSYBOX=$w/bin/busybox \
		BUNTOS_WIFI_KICK_MODPROBE=$w/bin/modprobe \
		BUNTOS_WIFI_KICK_SYSTEMCTL=$w/bin/systemctl \
		BUNTOS_WIFI_KICK_SLEEP=$w/bin/sleep \
		"$tool" >"$FAKE/out" 2>"$FAKE/err" || rc=$?
	calls=$(cat "$FAKE/calls")
	err=$(cat "$FAKE/err")
}
check() {
	local name=$1 cond=$2
	if eval "$cond"; then
		pass=$((pass + 1))
	else
		fail=$((fail + 1))
		printf 'FAIL %s\n  조건: %s\n  rc=%s\n  calls:\n%s\n  err:\n%s\n' "$name" "$cond" "$rc" "$calls" "$err" >&2
	fi
}

LOOK=$'sleep 75\nbusybox ip -4 addr show wlan0'
UNLOAD=$'modprobe -r btmtkbeif mt7921soc\nsleep 2\nmodprobe mt7921soc'
ADDR=$'3: wlan0: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500 qdisc mq qlen 1000\n    inet 192.168.0.83/24 brd 192.168.0.255 scope global dynamic wlan0\n       valid_lft 7180sec preferred_lft 7180sec'
NOADDR='3: wlan0: <NO-CARRIER,BROADCAST,MULTICAST,UP> mtu 1500 qdisc mq qlen 1000'

# 1. 75초 뒤 주소가 있으면 아무것도 하지 않는다(대부분의 부팅)
new_case
echo "$ADDR" >"$FAKE/ip"
echo active >"$FAKE/bt-state"
run
check "주소 있음: 손대지 않음" '[ "$rc" = 0 ] && [ "$calls" = "$LOOK" ] && [ -z "$err" ]'

# 2. 주소가 없으면 둘 다 내리고 Wi-Fi를 올린 뒤 bluetooth-up을 다시 돌려 주소까지 넣는다
new_case
echo "$NOADDR" >"$FAKE/ip"
echo active >"$FAKE/bt-state"
mkdir -p "$FAKE/sys/module/btmtkbeif"
run
expect="$LOOK"$'\n'"$UNLOAD"$'\nsystemctl is-active buntos-bluetooth.service\nsystemctl restart buntos-bluetooth.service'
check "주소 없음: 차례대로 다시 올림" '[ "$rc" = 0 ] && [ "$calls" = "$expect" ]'
check "주소 없음: 다시 올린 까닭을 남김" '[[ $err == *"wifi-boot-kick: no IPv4 address on wlan0 75 s after boot"* ]]'
check "주소 없음: btmtkbeif를 따로 올리지 않음(주소 없이 남음)" '! grep -qx "modprobe btmtkbeif" "$FAKE/calls"'

# 3. wlan0 자체가 없어도(드라이버가 안 올라옴) 다시 올린다
new_case
echo active >"$FAKE/bt-state"
run
check "wlan0 없음: 다시 올림" '[ "$rc" = 0 ] && grep -qx "modprobe mt7921soc" "$FAKE/calls" && grep -qx "systemctl restart buntos-bluetooth.service" "$FAKE/calls"'

# 4. IPv6 주소만 있으면 IPv4가 없는 것이다(busybox ip -4는 inet6 줄을 내지 않는다. 가짜도 그대로 둔 줄만 낸다)
new_case
printf '%s\n    inet6 fe80::1/64 scope link\n' "$NOADDR" >"$FAKE/ip"
echo active >"$FAKE/bt-state"
run
check "inet6만: 다시 올림" 'grep -qx "modprobe mt7921soc" "$FAKE/calls"'

# 5. bluetooth-up이 이번 부팅에 실패했어도 다시 돌린다(connsys를 내렸다 올리면 살아날 수 있다)
new_case
echo "$NOADDR" >"$FAKE/ip"
echo failed >"$FAKE/bt-state"
run
check "Bluetooth 서비스 실패: 다시 시작" '[ "$rc" = 0 ] && grep -qx "systemctl restart buntos-bluetooth.service" "$FAKE/calls"'

# 6. 서비스가 돌지 않은 부팅에서 드라이버가 올라와 있었으면 드라이버만 되돌린다
new_case
echo "$NOADDR" >"$FAKE/ip"
echo inactive >"$FAKE/bt-state"
mkdir -p "$FAKE/sys/module/btmtkbeif"
run
check "서비스 없음, 드라이버 있었음: 드라이버만" \
	'[ "$rc" = 0 ] && [ "$(tail -n 1 "$FAKE/calls")" = "modprobe btmtkbeif" ] && ! grep -q "systemctl restart" "$FAKE/calls"'

# 7. 서비스도 드라이버도 없던 부팅(Bluetooth를 막아 둠)에서는 Bluetooth를 새로 올리지 않는다
new_case
echo "$NOADDR" >"$FAKE/ip"
echo inactive >"$FAKE/bt-state"
run
check "Bluetooth 막아 둠: 올리지 않음" \
	'[ "$rc" = 0 ] && ! grep -qx "modprobe btmtkbeif" "$FAKE/calls" && ! grep -q "systemctl restart" "$FAKE/calls"'

# 8. 내리기가 실패해도(이미 내려가 있음 등) 올리기는 한다
new_case
echo "$NOADDR" >"$FAKE/ip"
echo active >"$FAKE/bt-state"
echo "modprobe -r" >"$FAKE/fail"
run
check "내리기 실패: 그래도 올림" \
	'[ "$rc" = 0 ] && grep -qx "modprobe mt7921soc" "$FAKE/calls" && [[ $err == *"could not unload"* ]]'

# 9. Wi-Fi 올리기가 실패하면 Bluetooth는 그래도 다시 돌리고 실패로 끝낸다(systemctl --failed에 보인다)
new_case
echo "$NOADDR" >"$FAKE/ip"
echo active >"$FAKE/bt-state"
echo "modprobe mt7921soc" >"$FAKE/fail"
run
check "Wi-Fi 올리기 실패: 실패로 끝냄" \
	'[ "$rc" = 1 ] && grep -qx "systemctl restart buntos-bluetooth.service" "$FAKE/calls" && [[ $err == *"could not load mt7921soc"* ]]'

# 10. Bluetooth 다시 시작이 실패하면 실패로 끝낸다
new_case
echo "$NOADDR" >"$FAKE/ip"
echo active >"$FAKE/bt-state"
echo "systemctl restart" >"$FAKE/fail"
run
check "Bluetooth 다시 시작 실패: 실패로 끝냄" '[ "$rc" = 1 ] && [[ $err == *"could not restart buntos-bluetooth.service"* ]]'

# 11. 드라이버만 되돌리다 실패해도 실패로 끝낸다
new_case
echo "$NOADDR" >"$FAKE/ip"
mkdir -p "$FAKE/sys/module/btmtkbeif"
echo "modprobe btmtkbeif" >"$FAKE/fail"
run
check "btmtkbeif 올리기 실패: 실패로 끝냄" '[ "$rc" = 1 ] && [[ $err == *"could not load btmtkbeif"* ]]'

# 12. 주소가 다른 인터페이스에만 있는 경우는 busybox가 wlan0 것만 내므로 가짜에서는 1·2번과 같다.
#     대신 "inet"이 줄 머리에 없는 글(예: 링크 줄의 이름)에 속지 않는지 본다
new_case
echo '3: inet-wlan0: <BROADCAST> mtu 1500' >"$FAKE/ip"
echo active >"$FAKE/bt-state"
run
check "줄 머리가 아닌 inet: 주소로 보지 않음" 'grep -qx "modprobe mt7921soc" "$FAKE/calls"'

echo "wifi-boot-kick: 통과 $pass, 실패 $fail"
[ "$fail" = 0 ]

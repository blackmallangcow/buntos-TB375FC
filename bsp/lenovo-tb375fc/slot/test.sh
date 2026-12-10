#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# slot-keep을 가짜 misc 파일로 시험한다. crc32는 파이썬 zlib으로 따로 계산해 맞댄다. GNU coreutils가 있어야 한다.
# 바뀐 곳(2026-12-11): 복구로 다시 켜기 훅(system-shutdown/buntos-recovery-reboot)도 같은 가짜 misc로 시험하고,
# 그 훅이 적은 명령을 복구 메뉴의 도구(buntos-recovery clear-recovery)가 지우는지도 본다(cargo가 있으면).
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
tool=$here/../mkosi.extra/usr/libexec/buntos/slot-keep
w=$(mktemp -d)
trap 'rm -rf "$w"' EXIT
pass=0 fail=0

# make <_a 첫 바이트> <_b 첫 바이트> [crc를 깨면 1] [매직을 깨면 1]: 앞뒤를 채운 가짜 misc를 만든다
make() {
	python3 -I - "$w/misc" "$@" <<'PY'
import sys, zlib
path, a, b, *rest = sys.argv[1:]
badcrc = rest[:1] == ['1']
badmagic = rest[1:2] == ['1']
s = bytearray(b'_a\0\0' + (b'XXXX' if badmagic else b'BCAB') + bytes([1, 2, 0, 0, int(a, 16), 0, int(b, 16), 0]) + bytes(12))
s += (zlib.crc32(bytes(s)) ^ (1 if badcrc else 0)).to_bytes(4, 'little')
open(path, 'wb').write(bytes(range(256)) * 8 + bytes(s) + bytes(range(256)) * 8)
PY
}

# check <이름> <기대 _b 바이트, 또는 same> <기대 종료 코드>
check() {
	local name=$1 want=$2 wantrc=$3 rc=0
	cp "$w/misc" "$w/before"
	"$tool" "$w/misc" >/dev/null 2>&1 || rc=$?
	if python3 -I - "$w/before" "$w/misc" "$want" "$rc" "$wantrc" <<'PY'; then
import sys, zlib
before, after = open(sys.argv[1], 'rb').read(), open(sys.argv[2], 'rb').read()
want, rc, wantrc = sys.argv[3], int(sys.argv[4]), int(sys.argv[5])
ok = rc == wantrc and len(before) == len(after)
ok = ok and before[:0x800] == after[:0x800] and before[0x820:] == after[0x820:]
s = after[0x800:0x820]
if want == 'same':
    ok = ok and before == after
else:
    ok = ok and s[14] == int(want, 16) and before[0x800:0x80e] == after[0x800:0x80e] and before[0x80f:0x81c] == after[0x80f:0x81c]
    ok = ok and int.from_bytes(s[28:], 'little') == zlib.crc32(s[:28])
sys.exit(0 if ok else 1)
PY
		pass=$((pass + 1))
	else
		fail=$((fail + 1))
		echo "실패: $name"
	fi
}

make 96 67; check "재시도 6을 7로" 77 0
make 96 07; check "재시도 0을 7로" 77 0
make 96 e7; check "successful_boot를 지우지 않는다" f7 0
make 96 77; check "이미 7이면 쓰지 않는다" same 0
make 97 66; check "_a가 활성이면 쓰지 않는다" same 0
make 96 96; check "우선순위가 같으면 쓰지 않는다" same 0
make 96 67 1; check "crc32가 틀리면 쓰지 않는다" same 1
make 96 67 0 1; check "매직이 틀리면 쓰지 않는다" same 1

# --- 복구로 다시 켜기 훅 ---
hook=$here/../mkosi.extra/usr/lib/systemd/system-shutdown/buntos-recovery-reboot

# hook_case <이름> <훅 인자> <재부팅 인자, 없으면 -> <기대: set|same> [맨 앞에 미리 둘 명령] [매직을 깨면 1]
hook_case() {
	local name=$1 arg=$2 param=$3 want=$4 pre=${5:-} badmagic=${6:-0} rc=0
	make 96 77 0 "$badmagic"
	if [ -n "$pre" ]; then
		printf '%s' "$pre" | dd of="$w/misc" bs=1 conv=notrunc 2>/dev/null
	fi
	rm -f "$w/param" "$w/kmsg"
	[ "$param" = - ] || printf '%s\n' "$param" >"$w/param"
	cp "$w/misc" "$w/before"
	BUNTOS_REBOOT_PARAM=$w/param BUNTOS_MISC=$w/misc BUNTOS_KMSG=$w/kmsg "$hook" "$arg" || rc=$?
	if python3 -I - "$w/before" "$w/misc" "$want" "$rc" <<'PY'; then
import sys
before, after = open(sys.argv[1], 'rb').read(), open(sys.argv[2], 'rb').read()
want, rc = sys.argv[3], int(sys.argv[4])
ok = rc == 0 and len(before) == len(after)
if want == 'same':
    ok = ok and before == after
else:
    ok = ok and after[:32] == b'boot-recovery' + bytes(19) and before[32:] == after[32:]
sys.exit(0 if ok else 1)
PY
		pass=$((pass + 1))
	else
		fail=$((fail + 1))
		echo "실패: $name"
	fi
}

hook_case "recovery 인자로 다시 켜면 boot-recovery를 적는다" reboot recovery set
hook_case "남아 있던 다른 명령을 남김없이 덮는다" reboot recovery set bootonce-bootloader
hook_case "인자가 없으면 그대로" reboot - same
hook_case "다른 인자면 그대로" reboot bootloader same
hook_case "recovery로 시작하는 다른 인자도 그대로" reboot recovery-x same
hook_case "끄기면 그대로" poweroff recovery same
hook_case "A/B misc가 아니면 쓰지 않는다" reboot recovery same "" 1

# misc가 없으면 아무것도 하지 않고 0
rc=0
printf 'recovery\n' >"$w/param"
BUNTOS_REBOOT_PARAM=$w/param BUNTOS_MISC=$w/none BUNTOS_KMSG=$w/kmsg "$hook" reboot || rc=$?
if [ "$rc" = 0 ] && [ ! -e "$w/none" ]; then pass=$((pass + 1)); else fail=$((fail + 1)) && echo "실패: misc가 없으면 0"; fi

# 기록 한 줄을 남긴다(다음 켜기의 pstore에서 본다)
hook_case "적었다고 기록한다" reboot recovery set
if grep -q "misc set to boot-recovery" "$w/kmsg"; then pass=$((pass + 1)); else fail=$((fail + 1)) && echo "실패: 기록"; fi

# 통합: 복구 메뉴의 도구가 훅이 적은 명령을 알아보고 지운다. bootloader_control은 그대로다
root=$here/../../..
if command -v cargo >/dev/null && cargo build -q --manifest-path "$root/Cargo.toml" -p buntos-recovery 2>/dev/null; then
	tool_bin=$(cargo metadata -q --format-version 1 --no-deps --manifest-path "$root/Cargo.toml" |
		python3 -I -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/debug/buntos-recovery
	hook_case "(통합 준비) 훅이 적는다" reboot recovery set
	cp "$w/misc" "$w/before"
	"$tool_bin" clear-recovery "$w/misc" >/dev/null
	if python3 -I - "$w/before" "$w/misc" <<'PY'; then
import sys
before, after = open(sys.argv[1], 'rb').read(), open(sys.argv[2], 'rb').read()
sys.exit(0 if after[:32] == bytes(32) and before[32:] == after[32:] else 1)
PY
		pass=$((pass + 1))
	else
		fail=$((fail + 1))
		echo "실패: clear-recovery가 훅이 적은 명령을 지운다"
	fi
else
	echo "건너뜀: cargo가 없어 clear-recovery 통합 시험을 하지 않았다"
fi
echo "통과 $pass, 실패 $fail"
((fail == 0))

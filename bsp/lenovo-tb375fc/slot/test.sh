#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# slot-keep을 가짜 misc 파일로 시험한다. crc32는 파이썬 zlib으로 따로 계산해 맞댄다. GNU coreutils가 있어야 한다.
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

# 켜져 있는 커널의 판과 보드 설명의 자리. 경우마다 바꾼다
release=7.2.12-tb375fc-384 boards=$here/../board

# check <이름> <기대 buntOS 슬롯 바이트, 또는 same> <기대 종료 코드> [buntOS 슬롯 바이트의 자리, 기본 14(_b)]
check() {
	local name=$1 want=$2 wantrc=$3 at=${4:-14} rc=0
	cp "$w/misc" "$w/before"
	BUNTOS_SLOT_KEEP_RELEASE=$release BUNTOS_SLOT_KEEP_BOARDS=$boards "$tool" "$w/misc" >/dev/null 2>&1 || rc=$?
	if python3 -I - "$w/before" "$w/misc" "$want" "$rc" "$wantrc" "$at" <<'PY'; then
import sys, zlib
before, after = open(sys.argv[1], 'rb').read(), open(sys.argv[2], 'rb').read()
want, rc, wantrc, at = sys.argv[3], int(sys.argv[4]), int(sys.argv[5]), int(sys.argv[6])
ok = rc == wantrc and len(before) == len(after)
ok = ok and before[:0x800] == after[:0x800] and before[0x820:] == after[0x820:]
s = after[0x800:0x820]
if want == 'same':
    ok = ok and before == after
else:
    a = 0x800 + at
    ok = ok and s[at] == int(want, 16) and before[0x800:a] == after[0x800:a] and before[a + 1:0x81c] == after[a + 1:0x81c]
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

# 보드 설명(bsp/README.md)
boards=$w/boards
mkdir "$boards"
make 96 67; check "보드 파일이 없는 TB375FC는 _b" 77 0
echo recovery-key=volume-down >"$boards/tb375fc.conf"
make 96 67; check "1.0.5의 보드 파일(recovery-key뿐)인 TB375FC도 _b" 77 0
release=7.3.6-demo-1
echo kernel-partition=boot_a >"$boards/demo.conf"
make 67 96; check "buntOS가 _a인 보드는 _a의 재시도를 되돌린다" 77 0 12
make 66 66; check "우선순위가 같으면 LK가 켜는 것은 _a다" 76 0 12
make 96 67; check "그 보드에서 _b가 활성이면 쓰지 않는다" same 0
echo kernel-partition=boot >"$boards/demo.conf"
make 67 96; check "kernel-partition에 슬롯이 없으면 쓰지 않는다" same 1
release=6.12.0-1-arm64
make 96 67; check "보드를 모르는 커널이면 쓰지 않는다" same 1
echo "통과 $pass, 실패 $fail"
((fail == 0))

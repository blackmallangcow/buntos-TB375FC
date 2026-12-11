#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 부트 프로필(profiles/<이름>.cmdline)의 커널 명령줄을 한 줄로 낸다. build-test.sh가 시험 트리의 /chosen bootargs에 넣는다.
# 설명 줄('#')을 빼고 나머지 줄을 공백 하나로 잇는다. 잘못된 프로필이면 아무것도 내지 않고 멈춘다:
# - 출시용(release)에 개발용 문(USB 셸, 암호 없는 telnet, 자동 재부팅, 상태 덤프, set -x, 모든 기록 내기)이 있으면
# - 루트를 가리키는 root=PARTLABEL=buntos가 없으면 (initramfs가 넘어가지 못하고 셸에 머문다)
# - 명령줄이 커널 한도(arm64 COMMAND_LINE_SIZE 2048바이트)를 넘으면. LK 값과 커널이 덧붙이는 낱말의 자리를 남긴다
# - 바뀐 곳(2026-12-11): 프로필 이름 낱말 buntos.profile=<이름>이 꼭 하나 없거나 파일 이름과 다르면. 커널 꾸러미와
#   buntos-bootimg가 이 낱말로 켜진 기기의 프로필을 안다(설치기·복구 설계안 7.2a절)
# 사용법: profile.sh <dev|release>
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

# 출시용에 들어가면 안 되는 낱말. 값이 있는 옵션은 '=' 앞의 이름으로 견준다
DEV_ONLY=(buntos.usbdebug buntos.usbshell buntos.telnet buntos.autoreboot buntos.dump buntos.debug ignore_loglevel initcall_debug)
# 커널이 붙이는 buntos.lk_bootmode=·buntos.lk_bootreason=(builtin-dtb.py) 자리를 남긴 한도
MAX_LEN=1900

die() {
	echo "profile.sh: $*" >&2
	exit 1
}

[[ $# -eq 1 ]] || die "사용법: profile.sh <dev|release>"
name=$1
case $name in
dev | release) ;;
*) die "모르는 프로필 '$name' (dev 또는 release)" ;;
esac
file=$here/profiles/$name.cmdline
[[ -f $file ]] || die "$file이 없다"

# 설명만 있으면 grep이 1로 끝나므로 받아 넘기고 아래에서 빈 줄로 멈춘다
line=$({ grep -v '^[[:space:]]*#' "$file" || true; } | tr -s ' \t\n' ' ' | sed 's/^ //; s/ $//')
[[ -n $line ]] || die "$name: 명령줄이 비었다"
# dts 문자열과 fdtput에 그대로 들어가므로 따옴표와 역빗금을 받지 않는다
[[ $line != *[\"\\]* ]] || die "$name: 따옴표나 역빗금이 있다"
(( ${#line} <= MAX_LEN )) || die "$name: 명령줄이 ${#line}바이트로 한도 ${MAX_LEN}을 넘는다"

read -r -a words <<<"$line"
has_root=0
profiles=()
for w in "${words[@]}"; do
	[[ $w == root=PARTLABEL=buntos ]] && has_root=1
	[[ $w == buntos.profile=* ]] && profiles+=("${w#buntos.profile=}")
	if [[ $name == release ]]; then
		for bad in "${DEV_ONLY[@]}"; do
			[[ ${w%%=*} == "$bad" ]] && die "release: 개발용 낱말 '$w'이 있다"
		done
	fi
done
(( has_root )) || die "$name: root=PARTLABEL=buntos가 없다"
[[ ${#profiles[@]} -eq 1 ]] || die "$name: buntos.profile= 낱말이 하나여야 한다(${#profiles[@]}개)"
[[ ${profiles[0]} == "$name" ]] || die "$name: buntos.profile=${profiles[0]}이 프로필 이름과 다르다"
printf '%s\n' "$line"

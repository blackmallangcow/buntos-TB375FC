#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# ELF가 쓰는 공유 라이브러리를 Debian 꾸러미 의존성으로 바꾼다(dpkg-shlibdeps, 설치기·복구 설계안 7.1a절, 2026-12-11).
# 그 바이너리를 링크한 환경(같은 라이브러리 꾸러미가 깔린 곳)에서 돌려야 이름과 판이 맞는다. 그래서 이 스크립트는
# 빌드 VM, cargo-debian.sh의 컨테이너(--exec), 얼굴 엔진·foot의 빌드 컨테이너에서 그대로 돈다.
# 사용법: shlibdeps.sh <ELF>...
# 출력: ELF마다 한 줄 "<받은 경로>\t<Depends 값>". 라이브러리를 찾지 못하면(그 꾸러미가 깔려 있지 않다) 실패한다
set -euo pipefail

command -v dpkg-shlibdeps >/dev/null || {
	echo "shlibdeps.sh: dpkg-shlibdeps가 없다(dpkg-dev)" >&2
	exit 1
}
[[ $# -gt 0 ]] || {
	echo "사용법: shlibdeps.sh <ELF>..." >&2
	exit 2
}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# dpkg-shlibdeps는 debian/control이 있는 곳에서 돈다. 이름은 결과에 쓰이지 않는다
mkdir "$work/debian"
printf 'Source: buntos\n\nPackage: buntos\nArchitecture: any\n' >"$work/debian/control"
for elf; do
	abs=$(realpath -e "$elf")
	if ! out=$(cd "$work" && dpkg-shlibdeps -O "$abs" 2>"$work/err"); then
		cat "$work/err" >&2
		echo "shlibdeps.sh: $elf의 의존성을 재지 못했다" >&2
		exit 1
	fi
	printf '%s\t%s\n' "$elf" "$(sed -n 's/^shlibs:Depends=//p' <<<"$out")"
done

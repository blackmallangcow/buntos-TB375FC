# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# shellcheck shell=bash
#
# 개발 커널의 빌드 번호. build.sh와 test-kernel/build-test.sh가 source한다(2026-12-09, 설치기·복구 설계안 7.2절).
# 빌드마다 커널 판 이름을 7.2.12-tb375fc-<n>으로 다르게 주고, `uname -v`의 #<n>도 같은 수로 맞춘다. 그러면 빌드마다
# 모듈 폴더(/usr/lib/modules/<판>)가 따로 생겨, 부트 이미지만 되돌려도 그 커널이 자기 모듈을 찾는다. 이전에는 모든 빌드가
# 7.2.12-tb375fc 한 이름이라 모듈 폴더를 손으로 바꿔 넣었다.
# 번호는 $build_root/kernel-build 한 곳에 둔다. build.sh kernel만 올리고, 나머지(config, dtbs, build-test.sh)는 읽기만 한다.
# 이미지용 커널(build.sh image)은 꾸러미 이름이 판을 따르므로 여기에 묶지 않는다(4단계에서 꾸러미와 함께 정한다).

# 1부터 999999999까지. 앞의 0과 부호, 공백은 받지 않는다(판 이름과 파일 이름에 들어간다)
buildno_valid() {
	[[ $1 =~ ^[1-9][0-9]{0,8}$ ]]
}

# 마지막으로 올린 번호. 아직 없으면 아무것도 내지 않고, 파일이 깨졌으면 멈춘다
buildno_current() {
	local f=$1/kernel-build n
	[[ -e $f ]] || return 0
	n=$(<"$f")
	if ! buildno_valid "$n"; then
		echo "빌드 번호 파일 $f가 깨졌다: '$n'. 마지막 번호를 적어 고친다" >&2
		return 1
	fi
	echo "$n"
}

# 다음 번호를 정해 적고 낸다. 커널의 링크 횟수($out/.version, 지금까지 쓴 #번호)보다 작아지지 않게 해 번호가 겹치지 않는다.
# 쓰기는 새 파일에 쓰고 이름을 바꾼다(전원이 나가도 둘 중 하나가 온전). 빌드가 실패해도 번호는 쓴 것으로 친다(빈 번호는 괜찮다)
buildno_next() {
	local root=$1 out=$2 cur link n
	cur=$(buildno_current "$root") || return 1
	link=$(cat "$out/.version" 2>/dev/null || true)
	buildno_valid "$link" || link=0
	n=$(((${cur:-0} > link ? ${cur:-0} : link) + 1))
	if ! buildno_valid "$n"; then
		echo "빌드 번호가 너무 크다: $n" >&2
		return 1
	fi
	mkdir -p "$root" "$out"
	printf '%s\n' "$n" >"$root/kernel-build.tmp"
	mv -f "$root/kernel-build.tmp" "$root/kernel-build"
	# 커널이 스스로 세는 번호도 맞춰 둔다. 우리 래퍼 없이 make를 돌려도 다음 수부터 센다
	printf '%s\n' "$n" >"$out/.version"
	echo "$n"
}

# initramfs(LZ4 legacy로 누른 newc cpio)가 넣은 모듈의 판. mkinitramfs.sh가 etc/buntos/initramfs에 적은 값이고,
# 모듈 없이 만들었으면 none이다. 읽지 못하면 아무것도 내지 않는다
buildno_initramfs_modules() {
	lz4 -dc "$1" 2>/dev/null | cpio -i --quiet --to-stdout etc/buntos/initramfs 2>/dev/null |
		sed -n 's/.*modules \([^,]*\),.*/\1/p'
}

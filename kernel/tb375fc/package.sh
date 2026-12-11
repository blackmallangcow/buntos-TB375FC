#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 커널 꾸러미 buntos-tb375fc-kernel-<n>_<커널 판>-<n>_arm64.deb를 만든다(설치기·복구 설계안 7.2a절, 2026-12-11).
# 빌드 VM에서 build.sh kernel과 두 프로필의 test-kernel/build-test.sh(개발용 boot.img, 출시용 boot-release.img)를 돌린 뒤
# 돌린다. 꾸러미에 넣는 것:
#   /usr/lib/modules/<판>/                         build.sh kernel이 modules_install한 모듈. depmod가 만드는 색인(modules.dep
#                                                  따위)과 빌드 트리 고리(build, source)는 뺀다. 색인은 postinst가 depmod로
#                                                  만들고 prerm·postrm이 지운다(Debian의 linux-image와 같다)
#   /usr/lib/buntos/boot/<판>/boot-dev.img·.info, boot-release.img·.info   두 프로필의 부트 이미지와 판 정보(boot.info)
#   꾸러미 스크립트 package/postinst·prerm·postrm(@RELEASE@를 판 이름으로 바꾼다). 굽는 일은 기기의 buntos-bootimg가 한다
# 같은 빌드의 두 프로필은 커널과 모듈이 같고 명령줄만 다르다(설계안 3.3절 기기 확인). 그래서 두 boot.info의 판 이름이
# 같아야 하고, 모듈 폴더도 그 판이어야 한다. 이름(빌드 번호)이 같은 꾸러미의 내용은 바꾸지 않는다: 출력에 같은 이름의
# .deb가 있으면 바이트까지 같을 때만 그대로 두고, 다르면 멈춘다(apt 저장소는 같은 판의 다른 파일을 받지 않는다).
# 같은 입력이면 같은 .deb가 나온다: 파일 시각을 모듈 목록(modules.order)의 시각으로 맞추고, xz는 한 스레드로 누른다.
# 두 이미지가 거의 같아 xz -9(64 MiB 사전)로 겹침을 줄인다.
# 사용법: package.sh [--images <디렉터리>] [--modules <디렉터리>] [--out <디렉터리>]
#   --images   boot.img·boot.info(개발용)와 boot-release.img·boot-release.info(출시용)가 있는 곳
#              (기본: build-test.sh의 기본 출력, 주 체크아웃의 .handoff/tb375fc-test-kernel/images)
#   --modules  modules_install의 출력(그 아래 lib/modules/<판>) (기본: $BUNTOS_BUILD_DIR/tb375fc/modules)
#   --out      .deb를 둘 곳 (기본: $BUNTOS_BUILD_DIR/tb375fc/kernel-deb)
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../.." && pwd)
B=${BUNTOS_BUILD_DIR:-$HOME/buntos-build}/tb375fc
images=
modules=$B/modules
out=$B/kernel-deb

die() {
	echo "package.sh: $*" >&2
	exit 1
}

while [[ $# -gt 0 ]]; do
	case $1 in
	--images | --modules | --out)
		[[ $# -ge 2 ]] || die "$1 뒤에 디렉터리가 없다"
		printf -v "${1#--}" '%s' "$2"
		shift 2
		;;
	*) die "사용법: package.sh [--images <디렉터리>] [--modules <디렉터리>] [--out <디렉터리>]" ;;
	esac
done
if [[ -z $images ]]; then
	common=$(cd "$(git -c safe.directory='*' -C "$repo" rev-parse --path-format=absolute --git-common-dir)/.." && pwd)
	images=$common/.handoff/tb375fc-test-kernel/images
fi
for t in dpkg-deb sha256sum md5sum od; do
	command -v "$t" >/dev/null || die "$t이 없다"
done

# boot.info의 값. 여러 번 나오면 마지막 것(buntos-bootimg의 info와 같다)
info() {
	sed -n "s/^$2=//p" "$1" | tail -n 1
}

# 부트 이미지 하나를 확인하고 판 이름을 낸다. check_image <이미지> <boot.info> <프로필>
check_image() {
	local img=$1 meta=$2 want=$3 rel
	[[ -s $img ]] || die "$img이 없다(BUNTOS_BOOT_PROFILE=$want build-test.sh로 만든다)"
	[[ -f $meta ]] || die "$meta가 없다"
	rel=$(info "$meta" release)
	# 판 이름은 꾸러미 이름과 경로, 꾸러미 스크립트에 들어가므로 좁게 받는다(buntos-bootimg의 release_ok와 같은 꼴)
	[[ $rel =~ ^[0-9]+\.[0-9]+\.[0-9]+-tb375fc-[1-9][0-9]{0,8}$ ]] || die "$meta의 판 이름이 우리 커널 것이 아니다: '$rel'"
	[[ $(info "$meta" build) == "${rel##*-}" ]] || die "$meta의 빌드 번호가 판 이름($rel)과 다르다"
	[[ $(info "$meta" profile) == "$want" ]] || die "$meta의 프로필이 $want가 아니다($(info "$meta" profile))"
	[[ $(info "$meta" size) == "$(stat -c %s "$img")" ]] || die "$img의 크기가 $meta와 다르다"
	[[ $(sha256sum <"$img" | cut -d' ' -f1) == "$(info "$meta" sha256)" ]] || die "$img의 해시가 $meta와 다르다"
	# mkimages.sh가 만드는 부트 이미지 머리 v4(buntos-bootimg install도 같은 것을 본다)
	[[ $(head -c 8 "$img") == 'ANDROID!' ]] || die "$img이 안드로이드 부트 이미지가 아니다"
	[[ $(od -An -tu4 -j40 -N4 "$img" | tr -d ' ') == 4 ]] || die "$img의 머리 판이 4가 아니다"
	echo "$rel"
}

release=$(check_image "$images/boot.img" "$images/boot.info" dev)
rel_release=$(check_image "$images/boot-release.img" "$images/boot-release.info" release)
[[ $release == "$rel_release" ]] ||
	die "두 프로필의 커널이 다르다(개발용 $release, 출시용 $rel_release). 같은 빌드로 두 프로필을 다시 만든다"
if [[ $(info "$images/boot.info" commit) != "$(info "$images/boot-release.info" commit)" ]]; then
	echo "알림: 두 이미지를 만든 커밋이 다르다(개발용 $(info "$images/boot.info" commit), 출시용 $(info "$images/boot-release.info" commit)). 커널은 같다" >&2
fi
moddir=$modules/lib/modules/$release
[[ -s $moddir/modules.order ]] || die "$moddir/modules.order가 없다. build.sh kernel의 모듈인지 본다"
find "$moddir" -name '*.ko*' -print -quit | grep -q . || die "$moddir에 모듈(.ko)이 없다"

build=${release##*-}
name=buntos-tb375fc-kernel-$build
version=${release%%-*}-$build
deb=$out/${name}_${version}_arm64.deb
# 같은 입력이면 같은 꾸러미: 파일 시각과 ar 시각을 모듈 목록의 시각에 맞춘다
epoch=$(stat -c %Y "$moddir/modules.order")
export SOURCE_DATE_EPOCH=$epoch

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
stage=$work/stage
mkdir -p "$stage/DEBIAN" "$stage/usr/lib/modules" "$stage/usr/lib/buntos/boot/$release"
# 모듈: 색인과 빌드 트리 고리를 뺀다
cp -a "$moddir" "$stage/usr/lib/modules/$release"
for f in build source modules.alias modules.alias.bin modules.builtin.alias.bin modules.builtin.bin modules.dep \
	modules.dep.bin modules.devname modules.softdep modules.symbols modules.symbols.bin modules.weakdep; do
	rm -f "$stage/usr/lib/modules/$release/$f"
done
bdir=$stage/usr/lib/buntos/boot/$release
cp "$images/boot.img" "$bdir/boot-dev.img"
cp "$images/boot.info" "$bdir/boot-dev.info"
cp "$images/boot-release.img" "$bdir/boot-release.img"
cp "$images/boot-release.info" "$bdir/boot-release.info"
for s in postinst prerm postrm; do
	sed "s/@RELEASE@/$release/g" "$here/package/$s" >"$stage/DEBIAN/$s"
	! grep -q '@RELEASE@' "$stage/DEBIAN/$s" || die "$s에 바꾸지 못한 @RELEASE@가 남았다"
done
# 권한: 파일 0644, 디렉터리와 꾸러미 스크립트 0755. 소유자는 dpkg-deb --root-owner-group가 root로 맞춘다
find "$stage" -type d -exec chmod 0755 {} +
find "$stage" -type f -exec chmod 0644 {} +
chmod 0755 "$stage/DEBIAN/postinst" "$stage/DEBIAN/prerm" "$stage/DEBIAN/postrm"
(cd "$stage" && find usr -type f -print0 | LC_ALL=C sort -z | xargs -0 md5sum) >"$stage/DEBIAN/md5sums"
chmod 0644 "$stage/DEBIAN/md5sums"
size_k=$(du -sk --apparent-size --exclude=DEBIAN "$stage" | cut -f1)
cat >"$stage/DEBIAN/control" <<EOF
Package: $name
Source: buntos-tb375fc-kernel
Version: $version
Architecture: arm64
Maintainer: buntOS <buntos@localhost>
Installed-Size: $size_k
Depends: kmod
Section: kernel
Priority: optional
Description: buntOS kernel $release for Lenovo TB375FC
 Modules and boot images (release and dev profiles) of kernel build $build.
 On the tablet, installing it writes the boot image of the device's profile
 to boot_b with buntos-bootimg, if the build is newer than the one in boot_b,
 and keeps the previous kernel for the recovery menu.
EOF
find "$stage" -exec touch -h -d "@$epoch" {} +
dpkg-deb --root-owner-group --uniform-compression -Zxz -z9 --threads-max=1 --build "$stage" "$work/out.deb" >/dev/null

mkdir -p "$out"
if [[ -e $deb ]]; then
	if cmp -s "$deb" "$work/out.deb"; then
		echo "$deb는 이미 같은 내용이다"
		exit 0
	fi
	die "$deb가 이미 있고 내용이 다르다. 한 번 낸 꾸러미($name $version)는 바꾸지 않는다. 새 빌드 번호로 만든다"
fi
mv "$work/out.deb" "$deb.tmp"
mv -f "$deb.tmp" "$deb"
echo "$deb ($(stat -c %s "$deb")바이트, sha256 $(sha256sum <"$deb" | cut -d' ' -f1))"
echo "기기에서: apt install ./$(basename "$deb")  (이 기기 프로필의 부트 이미지를 boot_b에 굽는다. 프로필: /etc/buntos/boot-profile 또는 켜진 커널)"

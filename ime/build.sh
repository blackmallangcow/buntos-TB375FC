#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# fcitx5의 부품 buntosk(buntosk.cpp)를 빌드한다: 화면 키보드가 떠 있는 동안 입력기의 후보를 키보드 윗줄로 보낸다.
# 이미지와 같은 Debian 스냅숏(image/mkosi.conf의 Snapshot=)의 컨테이너에서 Debian의 fcitx5 개발 꾸러미로 빌드한다. fcitx5는
# C++ 라이브러리라 헤더의 판이 이미지의 것과 같아야 한다. 꾸러미 buntos-desktop(tools/package)이
# /usr/lib/<아키텍처>/fcitx5/libbuntosk.so로 넣는다.
# 사용법: ime/build.sh   (빌드 VM이나 CI. docker나 nerdctl이 있어야 한다)
# 출력: $BUNTOS_BUILD_DIR/ime/<아키텍처>/libbuntosk.so와 그 라이브러리 꾸러미 의존성 libbuntosk.so.shlibs. 마지막 줄에 .so의
#       경로를 낸다. 소스와 프로토콜, 이 파일, 스냅숏이 그대로면 다시 빌드하지 않는다. 만드는 법은 face/engine/build.sh와 같다
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/.." && pwd)
case "$(uname -m)" in
aarch64) arch=arm64 ;;
x86_64) arch=amd64 ;;
*)
	echo "입력기 부품을 빌드하지 않는 아키텍처다: $(uname -m)" >&2
	exit 1
	;;
esac
build_root=${BUNTOS_BUILD_DIR:-$HOME/buntos-build}/ime
out=$build_root/$arch
mkdir -p "$out" "$build_root/apt/archives"

release=$(sed -n 's/^Release=//p' "$repo/image/mkosi.conf")
snapshot=$(sed -n 's/^Snapshot=//p' "$repo/image/mkosi.conf")
base=$(sed -n 's/^base=//p' "$repo/tools/image/cargo-debian.sh")
build_deps="build-essential meson ninja-build pkg-config libfcitx5core-dev fcitx5-modules-dev libwayland-dev libwayland-bin"
stamp=$({
	printf '%s\n' "$base" "$release" "$snapshot" "$build_deps"
	cat "$here/build.sh" "$here/meson.build" "$here/buntosk.cpp" "$repo/comp/protocols/bunt-ime-v1.xml" "$repo/tools/package/shlibdeps.sh"
} | sha256sum | cut -c1-16)
if [[ -s "$out/libbuntosk.so" && -s "$out/libbuntosk.so.shlibs" && "$(cat "$out/.stamp" 2>/dev/null)" == "$stamp" ]]; then
	echo "$out/libbuntosk.so"
	exit 0
fi

# 컨테이너는 docker나 rootless nerdctl(빌드 VM)로 띄운다. rootless에서는 컨테이너의 root가 이 사용자이고, docker(CI)에서는
# 빌드를 이 사용자로 돌려 산출물의 소유자를 맞춘다
user=(--user "$(id -u):$(id -g)")
if ! command -v docker >/dev/null; then
	docker() { nerdctl "$@"; }
	user=()
fi

# 빌드 의존성을 담은 컨테이너 이미지 (처음 한 번 만든다)
image="buntos-ime-build:$(printf '%s\n' "$base" "$release" "$snapshot" "$build_deps" | sha256sum | cut -c1-16)"
if ! docker image inspect "$image" >/dev/null 2>&1; then
	name=buntos-ime-build-$$
	# shellcheck disable=SC2016 # 컨테이너 안의 bash가 펼친다
	docker run --name "$name" --volume "$build_root/apt/archives:/var/cache/apt/archives" \
		--env RELEASE="$release" --env SNAPSHOT="$snapshot" --env BUILD_DEPS="$build_deps" \
		"$base" bash -euo pipefail -c '
rm -f /etc/apt/sources.list /etc/apt/sources.list.d/* /etc/apt/apt.conf.d/docker-clean
keyring=$(ls /usr/share/keyrings/debian-archive-keyring.pgp /usr/share/keyrings/debian-archive-keyring.gpg 2>/dev/null | head -n 1)
cat >/etc/apt/apt.conf.d/90buntos <<CONF
Binary::apt::APT::Keep-Downloaded-Packages "true";
APT::Sandbox::User "root";
Acquire::Retries "8";
Acquire::Queue-Mode "access";
CONF
cat >/etc/apt/sources.list.d/buntos-snapshot.sources <<SOURCES
Types: deb
URIs: http://snapshot.debian.org/archive/debian/$SNAPSHOT/
Suites: $RELEASE
Components: main
Signed-By: $keyring
Check-Valid-Until: no
SOURCES
export DEBIAN_FRONTEND=noninteractive
apt-get -q update
apt-get -q -y --allow-downgrades dist-upgrade
apt-get -q -y --no-install-recommends install ca-certificates $BUILD_DEPS
' >&2 || {
		docker rm "$name" >/dev/null 2>&1 || true
		exit 1
	}
	docker commit "$name" "$image" >/dev/null
	docker rm "$name" >/dev/null
fi

work=$(mktemp -d "$build_root/work.XXXXXX")
trap 'rm -rf "$work"' EXIT
# shellcheck disable=SC2016 # 컨테이너 안의 bash가 펼친다
docker run --rm "${user[@]}" --volume "$here:/src/ime:ro" --volume "$repo/comp/protocols:/src/comp/protocols:ro" \
	 --volume "$repo/tools/package:/pkgtools:ro" --volume "$work:/out" \
	--env HOME=/tmp "$image" bash -euo pipefail -c '
meson setup /tmp/build /src/ime --buildtype=release >/tmp/meson.log || { cat /tmp/meson.log; exit 1; }
ninja -C /tmp/build >/tmp/ninja.log 2>&1 || { cat /tmp/ninja.log; exit 1; }
grep -i -E "warning" /tmp/ninja.log || true
install -m 0644 /tmp/build/libbuntosk.so /out/libbuntosk.so
if ldd /out/libbuntosk.so | grep "not found"; then
	exit 1
fi
/pkgtools/shlibdeps.sh /out/libbuntosk.so | cut -f2 >/out/libbuntosk.so.shlibs
' >&2
install -m 0644 "$work/libbuntosk.so" "$out/libbuntosk.so"
install -m 0644 "$work/libbuntosk.so.shlibs" "$out/libbuntosk.so.shlibs"
echo "$stamp" >"$out/.stamp"
echo "$out/libbuntosk.so"

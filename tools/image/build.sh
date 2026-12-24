#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# buntOS 이미지를 빌드하거나 띄운다. 빌드 VM(Linux) 안에서 실행한다.
# 사용법: tools/image/build.sh <보드> [mkosi 인자...]
#   tools/image/build.sh qemu-aarch64        자체 컴포넌트와 이미지 빌드 (mkosi -f build)
#   tools/image/build.sh qemu-aarch64 --ephemeral=yes vm   빌드한 이미지를 임시 복사본으로 부팅
# 산출물은 저장소 밖 $BUNTOS_BUILD_DIR/<보드>에 둔다 (기본 ~/buntos-build).
# BUNTOS_IMAGE_DIR을 주면 이미지만 그 디렉터리에 만든다 (다른 사람이 띄운 VM이 기본 이미지를
# 쓰는 동안 따로 빌드해 시험할 때). tools/image/vmctl.sh와 tests/e2e도 같은 변수를 읽는다.
# 자체 컴포넌트의 cargo 대상 디렉터리는 CARGO_TARGET_DIR이고, 없으면 $BUNTOS_BUILD_DIR/cargo-target이다.
# 다른 소스 트리(git worktree)에서 빌드할 때는 따로 준다. cargo는 작업 공간 안의 경로를 상대 경로로
# 기억하므로, 두 소스 트리가 한 디렉터리를 쓰면 서로의 산출물을 다시 빌드하거나 소스가 더 오래된 쪽이
# 다른 트리의 바이너리를 그대로 쓴다.
# 자체 컴포넌트는 BUNTOS_CARGO의 명령으로 빌드한다(기본은 이 컴퓨터의 cargo). 빌드 환경의 라이브러리가 이미지와
# 맞지 않는 곳(CI의 Ubuntu 러너)에서는 이미지와 같은 Debian 스냅숏의 컨테이너에서 빌드하는
# tools/image/cargo-debian.sh를 준다.
# BUNTOS_TOOLS_TREE를 주면 mkosi가 이 컴퓨터의 도구 대신 그 도구 트리(ToolsTree=)의 도구로 이미지를 만들고 띄운다.
# 빌드 VM(Debian 13)이 아닌 곳에서 같은 판의 도구를 쓰려고 tools/image/tools-tree.sh로 만든 트리를 준다(CI).
# 이 파일은 실행 중에도 bash가 이어 읽으므로, 빌드가 도는 동안 고칠 때는 새 파일로 바꿔 넣는다.
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
board=${1:?"보드 이름이 필요하다 (bsp/ 아래 디렉터리 이름)"}
shift
bsp="$repo/bsp/$board/mkosi.conf"
if [[ ! -f "$bsp" ]]; then
	echo "bsp/$board/mkosi.conf가 없다" >&2
	exit 1
fi

build_root="${BUNTOS_BUILD_DIR:-$HOME/buntos-build}"
out="${BUNTOS_IMAGE_DIR:-$build_root/$board}"
mkdir -p "$out"
mkosi=$(command -v mkosi || echo "$HOME/.local/bin/mkosi")
extra=()
# mkosi vm의 VM 이름. 이미지(BUNTOS_IMAGE_DIR)마다 달라 다른 이미지로 띄운 VM과 함께 돌 수 있다.
# mkosi의 기본 이름(image)은 빌드 VM 안에서 하나만 돈다("Another virtual machine named image")
if [[ $# -gt 0 ]]; then
	extra+=(--machine="buntos-$(basename "$out")")
fi
# 도구 트리 (머리말 참고). 빌드와 vm(e2e) 모두 같은 트리의 도구를 쓴다
if [[ -n "${BUNTOS_TOOLS_TREE:-}" ]]; then
	extra+=(--tools-tree="$BUNTOS_TOOLS_TREE")
fi

# 자체 컴포넌트(bunt-comp, bunt-shell, bunt-settings, bunt-packages, buntd-agent와 bunt, bunt-greeter와 bunt-lock, 얼굴
# 확인 서비스와 엔진)와 고친 foot(image/foot)을 빌드해 꾸러미로 만든다. mkosi가 그 꾸러미를 dpkg로 깐다.
# 지금은 빌드 VM과 아키텍처가 같은 보드만 지원한다. 다른 아키텍처는 CI에서 빌드한다.
# 바뀐 곳(2026-12-11, 꾸러미, 설치기·복구 설계안 7.1a절): 예전에는 모은 트리를 --extra-tree로 루트에 그대로 덮어 dpkg가
# 그 파일을 몰랐다(기기에서 apt로 올릴 수 없었다). 이제 tools/image/stage.sh가 모으고 tools/package/build.sh가
# buntos-desktop·buntos-agent·buntos-face·buntos-foot으로 나눈다. Debian 꾸러미의 설정 파일과 같은 경로인 것(greetd와
# foot의 설정)은 두 꾸러미가 한 파일을 가질 수 없어 전처럼 이미지에만 덮는다($out/image-only)
# 보드에 꾸러미 정보(bsp/<보드>/package)가 있으면 보드 파일도 꾸러미 buntos-<보드 이름>-board로 만든다. mkosi가 mkosi.extra를
# 그 뒤에 덮지만 같은 파일이라 dpkg가 아는 것과 어긋나지 않는다
stage_components() {
	local arch host debarch board_args=()
	arch=$(sed -n 's/^Architecture=//p' "$bsp")
	host=$(uname -m)
	rm -rf "$out/stage" "$out/stage-shlibs" "$out/debs" "$out/image-only"
	case "$arch/$host" in
	arm64/aarch64) debarch=arm64 ;;
	x86-64/x86_64) debarch=amd64 ;;
	*)
		echo "알림: $host 빌드 VM에서는 $arch용 자체 컴포넌트를 빌드하지 않는다. 그래픽 세션 없이 이미지를 만든다" >&2
		return
		;;
	esac
	[[ ! -d "$repo/bsp/$board/package" ]] || board_args=(--board "$repo/bsp/$board")
	"$repo/tools/image/stage.sh" "$out/stage" "$out/stage-shlibs"
	"$repo/tools/package/build.sh" --stage "$out/stage" --shlibs "$out/stage-shlibs" --out "$out/debs" \
		--image-only "$out/image-only" --arch "$debarch" "${board_args[@]}" >&2
}

if [[ $# -eq 0 ]]; then
	# 같은 이미지는 한 번에 하나만 빌드한다. tools/image/vmctl.sh는 이 잠금을 공유로 잡아
	# 빌드 중에는 그 이미지로 VM을 띄우지 않는다
	exec 9>"$out.lock"
	if ! flock -n 9; then
		echo "다른 빌드가 끝나기를 기다린다 ($out.lock)" >&2
		flock 9
	fi
	# mkosi vm(tests/e2e, screenshot.sh)은 도는 동안 이미지를 잠가 빌드를 막는다. 2분까지 기다리고,
	# 그래도 돌면 알리고 끝낸다
	local_vm() { pgrep -f -- "--output-directory=$out vm" >/dev/null; }
	for _ in $(seq 1 12); do
		local_vm || break
		echo "이 이미지로 띄운 VM(mkosi vm)이 끝나기를 기다린다" >&2
		sleep 10
	done
	if local_vm; then
		echo "이 이미지로 띄운 VM(mkosi vm)이 아직 돈다. VM을 멈추거나 BUNTOS_IMAGE_DIR로 다른 디렉터리에 빌드한다" >&2
		exit 1
	fi
	stage_components
	# 바뀐 곳(2026-12-11, 꾸러미): 모은 트리 대신 꾸러미를 지역 저장소로 주고 이름으로 깐다. mkosi는 꾸러미를 깐 뒤에
	# 덮을 트리를 복사하므로 image-only의 설정 파일이 Debian 꾸러미의 것을 이긴다
	if [[ -d "$out/debs" ]]; then
		pkgs=$(find "$out/debs" -maxdepth 1 -name '*.deb' -printf '%f\n' | sed 's/_.*//' | sort -u | paste -sd,)
		[[ -n "$pkgs" ]] || {
			echo "$out/debs에 꾸러미가 없다" >&2
			exit 1
		}
		extra+=(--package-directory="$out/debs" --package="$pkgs" --extra-tree="$out/image-only")
	fi
	set -- -f build
fi

exec "$mkosi" -C "$repo/image" --include="$repo/bsp/$board" --output-directory="$out" "${extra[@]}" "$@"

#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 자체 컴포넌트(bunt-comp, bunt-shell, bunt-settings, bunt-packages, buntd-agent와 bunt, bunt-greeter와 bunt-lock, 얼굴
# 확인 서비스와 엔진)와 입력기 부품(ime), 고친 foot(image/foot)을 빌드해 이미지 안 경로 그대로 한 트리로 모은다. 그 트리를
# tools/package/build.sh가 꾸러미로 나눈다(설치기·복구 설계안 7.1a절).
# 바뀐 곳(2026-12-11, 꾸러미): 예전에는 tools/image/build.sh 안의 stage_components였고, mkosi가 이 트리를 루트에 그대로
# 덮었다(dpkg가 모르는 파일). 시험(tools/package/test.sh)이 빌드 없이 돌리도록 따로 떼었다. 하는 일은 같고, 바이너리마다
# 라이브러리 꾸러미 의존성(dpkg-shlibdeps)을 그 바이너리를 빌드한 환경에서 재어 <의존성 트리>에 둔다.
# 바뀐 곳(2026-12-11, 첫 apt 발행 전): 바이너리마다 담은 외부 Rust 크레이트의 라이선스 고지 재료(.licenses.json)도
# <의존성 트리>에 둔다(cargo-about, tools/package/licenses.py). 꾸러미가 그것을 합쳐 고지로 넣는다.
# 사용법: tools/image/stage.sh <트리> <의존성 트리>
#   <트리>        이미지 안 경로 그대로의 파일. 먼저 지운다
#   <의존성 트리>  ELF마다 <트리 안 경로>.shlibs(Depends 값 한 줄)와 <트리 안 경로>.licenses.json(담은 외부 Rust
#                  크레이트와 라이선스 원문). 먼저 지운다
# 빌드 VM과 같은 아키텍처의 이미지만 만든다(호출하는 쪽이 본다).
# 환경 변수:
#   BUNTOS_BUILD_DIR       산출물의 바탕(기본 ~/buntos-build). 배경화면·소리 캐시와 cargo 대상의 기본 자리
#   CARGO_TARGET_DIR       cargo 대상 디렉터리(기본 $BUNTOS_BUILD_DIR/cargo-target)
#   BUNTOS_CARGO           cargo 대신 쓸 명령(CI: tools/image/cargo-debian.sh). 그것이 cargo-debian.sh이면 의존성도 같은
#                          컨테이너에서 잰다(cargo-debian.sh --exec)
#   BUNTOS_SHLIBDEPS_EXEC  의존성을 재는 명령 앞에 붙일 것(빈칸으로 나눈다). 주면 위의 판단 대신 쓴다
#   BUNTOS_COMMIT          bunt --version이 알릴 커밋(아래)
#   BUNTOS_CARGO_ABOUT     cargo-about 실행 파일(판은 아래 about_version이어야 한다). 없으면 $BUNTOS_BUILD_DIR/tools에
#                          한 번 깐다(cargo install, 몇 분). 외부 크레이트 고지는 이 컴퓨터의 cargo로 뽑는다(CI도)
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
stage=${1:?"트리 디렉터리가 필요하다"}
shlibs=${2:?"의존성 트리 디렉터리가 필요하다"}
build_root="${BUNTOS_BUILD_DIR:-$HOME/buntos-build}"
host=$(uname -m)

# BUNTOS_CARGO가 있으면 그 명령으로 빌드한다 (CI: tools/image/cargo-debian.sh, build.sh 머리말 참고)
cargo=${BUNTOS_CARGO:-$(command -v cargo || echo "$HOME/.cargo/bin/cargo")}
# 내보낸다: cargo-debian.sh --exec(아래 의존성 재기)도 같은 대상 디렉터리를 컨테이너에 붙여야 바이너리가 보인다
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$build_root/cargo-target}"
target=$CARGO_TARGET_DIR
# `bunt --version`과 buntd-agent의 시작 기록이 알리는 빌드 커밋. 바깥에서 주면 그 값(git 정보 없이 꺼낸 트리 사본),
# 아니면 이 저장소의 HEAD이고 바뀐 파일이 있으면 -dirty를 붙인다. 값이 바뀌면 cargo가 에이전트를 다시 빌드한다
commit=${BUNTOS_COMMIT:-}
if [[ -z "$commit" ]] && commit=$(git -C "$repo" rev-parse --short=12 HEAD 2>/dev/null); then
	git -C "$repo" diff --quiet HEAD -- 2>/dev/null || commit+=-dirty
fi
(cd "$repo" && BUNTOS_COMMIT="${commit:-unknown}" "$cargo" build --release --locked --workspace)
rm -rf "$stage" "$shlibs"
mkdir -p "$stage" "$shlibs"

# cargo가 만든 ELF: <cargo 산출물 이름> <트리 안 경로>. 의존성을 한 번에 재려고 표로 둔다
rust=(
	bunt-comp /usr/bin/bunt-comp
	bunt-shell /usr/bin/bunt-shell
	bunt-settings /usr/bin/bunt-settings
	bunt-packages /usr/bin/bunt-packages
	buntd-agent /usr/bin/buntd-agent
	bunt /usr/bin/bunt
	bunt-greeter /usr/bin/bunt-greeter
	# 잠금 화면 (컴포지터가 화면을 잠그면 띄운다. PAM 서비스는 image/mkosi.extra/etc/pam.d/bunt-lock)
	bunt-lock /usr/bin/bunt-lock
	buntd-setup /usr/libexec/buntos/buntd-setup
	bunt-access-helper /usr/libexec/buntos/bunt-access-helper
	# 얼굴 확인 서비스 (ADR-016, face/faced). 시스템 버스에서 org.buntos.Face1로 활성화된다. 유닛, D-Bus 설정, PAM
	# 서비스는 그 크레이트의 data/root에 있다
	buntos-faced /usr/libexec/buntos/buntos-faced
	# sudo와 관리자 인증의 PAM 모듈(face/pam, ADR-016 3단계). PAM은 다중 아키텍처 디렉터리에서 모듈을 찾는다. 쓰는
	# PAM 서비스는 image/mkosi.extra/etc/pam.d/{sudo,sudo-i,polkit-1}이다
	libpam_buntos_face.so "/usr/lib/$host-linux-gnu/security/pam_buntos_face.so"
)
elfs=()
for ((i = 0; i < ${#rust[@]}; i += 2)); do
	mode=0755
	[[ ${rust[i]} == *.so ]] && mode=0644
	install -D -m "$mode" "$target/release/${rust[i]}" "$stage${rust[i + 1]}"
	elfs+=("$target/release/${rust[i]}")
done
for unit in buntd-agent.service buntd-agent.socket; do
	install -D -m 0644 "$repo/agent/data/$unit" "$stage/usr/lib/systemd/user/$unit"
done

# 라이브러리 꾸러미 의존성(바뀐 곳, 2026-12-11). 바이너리를 링크한 환경에서 재야 꾸러미 이름과 판이 맞는다: CI는
# cargo-debian.sh의 컨테이너(이미지와 같은 Debian), 빌드 VM은 이 컴퓨터. cargo 산출물 자리는 컨테이너에도 같은 경로로 붙는다
shlibdeps_exec=()
if [[ -n ${BUNTOS_SHLIBDEPS_EXEC:-} ]]; then
	read -ra shlibdeps_exec <<<"$BUNTOS_SHLIBDEPS_EXEC"
elif [[ $(basename "${BUNTOS_CARGO:-}") == cargo-debian.sh ]]; then
	shlibdeps_exec=("$BUNTOS_CARGO" --exec)
fi
deps=$("${shlibdeps_exec[@]}" "$repo/tools/package/shlibdeps.sh" "${elfs[@]}")
for ((i = 0; i < ${#rust[@]}; i += 2)); do
	line=$(awk -F '\t' -v f="$target/release/${rust[i]}" '$1 == f { print $2; found = 1 } END { exit !found }' <<<"$deps") ||
		{
			echo "stage.sh: ${rust[i]}의 의존성을 재지 못했다" >&2
			exit 1
		}
	install -D -m 0644 /dev/null "$shlibs${rust[i + 1]}.shlibs"
	printf '%s\n' "$line" >"$shlibs${rust[i + 1]}.shlibs"
done

# 외부 크레이트 라이선스 고지의 재료(바뀐 곳, 2026-12-11, 첫 apt 발행 전). Rust 바이너리는 외부 크레이트를 안에 담으니
# MIT·Apache-2.0 같은 라이선스가 요구하는 저작권 표시와 원문을 꾸러미에 함께 내야 한다. 산출물마다 그 크레이트가 담는
# 외부 크레이트와 원문을 cargo-about으로 뽑아 <의존성 트리>/<경로>.licenses.json에 두고, tools/package/build.sh가
# 꾸러미마다 합쳐 /usr/share/doc/<꾸러미>/THIRD-PARTY-LICENSES로 넣는다(tools/package/licenses.py 머리말). 받을 라이선스
# 목록은 tools/package/about.toml이고, 그 밖이면 멈춘다. cargo-about은 판을 고정한다(같은 Cargo.lock이면 같은 고지)
about_version=0.9.2
host_cargo=$(command -v cargo || echo "$HOME/.cargo/bin/cargo")
cargo_about=${BUNTOS_CARGO_ABOUT:-$build_root/tools/cargo-about-$about_version/bin/cargo-about}
if [[ -z ${BUNTOS_CARGO_ABOUT:-} && ! -x $cargo_about ]]; then
	# 저장소 안에서 깔아 rust-toolchain.toml의 툴체인을 쓴다(빌드 VM에 이미 있다). 위에서 내보낸 CARGO_TARGET_DIR은
	# 뺀다: 있으면 cargo install이 그 폴더(자체 컴포넌트의 cargo 대상)에 cargo-about을 빌드해 남기고, 없으면 임시
	# 폴더에 빌드한 뒤 지운다
	(cd "$repo" && env -u CARGO_TARGET_DIR "$host_cargo" install --locked --features cli --version "$about_version" \
		--root "$build_root/tools/cargo-about-$about_version" cargo-about)
fi
if [[ $("$cargo_about" --version 2>/dev/null) != "cargo-about $about_version" ]]; then
	echo "stage.sh: cargo-about $about_version이 아니다: $cargo_about" >&2
	exit 1
fi
python3 -I "$repo/tools/package/licenses.py" collect --repo "$repo" --cargo "$host_cargo" --cargo-about "$cargo_about" \
	--config "$repo/tools/package/about.toml" --out "$shlibs" "${rust[@]}"

# 다른 컨테이너에서 빌드한 ELF는 그 빌드가 옆에 둔 <파일>.shlibs를 함께 옮긴다
add_built() {
	local src=$1 dst=$2 mode=${3:-0755}
	install -D -m "$mode" "$src" "$stage$dst"
	[[ -s $src.shlibs ]] || {
		echo "stage.sh: $src.shlibs가 없다(그 빌드 스크립트가 의존성을 재어 둔다)" >&2
		exit 1
	}
	install -D -m 0644 "$src.shlibs" "$shlibs$dst.shlibs"
	# 바뀐 곳(2026-12-11): 여기서 옮기는 C·C++ 프로그램(foot, 얼굴 엔진, 입력기 부품)은 외부 Rust 크레이트를 담지 않는다. 담은 코드의
	# 라이선스(foot의 MIT)는 꾸러미 copyright가 적는다
	printf '{"licenses": []}\n' >"$shlibs$dst.licenses.json"
}

# 얼굴 인식 엔진(face/engine): 서비스가 자식 프로세스로 띄워 libcamera의 카메라로 얼굴을 찾고 특징을 뽑는다. 이미지와
# 같은 Debian 스냅숏의 컨테이너에서 빌드하고, 소스가 그대로면 다시 빌드하지 않는다. 모델 두 파일과 그 라이선스는
# OpenCV Zoo에서 받아 sha256을 맞춘 것이다(face/engine/models.sh)
engine=$("$repo/face/engine/build.sh" | tail -n 1)
add_built "$engine" /usr/libexec/buntos/buntos-face-engine
models=$("$repo/face/engine/models.sh" | tail -n 1)
install -d "$stage/usr/share/buntos/face/models"
install -m 0644 "$models"/*.onnx "$models"/LICENSE-* "$stage/usr/share/buntos/face/models/"
# fcitx5의 부품 buntosk(ime): 화면 키보드가 떠 있는 동안 후보를 키보드 윗줄로 보낸다. 엔진처럼 컨테이너에서 빌드한다
ime=$("$repo/ime/build.sh" | tail -n 1)
add_built "$ime" "/usr/lib/$host-linux-gnu/fcitx5/libbuntosk.so" 0644
install -D -m 0644 "$repo/ime/buntosk.conf" "$stage/usr/share/fcitx5/addon/buntosk.conf"
# 크레이트의 data/root는 이미지 루트에 그대로 놓는다(안의 경로가 이미지 안의 경로다):
# 로그인 화면의 greetd·D-Bus 설정, 업데이트 도우미와 접근 정책의 polkit 동작, 얼굴 확인 서비스의 유닛 등
for crate in greeter settings access face/faced; do
	if [[ -d "$repo/$crate/data/root" ]]; then
		cp -a "$repo/$crate/data/root/." "$stage/"
	fi
done
# 이미지에 덮는 공통 파일(apt 보호, 기본 설정, 유닛, PAM). mkosi가 꾸러미를 깐 뒤에 같은 것을 덮지만, 꾸러미에도 넣어야
# 이미 깐 기기에 새 판이 간다. 보드의 mkosi.extra는 tools/package/build.sh --board가 그 보드의 꾸러미로 만든다
cp -a "$repo/image/mkosi.extra/." "$stage/"
# apt 보호(apt-guard)의 공통 설정과 보드마다 다른 사실
install -D -m 0644 "$repo/image/apt-guard.conf" "$stage/etc/buntos/apt-guard.conf"
install -d "$stage/usr/lib/buntos/boards"
install -m 0644 "$repo"/bsp/*/board/*.conf "$stage/usr/lib/buntos/boards/"
# 터미널 foot: 터미널에서도 Ctrl+C·Ctrl+V로 복사하고 붙이도록 고친 판과 그 설정(image/foot). Debian의 foot을
# 덮고, 꾸러미 buntos-foot이 경로를 돌려(dpkg-divert) Debian이 foot을 올려도 이것이 남는다. 처음 한 번 몇 분 걸리고, 소스
# 판과 패치가 그대로면 다시 빌드하지 않는다
foot=$("$repo/image/foot/build.sh" | tail -n 1)
add_built "$foot" /usr/bin/foot
install -D -m 0644 "$repo/image/foot/foot.ini" "$stage/etc/xdg/foot/foot.ini"
install -D -m 0644 "$repo/settings/data/org.buntos.Settings.desktop" \
	"$stage/usr/share/applications/org.buntos.Settings.desktop"
install -D -m 0644 "$repo/packages/data/org.buntos.PackageManager.desktop" \
	"$stage/usr/share/applications/org.buntos.PackageManager.desktop"
install -D -m 0644 "$repo/shell/data/org.buntos.shell.gschema.xml" \
	"$stage/usr/share/glib-2.0/schemas/org.buntos.shell.gschema.xml"
# 앱 창에 입히는 모양(창 단추 신호등). 세션 스크립트가 사용자 CSS에서 읽게 한다
install -D -m 0644 "$repo/theme/gtk4-apps.css" "$stage/usr/share/buntos/gtk-4.0/buntos.css"
install -D -m 0644 "$repo/theme/gtk3-apps.css" "$stage/usr/share/buntos/gtk-3.0/buntos.css"
# 기본 배경화면 (tools/wallpapers/generate.py). 만드는 데 몇 분 걸리므로 생성기가 바뀌었을 때만
# 다시 만든다
wallpapers="$build_root/wallpapers"
stamp=$(sha256sum "$repo/tools/wallpapers/generate.py" | cut -d' ' -f1)
if [[ "$(cat "$wallpapers/.stamp" 2>/dev/null)" != "$stamp" ]]; then
	rm -rf "$wallpapers"
	python3 -I "$repo/tools/wallpapers/generate.py" "$wallpapers"
	echo "$stamp" >"$wallpapers/.stamp"
fi
install -d "$stage/usr/share/backgrounds/buntos"
install -m 0644 "$wallpapers"/*.png "$stage/usr/share/backgrounds/buntos/"
# 경고음과 시동음: XDG 사운드 테마 buntos (tools/sounds/generate.py). 배경화면처럼 생성기가 바뀌었을 때만
# 다시 만든다
sounds="$build_root/sounds"
stamp=$(sha256sum "$repo/tools/sounds/generate.py" | cut -d' ' -f1)
if [[ "$(cat "$sounds/.stamp" 2>/dev/null)" != "$stamp" ]]; then
	rm -rf "$sounds"
	python3 -I "$repo/tools/sounds/generate.py" "$sounds"
	echo "$stamp" >"$sounds/.stamp"
fi
install -D -m 0644 "$sounds/index.theme" "$stage/usr/share/sounds/buntos/index.theme"
install -d "$stage/usr/share/sounds/buntos/stereo"
install -m 0644 "$sounds"/stereo/*.wav "$stage/usr/share/sounds/buntos/stereo/"
for icon in "$repo"/shell/data/icons/*.svg "$repo/settings/data/org.buntos.Settings.svg" \
	"$repo/packages/data/org.buntos.PackageManager.svg"; do
	install -D -m 0644 "$icon" "$stage/usr/share/icons/hicolor/scalable/apps/$(basename "$icon")"
done

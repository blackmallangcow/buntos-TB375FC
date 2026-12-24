#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 자체 컴포넌트 꾸러미(tools/image/stage.sh, tools/package/build.sh, 꾸러미 스크립트)의 시험(2026-12-11). Rust·얼굴 엔진·foot
# 빌드 없이 돈다: 저장소를 임시 디렉터리에 베끼고 무거운 빌드만 대역(이 컴퓨터의 /usr/bin/true를 베낀 ELF)으로 바꾼 뒤,
# 진짜 stage.sh와 build.sh를 돌린다. 의존성은 진짜 dpkg-shlibdeps로 잰다.
# 1) 만들기: 꾸러미 다섯(공통 넷과 보드 하나)과 이미지에만 덮는 트리가 모은 파일을 빠짐없이 한 번씩 나누는지, 이미지에 덮는
#    트리(mkosi.extra)의 파일이 모두 같은 내용으로 꾸러미에 있는지, control(판, 같은 판 의존, 라이브러리 의존 합치기), 권한·소유자, conffiles, md5sums, 외부 크레이트 고지(바뀐 곳,
#    2026-12-11: cargo-about 대역으로 산출물마다 재료를 뽑고, 꾸러미마다 같은 원문은 한 번으로 합친다)
# 2) 같은 입력이면 같은 .deb(파일 시각과 권한, umask가 달라도)
# 3) 판: git 커밋 수, 바뀐 파일(+dirty), 얕은 클론(+shallow), BUNTOS_PACKAGE_VERSION, 잘못된 판, git 없는 트리
# 4) 막기: 어느 줄에도 맞지 않는 파일, 두 줄에 맞는 파일, 맞는 파일 없는 줄, 의존성 없는 ELF, --image-only 없음, 빈 트리,
#    고지 재료가 없거나 꼴이 다른 ELF, cargo-about이 라이선스를 정하지 못함, 다른 판의 cargo-about, 크레이트를 못 찾는 산출물,
#    cargo-about 깔기(작업 공간에서 한 번, 공유 cargo 대상 폴더 없이)와 그 실패
# 5) dpkg로 깔기·올리기·지우기(통합, dpkg --root … --force-script-chrootless): Debian foot 돌리기(새로 깔 때, 꾸러미 이전의
#    로컬 돌리기를 넘겨받을 때, Debian foot을 올릴 때, 지울 때, 처음 깔다 멈출 때, 다른 꾸러미가 돌리고 있을 때)
#    이미지에만 있던 파일 넘겨받기(옛 판, 손으로 넣은 새 판, 고친 판, 올리다 멈출 때), 기본 앱 목록 돌리기, 새 유닛 켜기
# 6) 설정 맞대기: apt-guard의 GUARD_OWNED가 꾸러미 목록과 같고, 이미지에만 덮는 파일은 apt-guard가 지켜 본다
# root가 아니어도 돈다(다른 루트에 까는 시험이라 --force-not-root). 필요한 것: dpkg-dev(dpkg-shlibdeps), git, python3.
# 사용법: tools/package/test.sh
#   REAL_CARGO_ABOUT=<cargo-about 실행 파일>이면 진짜 작업 공간에서 진짜 cargo·cargo-about으로 고지 재료를 뽑아 보는
#   검사를 더한다(크레이트 소스를 받으니 네트워크가 필요하고 1분 안팎 걸린다)
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀고, 그 안에서 읽는 값은 안 쓰는 것처럼 보인다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../.." && pwd)
for t in dpkg-deb dpkg dpkg-divert dpkg-shlibdeps git python3 tar cmp systemctl; do
	command -v "$t" >/dev/null || { echo "$t이 없다" >&2; exit 1; }
done
work=$(mktemp -d)
# KEEP=1이면 임시 디렉터리를 남긴다(실패를 들여다볼 때)
trap '[[ -n ${KEEP:-} ]] && echo "남김: $work" >&2 || rm -rf "$work"' EXIT
arch=$(dpkg --print-architecture)

pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }
# 조건은 함수 안에서 풀어, 조건 안의 return 1이 check를 끝내지 않고 실패로 남는다
_cond() { eval "$1"; }
check() {
	local _ok=0
	_cond "$2" || _ok=1
	if [[ $_ok == 0 ]]; then ok "$1"; else bad "$1 ($2)"; fi
}
# 실패해야 하는 명령: fails <글자> <명령...>. 0이 아니고 표준 오류에 그 글자가 있어야 한다
fails() {
	local want=$1 rc=0
	shift
	"$@" >"$work/fail.out" 2>&1 || rc=$?
	[[ $rc != 0 ]] && grep -qF -- "$want" "$work/fail.out"
}

# 저장소 사본. cargo 산출물과 git은 빼고, 아직 커밋하지 않은 파일은 넣는다
fake=$work/repo
mkdir -p "$fake"
tar -C "$repo" --exclude=./target --exclude=./.git --exclude=./.worktrees -cf - . | tar -C "$fake" -xf -
true_elf=$(type -P true)  # 셸 내장이 아니라 파일
mkelf() { { cat "$true_elf"; printf '\n%s\n' "$2"; } >"$1" && chmod 0755 "$1"; }

# cargo 대역: stage.sh의 rust=( ) 표에 적힌 산출물을 ELF로 만든다. STUB_TAG가 바뀌면 내용도 바뀐다(올리기 시험)
mapfile -t bins < <(sed -n '/^rust=(/,/^)/p' "$fake/tools/image/stage.sh" | awk '$1 !~ /^(#|rust=|\))/ { print $1 }')
mkdir -p "$work/bin"
# 바뀐 곳(2026-12-11): 외부 크레이트 고지(licenses.py collect)가 부르는 metadata는 $work/metadata.json(FAKE_METADATA로
# 바꾼다)을 내고, fetch는 받은 표시($work/fetched)만 남긴다. 둘 다 작업 공간에서 불려야 한다(rustup이 rust-toolchain.toml을
# 그 폴더에서 찾는다). install(cargo-about 깔기)은 부른 폴더·CARGO_TARGET_DIR·인자를 install.log에 남기고 --root 아래에
# cargo-about 대역을 둔다. FAKE_INSTALL_FAIL이 있으면 실패한다
cat >"$work/bin/cargo" <<EOF
#!/bin/bash
set -e
case \${1:-} in
metadata | fetch)
	[[ \$PWD == "$fake" ]] || { echo "cargo 대역: 작업 공간 밖(\$PWD)에서 불렸다" >&2; exit 4; } ;;&
metadata) cat "\${FAKE_METADATA:-$work/metadata.json}"; exit ;;
fetch) touch "$work/fetched"; exit ;;
install)
	echo "cwd=\$PWD target=\${CARGO_TARGET_DIR-없음} \$*" >>"$work/install.log"
	[[ -z \${FAKE_INSTALL_FAIL:-} ]] || { echo "error: failed to compile cargo-about" >&2; exit 101; }
	root=" \$* "
	root=\${root##* --root }
	root=\${root%% *}
	install -D -m 0755 "$work/bin/cargo-about" "\$root/bin/cargo-about"
	exit ;;
esac
mkdir -p "\$CARGO_TARGET_DIR/release"
for n in ${bins[*]}; do
	{ cat "$true_elf"; printf '\n%s %s\n' "\$n" "\${STUB_TAG:-1}"; } >"\$CARGO_TARGET_DIR/release/\$n"
	chmod 0755 "\$CARGO_TARGET_DIR/release/\$n"
done
EOF
chmod +x "$work/bin/cargo"
# 다른 컨테이너에서 빌드하는 것의 대역: 산출물 경로를 마지막 줄에 내고, 옆에 의존성(.shlibs)을 둔다
cat >"$fake/face/engine/build.sh" <<EOF
#!/bin/bash
set -e
mkdir -p "$work/engine"
{ cat "$true_elf"; printf '\nengine %s\n' "\${STUB_TAG:-1}"; } >"$work/engine/buntos-face-engine"
echo 'libc6 (>= 2.40), libcamera0.7 (>= 0.7.0), libopencv-core410 (>= 4.10.0+dfsg)' >"$work/engine/buntos-face-engine.shlibs"
echo "$work/engine/buntos-face-engine"
EOF
cat >"$fake/face/engine/models.sh" <<EOF
#!/bin/bash
set -e
mkdir -p "$work/models"
for f in face_detection_yunet_2023mar.onnx face_recognition_sface_2021dec.onnx LICENSE-yunet LICENSE-sface; do echo "\$f" >"$work/models/\$f"; done
echo "$work/models"
EOF
cat >"$fake/ime/build.sh" <<EOF
#!/bin/bash
set -e
mkdir -p "$work/ime"
{ cat "$true_elf"; printf '\nime %s\n' "\${STUB_TAG:-1}"; } >"$work/ime/libbuntosk.so"
echo 'libc6 (>= 2.38), libfcitx5core7 (>= 5.1.12), libwayland-client0 (>= 1.22.0)' >"$work/ime/libbuntosk.so.shlibs"
echo "$work/ime/libbuntosk.so"
EOF
cat >"$fake/image/foot/build.sh" <<EOF
#!/bin/bash
set -e
mkdir -p "$work/foot"
{ cat "$true_elf"; printf '\nbuntos foot %s\n' "\${STUB_TAG:-1}"; } >"$work/foot/foot"
echo 'libc6 (>= 2.38), libfcft4t64 (>= 3.0.0)' >"$work/foot/foot.shlibs"
echo "$work/foot/foot"
EOF
cat >"$fake/tools/wallpapers/generate.py" <<'EOF'
import os, sys
os.makedirs(sys.argv[1], exist_ok=True)
for n in ('buntos-light.png', 'buntos-dark.png'):
    open(os.path.join(sys.argv[1], n), 'w').write(n)
EOF
cat >"$fake/tools/sounds/generate.py" <<'EOF'
import os, sys
os.makedirs(os.path.join(sys.argv[1], 'stereo'), exist_ok=True)
open(os.path.join(sys.argv[1], 'index.theme'), 'w').write('[Sound Theme]\n')
open(os.path.join(sys.argv[1], 'stereo', 'bell.wav'), 'w').write('RIFF')
EOF
chmod +x "$fake/face/engine/build.sh" "$fake/face/engine/models.sh" "$fake/ime/build.sh" "$fake/image/foot/build.sh"
g() { git -C "$fake" -c user.name=t -c user.email=t@t "$@"; }
g init -q
g add -A
g commit -q -m one
base=$(sed -n '/^\[workspace\.package\]/,/^\[/ s/^version = "\(.*\)"/\1/p' "$fake/Cargo.toml")
sha() { g rev-parse --short=12 HEAD; }

# cargo metadata 대역(바뀐 곳, 2026-12-11): 산출물마다 크레이트 하나. bunt-lock·buntd-setup은 bunt-greeter 크레이트의 bin이고
# (한 크레이트의 산출물 여럿), PAM 모듈은 cdylib이다(이름의 -는 산출물에서 _). 산출물을 남기지 않는 lib 대상도 섞는다
python3 - "$work/metadata.json" "$work/crates" "${bins[@]}" <<'PY'
import json, sys
out, root, bins = sys.argv[1], sys.argv[2], sys.argv[3:]
pkgs = {}
for b in bins:
    if b in ("bunt-lock", "buntd-setup"):
        crate, target = "bunt-greeter", {"name": b, "kind": ["bin"]}
    elif b.endswith(".so"):
        crate, target = "pam-buntos-face", {"name": "pam-buntos-face", "kind": ["cdylib"]}
    else:
        crate, target = b, {"name": b, "kind": ["bin"]}
    pkgs.setdefault(crate, []).append(target)
meta = {"packages": [{"name": c, "manifest_path": f"{root}/{c}/Cargo.toml",
                      "targets": t + [{"name": c.replace("-", "_"), "kind": ["lib"]}]} for c, t in sorted(pkgs.items())]}
json.dump(meta, open(out, "w"))
PY
# cargo-about 대역: 판을 알리고(FAKE_ABOUT_VERSION으로 바꾼다), generate는 고정한 선택이 다 있어야 하고 cargo fetch가 먼저
# 돌았어야 한다(--frozen은 크레이트를 받지 않는다). 크레이트마다 모두가 쓰는 shared·shared-b(한 MIT 원문)와 그 크레이트만
# 쓰는 dep-<크레이트>(Apache-2.0)를 낸다. ABOUT_FAIL이 있으면 라이선스를 정하지 못한 것처럼 실패한다. 부른 -m은 about.log에
about_version=$(sed -n 's/^about_version=//p' "$fake/tools/image/stage.sh")
cat >"$work/bin/cargo-about" <<EOF
#!/bin/bash
set -e
if [[ \$1 == --version ]]; then echo "cargo-about \${FAKE_ABOUT_VERSION:-$about_version}"; exit; fi
args=" \$* "
for want in " generate " " --format json " " --frozen " " --fail " " -c $fake/tools/package/about.toml "; do
	[[ \$args == *"\$want"* ]] || { echo "cargo-about 대역: '\$want'이 없다" >&2; exit 2; }
done
[[ -e $work/fetched ]] || { echo "cargo-about 대역: 크레이트를 받지 않았다(cargo fetch)" >&2; exit 3; }
[[ \$PWD == "$fake" ]] || { echo "cargo-about 대역: 작업 공간 밖(\$PWD)에서 불렸다" >&2; exit 4; }
[[ -z \${ABOUT_FAIL:-} ]] || { echo "error: failed to satisfy license requirements" >&2; exit 1; }
m=\${args##* -m }
m=\${m%% *}
echo "\$m" >>"$work/about.log"
c=\$(basename "\$(dirname "\$m")")
shared='{"name": "MIT License", "id": "MIT", "text": "MIT shared text", "source_path": null, "used_by": [{"crate": {"name": "shared", "version": "1.0.0"}, "path": null}, {"crate": {"name": "shared-b", "version": "2.0.0"}, "path": null}]}'
own='{"name": "Apache License 2.0", "id": "Apache-2.0", "text": "Apache text of '\$c'", "source_path": null, "used_by": [{"crate": {"name": "dep-'\$c'", "version": "0.1.0"}, "path": null}]}'
echo '{"overview": [], "crates": [], "licenses": ['"\$shared"', '"\$own"']}'
EOF
chmod +x "$work/bin/cargo-about"

# stage [<트리> <의존성 트리>]: 대역 빌드로 진짜 stage.sh를 돌린다. 고지는 PATH의 cargo(대역)와 cargo-about 대역으로
# 뽑는다(바뀐 곳, 2026-12-11). 저장소 사본 밖($work)에서 부른다. ABOUT_BIN=''이면 BUNTOS_CARGO_ABOUT을 비워 stage.sh가
# 빌드 폴더에 깐 것을 쓰게 한다
stage() {
	local st=${1:-$work/stage} sh=${2:-$work/shlibs}
	rm -f "$work/fetched" "$work/about.log"
	(cd "$work" && PATH=$work/bin:$PATH BUNTOS_CARGO_ABOUT=${ABOUT_BIN-$work/bin/cargo-about} \
		BUNTOS_BUILD_DIR=$work/build CARGO_TARGET_DIR=$work/target BUNTOS_CARGO=$work/bin/cargo BUNTOS_COMMIT=test \
		BUNTOS_SHLIBDEPS_EXEC='' "$fake/tools/image/stage.sh" "$st" "$sh") >"$work/stage.out" 2>&1 ||
		{ cat "$work/stage.out"; return 1; }
}
pkgbuild() { "$fake/tools/package/build.sh" --stage "$work/stage" --shlibs "$work/shlibs" --arch "$arch" --board "$fake/bsp/lenovo-tb375fc" "$@"; }
# 꾸러미 안의 파일 경로(폴더 빼고)
deb_files() { dpkg-deb --fsys-tarfile "$1" | tar -t | sed -n 's|^\./|/|; /[^/]$/p' | sort; }
field() { dpkg-deb -f "$1" "$2"; }

echo "== 만들기"
check "stage.sh가 대역 빌드로 끝난다" 'stage'
check "의존성을 이 컴퓨터의 dpkg-shlibdeps로 쟀다(cargo 산출물마다 libc6)" \
	'[[ $(find "$work/shlibs" -name "*.shlibs" | wc -l) == $((${#bins[@]} + 3)) ]] && grep -q "^libc6 (>= " "$work/shlibs/usr/bin/bunt-comp.shlibs"'
check "외부 크레이트 고지 재료가 ELF마다 있고, foot·얼굴 엔진·입력기 부품(C·C++)은 빈 목록이다" \
	'[[ $(find "$work/shlibs" -name "*.licenses.json" | wc -l) == $((${#bins[@]} + 3)) ]] &&
	 [[ $(cat "$work/shlibs/usr/bin/foot.licenses.json") == "{\"licenses\": []}" &&
	    $(cat "$work/shlibs/usr/libexec/buntos/buntos-face-engine.licenses.json") == "{\"licenses\": []}" &&
	    $(cat "$work/shlibs/usr/lib/$(uname -m)-linux-gnu/fcitx5/libbuntosk.so.licenses.json") == "{\"licenses\": []}" ]]'
check "cargo-about은 cargo fetch 뒤에 크레이트마다 한 번(산출물이 셋인 bunt-greeter도 한 번)" \
	'[[ $(wc -l <"$work/about.log") == $((${#bins[@]} - 2)) && -z $(sort "$work/about.log" | uniq -d) ]]'
check "한 크레이트의 산출물은 같은 재료, cdylib은 lib<이름>.so로 맞춘다" \
	'cmp -s "$work/shlibs/usr/bin/bunt-lock.licenses.json" "$work/shlibs/usr/bin/bunt-greeter.licenses.json" &&
	 grep -q "dep-bunt-greeter 0.1.0" "$work/shlibs/usr/libexec/buntos/buntd-setup.licenses.json" &&
	 grep -q "dep-pam-buntos-face 0.1.0" "$work/shlibs/usr/lib/$(uname -m)-linux-gnu/security/pam_buntos_face.so.licenses.json"'
pkgbuild --out "$work/out1" --image-only "$work/io1" >"$work/build.out" 2>&1 || { cat "$work/build.out"; exit 1; }
ver=$base+r1.g$(sha)
names=(buntos-agent buntos-desktop buntos-face buntos-foot buntos-tb375fc-board)
# 꾸러미의 control·copyright가 있는 폴더
meta() { if [[ $1 == *-board ]]; then echo "$fake/bsp/lenovo-tb375fc/package"; else echo "$fake/tools/package/$1"; fi; }
check "꾸러미 다섯이 <이름>_<판>_<아키텍처>.deb로 나온다(판 $ver)" \
	'[[ $(cd "$work/out1" && ls) == "$(for n in "${names[@]}"; do echo "${n}_${ver}_$arch.deb"; done)" ]]'
check "만든 꾸러미 경로를 한 줄씩 낸다" '[[ $(grep -c "\.deb$" "$work/build.out") == 5 ]]'
deb() { echo "$work/out1/${1}_${ver}_$arch.deb"; }
# out1에 든 foot(아래에서 새 판을 모으면 stage의 것은 바뀐다)
cp "$work/stage/usr/bin/foot" "$work/foot.v1"

# 모은 파일과 보드 파일 = 꾸러미 다섯(build.sh가 얹는 문서 copyright·THIRD-PARTY-LICENSES 빼고) + 이미지에만 덮는 것, 겹침 없이.
# 바뀐 곳(2026-12-11): 외부 크레이트 고지도 문서로 뺀다
for d in "$work/stage" "$fake/bsp/lenovo-tb375fc/mkosi.extra"; do
	(cd "$d" && find . \( -type f -o -type l \) -printf '/%P\n')
done | sort >"$work/staged"
for n in "${names[@]}"; do
	deb_files "$(deb "$n")" | grep -vxE "/usr/share/doc/$n/(copyright|THIRD-PARTY-LICENSES)" >"$work/files.$n"
done
(cd "$work/io1" && find . -type f -printf '/%P\n' | sort) >"$work/files.image-only"
check "모은 파일이 꾸러미와 이미지 트리에 빠짐없이 한 번씩 든다" \
	'cmp -s "$work/staged" <(sort "$work"/files.*) && [[ -z $(sort "$work"/files.* | uniq -d) ]]'
check "이미지에만 덮는 것은 Debian 설정 파일과 같은 경로인 넷이다" \
	'[[ $(cat "$work/files.image-only") == $(printf "%s\n" /etc/greetd/config.toml /etc/pam.d/sudo /etc/pam.d/sudo-i /etc/xdg/foot/foot.ini) ]]'
check "자리 맞추기: bunt-comp는 desktop, bunt는 agent, 얼굴 엔진은 face, foot은 foot" \
	'grep -qx /usr/bin/bunt-comp "$work/files.buntos-desktop" && grep -qx /usr/bin/bunt "$work/files.buntos-agent" &&
	 grep -qx /usr/libexec/buntos/buntos-face-engine "$work/files.buntos-face" && [[ $(cat "$work/files.buntos-foot") == /usr/bin/foot ]]'
# 이미지의 덮을 트리(mkosi.extra)는 꾸러미를 깐 뒤에 복사된다. 꾸러미에 없는 파일은 이미 깐 기기에 새 판이 가지 않고, 꾸러미와
# 다른 파일은 dpkg가 모르는 사이에 꾸러미 파일을 덮는다. 새로 넣은 파일을 잊으면 여기서 걸린다
extra_in_packages() {
	local d rel n unpacked=$work/unpacked
	rm -rf "$unpacked" && mkdir "$unpacked"
	for n in "${names[@]}"; do dpkg-deb -x "$(deb "$n")" "$unpacked"; done
	cp -a "$work/io1/." "$unpacked/"
	for d in "$repo/image/mkosi.extra" "$repo"/bsp/*/mkosi.extra; do
		while read -r rel; do
			cmp -s "$d/$rel" "$unpacked/$rel" || { echo "$d/$rel 이 꾸러미에 없거나 다르다"; return 1; }
			[[ $(stat -c %a "$d/$rel") == "$(stat -c %a "$unpacked/$rel")" ]] || { echo "$d/$rel 의 권한이 꾸러미와 다르다"; return 1; }
		done < <(cd "$d" && find . \( -type f -o -type l \) -printf '%P\n')
	done
}
check "이미지와 보드의 mkosi.extra 파일은 모두 같은 내용과 권한으로 꾸러미에 있다" 'extra_in_packages'

check "control: 이름, 판, 아키텍처, 지은이, Source와 꾸러미별 값" \
	'for n in "${names[@]}"; do d=$(deb "$n");
	   [[ $(field "$d" Package) == "$n" && $(field "$d" Version) == "$ver" && $(field "$d" Architecture) == "$arch" &&
	      $(field "$d" Source) == buntos && -n $(field "$d" Maintainer) && -n $(field "$d" Section) &&
	      -n $(field "$d" Description) && $(field "$d" Installed-Size) =~ ^[0-9]+$ ]] || return 1; done'
check "desktop은 나머지 셋에 같은 판으로 기댄다(@VERSION@이 남지 않는다)" \
	'dep=$(field "$(deb buntos-desktop)" Depends);
	 [[ $dep == *"buntos-agent (= $ver)"* && $dep == *"buntos-face (= $ver)"* && $dep == *"buntos-foot (= $ver)"* && $dep != *@* ]]'
check "desktop은 fcitx5의 후보 부품과 그 라이브러리를 담는다" \
	'grep -qx "/usr/lib/$(uname -m)-linux-gnu/fcitx5/libbuntosk.so" "$work/files.buntos-desktop" &&
	 grep -qx /usr/share/fcitx5/addon/buntosk.conf "$work/files.buntos-desktop" &&
	 [[ $(field "$(deb buntos-desktop)" Depends) == *"libfcitx5core7 (>= 5.1.12)"* ]]'
# 기기의 apt는 Recommends도 깐다. fcitx5-pinyin의 fcitx5-pinyin-gui는 Qt WebEngine을 끌어오므로 그 자리를 채워 둔다
# (image/mkosi.conf.d/25-input-method.conf)
check "desktop은 이미지의 입력기 셋에 기대고, 병음의 사전 관리 창은 끌어오지 않는다" \
	'dep=$(field "$(deb buntos-desktop)" Depends);
	 for n in fcitx5 fcitx5-hangul fcitx5-pinyin; do
	   grep -qx "[[:space:]]*$n" "$repo/image/mkosi.conf.d/25-input-method.conf" && [[ ", $dep," == *", $n,"* ]] || return 1; done;
	 [[ $(field "$(deb buntos-desktop)" Provides) == fcitx5-pinyin-gui ]]'
# libc6 조건은 바이너리마다 다를 수 있다. 합치면 이름마다 가장 높은 판 하나다
libc_true=$(head -n 1 "$work/shlibs/usr/bin/bunt-comp.shlibs" | grep -o 'libc6 (>= [^)]*)' | sed 's/libc6 (>= \(.*\))/\1/')
maxv() { if dpkg --compare-versions "$1" gt "$2"; then echo "$1"; else echo "$2"; fi; }
check "face: 엔진이 잰 의존성을 합치고 libc6은 높은 판 하나(PAM 모듈·서비스의 ${libc_true}와 가운데 엔진의 2.40)" \
	'dep=$(field "$(deb buntos-face)" Depends);
	 [[ $dep == *"libcamera0.7 (>= 0.7.0)"* && $dep == *"libopencv-core410 (>= 4.10.0+dfsg)"* &&
	    $(grep -o "libc6 " <<<"$dep" | wc -l) == 1 && $dep == *"libc6 (>= $(maxv "$libc_true" 2.40))"* ]]'
check "foot: Debian foot과 고친 foot이 쓰는 라이브러리에 기댄다" \
	'dep=$(field "$(deb buntos-foot)" Depends);
	 [[ $dep == *"foot,"* || $dep == foot* ]] && [[ $dep == *"libfcft4t64 (>= 3.0.0)"* && $dep == *"libc6 (>= $(maxv "$libc_true" 2.38))"* ]]'
check "agent의 Depends는 라이브러리뿐이고 같은 이름이 두 번 나오지 않는다" \
	'dep=$(field "$(deb buntos-agent)" Depends); [[ -z $(tr "," "\n" <<<"$dep" | sed "s/^ *//; s/ .*//" | sort | uniq -d) ]]'
check "소유자는 root, 실행 파일 0755, 나머지(PAM 모듈 포함) 0644" \
	'for n in "${names[@]}"; do dpkg-deb -c "$(deb "$n")"; done >"$work/list" &&
	 ! awk "\$2 != \"root/root\"" "$work/list" | grep -q . &&
	 grep -q "^-rwxr-xr-x .* ./usr/bin/bunt-comp$" "$work/list" && grep -q "^-rw-r--r-- .*/security/pam_buntos_face.so$" "$work/list" &&
	 grep -q "^-rw-r--r-- .*/fcitx5/libbuntosk.so$" "$work/list" &&
	 grep -q "^-rw-r--r-- .* ./usr/share/applications/org.buntos.Settings.desktop$" "$work/list" &&
	 ! grep -E "^-" "$work/list" | grep -vqE "^-(rwxr-xr-x|rw-r--r--) "'
ctrl() { rm -rf "$work/ctrl" && dpkg-deb -e "$(deb "$1")" "$work/ctrl"; }
check "conffiles는 그 꾸러미의 /etc 파일 그대로" \
	'for n in "${names[@]}"; do ctrl "$n"; want=$(grep "^/etc/" "$work/files.$n" || true);
	   have=$(cat "$work/ctrl/conffiles" 2>/dev/null || true); [[ $want == "$have" ]] || return 1; done'
check "desktop의 /etc/buntos/greeter.toml과 face의 /etc/pam.d/buntos-face가 설정 파일이다" \
	'ctrl buntos-desktop && grep -qx /etc/buntos/greeter.toml "$work/ctrl/conffiles" &&
	 ctrl buntos-face && grep -qx /etc/pam.d/buntos-face "$work/ctrl/conffiles"'
check "md5sums가 파일마다 한 줄이고 맞다" \
	'for n in "${names[@]}"; do ctrl "$n"; rm -rf "$work/x"; mkdir "$work/x"; dpkg-deb -x "$(deb "$n")" "$work/x";
	   docs=$(find "$work/x/usr/share/doc/$n" -type f | wc -l);
	   [[ $(wc -l <"$work/ctrl/md5sums") == $(($(wc -l <"$work/files.$n") + docs)) ]] && (cd "$work/x" && md5sum --quiet -c "$work/ctrl/md5sums") || return 1; done'
scripts_of() { ctrl "$1" && (cd "$work/ctrl" && find . -type f -perm 0755 -printf '%P\n' | sort | paste -sd' '); }
check "꾸러미 스크립트: 켤 유닛이나 넘겨받을 설정이 있는 agent·desktop·보드는 셋 다, foot은 preinst·postrm, face는 postinst·postrm" \
	'for n in buntos-agent buntos-desktop buntos-tb375fc-board; do [[ $(scripts_of "$n") == "postinst postrm preinst" ]] || return 1; done &&
	 [[ $(scripts_of buntos-foot) == "postrm preinst" && $(scripts_of buntos-face) == "postinst postrm" ]]'
check "꾸러미 스크립트에 채우지 않은 자리(@…@)가 없다" \
	'for n in "${names[@]}"; do ctrl "$n"; ! grep -nE "@[A-Za-z]+@" "$work"/ctrl/{pre,post}{inst,rm} 2>/dev/null || return 1; done'
check "보드 꾸러미: 커널과 같은 보드 이름이고 desktop에 같은 판으로 기댄다" \
	'[[ $(field "$(deb buntos-tb375fc-board)" Depends) == "buntos-desktop (= $ver)" ]] &&
	 [[ -e $fake/kernel/tb375fc/package.sh ]] && grep -q "buntos-tb375fc-kernel" "$fake/kernel/tb375fc/package.sh"'
check "copyright가 /usr/share/doc/<꾸러미>/에 있다" \
	'for n in "${names[@]}"; do deb_files "$(deb "$n")" | grep -qx "/usr/share/doc/$n/copyright" || return 1; done'
# copyright의 Files: 글롭(* 빼고)마다 그 꾸러미에 맞는 파일이 있어야 한다(모델 이름이 바뀌면 라이선스 줄이 헛돈다)
copyright_globs_hit() {
	local n g f hit
	for n in "${names[@]}"; do
		while read -r g; do
			hit=''
			while read -r f; do
				# shellcheck disable=SC2053 # 오른쪽은 글롭이다
				[[ ${f#/} == $g ]] && hit=1
			done <"$work/files.$n"
			[[ -n $hit ]] || { echo "$n: $g"; return 1; }
		done < <(sed -n 's/^Files: //p' "$(meta "$n")/copyright" | tr ' ' '\n' | grep -vx '\*')
	done
}
check "copyright의 Files: 글롭마다 꾸러미에 맞는 파일이 있다" 'copyright_globs_hit'
# 외부 크레이트 고지(바뀐 곳, 2026-12-11)
notice() { dpkg-deb --fsys-tarfile "$(deb "$1")" | tar -xO "./usr/share/doc/$1/THIRD-PARTY-LICENSES"; }
check "Rust 프로그램이 든 꾸러미 셋에 THIRD-PARTY-LICENSES(0644)가 있고 foot과 보드에는 없다" \
	'for n in buntos-desktop buntos-agent buntos-face; do grep -q "^-rw-r--r-- .* ./usr/share/doc/$n/THIRD-PARTY-LICENSES$" "$work/list" || return 1; done &&
	 ! grep -qE "/usr/share/doc/buntos-(foot|tb375fc-board)/THIRD-PARTY-LICENSES" "$work/list"'
check "같은 원문은 꾸러미에 한 번, 그 크레이트들은 모두(desktop: 크레이트 다섯과 shared·shared-b)" \
	'notice buntos-desktop >"$work/n.desktop" &&
	 [[ $(grep -c "^MIT shared text$" "$work/n.desktop") == 1 && $(grep -o "shared 1\.0\.0" "$work/n.desktop" | wc -l) == 1 &&
	    $(grep -o "shared-b 2\.0\.0" "$work/n.desktop" | wc -l) == 1 &&
	    $(grep -c "^Apache text of bunt-greeter$" "$work/n.desktop") == 1 ]] &&
	 for c in bunt-comp bunt-shell bunt-settings bunt-packages bunt-greeter; do grep -q "dep-$c 0\.1\.0" "$work/n.desktop" || return 1; done &&
	 [[ $(grep -c "^Apache text of " "$work/n.desktop") == 5 ]]'
check "agent·face의 고지는 그 꾸러미 프로그램의 크레이트만" \
	'notice buntos-agent >"$work/n.agent" && notice buntos-face >"$work/n.face" &&
	 [[ $(grep -o "dep-[a-z-]* " "$work/n.agent" | LC_ALL=C sort | tr -d "\n") == "dep-bunt dep-bunt-access-helper dep-buntd-agent " ]] &&
	 [[ $(grep -o "dep-[a-z-]* " "$work/n.face" | LC_ALL=C sort | tr -d "\n") == "dep-buntos-faced dep-pam-buntos-face " ]]'
check "copyright가 고지를 가리킨다(Rust 프로그램이 든 꾸러미)" \
	'for n in buntos-desktop buntos-agent buntos-face; do grep -q "THIRD-PARTY-LICENSES next to this file" "$fake/tools/package/$n/copyright" || return 1; done'

echo "== 같은 입력이면 같은 .deb"
pkgbuild --out "$work/out2" --image-only "$work/io2" >/dev/null 2>&1
check "다시 만들면 바이트까지 같다" 'for n in "${names[@]}"; do cmp -s "$(deb "$n")" "$work/out2/${n}_${ver}_$arch.deb" || return 1; done'
find "$work/stage" -exec touch -h -d '2030-01-02 03:04:05' {} +
find "$work/stage" -type f -exec chmod g+w {} +
(umask 0007 && pkgbuild --out "$work/out3" --image-only "$work/io3" >/dev/null 2>&1)
check "모은 파일의 시각·권한과 umask가 달라도 같다" \
	'for n in "${names[@]}"; do cmp -s "$(deb "$n")" "$work/out3/${n}_${ver}_$arch.deb" || return 1; done'
check "파일 시각은 HEAD의 커밋 시각이다" \
	'[[ $(dpkg-deb --fsys-tarfile "$(deb buntos-agent)" | TZ=UTC tar -tv --full-time ./usr/bin/bunt | awk "{ print \$4, \$5 }") == "$(date -u -d "@$(g log -1 --format=%ct)" "+%F %T")" ]]'

echo "== 판"
verof() { (cd "$work" && "$@" --out "$work/v" --image-only "$work/vio" | sed -n '1s|.*/[^_]*_\([^_]*\)_.*|\1|p'); }
echo change >>"$fake/README.md"
check "바뀐 파일이 있으면 +dirty" '[[ $(verof pkgbuild) == "$base+r1.g$(sha)+dirty" ]]'
g commit -q -am two
check "커밋 수가 늘면 판도 는다(r2), apt가 새 판으로 본다" \
	'v2=$(verof pkgbuild); [[ $v2 == "$base+r2.g$(sha)" ]] && dpkg --compare-versions "$v2" gt "$ver"'
git clone -q --depth 1 "file://$fake" "$work/shallow"
check "얕은 클론은 r0에 +shallow" \
	'[[ $(verof "$work/shallow/tools/package/build.sh" --stage "$work/stage" --shlibs "$work/shlibs" --arch "$arch") == "$base+r0.g$(sha)+shallow" ]]'
check "BUNTOS_PACKAGE_VERSION을 그대로 쓴다" '[[ $(BUNTOS_PACKAGE_VERSION=1.2.3+x verof pkgbuild) == 1.2.3+x ]]'
check "--out을 먼저 비워 지난 판의 .deb가 남지 않는다(mkosi가 한 꾸러미의 두 판을 보지 않게)" \
	'[[ $(ls "$work/v" | wc -l) == 5 && -z $(ls "$work/v" | grep -v "_1.2.3+x_") ]]'
check "Debian 판 꼴이 아닌 판(빈칸, 에포크, 개정)은 막는다" \
	'for v in "1.0 x" 1:2.0 1.0-1 x1.0; do BUNTOS_PACKAGE_VERSION=$v fails "Debian 판 꼴이 아니다" pkgbuild --out "$work/v" || return 1; done'
mkdir -p "$work/nogit/tools"
cp -a "$fake/tools/package" "$work/nogit/tools/"
cp "$fake/Cargo.toml" "$work/nogit/"
check "git 정보가 없으면 판을 달라고 멈춘다" \
	'fails "BUNTOS_PACKAGE_VERSION" "$work/nogit/tools/package/build.sh" --stage "$work/stage" --shlibs "$work/shlibs" --out "$work/v" --arch "$arch"'
check "SOURCE_DATE_EPOCH가 수가 아니면 막는다" \
	'SOURCE_DATE_EPOCH=yesterday fails "수가 아니다" pkgbuild --out "$work/v" --image-only "$work/vio"'

echo "== 막기"
cp -a "$work/stage" "$work/stage.bak"
cp -a "$fake/tools/package/files.list" "$work/filelist.bak"
restore() {
	rm -rf "$work/stage" && cp -a "$work/stage.bak" "$work/stage"
	cp "$work/filelist.bak" "$fake/tools/package/files.list"
	rm -rf "$work/shlibs.x"
}
mkdir -p "$work/stage/opt"
echo x >"$work/stage/opt/stray"
check "어느 줄에도 맞지 않는 파일" 'fails "어느 줄에도 맞지 않는다" pkgbuild --out "$work/v" --image-only "$work/vio"'
restore
echo "buntos-agent /usr/bin/bunt-comp" >>"$fake/tools/package/files.list"
check "두 줄에 맞는 파일" 'fails "여러 줄에 맞는다" pkgbuild --out "$work/v" --image-only "$work/vio"'
restore
echo "buntos-agent /usr/bin/bunt-gone" >>"$fake/tools/package/files.list"
check "맞는 파일이 없는 줄(낡은 줄)" 'fails "맞는 파일이 없다" pkgbuild --out "$work/v" --image-only "$work/vio"'
restore
rm "$work/stage/usr/bin/bunt"
check "stage.sh가 빠뜨린 파일도 낡은 줄로 잡힌다" 'fails "/usr/bin/bunt'"'"'에 맞는 파일이 없다" pkgbuild --out "$work/v" --image-only "$work/vio"'
restore
echo "buntos-nothere /opt/x" >>"$fake/tools/package/files.list"
check "control이 없는 꾸러미 이름" 'fails "control" pkgbuild --out "$work/v" --image-only "$work/vio"'
restore
echo "Buntos-x /opt/x" >>"$fake/tools/package/files.list"
check "꾸러미 이름 꼴" 'fails "꾸러미 이름이 이상하다" pkgbuild --out "$work/v" --image-only "$work/vio"'
restore
echo "buntos-agent opt/x" >>"$fake/tools/package/files.list"
check "절대 경로가 아닌 줄" 'fails "꼴이 아니다" pkgbuild --out "$work/v" --image-only "$work/vio"'
restore
cp -a "$work/shlibs" "$work/shlibs.x"
rm "$work/shlibs.x/usr/bin/foot.shlibs"
check "의존성(.shlibs)이 없는 ELF" \
	'fails "/usr/bin/foot의 의존성" "$fake/tools/package/build.sh" --stage "$work/stage" --shlibs "$work/shlibs.x" --arch "$arch" --out "$work/v" --image-only "$work/vio"'
restore
# 바뀐 곳(2026-12-11): 외부 크레이트 고지 재료
cp -a "$work/shlibs" "$work/shlibs.x"
rm "$work/shlibs.x/usr/bin/foot.licenses.json"
check "고지 재료(.licenses.json)가 없는 ELF(외부 크레이트가 없는 foot도)" \
	'fails "/usr/bin/foot의 라이선스 고지 재료" "$fake/tools/package/build.sh" --stage "$work/stage" --shlibs "$work/shlibs.x" --arch "$arch" --out "$work/v" --image-only "$work/vio"'
restore
cp -a "$work/shlibs" "$work/shlibs.x"
echo '{"licenses": [{"id": "MIT", "name": "MIT License", "text": "x", "crates": []}]}' >"$work/shlibs.x/usr/bin/bunt.licenses.json"
check "고지 재료의 꼴이 다르면(크레이트 없는 원문) 멈춘다" \
	'fails "bunt.licenses.json를 읽지 못했다" "$fake/tools/package/build.sh" --stage "$work/stage" --shlibs "$work/shlibs.x" --arch "$arch" --out "$work/v" --image-only "$work/vio"'
restore
check "cargo-about이 라이선스를 정하지 못하면(accepted 밖) stage.sh가 멈춘다" \
	'! ABOUT_FAIL=1 stage "$work/stage.f" "$work/shlibs.f" >/dev/null && grep -q "failed to satisfy license requirements" "$work/stage.out"'
check "고정한 판이 아닌 cargo-about은 쓰지 않는다" \
	'! FAKE_ABOUT_VERSION=0.0.1 stage "$work/stage.f" "$work/shlibs.f" >/dev/null && grep -q "cargo-about $about_version이 아니다" "$work/stage.out"'
# cargo-about을 주지 않으면 stage.sh가 빌드 폴더에 고정한 판을 한 번 깐다. 깔기가 실패하면 고지 재료 없이 멈추고, 다음에
# 다시 깔며, 깔린 뒤에는 다시 깔지 않는다
installed=$work/build/tools/cargo-about-$about_version
check "cargo-about 깔기가 실패하면 stage.sh가 멈춘다" \
	'! ABOUT_BIN="" FAKE_INSTALL_FAIL=1 stage "$work/stage.f" "$work/shlibs.f" >/dev/null && grep -q "failed to compile cargo-about" "$work/stage.out" &&
	 [[ ! -e $installed/bin/cargo-about && -z $(find "$work/shlibs.f" -name "*.licenses.json") ]]'
check "cargo-about이 없으면 고정한 판을 작업 공간에서, 공유 cargo 대상 폴더 없이 빌드 폴더에 깐다" \
	'ABOUT_BIN="" stage "$work/stage.f" "$work/shlibs.f" && [[ $(wc -l <"$work/install.log") == 2 ]] &&
	 [[ $(tail -n 1 "$work/install.log") == "cwd=$fake target=없음 install --locked --features cli --version $about_version --root $installed cargo-about" ]] &&
	 cmp -s "$work/shlibs.f/usr/bin/bunt.licenses.json" "$work/shlibs/usr/bin/bunt.licenses.json"'
check "깔린 cargo-about은 다시 깔지 않는다" \
	'ABOUT_BIN="" stage "$work/stage.f" "$work/shlibs.f" && [[ $(wc -l <"$work/install.log") == 2 ]]'
lic() { (cd "$work" && python3 -I "$fake/tools/package/licenses.py" collect --repo "$fake" --cargo "$work/bin/cargo" \
	--cargo-about "$work/bin/cargo-about" --config "$fake/tools/package/about.toml" --out "$work/lx" "$@"); }
check "어느 크레이트도 만들지 않는 산출물은 멈춘다" 'fails "하나로 정하지 못했다" lic bunt-nothere /usr/bin/bunt-nothere'
python3 -c 'import json, sys; m = json.load(open(sys.argv[1])); m["packages"].append({"name": "twin", "manifest_path": "/x/twin/Cargo.toml", "targets": [{"name": "bunt", "kind": ["bin"]}]}); json.dump(m, open(sys.argv[2], "w"))' \
	"$work/metadata.json" "$work/metadata.twin.json"
check "두 크레이트가 같은 이름의 산출물을 만들면 멈춘다" 'FAKE_METADATA=$work/metadata.twin.json fails "하나로 정하지 못했다" lic bunt /usr/bin/bunt'
check "이미지 안 경로가 절대 경로가 아니거나 ..가 들면 멈춘다" \
	'fails "경로가 이상하다" lic bunt usr/bin/bunt && fails "경로가 이상하다" lic bunt /usr/../bunt'
# 보드 꾸러미와 꾸러미 스크립트의 공통 토막
cp -a "$fake/bsp/lenovo-tb375fc" "$work/board"
bad_board() { fails "$1" "$fake/tools/package/build.sh" --stage "$work/stage" --shlibs "$work/shlibs" --arch "$arch" \
	--out "$work/v" --image-only "$work/vio" --board "$work/board"; }
mkdir -p "$work/board/mkosi.extra/usr/bin" && echo x >"$work/board/mkosi.extra/usr/bin/bunt"
check "보드 파일이 공통 꾸러미의 파일과 겹치면 멈춘다" 'bad_board "보드 꾸러미와 공통 꾸러미에 함께"'
rm -r "$work/board/mkosi.extra/usr/bin"
echo "$(printf x | sha256sum | cut -c1-64) /etc/nothere.conf" >>"$work/board/package/takeover"
check "넘겨받는다고 적은 설정 파일이 꾸러미에 없으면 멈춘다" 'bad_board "/etc/nothere.conf 이 꾸러미에 없다"'
echo "123 /etc/apt/preferences.d/buntos.pref" >"$work/board/package/takeover"
check "넘겨받기 표의 꼴이 다르면 멈춘다" 'bad_board "takeover 줄이"'
cp "$fake/bsp/lenovo-tb375fc/package/takeover" "$work/board/package/takeover"
printf '#!/bin/sh\nexit 0\n' >"$work/board/package/postinst"
check "공통 토막이 필요한 꾸러미의 스크립트에 끼울 줄이 없으면 멈춘다" 'bad_board "#@common@ 줄이 없다"'
rm "$work/board/package/postinst"
cp "$work/board/board/tb375fc.conf" "$work/board/board/other.conf"
check "보드 이름을 하나로 정하지 못하면 멈춘다" 'bad_board "하나 있어야 한다"'
check "이미지에만 덮는 파일이 있는데 --image-only가 없다" 'fails "--image-only가 없다" pkgbuild --out "$work/v"'
mkdir -p "$work/empty"
check "빈 트리" 'fails "파일이 없다" "$fake/tools/package/build.sh" --stage "$work/empty" --shlibs "$work/shlibs" --arch "$arch" --out "$work/v"'
check "아키텍처는 arm64나 amd64" 'fails "--arch" pkgbuild --out "$work/v" --image-only "$work/vio" --arch i386'
echo "buntos-agent /usr/bin/bunt-gone" >>"$fake/tools/package/files.list"
pkgbuild --out "$work/out1" --image-only "$work/io1" >/dev/null 2>&1 || true
check "같은 --out으로 실패해도 그 안의 꾸러미를 지우지 않는다(나누기가 끝나야 --out을 비운다)" '[[ $(ls "$work/out1" | wc -l) == 5 ]]'
restore

echo "== dpkg로 깔기·올리기·지우기"
# Debian foot 대역: /usr/bin/foot과 설정 파일 /etc/xdg/foot/foot.ini
mkfoot() {
	local d=$work/dfoot$1
	rm -rf "$d"
	mkdir -p "$d/DEBIAN" "$d/usr/bin" "$d/etc/xdg/foot" "$d/usr/share/doc/foot"
	echo "debian foot $1" >"$d/usr/bin/foot"
	chmod 0755 "$d/usr/bin/foot"
	echo "debian ini $1" >"$d/etc/xdg/foot/foot.ini"
	echo x >"$d/usr/share/doc/foot/copyright"
	echo /etc/xdg/foot/foot.ini >"$d/DEBIAN/conffiles"
	printf 'Package: foot\nVersion: %s\nArchitecture: %s\nMaintainer: x <x@x>\nDescription: x\n' "$1" "$arch" >"$d/DEBIAN/control"
	dpkg-deb --root-owner-group --build "$d" "$work/foot_$1.deb" >/dev/null
}
mkfoot 1
mkfoot 2
# 손대기 대역: buntos-foot의 문서 파일을 가진 꾸러미(같은 파일이라 풀다 멈춘다)
d=$work/clash
mkdir -p "$d/DEBIAN" "$d/usr/share/doc/buntos-foot"
echo x >"$d/usr/share/doc/buntos-foot/copyright"
printf 'Package: clash\nVersion: 1\nArchitecture: %s\nMaintainer: x <x@x>\nDescription: x\n' "$arch" >"$d/DEBIAN/control"
dpkg-deb --root-owner-group --build "$d" "$work/clash.deb" >/dev/null

fresh_root() {
	r=$work/root
	rm -rf "$r"
	mkdir -p "$r/var/lib/dpkg/info" "$r/var/lib/dpkg/updates" "$r/var/lib/dpkg/triggers"
	: >"$r/var/lib/dpkg/status"
}
# 라이브러리 의존성은 이 루트에 없으니 --force-depends로 깐다. 꾸러미 스크립트는 DPKG_ROOT를 받고 이 컴퓨터의 sh로 돈다
dpkgr() {
	set +e
	dpkg --root="$r" --force-script-chrootless --force-not-root --force-depends --log=/dev/null "$@" >"$work/dpkg.out" 2>&1
	rc=$?
	set -e
}
owner() { dpkg-divert --root="$r" --listpackage /usr/bin/foot; }
status() { dpkg --root="$r" -s "$1" 2>/dev/null | sed -n 's/^Status: //p'; }
debs=("$work"/out1/*.deb)

fresh_root
dpkgr -i "$work/foot_1.deb"
dpkgr -i "${debs[@]}"
check "새 루트(Debian foot 다음)에 다섯을 깐다" \
	'[[ $rc == 0 ]] && for n in "${names[@]}"; do [[ $(status "$n") == "install ok installed" ]] || return 1; done || { cat "$work/dpkg.out"; false; }'
check "/usr/bin/foot은 우리 것, Debian 것은 .dpkg-dist, 돌리기는 buntos-foot의 것" \
	'cmp -s "$r/usr/bin/foot" "$work/foot.v1" && grep -qx "debian foot 1" "$r/usr/bin/foot.dpkg-dist" && [[ $(owner) == buntos-foot ]]'
check "깐 파일이 모은 파일과 같다(bunt-comp, 얼굴 모델, 소리)" \
	'cmp -s "$r/usr/bin/bunt-comp" "$work/stage/usr/bin/bunt-comp" &&
	 cmp -s "$r/usr/share/buntos/face/models/LICENSE-sface" "$work/stage/usr/share/buntos/face/models/LICENSE-sface" &&
	 cmp -s "$r/usr/share/sounds/buntos/stereo/bell.wav" "$work/stage/usr/share/sounds/buntos/stereo/bell.wav"'
check "Debian foot의 설정 파일은 Debian 것 그대로(이미지 트리가 덮는다)" 'grep -qx "debian ini 1" "$r/etc/xdg/foot/foot.ini"'
dpkgr -i "$work/foot_2.deb"
check "Debian foot을 올려도 /usr/bin/foot은 우리 것, 새 Debian 것은 .dpkg-dist" \
	'[[ $rc == 0 ]] && cmp -s "$r/usr/bin/foot" "$work/foot.v1" && grep -qx "debian foot 2" "$r/usr/bin/foot.dpkg-dist"'

# 새 판: 다른 커밋과 다른 바이너리
STUB_TAG=2 stage
g commit -q --allow-empty -m three
pkgbuild --out "$work/out4" --image-only "$work/io4" >/dev/null
ver4=$base+r3.g$(sha)
dpkgr -i "$work"/out4/*.deb
check "새 판으로 올린다(r3), 파일이 새 것이 된다" \
	'[[ $rc == 0 && $(dpkg-query --root="$r" -W -f "\${Version}" buntos-desktop) == "$ver4" ]] && grep -aq "bunt-comp 2" "$r/usr/bin/bunt-comp" &&
	 grep -aq "buntos foot 2" "$r/usr/bin/foot" && grep -qx "debian foot 2" "$r/usr/bin/foot.dpkg-dist" && [[ $(owner) == buntos-foot ]]'
check "올려도 .dpkg-new·.dpkg-old 따위가 남지 않는다" '[[ -z $(find "$r" -name "*.dpkg-new" -o -name "*.dpkg-old" -o -name "*.dpkg-tmp") ]]'
dpkgr -r "${names[@]}"
check "다섯을 지우면 Debian foot이 /usr/bin/foot으로 돌아오고 돌리기가 없다" \
	'[[ $rc == 0 && -z $(owner) && ! -e $r/usr/bin/foot.dpkg-dist ]] && grep -qx "debian foot 2" "$r/usr/bin/foot"'
check "지우면 우리 파일이 없고 설정 파일만 남는다(rc)" \
	'[[ ! -e $r/usr/bin/bunt-comp && ! -e $r/usr/libexec/buntos/buntos-face-engine && -e $r/etc/buntos/greeter.toml && $(status buntos-desktop) == "deinstall ok config-files" ]]'
dpkgr -P "${names[@]}"
check "다 지우면(purge) 설정 파일도 없다" '[[ $rc == 0 && ! -e $r/etc/buntos/greeter.toml && ! -e $r/etc/pam.d/buntos-face ]]'

# 꾸러미 이전의 이미지: Debian foot 위에 이미지 트리가 우리 foot을 덮고 apt-guard install이 로컬 돌리기를 걸었다
# (Debian 것은 덮여서 .dpkg-dist가 없다)
old_image() {
	fresh_root
	dpkgr -i "$work/foot_1.deb"
	echo "hand foot" >"$r/usr/bin/foot"
	dpkg-divert --root="$r" --quiet --local --no-rename --divert /usr/bin/foot.dpkg-dist --add /usr/bin/foot
}
old_image
dpkgr -i "${debs[@]}"
check "꾸러미 이전 이미지: 로컬 돌리기를 넘겨받아 깐다" \
	'[[ $rc == 0 && $(owner) == buntos-foot ]] && cmp -s "$r/usr/bin/foot" "$work/foot.v1" && [[ ! -e $r/usr/bin/foot.dpkg-dist ]]'
dpkgr -i "$work/foot_2.deb"
check "그 뒤 Debian foot을 올리면 .dpkg-dist로 받는다" '[[ $rc == 0 ]] && grep -qx "debian foot 2" "$r/usr/bin/foot.dpkg-dist" && cmp -s "$r/usr/bin/foot" "$work/foot.v1"'
dpkgr -r buntos-tb375fc-board buntos-desktop buntos-foot
check "buntos-foot을 지우면 Debian foot이 돌아온다" '[[ $rc == 0 && -z $(owner) ]] && grep -qx "debian foot 2" "$r/usr/bin/foot"'

old_image
dpkgr -i "${debs[@]}"
dpkgr -r buntos-tb375fc-board buntos-desktop buntos-foot
check "Debian foot을 올리기 전에 buntos-foot을 지우면 되돌릴 것이 없어 다시 깔라고 알린다" \
	'[[ $rc == 0 && -z $(owner) && ! -e $r/usr/bin/foot ]] && grep -q "reinstall foot" "$work/dpkg.out"'

old_image
dpkgr -i "$work/clash.deb"
dpkgr -i "$(deb buntos-foot)"
check "로컬 돌리기를 넘겨받다 멈추면 로컬 돌리기와 손으로 덮은 foot이 돌아온다" \
	'[[ $rc != 0 && $(owner) == LOCAL && $(cat "$r/usr/bin/foot") == "hand foot" && $(status buntos-foot) != "install ok installed" ]] ||
	 { cat "$work/dpkg.out"; false; }'
fresh_root
dpkgr -i "$work/foot_1.deb" "$work/clash.deb"
dpkgr -i "$(deb buntos-foot)"
check "새로 깔다 멈추면 돌리기가 없고 Debian foot이 제자리다" \
	'[[ $rc != 0 && -z $(owner) && ! -e $r/usr/bin/foot.dpkg-dist ]] && grep -qx "debian foot 1" "$r/usr/bin/foot"'
fresh_root
dpkgr -i "$work/foot_1.deb"
dpkg-divert --root="$r" --quiet --package other --rename --divert /usr/bin/foot.other --add /usr/bin/foot
dpkgr -i "$(deb buntos-foot)"
check "다른 꾸러미가 /usr/bin/foot을 돌리고 있으면 깔지 않는다" \
	'[[ $rc != 0 && $(owner) == other ]] && grep -q "이미 other 꾸러미가" "$work/dpkg.out" && grep -qx "debian foot 1" "$r/usr/bin/foot.other"'

# 이미지에만 있던 파일을 꾸러미가 넘겨받기: 이미 깐 기기에는 dpkg가 모르는 apt-guard.conf·세션 스크립트가 남아 있다. 옛 판의
# 해시는 꾸러미에 적힌 것 하나를 시험용 파일의 것으로 바꿔 흉내 낸다. apt처럼 표준 입력 없이 --force-confold로 깐다
echo "shipped" >"$work/shipped.conf"
desktop_like() {
	local d=$work/dlike.$1
	rm -rf "$d"
	dpkg-deb -R "$(deb buntos-desktop)" "$d"
	sed -i "s/64d21ea355e94f0deaf5dec99ae268803680204476bc50873fbc67f1d520b90f/$(sha256sum <"$work/shipped.conf" | cut -c1-64)/" "$d/DEBIAN/preinst"
	sed -i "s/^Version: .*/Version: $1/" "$d/DEBIAN/control"
	[[ -z ${2:-} ]] || echo "$2" >"$d/etc/buntos/apt-guard.conf"
	[[ -z ${3:-} ]] || (cd "$d" && eval "$3")
	dpkg-deb --root-owner-group --build "$d" "$work/dlike_$1.deb" >/dev/null
}
desktop_like 5 "new 5"
desktop_like 6 "new 6"
desktop_like 4 "" "rm etc/buntos/apt-guard.conf usr/libexec/buntos/session DEBIAN/preinst; sed -i /apt-guard/d DEBIAN/conffiles"
g_conf=/etc/buntos/apt-guard.conf
# 옛 이미지: 설정이 든 꾸러미 전의 판(4)이 깔려 있고, 두 파일은 dpkg가 모른다. $1은 그 설정 파일이다
image_with() {
	fresh_root
	dpkgr -i "$work/dlike_4.deb"
	mkdir -p "$r/etc/buntos" "$r/usr/libexec/buntos"
	cp "$1" "$r$g_conf"
	echo "old session" >"$r/usr/libexec/buntos/session"
	chmod 0755 "$r/usr/libexec/buntos/session"
}
leftovers() { find "$r" -name '*.dpkg-*'; }
up() { dpkgr --force-confold -i "$@" </dev/null; }
image_with "$work/shipped.conf"
up "$work/dlike_5.deb"
check "이미지가 낸 그대로인 apt-guard.conf와 세션 스크립트는 새 판이 된다" \
	'[[ $rc == 0 && $(cat "$r$g_conf") == "new 5" && -z $(leftovers) ]] && cmp -s "$r/usr/libexec/buntos/session" "$work/stage/usr/libexec/buntos/session" ||
	 { cat "$work/dpkg.out"; false; }'
up "$work/dlike_6.deb"
check "그 뒤에는 dpkg가 올린다" '[[ $rc == 0 && $(cat "$r$g_conf") == "new 6" && -z $(leftovers) ]]'
cp "$work/shipped.conf" "$r$g_conf"
up "$work/dlike_5.deb"
check "넘겨받은 뒤 사용자가 옛 판의 내용으로 바꿔 두면 고친 파일로 본다" '[[ $rc == 0 && $(cat "$r$g_conf") == shipped ]]'
image_with "$work/shipped.conf"
dpkgr -i "$work/dlike_5.deb" </dev/null
check "--force-confold 없이도 묻다가 멈추지 않는다" '[[ $rc == 0 && $(cat "$r$g_conf") == "new 5" && -z $(leftovers) ]]'
echo "new 5" >"$work/hand.conf"
image_with "$work/hand.conf"
up "$work/dlike_5.deb"
check "새 판을 손으로 넣어 둔 기기에도 깔린다" '[[ $rc == 0 && $(cat "$r$g_conf") == "new 5" && -z $(leftovers) ]]'
up "$work/dlike_6.deb"
check "손으로 넣은 파일도 다음 판으로 올라간다" '[[ $rc == 0 && $(cat "$r$g_conf") == "new 6" && -z $(leftovers) ]]'
echo "mine" >"$work/mine.conf"
image_with "$work/mine.conf"
up "$work/dlike_5.deb"
check "사용자가 고친 설정은 남기고 새 판을 옆에 둔다" '[[ $rc == 0 && $(cat "$r$g_conf") == mine && $(cat "$r$g_conf.dpkg-dist") == "new 5" ]]'
image_with "$work/shipped.conf"
rm "$r$g_conf"
up "$work/dlike_5.deb"
check "설정이 없던 기기에는 새로 넣는다" '[[ $rc == 0 && $(cat "$r$g_conf") == "new 5" ]]'
# 풀다 멈추기: 이 꾸러미의 파일을 다른 꾸러미가 이미 가졌다
d=$work/clash2
mkdir -p "$d/DEBIAN" "$d/usr/lib/buntos/boards"
echo x >"$d/usr/lib/buntos/boards/tb375fc.conf"
printf 'Package: clash2\nVersion: 1\nArchitecture: %s\nMaintainer: x <x@x>\nDescription: x\n' "$arch" >"$d/DEBIAN/control"
dpkg-deb --root-owner-group --build "$d" "$work/clash2.deb" >/dev/null
desktop_like 4.1 "" "rm -r etc/buntos/apt-guard.conf usr/libexec/buntos/session usr/lib/buntos DEBIAN/preinst; sed -i /apt-guard/d DEBIAN/conffiles"
image_with "$work/shipped.conf"
dpkgr -i "$work/dlike_4.1.deb"
dpkgr -i "$work/clash2.deb"
up "$work/dlike_5.deb"
check "판을 올리다 멈추면 옛 설정과 세션 스크립트가 돌아온다" \
	'[[ $rc != 0 && $(cat "$r$g_conf") == shipped && $(cat "$r/usr/libexec/buntos/session") == "old session" && -z $(leftovers) ]] ||
	 { cat "$work/dpkg.out"; leftovers; false; }'

# 이미지에 덮던 파일(mkosi.extra) 전부 넘겨받기: 1.0.5까지의 이미지처럼 그 파일들이 dpkg가 모르는 채 있고 기본 앱 목록에 로컬
# 돌리기가 걸린 루트에, 그 뒤로 설정 파일이 모두 바뀐 판을 깐다
apps=/usr/share/applications/mimeapps.list
apps_owner() { dpkg-divert --root="$r" --listpackage "$apps"; }
extra_conf=() # 이미지에만 있던 설정 파일(지금 판의 해시가 넘겨받기 표에 있어야 한다)
while read -r f; do
	[[ $f == /etc/pam.d/sudo || $f == /etc/pam.d/sudo-i ]] || extra_conf+=("$f")
done < <(for d in image bsp/lenovo-tb375fc; do (cd "$repo/$d/mkosi.extra" && find ./etc -type f -printf '/%P\n' | sed 's|^/|/etc/|'); done)
desktop_like 4.2 "" "rm -r etc/apt etc/pam.d etc/xdg etc/buntos/apt-guard.conf usr/libexec/buntos usr/lib/buntos usr/lib/systemd usr/sbin usr/local \
	usr/share/applications/mimeapps.list DEBIAN/*inst DEBIAN/postrm; grep greeter DEBIAN/conffiles >c; mv c DEBIAN/conffiles"
next_debs() {
	local n d f
	for n in "${names[@]}"; do
		d=$work/next.$n
		rm -rf "$d"
		dpkg-deb -R "$(deb "$n")" "$d"
		for f in "${extra_conf[@]}"; do
			[[ ! -f $d$f ]] || echo "# next" >>"$d$f"
		done
		dpkg-deb --root-owner-group --build "$d" "$work/next_$n.deb" >/dev/null
	done
}
next_debs
overlay_image() {
	fresh_root
	dpkgr -i "$work/dlike_4.2.deb"
	cp -a "$repo/image/mkosi.extra/." "$repo/bsp/lenovo-tb375fc/mkosi.extra/." "$r/"
	dpkg-divert --root="$r" --quiet --local --no-rename --divert "$apps.dpkg-dist" --add "$apps"
}
overlay_image
# 사용자가 고친 설정, 이 기기에 아직 없는 유닛 셋, 꺼 둔 유닛
echo "# mine" >>"$r/etc/xdg/fcitx5/profile"
rm "$r/usr/lib/systemd/system/buntos-power-profile.service" "$r/usr/lib/systemd/system/swap-swapfile.swap" \
	"$r/usr/lib/systemd/user/buntos-auto-brightness.service"
echo "disable buntos-power-profile.service" >"$r/usr/lib/systemd/system-preset/00-off.preset"
up "$work"/next_*.deb
check "옛 이미지의 파일을 모두 넘겨받아 깐다(공통과 보드)" \
	'[[ $rc == 0 ]] && for n in "${names[@]}"; do [[ $(status "$n") == "install ok installed" ]] || return 1; done || { cat "$work/dpkg.out"; false; }'
check "이미지가 낸 그대로인 설정 파일 ${#extra_conf[@]}개는 새 판이 되고, 고친 하나만 남는다" \
	'for f in "${extra_conf[@]}"; do
	   if [[ $f == /etc/xdg/fcitx5/profile ]]; then [[ $(tail -n 1 "$r$f") == "# mine" && $(tail -n 1 "$r$f.dpkg-dist") == "# next" ]];
	   else [[ $(tail -n 1 "$r$f") == "# next" ]]; fi || { echo "$f"; return 1; }; done; [[ $(leftovers) == "$r/etc/xdg/fcitx5/profile.dpkg-dist" ]]'
check "기본 앱 목록의 로컬 돌리기를 buntos-desktop이 넘겨받고 파일은 제자리다" \
	'[[ $(apps_owner) == buntos-desktop ]] && cmp -s "$r$apps" "$repo/image/mkosi.extra$apps"'
wants() { find "$r/etc/systemd" -name "$1" 2>/dev/null; }
check "새로 온 유닛은 프리셋대로 켠다(사용자 유닛도), 프리셋이 끈 것은 켜지 않는다" \
	'[[ -n $(wants swap-swapfile.swap) && $(wants buntos-auto-brightness.service) == "$r/etc/systemd/user/"* && -z $(wants buntos-power-profile.service) ]]'
check "전부터 있던 유닛은 꺼져 있어도 켜지 않는다" '[[ -z $(wants buntos-bluetooth.service) && -z $(wants buntos-wifi-boot-kick.service) ]]'
check "새 유닛을 적어 둔 파일이 남지 않는다" '[[ -z $(find "$r/var/lib/buntos" -name "new-units.*" 2>/dev/null) ]]'
rm -r "$r/etc/systemd"
up "$work"/next_*.deb
check "같은 유닛을 다시 켜지 않는다(사용자가 끈 뒤 판을 올릴 때)" '[[ $rc == 0 && -z $(wants "*.s*") ]]'
dpkgr -r "${names[@]}"
check "지우면 기본 앱 목록의 돌리기를 푼다" '[[ $rc == 0 && -z $(apps_owner) && ! -e $r$apps ]] || { cat "$work/dpkg.out"; false; }'
overlay_image
dpkg --root="$r" --force-script-chrootless --force-not-root --force-depends --log=/dev/null -P buntos-desktop >/dev/null 2>&1
dpkgr -i "$work/clash2.deb"
up "$work/next_buntos-desktop.deb"
check "처음 깔다 멈추면 설정 파일과 로컬 돌리기가 그대로다" \
	'[[ $rc != 0 && $(apps_owner) == LOCAL && -z $(leftovers) && ! -e $r/var/lib/buntos/new-units.buntos-desktop ]] &&
	 cmp -s "$r$apps" "$repo/image/mkosi.extra$apps" && cmp -s "$r/etc/pam.d/bunt-lock" "$repo/image/mkosi.extra/etc/pam.d/bunt-lock" ||
	 { cat "$work/dpkg.out"; leftovers; false; }'

echo "== 진짜 작업 공간의 외부 크레이트 고지(REAL_CARGO_ABOUT)"
if [[ -n ${REAL_CARGO_ABOUT:-} ]]; then
	mapfile -t real < <(sed -n '/^rust=(/,/^)/p' "$repo/tools/image/stage.sh" | awk '$1 !~ /^(#|rust=|\))/ { print $1; print $2 }' |
		sed "s|^\"/usr/lib/\$host-linux-gnu|/usr/lib/$(uname -m)-linux-gnu|; s|\"$||")
	check "진짜 cargo·cargo-about으로 산출물마다 재료를 뽑는다(accepted 밖 라이선스 없음)" \
		'python3 -I "$repo/tools/package/licenses.py" collect --repo "$repo" --cargo "$(command -v cargo)" --cargo-about "$REAL_CARGO_ABOUT" \
		   --config "$repo/tools/package/about.toml" --out "$work/real" "${real[@]}" 2>"$work/real.err" || { cat "$work/real.err"; false; }'
	check "Rust 산출물마다 외부 크레이트가 있고, 컴포지터에는 third_party의 smithay가 든다" \
		'[[ $(find "$work/real" -name "*.licenses.json" | wc -l) == $((${#real[@]} / 2)) ]] &&
		 for f in $(find "$work/real" -name "*.licenses.json"); do grep -q "\"crates\": \[\"" "$f" || return 1; done &&
		 grep -q "\"smithay 0\." "$work/real/usr/bin/bunt-comp.licenses.json"'
else
	echo "  건너뜀(REAL_CARGO_ABOUT 없음)"
fi

echo "== 설정 맞대기"
conf=$repo/image/apt-guard.conf
owned=$(bash -c '. "$1"; printf "%s\n" "${GUARD_OWNED[@]}"' _ "$conf" | sort)
check "apt-guard의 GUARD_OWNED가 꾸러미 목록과 같다(보드 꾸러미는 buntos-*-board)" \
	'[[ $owned == "$(printf "%s\n" "${names[@]/#buntos-tb375fc-board/buntos-*-board}" | sort)" ]]'
divert=$(bash -c '. "$1"; printf "%s\n" "${GUARD_DIVERT[@]}"' _ "$conf")
check "GUARD_DIVERT는 꾸러미가 가진 경로를 돌리지 않는다(그 꾸러미가 돌린다)" \
	'[[ -z $(comm -12 <(sort <<<"$divert") <(sort -u "$work"/files.buntos-*)) ]]'
paths=$(bash -c 'cd / && . "$1"; printf "%s\n" "${GUARD_PATHS[@]}"' _ "$conf")
check "보드 파일은 켜져 있는 커널의 보드 이름으로 찾을 수 있는 이름이다(bsp/*/board/<보드>.conf)" \
	'grep -q "^/usr/lib/buntos/boards/tb375fc.conf$" "$work/files.buntos-desktop" &&
	 ! grep "^/usr/lib/buntos/boards/" "$work/files.buntos-desktop" | grep -vE "/[a-z][a-z0-9]*\.conf$"'
check "이미지에만 덮는 파일은 apt-guard가 지켜 본다(GUARD_PATHS)" \
	'while read -r f; do grep -qx -- "$f" <<<"$paths" || return 1; done <"$work/files.image-only"'

echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

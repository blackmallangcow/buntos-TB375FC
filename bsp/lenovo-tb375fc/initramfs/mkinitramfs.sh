#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# TB375FC 첫 부팅용 initramfs를 만든다. 빌드 VM(Debian arm64)에서 돈다.
# busybox-static, 같은 디렉터리의 init·profile, modules.list의 커널 모듈을 newc cpio로 묶어(mkcpio.py) LZ4 legacy로
# 누른다. 원래 init_boot의 램디스크와 같은 꼴이고, ../boot/mkimages.sh가 init_boot.img에 넣는다.
# 복구 메뉴(설치기·복구 설계안 5절, 2026-12-09에 더함): 저장소의 recovery 크레이트를 정적 링크로 빌드해 /usr/bin/buntos-recovery로,
# 그 동작 스크립트를 /usr/libexec/buntos/recovery-action으로 넣는다. 빌드는 이 컴퓨터의 cargo(BUNTOS_CARGO로 바꾼다)로 하고,
# 대상 디렉터리는 이미지 빌드와 섞이지 않게 따로 둔다(BUNTOS_BUILD_DIR/cargo-target-initramfs).
# 설치 모드(2026-12-25에 더함): recovery/install-action과 그것이 쓰는 mkfs.btrfs·btrfs·zstd를 라이브러리까지 넣는다. 셋은 이
# 컴퓨터의 btrfs-progs와 zstd 꾸러미에서 가져온다
# 사용법: mkinitramfs.sh [--out 파일] [--modules 디렉터리] [--extra-modules 파일] [--busybox 파일]
#                        [--recovery 파일 | --no-recovery] [--tools 디렉터리]
#   --out      출력 (기본 ~/buntos-build/tb375fc/images/initramfs.cpio.lz4)
#   --modules  커널 모듈을 설치한 디렉터리(make modules_install INSTALL_MOD_PATH=<여기>). 그 아래 lib/modules/<판>이
#              하나 있어야 한다. modules.list의 모듈과 그 의존 모듈만 넣는다. 주지 않으면 모듈 없이 만든다(모두 내장일 때)
#   --extra-modules  modules.list 뒤에 더할 모듈 목록(같은 꼴). 시험(test.sh)에만 필요한 모듈을 modules.list에 섞지 않으려고 쓴다
#   --busybox  정적 링크한 busybox (기본 /bin/busybox, Debian busybox-static). 이 컴퓨터에서 돌아야 한다(애플릿 목록)
#   --recovery 이미 빌드한 정적 buntos-recovery를 쓴다(주지 않으면 cargo로 빌드한다)
#   --no-recovery  복구 메뉴와 설치 모드 없이 만든다. 넘어가지 못하면 예전처럼 셸로 남는다
#   --tools    mkfs.btrfs·btrfs·zstd를 찾을 루트(기본 /). 이 컴퓨터에서 돌아야 한다(라이브러리 목록)
set -euo pipefail
umask 022

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../../.." && pwd)
out="$HOME/buntos-build/tb375fc/images/initramfs.cpio.lz4"
modroot=
extra_modules=/dev/null
busybox=/bin/busybox
recovery=build
tools=

die() {
	echo "mkinitramfs: $*" >&2
	exit 1
}

while [[ $# -gt 0 ]]; do
	case $1 in
	--out) out=${2:?"--out에 파일이 필요하다"}; shift 2 ;;
	--modules) modroot=${2:?"--modules에 디렉터리가 필요하다"}; shift 2 ;;
	--extra-modules) extra_modules=${2:?"--extra-modules에 파일이 필요하다"}; shift 2 ;;
	--busybox) busybox=${2:?"--busybox에 파일이 필요하다"}; shift 2 ;;
	--recovery) recovery=${2:?"--recovery에 파일이 필요하다"}; shift 2 ;;
	--no-recovery) recovery=none; shift ;;
	--tools) tools=${2:?"--tools에 디렉터리가 필요하다"}; shift 2 ;;
	*) die "모르는 인자: $1 (사용법은 이 파일의 머리말)" ;;
	esac
done

for tool in lz4 python3 cpio; do
	command -v "$tool" >/dev/null || die "$tool이 없다"
done
[[ -x $busybox ]] || die "$busybox가 없다 (busybox-static)"
if command -v file >/dev/null && ! file -L "$busybox" | grep -q 'statically linked'; then
	die "$busybox가 정적 링크가 아니다 (initramfs에는 라이브러리가 없다)"
fi

# 복구 메뉴: 정적 링크로 빌드한다. initramfs에는 라이브러리가 없다
if [[ $recovery == build ]]; then
	cargo=${BUNTOS_CARGO:-$(command -v cargo || echo "$HOME/.cargo/bin/cargo")}
	[[ -x $cargo ]] || die "cargo가 없어 복구 메뉴를 빌드하지 못한다(--no-recovery로 메뉴 없이 만든다)"
	triple=$("$cargo" -vV | sed -n 's/^host: //p')
	ctarget=${BUNTOS_BUILD_DIR:-$HOME/buntos-build}/cargo-target-initramfs
	# --target을 주어 crt-static이 빌드 스크립트와 매크로에는 걸리지 않게 한다. 디버그 정보는 빼고 기호를 지운다
	(cd "$repo" && RUSTFLAGS='-C target-feature=+crt-static' CARGO_PROFILE_RELEASE_DEBUG=false \
		CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_TARGET_DIR="$ctarget" \
		"$cargo" build --release --locked -q -p buntos-recovery --target "$triple") || die "복구 메뉴를 빌드하지 못했다"
	recovery=$ctarget/$triple/release/buntos-recovery
fi
if [[ $recovery != none ]]; then
	[[ -x $recovery ]] || die "$recovery가 없다"
	if command -v file >/dev/null && ! file -L "$recovery" | grep -E 'statically linked|static-pie linked' >/dev/null; then
		die "$recovery가 정적 링크가 아니다"
	fi
fi

# 동적 링크한 프로그램 하나를 라이브러리와 로더까지 /usr/bin에 넣는다. 자리는 원래 경로 그대로다. 로더가 목록을 내게 해서
# 그 기기에서 실제로 읽을 파일을 얻는다(ldd와 같은 방법)
copy_program() {
	local src='' d lib
	for d in usr/bin usr/sbin bin sbin; do
		[[ -x $tools/$d/$1 ]] && src=$tools/$d/$1 && break
	done
	[[ -n $src ]] || die "$1이 없다 (btrfs-progs, zstd)"
	install -m 0755 "$src" "$root/usr/bin/$1"
	LD_TRACE_LOADED_OBJECTS=1 "$src" >"$work/libs" || die "$1의 라이브러리를 알 수 없다"
	! grep -q 'not found' "$work/libs" || die "$1의 라이브러리가 없다: $(grep 'not found' "$work/libs" | xargs)"
	while read -r lib; do
		[[ -e $root$lib ]] || install -D -m 0755 "$lib" "$root$lib"
	done < <(sed -n 's/^[[:space:]]*\(.* => \)\?\(\/[^ ]*\) (0x.*/\2/p' "$work/libs")
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root="$work/root"
mkdir -p "$root"/{bin,sbin,usr/bin,usr/sbin,dev,proc,sys,run,tmp,root,mnt,var,etc/buntos}
chmod 1777 "$root/tmp"
install -m 0755 "$busybox" "$root/bin/busybox"
# Debian의 busybox는 자기 이름(bin/busybox)도 애플릿으로 낸다. 그 링크가 실행 파일을 덮지 않게 건너뛴다
"$busybox" --list-full | while read -r applet; do
	[[ $applet == linuxrc || ${applet##*/} == busybox ]] && continue
	mkdir -p "$root/$(dirname "$applet")"
	ln -sf /bin/busybox "$root/$applet"
done
[[ -L $root/sbin/init && -L $root/bin/sh && ! -L $root/bin/busybox ]] || die "$busybox에 init이나 sh 애플릿이 없다"
install -m 0755 "$here/init" "$root/init"
install -m 0644 "$here/profile" "$root/etc/profile"
# 가젯 스크립트는 진짜 루트와 같은 파일이다
install -D -m 0755 "$here/../mkosi.extra/usr/libexec/buntos/usb-gadget" "$root/usr/libexec/buntos/usb-gadget"
# boot.conf 라이브러리도 루트의 boot-ok와 같은 파일이다(2026-12-09에 더함)
install -D -m 0644 "$here/../mkosi.extra/usr/lib/buntos/bootconf.sh" "$root/usr/lib/buntos/bootconf.sh"
# 복구 메뉴와 그 동작(2026-12-09에 더함)
if [[ $recovery != none ]]; then
	install -D -m 0755 "$recovery" "$root/usr/bin/buntos-recovery"
	install -D -m 0755 "$here/../mkosi.extra/usr/libexec/buntos/recovery-action" "$root/usr/libexec/buntos/recovery-action"
	# 커널과 안드로이드의 자리를 적은 보드 설명(bsp/README.md). 이 initramfs는 이 보드의 것이라 보드 이름으로 고르지 않는다
	install -D -m 0644 "$here/../board/tb375fc.conf" "$root/usr/lib/buntos/board.conf"
	# 바뀐 곳(2026-12-12, 설치기·복구 설계안 4.1a절): "이전 시스템으로 켜기"가 @home 배치에서 계정 파일을 옮기는 라이브러리.
	# apt-guard rollback과 같은 파일이다(이미지 쪽)
	install -D -m 0644 "$repo/image/mkosi.extra/usr/lib/buntos/accounts.sh" "$root/usr/lib/buntos/accounts.sh"
	# 설치 모드. 보드 이름은 이 보드의 커널 판에 적힌 것이고, 받은 이미지가 이 기기 것인지 볼 때 쓴다. firmware.list는 꺼낼 펌웨어의
	# 원천 경로와 목적지다(목적지가 없는 줄은 아직 쓰는 곳이 없다)
	install -D -m 0755 "$repo/recovery/install-action" "$root/usr/libexec/buntos/install-action"
	echo tb375fc >"$root/usr/lib/buntos/board"
	awk -F '\t' '$1 == "file" && $3 != "-" { print $2 "\t" $3 }' "$here/../firmware/manifest.tsv" >"$root/usr/lib/buntos/firmware.list"
	[[ -s $root/usr/lib/buntos/firmware.list ]] || die "firmware/manifest.tsv에 꺼낼 파일이 없다"
	for tool in mkfs.btrfs btrfs zstd; do copy_program "$tool"; done
fi
echo 'root:x:0:0:root:/root:/bin/sh' >"$root/etc/passwd"
echo 'root:x:0:' >"$root/etc/group"
: >"$root/etc/buntos/modules"

# 모듈 하나를 넣는다. busybox modprobe가 누른 모듈을 다 읽지 못하므로 풀어서 넣는다
copy_module() {
	local src=$1 dst=$2 rel=$3
	mkdir -p "$(dirname "$dst/$rel")"
	case $rel in
	*.ko) install -m 0644 "$src/$rel" "$dst/$rel" ;;
	*.ko.xz) xz -dc "$src/$rel" >"$dst/${rel%.xz}" ;;
	*.ko.zst) zstd -dcq "$src/$rel" >"$dst/${rel%.zst}" ;;
	*.ko.gz) gzip -dc "$src/$rel" >"$dst/${rel%.gz}" ;;
	*) die "모르는 모듈 꼴: $rel" ;;
	esac
}

modver=none
if [[ -n $modroot ]]; then
	command -v depmod >/dev/null || die "depmod가 없다 (kmod)"
	vers=("$modroot"/lib/modules/*)
	[[ ${#vers[@]} -eq 1 && -f ${vers[0]}/modules.dep ]] || die "$modroot/lib/modules 아래에 modules.dep이 있는 판이 하나여야 한다"
	src=${vers[0]}
	modver=${src##*/}
	dst="$root/lib/modules/$modver"
	mkdir -p "$dst"
	# 모듈 이름(-와 _를 같게 본다) → modules.dep의 경로와 의존 모듈
	declare -A mpath mdeps
	while IFS=: read -r rel deps; do
		name=${rel##*/}
		name=${name%%.ko*}
		mpath[${name//-/_}]=$rel
		mdeps[${name//-/_}]=$deps
	done <"$src/modules.dep"
	added=() builtin=() missing=()
	while read -r m _; do
		[[ -z $m || $m == \#* ]] && continue
		m=${m//-/_}
		if [[ -n ${mpath[$m]:-} ]]; then
			for rel in ${mpath[$m]} ${mdeps[$m]}; do
				copy_module "$src" "$dst" "$rel"
			done
			echo "$m" >>"$root/etc/buntos/modules"
			added+=("$m")
		# grep -q는 첫 줄에서 끝나 tr이 SIGPIPE를 맞으면 pipefail이 내장 모듈을 "못 찾음"으로 가른다. 끝까지 읽게 한다
		elif [[ -f $src/modules.builtin ]] && tr '-' '_' <"$src/modules.builtin" | grep "/$m\.ko$" >/dev/null; then
			builtin+=("$m")
		else
			missing+=("$m")
		fi
	done < <(cat "$here/modules.list" "$extra_modules")
	for f in modules.order modules.builtin modules.builtin.modinfo; do
		[[ -f $src/$f ]] && install -m 0644 "$src/$f" "$dst/$f"
	done
	depmod -b "$root" "$modver"
	echo "모듈 $modver: 넣음 ${added[*]:-없음} / 내장 ${builtin[*]:-없음} / 못 찾음 ${missing[*]:-없음}"
fi

rev=$(git -C "$repo" rev-parse --short HEAD 2>/dev/null || echo unknown)
if [[ $rev != unknown && -n $(git -C "$repo" status --porcelain -- bsp/lenovo-tb375fc 2>/dev/null) ]]; then
	rev+=-dirty
fi
# head -n 1이면 pipefail에서 busybox가 SIGPIPE를 맞아 가끔(400번에 33번) 스크립트가 141로 끝난다. awk는 끝까지 읽는다
bbver=$("$busybox" 2>&1 | awk 'NR == 1 {print $2}')
menu=$([[ $recovery != none ]] && echo "recovery menu and installer" || echo "no recovery menu")
echo "busybox $bbver, modules $modver, $menu, git $rev" >"$root/etc/buntos/initramfs"

# 커널은 init을 띄우기 전에 /dev/console을 연다. initramfs에는 devtmpfs가 저절로 붙지 않으므로 노드를 넣는다
python3 -I "$here/mkcpio.py" "$work/initramfs.cpio" "$root" dev/console:600:c:5:1 dev/null:666:c:1:3
mkdir -p "$(dirname "$out")"
lz4 -l -9 -f -q "$work/initramfs.cpio" "$out"

# 스스로 확인: 풀리고, init과 루트 전환에 쓰는 애플릿과 /dev/console이 있고, busybox가 링크가 아닌 파일이다
lz4 -dc "$out" | cpio -itv --quiet >"$work/list"
for want in init sbin/init sbin/switch_root sbin/run-init usr/sbin/chroot usr/bin/timeout dev/console etc/profile \
	usr/libexec/buntos/usb-gadget usr/lib/buntos/bootconf.sh bin/stat bin/sync bin/mv; do
	grep -q " $want\( ->.*\)\?$" "$work/list" || die "만든 initramfs에 $want가 없다"
done
grep -q '^-.* bin/busybox$' "$work/list" || die "만든 initramfs의 bin/busybox가 실행 파일이 아니다"
if [[ $recovery != none ]]; then
	for want in usr/bin/buntos-recovery usr/libexec/buntos/recovery-action usr/lib/buntos/board.conf usr/lib/buntos/accounts.sh \
		usr/libexec/buntos/install-action usr/lib/buntos/board usr/lib/buntos/firmware.list \
		usr/bin/mkfs.btrfs usr/bin/btrfs usr/bin/zstd; do
		grep -q "^-.* $want$" "$work/list" || die "만든 initramfs에 $want가 없다"
	done
fi
echo "initramfs: $out ($(stat -c %s "$out")바이트, cpio $(stat -c %s "$work/initramfs.cpio")바이트," \
	"항목 $(wc -l <"$work/list")개, busybox $bbver, 모듈 $modver, $menu, git $rev)"

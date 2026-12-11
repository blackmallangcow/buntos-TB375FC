#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 장치 트리와 initramfs를 안에 넣은 시험 커널을 빌드 VM에서 만든다. 먼저 kernel/tb375fc/build.sh all과
# mkinitramfs.sh를 돌려 둔다. 공용 작업 트리를 잠깐 고치고 끝에 build.sh prepare로 되돌린다. out/은 시험용으로
# 남으니, 보통 커널이 필요하면 build.sh all을 다시 돌린다.
# 사용법: [BUNTOS_BOOT_PROFILE=dev|release] build-test.sh [출력 디렉터리]   (기본 저장소의 .handoff/tb375fc-test-kernel/images)
# 부트 프로필(2026-12-09, 설치기·복구 설계안 3.3절): 명령줄을 시험 dts에 박지 않고 profiles/<프로필>.cmdline에서 넣는다.
# 기본은 개발용(dev, 이전과 같은 명령줄)이고 결과는 boot.img다. 출시용(release)은 boot-release.img로 내어 개발용과 섞이지 않게 한다.
set -e
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../../.." && pwd)
cd "$repo"
# 결과는 주 체크아웃의 .handoff에 둔다. worktree에서 빌드해도 거기로 간다.
# 바뀐 곳(2026-12-11, 설치기·복구 설계안 3.1절): 퓨즈 사본(.handoff의 lk-private.dtsi)을 더는 찾지 않는다. 커널이 부팅 때
# LK 트리에서 퓨즈 사본과 메모리·예약 영역·펌웨어 주소를 옮겨 받고, 못 받으면 내장 트리로 켜지 않고 다시 켠다
# (efuse와 LVTS가 퓨즈 사본 없이 뜨지 않아 열 보호가 없는 커널이 되는 일은 그래서 생기지 않는다).
common=$(cd "$(git -c safe.directory='*' -C "$repo" rev-parse --path-format=absolute --git-common-dir)/.." && pwd)
# 바뀐 곳(2026-12-09): 명령줄은 프로필에서 받는다. profile.sh가 출시용의 개발용 낱말, 빠진 root=, 길이를 걸러 멈춘다
profile=${BUNTOS_BOOT_PROFILE:-dev}
cmdline=$("$here/profile.sh" "$profile")
# TEST_ROOTFLAGS를 주면 명령줄에 rootflags=로 넣는다. 같은 파티션의 다른 서브볼륨으로 켤 때 쓴다
if [[ -n ${TEST_ROOTFLAGS:-} ]]; then
	[[ $TEST_ROOTFLAGS != *[[:space:]\"\\]* ]] || { echo "멈춤: TEST_ROOTFLAGS에 공백, 따옴표, 역빗금이 있다" >&2; exit 1; }
	cmdline=${cmdline/root=PARTLABEL=buntos /root=PARTLABEL=buntos rootflags=$TEST_ROOTFLAGS }
fi
case $profile in
dev) suffix= ;;
*) suffix=-$profile ;;
esac
dest=${1:-$common/.handoff/tb375fc-test-kernel/images}
B=${BUNTOS_BUILD_DIR:-$HOME/buntos-build}/tb375fc; T=$B/linux-7.2.12-tb375fc; O=$B/out; K=$O/arch/arm64/boot; W=$B/test-kernel
# 바뀐 곳(2026-12-09): build.sh kernel이 올린 빌드 번호를 그대로 쓴다. 판 이름(7.2.12-tb375fc-<n>)과 #<n>이 모듈과 같아야
# initramfs와 루트가 이 커널의 모듈을 찾는다. 여기서는 번호를 올리지 않는다
# shellcheck source-path=SCRIPTDIR source=../buildno.sh
. "$here/../buildno.sh"
# 바뀐 곳(2026-12-11): 검사 모음의 이름이 device-values.sh에서 build-checks.sh로 바뀌었다(빌드 단계 검사를 더함)
# shellcheck source-path=SCRIPTDIR source=build-checks.sh
. "$here/build-checks.sh"
n=$(buildno_current "$B")
if [[ -z $n ]]; then
	echo "멈춤: 빌드 번호가 없다. 먼저 kernel/tb375fc/build.sh all(또는 kernel)을 돌린다" >&2
	exit 1
fi
release=$(cat "$O/include/config/kernel.release" 2>/dev/null || true)
if [[ $release != *-tb375fc-"$n" ]]; then
	echo "멈춤: out/의 커널 판($release)이 빌드 번호 $n과 다르다. build.sh kernel을 다시 돌린다" >&2
	exit 1
fi
# initramfs의 모듈이 이 빌드 것인지 본다. 다르면 initramfs의 modprobe가 판이 맞지 않아 아무것도 올리지 못한다
initramfs_mods=$(buildno_initramfs_modules "$B/images/initramfs.cpio.lz4")
if [[ $initramfs_mods != none && $initramfs_mods != "$release" ]]; then
	echo "멈춤: initramfs의 모듈(${initramfs_mods:-알 수 없음})이 이 커널($release) 것이 아니다." \
		"mkinitramfs.sh --modules $B/modules를 다시 돌린다" >&2
	exit 1
fi
mkdir -p "$W" "$dest"
restore() { kernel/tb375fc/build.sh prepare >/dev/null 2>&1 || true; }
trap restore EXIT
# 바뀐 곳(2026-12-11): 오래 걸리는 단계(prepare, olddefconfig, make Image, mkimages)는 run_logged로 돌린다. 예전처럼 출력을
# `| tail`로 거르면 파이프의 종료 코드가 tail의 것이라 실패해도 이어 간다(#383 첫 빌드가 지난 Image로 boot.img를 쌌다).
# 기록은 $W/<단계>.log에 남는다
run_logged "$W/prepare.log" kernel/tb375fc/build.sh prepare
tail -n 1 "$W/prepare.log" | cut -c1-100
cpp -nostdinc -I "$T/arch/arm64/boot/dts/mediatek" -I "$T/arch/arm64/boot/dts" -I "$T/include" -I "$T/scripts/dtc/include-prefixes" \
	-undef -D__DTS__ -x assembler-with-cpp "$here/mt6897-lenovo-tb375fc-test.dts" 2>/dev/null >"$W/test.pre.dts"
dtc -q -I dts -O dtb -i "$T/arch/arm64/boot/dts/mediatek" -o "$W/test.dtb" "$W/test.pre.dts"
# 바뀐 곳(2026-12-09): 프로필의 명령줄을 넣고 다시 읽어 맞댄다. 트리에 남은 옛 bootargs가 있어도 이것으로 바뀐다
fdtput -t s "$W/test.dtb" /chosen bootargs "$cmdline"
if [[ $(fdtget -t s "$W/test.dtb" /chosen bootargs) != "$cmdline" ]]; then
	echo "멈춤: 트리의 bootargs가 프로필($profile)과 다르다" >&2
	exit 1
fi
echo "프로필 $profile: $cmdline"
# 바뀐 곳(2026-12-11): 거꾸로, 내장 트리에 어느 기기의 값도 없어야 한다. 남아 있으면 그 기기의 퓨즈 사본이 부트 이미지에
# 실리고, 합치기가 그 값을 덮어쓰기 전까지 다른 기기의 메모리 배치가 트리에 있게 된다
leftover=$(fdt_device_values "$W/test.dtb")
if [[ -n $leftover ]]; then
	echo "멈춤: 시험 장치 트리에 기기 값이 남았다(커널이 LK에서 받는다): $leftover" >&2
	exit 1
fi
missing=$(fdt_merge_targets "$W/test.dtb")
if [[ -n $missing ]]; then
	echo "멈춤: 커널이 LK 값을 넣을 노드가 시험 장치 트리에 없다(이대로면 기기에서 켜지지 않는다): $missing" >&2
	exit 1
fi
python3 -I "$here/builtin-dtb.py" "$T" "$W/test.dtb"
"$T/scripts/config" --file "$O/.config" --set-str INITRAMFS_SOURCE "$B/images/initramfs.cpio.lz4" -e RD_LZ4
touch "$T/arch/arm64/kernel/tb375fc-dtb.S"
run_logged "$W/olddefconfig.log" make -C "$T" O="$O" ARCH=arm64 LOCALVERSION="-$n" KBUILD_BUILD_VERSION="$n" olddefconfig
run_logged "$W/make-image.log" make -C "$T" O="$O" ARCH=arm64 LOCALVERSION="-$n" KBUILD_BUILD_VERSION="$n" -j"$(nproc)" Image
# 성공한 빌드에서도 우리 파일의 경고는 보인다(보일 것이 없어도 grep의 1은 멈출 까닭이 아니다)
{ grep -E 'error|warning: .*(setup|tb375fc)|OBJCOPY' "$W/make-image.log" || true; } | tail -n 4
# 바뀐 곳(2026-12-11): make가 성공했다고 해도 Image가 이번 것인지 본다. 이번 내장 트리, 합치기 코드, 이 판 이름이 다 있어야 한다
if ! stale=$(image_has_build "$K/Image" "$W/test.dtb" "$release"); then
	echo "멈춤: $K/Image가 이번 빌드의 것이 아니다(없는 것: $(paste -sd, <<<"$stale")). boot.img를 만들지 않는다" >&2
	exit 1
fi
# 지난 boot.img가 남아 있으면 mkimages가 쓰지 못했을 때 그것을 옮길 수 있어 먼저 지운다
rm -f "$W/images/boot.img"
run_logged "$W/mkimages.log" bsp/lenovo-tb375fc/boot/mkimages.sh --kernel "$K/Image" --dtb "$W/test.dtb" \
	--initramfs "$B/images/initramfs.cpio.lz4" --out "$W/images"
tail -n 1 "$W/mkimages.log"
if [[ ! -s $W/images/boot.img ]]; then
	echo "멈춤: mkimages가 boot.img를 만들지 않았다(기록 $W/mkimages.log)" >&2
	exit 1
fi
cp "$W/images/boot.img" "$dest/boot$suffix.img"
cp "$W/test.dtb" "$dest/test$suffix.dtb"
# 바뀐 곳(2026-12-11): 부트 이미지 옆에 판 정보(boot.info)를 낸다. 기기의 buntos-bootimg install이 이것으로 판 이름과
# 해시를 맞대고, 굽기 전의 커널을 복구 메뉴의 "이전 커널로 켜기"용으로 떠 둔다
commit=$(git -c safe.directory='*' -C "$repo" rev-parse HEAD)
git -c safe.directory='*' -C "$repo" diff --quiet HEAD -- || commit+=+dirty
write_boot_info "$dest/boot$suffix.img" "$release" "$profile" "$commit" >"$dest/boot$suffix.info"
sha256sum "$dest/boot$suffix.img"
echo "커널 $release (#$n). 기기에는 $B/modules/lib/modules/$release를 /usr/lib/modules/에 그대로 넣고(이전 판 폴더는 남긴다) depmod한 뒤,"
echo "boot$suffix.img와 boot$suffix.info를 올려 buntos-bootimg install로 굽는다(지금 커널을 이전 커널로 떠 둔다)"

#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 공장 초기화용 루트 이미지(btrfs send 흐름)를 만든다(설치기·복구 설계안 4.1b절, 2026-12-12). 빌드 VM에서 root로 돈다.
# 기기의 buntos-factory receive가 받아 맨 위의 images/<판>(읽기 전용 서브볼륨)으로 두고, 복구 메뉴의 공장 초기화가 그
# 판으로 루트와 부트 이미지를 되돌린다.
# - mkosi 빌드의 루트 파티션(buntos.root-arm64.raw, btrfs, 파일이 맨 위에 있다)을 작업 사본으로 떠서 늘리고, 맨 위의
#   쓰기 가능한 스냅숏 <판>을 만든다. 원본 파티션은 건드리지 않는다
# - 그 스냅숏에 커널 꾸러미(buntos-tb375fc-kernel-<n>, kernel/tb375fc/package.sh)를 dpkg --root로 더 깐다. 지금 이미지는
#   linux-image-7.2.12-tb375fc(판 이름에 빌드 번호가 없다)를 깔아, 개발 부트 이미지(7.2.12-tb375fc-<n>)와 모듈 판이 맞지
#   않기 때문이다. 꾸러미 스크립트는 DPKG_ROOT가 있으면 그 루트의 depmod만 하고 굽지 않는다(--force-script-chrootless).
#   4단계 (다)의 메타 꾸러미가 생기면 mkosi가 바로 깔게 되고 이 단계는 빠진다
# - /usr/lib/buntos/image.info(version=<판>, commit=, kernel=<커널 판>, built=)를 적고 읽기 전용으로 바꿔 btrfs send로 낸다
# - 흐름은 zstd로 줄여 두고, SHA256SUMS와 크기는 압축을 푼 흐름의 것이다. 줄인 파일을 다시 풀어 세므로 그 파일이 온전한지도
#   함께 본다. receive.txt에 기기에 넣는 명령을 적는다
# <판>은 날짜(UTC)와 커밋 일곱 자리다(예: 20261213-4f7f90f). 같은 <판>의 출력이 이미 있으면 멈춘다.
# 이미지의 bootconf.sh가 한 번 켜 보기(trial)를 모르면 멈춘다: 기기의 buntos-factory try가 그 이미지를 받지 않는다.
# 사용법: sudo tools/image/factory-image.sh --kernel <커널 .deb> [--root <루트 파티션>] [--commit <커밋>] [--out <디렉터리>]
#                                           [--work <디렉터리>]
#   --kernel  buntos-tb375fc-kernel-<n>_<판>_arm64.deb
#   --root    기본 $BUNTOS_BUILD_DIR/lenovo-tb375fc/buntos.root-arm64.raw
#   --commit  그 이미지를 빌드한 커밋. 기본은 이 저장소의 HEAD이고, 그때는 추적하는 파일이 바뀌지 않았어야 한다
#   --out     기본: 주 체크아웃의 .handoff/factory-image (그 아래 <판>/에 둔다)
#   --work    작업 사본 자리(기본 $BUNTOS_BUILD_DIR/tb375fc/factory-work). 루트 파티션 크기 + 2 GiB의 여유가 있어야 한다
# BUNTOS_BUILD_DIR의 기본은 sudo를 부른 사용자의 ~/buntos-build다. 출력의 소유자도 그 사용자로 돌린다.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../.." && pwd)
# 꾸러미가 깔 아키텍처(이미지와 같다). 클라우드(amd64)의 시험만 바꾼다
ARCH=${BUNTOS_FACTORY_IMAGE_ARCH:-arm64}
GROW_MIB=2048

die() {
	echo "factory-image: $*" >&2
	exit 1
}

user=${SUDO_USER:-$(id -un)}
user_home=$(getent passwd "$user" | cut -d: -f6)
B=${BUNTOS_BUILD_DIR:-$user_home/buntos-build}
kernel='' root=$B/lenovo-tb375fc/buntos.root-arm64.raw commit='' out='' work=$B/tb375fc/factory-work
while [[ $# -gt 0 ]]; do
	case $1 in
	--kernel | --root | --commit | --out | --work)
		[[ $# -ge 2 ]] || die "$1 뒤에 값이 없다"
		printf -v "${1#--}" '%s' "$2"
		shift 2
		;;
	*) die "사용법: factory-image.sh --kernel <커널 .deb> [--root <루트 파티션>] [--commit <커밋>] [--out <디렉터리>] [--work <디렉터리>]" ;;
	esac
done
[[ $(id -u) == 0 ]] || die "root로 돌린다(루프 장치와 mount): sudo $0 ..."
for t in btrfs losetup mount umount mountpoint dpkg dpkg-deb dpkg-query zstd sha256sum git getent mkfifo; do
	command -v "$t" >/dev/null || die "$t이 없다"
done
[[ -n $kernel ]] || die "--kernel <커널 .deb>가 필요하다"
[[ -f $kernel ]] || die "$kernel이 없다"
[[ -f $root ]] || die "$root이 없다(tools/image/build.sh lenovo-tb375fc)"
git=(git -c safe.directory='*' -C "$repo")
if [[ -z $out ]]; then
	common=$(cd "$("${git[@]}" rev-parse --path-format=absolute --git-common-dir)/.." && pwd)
	out=$common/.handoff/factory-image
fi

# 커널 꾸러미: 이름, 아키텍처, 판(부트 이미지 자리에서 읽는다)
pkg=$(dpkg-deb -f "$kernel" Package)
[[ $pkg =~ ^buntos-tb375fc-kernel-[1-9][0-9]*$ ]] || die "$kernel은 커널 꾸러미(buntos-tb375fc-kernel-<n>)가 아니다: '$pkg'"
[[ $(dpkg-deb -f "$kernel" Architecture) == "$ARCH" ]] || die "$kernel의 아키텍처가 $ARCH가 아니다"
list=$(dpkg-deb -c "$kernel")
krel=$(sed -n 's|.* \./usr/lib/buntos/boot/\([^/]*\)/boot-dev\.img$|\1|p' <<<"$list")
[[ $krel =~ ^[0-9]+\.[0-9]+\.[0-9]+-tb375fc-[1-9][0-9]*$ ]] || die "$kernel에서 커널 판을 읽지 못했다: '$krel'"
[[ ${krel##*-} == "${pkg##*-}" ]] || die "꾸러미 이름($pkg)과 커널 판($krel)의 빌드 번호가 다르다"
grep -q " \./usr/lib/buntos/boot/$krel/boot-release\.img$" <<<"$list" || die "$kernel에 출시용 부트 이미지가 없다"

# 커밋과 판
if [[ -n $commit ]]; then
	[[ $commit =~ ^[0-9a-f]{7,40}$ ]] || die "--commit은 16진수 7~40자다: '$commit'"
else
	commit=$("${git[@]}" rev-parse HEAD)
	[[ -z $("${git[@]}" status --porcelain --untracked-files=no) ]] ||
		die "작업 트리에 바뀐 파일이 있다. 그 이미지를 빌드한 커밋을 --commit으로 준다"
	echo "커밋: ${commit:0:7} (이 저장소의 HEAD. 이미지를 이 커밋으로 빌드했는지 확인한다)"
fi
version=$(date -u +%Y%m%d)-${commit:0:7}
dest=$out/$version
[[ ! -e $dest ]] || die "$dest가 이미 있다"

# 작업 사본
mkdir -p "$work"
raw_size=$(stat -c %s "$root")
avail=$(df -Pk "$work" | awk 'NR == 2 { print $4 }')
((avail * 1024 >= raw_size + GROW_MIB * 1048576)) ||
	die "$work에 $((avail / 1024)) MiB만 남았다. $(((raw_size / 1048576) + GROW_MIB)) MiB가 있어야 한다"
w=$(mktemp -d "$work/run.XXXXXX")
loop='' mnt=$w/mnt
cleanup() {
	set +e
	if mountpoint -q "$mnt"; then umount "$mnt" || umount -l "$mnt"; fi
	[[ -n $loop ]] && losetup -d "$loop"
	rm -rf "$w"
}
trap cleanup EXIT
echo "작업 사본: $w/root.raw"
cp --reflink=auto --sparse=always "$root" "$w/root.raw"
truncate -s "+${GROW_MIB}M" "$w/root.raw"
loop=$(losetup -f --show "$w/root.raw")
mkdir -p "$mnt"
mount -t btrfs -o subvolid=5 "$loop" "$mnt"
btrfs -q filesystem resize max "$mnt" >/dev/null
[[ -d $mnt/usr/lib && -f $mnt/var/lib/dpkg/status ]] || die "$root의 맨 위가 Debian 루트가 아니다"

snap=$mnt/$version
btrfs -q subvolume snapshot "$mnt" "$snap"
grep -q '^bootconf_set_trial()' "$snap/usr/lib/buntos/bootconf.sh" 2>/dev/null ||
	die "이 이미지의 bootconf.sh가 한 번 켜 보기(trial)를 모른다. 그것이 든 커밋으로 이미지를 다시 빌드한다"

echo "$pkg($krel)을 이미지에 깐다"
# --no-triggers: 다른 꾸러미의 트리거 스크립트가 이 빌드 VM에서(chroot 없이) 돌지 않게 한다. 걸린 트리거가 남으면 아래에서
# 알리고 멈춘다(지금 커널 꾸러미의 경로에 관심을 둔 꾸러미는 없다)
if ! dpkg --root="$snap" --force-script-chrootless --force-architecture --no-triggers --log=/dev/null -i "$kernel" \
	>"$w/dpkg.out" 2>&1; then
	cat "$w/dpkg.out" >&2
	die "dpkg로 $pkg을 깔지 못했다"
fi
# 상태가 installed(또는 지운 꾸러미의 config-files·not-installed)가 아닌 꾸러미: triggers-pending, half-configured 따위
unsettled=$(dpkg-query --admindir="$snap/var/lib/dpkg" -W -f='${Package} ${Status}\n' |
	awk '$NF != "installed" && $NF != "config-files" && $NF != "not-installed" { print $1 "(" $NF ")" }' | paste -sd' ')
[[ -z $unsettled ]] || die "이미지의 꾸러미가 덜 설정됐다(트리거 따위): $unsettled"
[[ $(dpkg-query --admindir="$snap/var/lib/dpkg" -W -f='${Status}' "$pkg") == "install ok installed" ]] ||
	die "$pkg이 설치됨으로 적히지 않았다"
[[ -s $snap/usr/lib/modules/$krel/modules.dep ]] || die "depmod가 $krel의 modules.dep를 만들지 않았다"
for p in dev release; do
	[[ -s $snap/usr/lib/buntos/boot/$krel/boot-$p.img ]] || die "boot-$p.img가 깔리지 않았다"
done

printf 'version=%s\ncommit=%s\nkernel=%s\nbuilt=%s\n' "$version" "$commit" "$krel" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
	>"$snap/usr/lib/buntos/image.info"
chmod 0644 "$snap/usr/lib/buntos/image.info"
sync
btrfs property set -ts "$snap" ro true

mkdir -p "$dest"
name=root-$version.btrfs
echo "btrfs send → $dest/$name.zst"
btrfs send -q "$snap" | zstd -q -T0 -10 -o "$dest/$name.zst"
# 줄인 파일을 다시 풀어 해시와 크기를 센다(그 파일이 온전한지도 본다)
mkfifo "$w/count"
wc -c <"$w/count" >"$w/count.out" &
counter=$!
sha=$(zstd -dc "$dest/$name.zst" | tee "$w/count" | sha256sum | cut -d' ' -f1)
wait "$counter"
size=$(tr -d ' ' <"$w/count.out")
[[ $size =~ ^[1-9][0-9]*$ ]] || die "흐름 크기를 세지 못했다"
echo "$sha  $name" >"$dest/SHA256SUMS"
cp "$snap/usr/lib/buntos/image.info" "$dest/image.info"
cat >"$dest/receive.txt" <<EOF
# 공장 초기화 이미지 $version (커널 $krel, 커밋 $commit). 맥에서 USB SSH로 기기에 넣는다:
zstd -dc $name.zst | ssh root@172.16.42.1 buntos-factory receive $sha $size
EOF
# sudo로 돌렸으면 출력을 부른 사용자에게 돌린다(맥에서 옮기고 지울 수 있게)
if [[ -n ${SUDO_UID:-} ]]; then
	chown "$SUDO_UID:${SUDO_GID:-$SUDO_UID}" "$out"
	chown -R "$SUDO_UID:${SUDO_GID:-$SUDO_UID}" "$dest"
fi
echo "만들었다: $dest ($(du -h "$dest/$name.zst" | cut -f1), 푼 흐름 $size 바이트, sha256 $sha)"

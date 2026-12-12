#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# factory-image.sh(공장 초기화용 루트 이미지, 2026-12-12, 설치기·복구 설계안 4.1b절)의 시험. 빌드 VM도 기기도 없이 돈다.
# 루트 파티션은 작은 btrfs 파일(dpkg 상태와 bootconf.sh만 든 가짜 Debian 루트), 커널 꾸러미는 진짜 package.sh가 가짜 모듈과
# 두 프로필의 가짜 부트 이미지로 만든 것이다. depmod만 흉내 낸다(인자를 적고 modules.dep를 만든다).
# 만든 흐름을 기기 쪽 buntos-factory receive로 다른 btrfs에 받아 images/<판>이 되는지까지 잇는다(통합).
# 거절: 같은 판이 이미 있음, 커널 꾸러미가 아님, 아키텍처 다름, 잘못된 커밋, trial을 모르는 이미지, root가 아님.
# 거절할 때 출력도 작업 사본도 남기지 않는지, 원본 루트 파티션이 그대로인지 본다.
# 루트 권한이 필요하다(루프 장치와 mount). 맥 빌드 VM에서는 sudo로 돌린다.
# 사용법: tools/image/factory-image-test.sh
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀어, 그 안에서만 쓰는 값이 있다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../.." && pwd)
tool=$here/factory-image.sh
pkg=$repo/kernel/tb375fc/package.sh
factory=$repo/bsp/lenovo-tb375fc/mkosi.extra/usr/sbin/buntos-factory
bootconf=$repo/bsp/lenovo-tb375fc/mkosi.extra/usr/lib/buntos/bootconf.sh
# shellcheck source-path=SCRIPTDIR source=../../kernel/tb375fc/test-kernel/build-checks.sh
. "$repo/kernel/tb375fc/test-kernel/build-checks.sh"
[[ $(id -u) == 0 ]] || { echo "루트 권한이 필요하다(루프 장치와 mount)" >&2; exit 1; }
for t in mkfs.btrfs btrfs losetup dpkg dpkg-deb zstd python3 dash findmnt flock; do
	command -v "$t" >/dev/null || { echo "$t이 없다" >&2; exit 1; }
done

w=$(mktemp -d)
loops=()
cleanup() {
	set +e
	awk -v w="$w" 'index($5, w "/") == 1 { print $5 }' /proc/self/mountinfo | sort -r | while read -r m; do umount -l "$m"; done
	for l in "${loops[@]}"; do losetup -d "$l"; done
	# 실패한 factory-image.sh가 남긴 루프 장치(작업 사본)
	losetup -a | grep "$w/work" | cut -d: -f1 | while read -r l; do losetup -d "$l"; done
	rm -rf "$w"
}
trap cleanup EXIT

pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }
check() {
	local _ok=0
	eval "$2" || _ok=1
	if [[ $_ok == 0 ]]; then ok "$1"; else bad "$1 ($2) — out: ${out:-}"; fi
}

# 커널 꾸러미(진짜 package.sh, 가짜 입력). 부트 이미지 흉내는 package/test.sh와 같다
rel=7.2.12-tb375fc-389
mkimg() {
	python3 -I - "$@" <<'EOF'
import os, struct, sys
head = bytearray(4096)
head[0:8] = b'ANDROID!'
struct.pack_into('<I', head, 40, 4)
open(sys.argv[1], 'wb').write(bytes(head) + os.urandom(int(sys.argv[2])))
EOF
}
m=$w/mods/lib/modules/$rel
mkdir -p "$m/kernel/drivers/x" "$w/img" "$w/deb"
head -c 5000 /dev/urandom >"$m/kernel/drivers/x/x.ko.xz"
printf 'kernel/drivers/x/x.ko\n' >"$m/modules.order"
: >"$m/modules.builtin"
mkimg "$w/img/boot.img" 200000
mkimg "$w/img/boot-release.img" 200000
write_boot_info "$w/img/boot.img" "$rel" dev 4f7f90f >"$w/img/boot.info"
write_boot_info "$w/img/boot-release.img" "$rel" release 4f7f90f >"$w/img/boot-release.info"
"$pkg" --images "$w/img" --modules "$w/mods" --out "$w/deb" >/dev/null
deb=$w/deb/buntos-tb375fc-kernel-389_7.2.12-389_arm64.deb
[[ -s $deb ]] || { echo "커널 꾸러미를 만들지 못했다" >&2; exit 1; }
# 이름만 다른 꾸러미(커널 꾸러미가 아니다)
dpkg-deb -R "$deb" "$w/other"
sed -i 's/^Package: .*/Package: something-else/' "$w/other/DEBIAN/control"
dpkg-deb --root-owner-group -b "$w/other" "$w/other.deb" >/dev/null

# 가짜 루트 파티션: dpkg 상태(kmod 설치됨), /lib → usr/lib, bootconf.sh. $1 파일, $2가 old면 trial을 모르는 bootconf.sh,
# pending이면 커널 꾸러미가 까는 자리(/usr/lib/buntos)에 파일 트리거를 건 꾸러미가 있다(--no-triggers라 걸린 채 남는다)
mkroot() {
	local f=$1 mnt=$w/mk l
	truncate -s 256M "$f"
	mkfs.btrfs -q "$f"
	mkdir -p "$mnt"
	l=$(losetup -f --show "$f")
	mount "$l" "$mnt"
	mkdir -p "$mnt/var/lib/dpkg/info" "$mnt/var/lib/dpkg/updates" "$mnt/usr/lib/buntos" "$mnt/etc" "$mnt/home"
	printf 'Package: kmod\nStatus: install ok installed\nVersion: 34-1\nArchitecture: all\nMulti-Arch: foreign\nMaintainer: x\nDescription: x\n' \
		>"$mnt/var/lib/dpkg/status"
	: >"$mnt/var/lib/dpkg/info/kmod.list"
	if [[ ${2:-} == pending ]]; then
		printf '\nPackage: man-db\nStatus: install ok installed\nVersion: 2\nArchitecture: all\nMaintainer: x\nDescription: x\n' \
			>>"$mnt/var/lib/dpkg/status"
		: >"$mnt/var/lib/dpkg/info/man-db.list"
		mkdir -p "$mnt/var/lib/dpkg/triggers"
		echo "/usr/lib/buntos man-db" >"$mnt/var/lib/dpkg/triggers/File"
	fi
	ln -s usr/lib "$mnt/lib"
	if [[ ${2:-} == old ]]; then
		sed '/^bootconf_set_trial()/,/^}/d' "$bootconf" >"$mnt/usr/lib/buntos/bootconf.sh"
	else
		cp "$bootconf" "$mnt/usr/lib/buntos/bootconf.sh"
	fi
	echo "fake root" >"$mnt/etc/marker"
	umount "$mnt"
	losetup -d "$l"
}
mkroot "$w/root.raw"
mkroot "$w/root-old.raw" old
mkroot "$w/root-pending.raw" pending
before=$(sha256sum <"$w/root.raw")

mkdir -p "$w/fakebin"
cat >"$w/fakebin/depmod" <<EOF
#!/bin/sh
echo "\$*" >>"$w/depmod.calls"
while [ \$# -gt 1 ]; do [ "\$1" = -b ] && base=\$2; shift; done
echo "kernel/drivers/x/x.ko.xz:" >"\$base/usr/lib/modules/\$1/modules.dep"
EOF
chmod +x "$w/fakebin/depmod"
commit=4f7f90fdeadbeef0
version=$(date -u +%Y%m%d)-4f7f90f
dest=$w/out/$version
fi_run() {
	out=$(env PATH="$w/fakebin:$PATH" "$tool" --kernel "${k:-$deb}" --root "${rootf:-$w/root.raw}" --commit "${c:-$commit}" \
		--out "$w/out" --work "$w/work" 2>&1) && rc=0 || rc=$?
}
says() { case $out in *"$1"*) true ;; *) false ;; esac; }
clean_work() { [[ -z $(find "$w/work" -mindepth 1 2>/dev/null) ]] && ! losetup -a | grep -q "$w/work"; }

echo "== 만들기"
fi_run
check "이미지를 만든다" '[[ $rc == 0 && -s $dest/root-$version.btrfs.zst && -s $dest/SHA256SUMS && -s $dest/receive.txt ]]'
check "SHA256SUMS는 푼 흐름의 해시다" \
	'[[ $(zstd -dc "$dest/root-$version.btrfs.zst" | sha256sum | cut -d" " -f1) == $(cut -d" " -f1 "$dest/SHA256SUMS") ]]'
check "image.info: 판, 커밋, 커널 판" \
	'grep -qx "version=$version" "$dest/image.info" && grep -qx "commit=$commit" "$dest/image.info" && grep -qx "kernel=$rel" "$dest/image.info"'
check "depmod는 그 스냅숏을 기준으로 그 판만" '[[ $(cat "$w/depmod.calls") == "-a -b "*"/$version $rel" ]]'
check "작업 사본과 루프 장치를 남기지 않는다" 'clean_work'
check "원본 루트 파티션은 그대로" '[[ $(sha256sum <"$w/root.raw") == "$before" ]]'
size=$(sed -n 's/.*buntos-factory receive [0-9a-f]* \([0-9]*\)$/\1/p' "$dest/receive.txt" 2>/dev/null || true)
sha=$(cut -d" " -f1 "$dest/SHA256SUMS" 2>/dev/null || true)
check "receive.txt에 해시와 크기를 적는다" '[[ $size == $(zstd -dc "$dest/root-$version.btrfs.zst" | wc -c) ]]'

echo "== 기기 쪽 buntos-factory receive로 받기(통합)"
truncate -s 1G "$w/dev.raw"
mkfs.btrfs -q "$w/dev.raw"
dl=$(losetup -f --show "$w/dev.raw")
loops+=("$dl")
top=$w/top r=$w/rootmnt
mkdir -p "$top" "$r" "$w/run"
mount -t btrfs -o subvolid=5 "$dl" "$top"
btrfs -q subvolume create "$top/buntos-full"
printf 'default=buntos-full\npending=0\n' >"$top/boot.conf"
mount -t btrfs -o subvol=buntos-full "$dl" "$r"
fb() {
	env BUNTOS_FACTORY_ROOT="$r" BUNTOS_FACTORY_RUN="$w/run" BUNTOS_FACTORY_BOOTCONF="$bootconf" \
		BUNTOS_FACTORY_CMDLINE=/dev/null BUNTOS_FACTORY_RELEASE="$rel" dash "$factory" "$@"
}
out=$( (zstd -dc "$dest/root-$version.btrfs.zst" 2>/dev/null || true) | fb receive "$sha" "$size" 2>&1) && rc=0 || rc=$?
i=$top/images/$version
check "받으면 images/<판>이 된다" '[[ $rc == 0 ]] && says "images/$version: ready (kernel $rel"'
check "받은 판: 읽기 전용, 커널 꾸러미가 설치됨, 모듈 색인과 두 부트 이미지" \
	'[[ $(btrfs property get -ts "$i" ro) == ro=true ]] && [[ $(dpkg-query --admindir="$i/var/lib/dpkg" -W -f="\${Status}" buntos-tb375fc-kernel-389) == "install ok installed" ]] && [[ -s $i/usr/lib/modules/$rel/modules.dep ]] && cmp -s "$i/usr/lib/buntos/boot/$rel/boot-release.img" "$w/img/boot-release.img"'
check "받은 판에 원래 루트의 파일이 있다" 'grep -qx "fake root" "$i/etc/marker"'
out=$(fb status 2>&1) || true
check "status가 그 판을 쓸 수 있다고 본다" 'says "images/$version: kernel $rel"'

echo "== 거절"
fi_run
check "같은 판이 이미 있으면 멈춘다" '[[ $rc == 1 ]] && says "이미 있다" && clean_work'
rm -rf "$w/out"
k=$w/other.deb fi_run
check "커널 꾸러미가 아니면 멈춘다" '[[ $rc == 1 ]] && says "커널 꾸러미" && [[ ! -e $w/out ]] && clean_work'
out=$(env BUNTOS_FACTORY_IMAGE_ARCH=amd64 PATH="$w/fakebin:$PATH" "$tool" --kernel "$deb" --root "$w/root.raw" --commit "$commit" \
	--out "$w/out" --work "$w/work" 2>&1) && rc=0 || rc=$?
check "아키텍처가 다르면 멈춘다" '[[ $rc == 1 ]] && says "아키텍처" && [[ ! -e $w/out ]]'
for bad_c in xyz 4f7f9 "4f7f90f g" 4F7F90F; do
	c=$bad_c fi_run
	[[ $rc == 1 && ! -e $w/out ]] || bad "--commit '$bad_c'를 받았다: $out"
done
check "잘못된 커밋은 받지 않는다" '[[ ! -e $w/out ]]'
rootf=$w/root-old.raw fi_run
check "trial을 모르는 이미지면 출력 없이 멈춘다" '[[ $rc == 1 ]] && says "trial" && [[ ! -e $w/out/$version ]] && clean_work'
rootf=$w/root-pending.raw fi_run
check "덜 설정된 꾸러미(트리거)가 남으면 출력 없이 멈춘다" '[[ $rc == 1 ]] && says "man-db(triggers-pending)" && [[ ! -e $w/out/$version ]] && clean_work'
if command -v setpriv >/dev/null; then
	out=$(setpriv --reuid=65534 --regid=65534 --clear-groups "$tool" --kernel "$deb" 2>&1) && rc=0 || rc=$?
	check "root가 아니면 멈춘다" '[[ $rc == 1 ]] && says "root로"'
fi

echo
echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

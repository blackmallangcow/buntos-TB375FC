#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# apt-guard(image/mkosi.extra/usr/libexec/buntos/apt-guard)의 시험(2026-12-11). 기기 없이 돈다.
# 1) 꾸러미가 가진 폴더(GUARD_MANAGED): apt 앞뒤 해시 비교에서 커널 꾸러미의 모듈 폴더를 빼는지, 손으로 넣은 폴더는
#    그대로 지켜 보는지. dpkg 상태는 DPKG_ADMINDIR의 가짜 꾸러미 목록이다
# 1a) 자체 컴포넌트 꾸러미가 가진 파일(GUARD_OWNED, 2026-12-11): 꾸러미가 손으로 덮은 파일을 넘겨받거나 올리거나 지워도
#    알리지 않고, 같은 폴더의 꾸러미 밖 파일과 다른 꾸러미가 바꾼 것은 알리는지. install이 꾸러미가 돌린 경로를 그대로 두는지
# 2) rollback(통합): 루프 장치의 btrfs에 루트 서브볼륨과 스냅숏을 만들고, 보드 훅(GUARD_ROLLBACK_HOOK)으로 진짜
#    buntos-bootimg fit-root를 이어 돌린다. 스냅숏에 지금 커널의 모듈이 없으면 boot_b가 이전 커널이 되고 루트가 돈다
# 2a) rollback과 /home(2026-12-12, 설치기·복구 설계안 4.1a절): /home이 서브볼륨 @home으로 따로 붙었으면 계정 파일(진짜
#    accounts.sh)도 지금 것을 되돌린 루트로 옮기고 그렇게 알리는지, 계정 파일이 이상하면 옮기지 않는지, /home이 루트 안이면
#    전처럼 /home도 돌아간다고 알리는지 본다
# 루트 권한이 필요하다(루프 장치와 mount). 맥 빌드 VM에서는 sudo로 돌린다.
# 사용법: tests/unit/apt-guard-test.sh
# shellcheck disable=SC2016 # check의 조건은 작은따옴표 글을 eval로 푼다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
guard=$here/../../image/mkosi.extra/usr/libexec/buntos/apt-guard
accounts=$here/../../image/mkosi.extra/usr/lib/buntos/accounts.sh
bootimg=$here/../../bsp/lenovo-tb375fc/mkosi.extra/usr/sbin/buntos-bootimg
[[ $(id -u) == 0 ]] || { echo "루트 권한이 필요하다(루프 장치와 mount)" >&2; exit 1; }
for t in dpkg-query mkfs.btrfs btrfs losetup findmnt python3 dash flock; do
	command -v "$t" >/dev/null || { echo "$t이 없다" >&2; exit 1; }
done

w=$(mktemp -d)
loop=''
cleanup() {
	set +e
	for m in "$w/rootmnt/home" "$w/rootmnt" "$w/run/top" "$w/top"; do
		grep -q " $m " /proc/mounts && umount -l "$m"
	done
	[[ -n $loop ]] && losetup -d "$loop"
	rm -rf "$w"
}
trap cleanup EXIT

pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }
check() {
	local _ok=0
	eval "$2" || _ok=1
	if [[ $_ok == 0 ]]; then ok "$1"; else bad "$1 ($2)"; fi
}

r=$w/root
m=$r/usr/lib/modules
adm=$w/dpkg

# 가짜 dpkg 상태: pkg <이름> <상태 글 세 개(예: "install ok installed")> <파일...>
pkg() {
	local name=$1 st=$2
	shift 2
	python3 -I - "$adm/status" "$name" "$st" <<'EOF'
import sys
path, name, st = sys.argv[1:]
blocks = [b for b in open(path).read().split('\n\n') if b.strip() and f'Package: {name}\n' not in b + '\n']
blocks.append(f'Package: {name}\nStatus: {st}\nVersion: 1\nArchitecture: all\nMaintainer: x\nDescription: x')
open(path, 'w').write('\n\n'.join(blocks) + '\n')
EOF
	if [[ $st != *not-installed && $st != *config-files ]]; then
		{
			printf '/.\n'
			# dpkg는 꾸러미의 윗 폴더도 적는다(/usr/lib/modules까지)
			printf '%s\n' "$r" "$r/usr" "$r/usr/lib" "$m"
			printf '%s\n' "$@"
		} >"$adm/info/$name.list"
	else
		rm -f "$adm/info/$name.list"
	fi
}

# 커널 모듈 폴더 하나: modfolder <판> [표시]
modfolder() {
	mkdir -p "$m/$1/kernel"
	echo "${2:-$1}" >"$m/$1/kernel/a.ko"
	echo "kernel/a.ko:" >"$m/$1/modules.dep"
}
modlist() { printf '%s\n' "$m/$1" "$m/$1/kernel" "$m/$1/kernel/a.ko"; }
# 커널 모듈 폴더 하나를 가진 꾸러미: pkgmod <이름> <상태> <판>
pkgmod() {
	local f
	mapfile -t f < <(modlist "$3")
	pkg "$1" "$2" "${f[@]}"
}

fresh1() {
	rm -rf "$r" "$adm" "${w:?}/etc" "$w/run" "$w/state"
	mkdir -p "$adm/info" "$adm/updates" "$w/etc/conf.d" "$r/opt/ours"
	: >"$adm/status"
	modfolder 7.2.12-tb375fc-384
	echo ours >"$r/opt/ours/bin"
	cat >"$w/etc/apt-guard.conf" <<EOF
GUARD_PATHS=("$m" "$r/opt/ours")
GUARD_MANAGED=('buntos-tb375fc-kernel-*=$m/*')
EOF
}

guard() {
	set +e
	out=$(env DPKG_ADMINDIR="$adm" BUNTOS_APT_GUARD_CONF="$w/etc/apt-guard.conf" BUNTOS_APT_GUARD_CONF_D="$w/etc/conf.d" \
		BUNTOS_APT_GUARD_RUN="$w/run" BUNTOS_APT_GUARD_STATE="$w/state" BUNTOS_APT_GUARD_LOG="$w/log" \
		BUNTOS_APT_GUARD_ACCOUNTS="$accounts" \
		BUNTOS_APT_GUARD_ROOT="${groot:-/}" BUNTOS_APT_NO_SNAPSHOT=1 "${genv[@]}" bash "$guard" "$@" 2>&1)
	rc=$?
	set -e
}
genv=()
quiet() { [[ $out != *"우리 파일을 바꿨다"* && $out != *"파일을 더했다"* && ! -e $w/state/changed ]]; }

echo "== 꾸러미가 가진 폴더"
fresh1
guard pre
modfolder 7.2.12-tb375fc-386
pkgmod buntos-tb375fc-kernel-386 'install ok installed' 7.2.12-tb375fc-386
guard post
check "커널 꾸러미를 깔면 알리지 않는다" '[[ $rc == 0 ]] && quiet'

guard pre
echo changed >"$m/7.2.12-tb375fc-384/kernel/a.ko"
guard post
check "손으로 넣은 모듈 폴더(384)가 바뀌면 그대로 알린다(꾸러미가 /usr/lib/modules를 적어도)" \
	'[[ $out == *"우리 파일을 바꿨다"* ]] && grep -qx "$m/7.2.12-tb375fc-384/kernel/a.ko" "$w/state/changed"'
rm -f "$w/state/changed"

guard pre
rm -r "${m:?}/7.2.12-tb375fc-386"
pkg buntos-tb375fc-kernel-386 'deinstall ok not-installed'
guard post
check "커널 꾸러미를 지우면 알리지 않는다(restore가 되살릴 것이 없다)" '[[ $rc == 0 ]] && quiet'

# 꾸러미를 지웠는데 폴더에 depmod 파일이 남았다(postrm이 다 치우지 못했다). 앞에서 꾸러미 것이었으면 뒤에도 뺀다
modfolder 7.2.12-tb375fc-386
pkgmod buntos-tb375fc-kernel-386 'install ok installed' 7.2.12-tb375fc-386
guard pre
rm -r "${m:?}/7.2.12-tb375fc-386/kernel"
pkg buntos-tb375fc-kernel-386 'deinstall ok not-installed'
guard post
check "꾸러미를 지운 뒤 그 폴더에 남은 파일(modules.dep)은 알리지 않는다" 'quiet'
rm -r "${m:?}/7.2.12-tb375fc-386"

guard pre
modfolder 7.2.12-tb375fc-384 packaged
pkgmod buntos-tb375fc-kernel-384 'install ok installed' 7.2.12-tb375fc-384
guard post
check "꾸러미가 손으로 넣은 폴더(384)를 넘겨받아도 알리지 않는다(앞뒤 어느 쪽이든 꾸러미 것이면 뺀다)" 'quiet'

fresh1
modfolder 7.2.12-tb375fc
guard pre
echo debian >"$m/7.2.12-tb375fc/kernel/a.ko"
pkgmod linux-image-7.2.12-tb375fc 'install ok installed' 7.2.12-tb375fc
guard post
check "GUARD_MANAGED에 없는 꾸러미(Debian 커널)가 덮으면 알린다" '[[ $out == *"우리 파일을 바꿨다"* ]]'

fresh1
pkgmod buntos-tb375fc-kernel-386 'install ok installed' 7.2.12-tb375fc-386
guard pre
modfolder 7.2.12-tb375fc-386
guard post
check "꾸러미 목록에는 있지만 폴더가 없던 것이 생겨도(되풀이 설치) 알리지 않는다" 'quiet'

fresh1
pkgmod buntos-tb375fc-kernel-386 'deinstall ok config-files' 7.2.12-tb375fc-386
modfolder 7.2.12-tb375fc-386
guard sums
check "설정 파일만 남은(c) 꾸러미의 폴더는 지켜 본다" '[[ $out == *"$m/7.2.12-tb375fc-386/kernel/a.ko"* ]]'
pkgmod buntos-tb375fc-kernel-386 'install ok half-configured' 7.2.12-tb375fc-386
guard sums
check "반쯤 설정된(F) 꾸러미의 폴더는 빼고, 손으로 넣은 폴더와 다른 경로는 그대로 잰다" \
	'[[ $out != *"7.2.12-tb375fc-386"* && $out == *"7.2.12-tb375fc-384/kernel/a.ko"* && $out == *"$r/opt/ours/bin"* ]]'

# 데스크톱처럼 GUARD_MANAGED가 없어도 지금처럼 알린다. 처음 고친 판은 뺄 폴더 목록이 비면 비교할 것도 모두 버렸다
fresh1
sed -i '/^GUARD_MANAGED/d' "$w/etc/apt-guard.conf"
guard pre
echo changed >"$r/opt/ours/bin"
echo new >"$r/opt/ours/new"
guard post
check "GUARD_MANAGED가 없어도 바뀐 파일과 더한 파일을 알린다" \
	'[[ $out == *"우리 파일을 바꿨다"* && $out == *"파일을 더했다"* ]] && grep -qx "$r/opt/ours/bin" "$w/state/changed"'
fresh1
guard pre
rm -r "${r:?}/opt/ours" "${m:?}/7.2.12-tb375fc-384"
guard post
check "apt가 지켜 보는 파일을 모두 지워도 알린다(뒤 목록이 비어도)" \
	'[[ $out == *"우리 파일을 바꿨다"* ]] && grep -qx "$r/opt/ours/bin" "$w/state/changed"'
fresh1
pkgmod buntos-tb375fc-kernel-384 'install ok installed' 7.2.12-tb375fc-384
rm -r "${r:?}/opt/ours"
guard pre
mkdir -p "$r/opt/ours"
echo new >"$r/opt/ours/new"
guard post
check "앞 목록이 모두 꾸러미 것이라 비어도 새 파일을 알린다" '[[ $out == *"파일을 더했다"* && $out == *"$r/opt/ours/new"* ]]'

# buntos-desktop이 apt-guard.conf도 올리므로 한 번의 apt 앞뒤에서 지켜 보는 경로가 다를 수 있다
fresh1
mkdir -p "$r/opt/more"
echo old >"$r/opt/more/kept"
guard pre
sed -i "s|^GUARD_PATHS=(|&\"$r/opt/more\" |" "$w/etc/apt-guard.conf"
echo new >"$r/opt/more/new"
touch -d 2020-01-01 "$r/opt/more/new"
guard post
check "지켜 보는 경로가 늘어도 전부터 있던 파일은 더한 것으로 알리지 않는다" \
	'[[ $out == *"파일을 더했다"* && $out == *"$r/opt/more/new"* && $out != *"$r/opt/more/kept"* ]]'

# 폴더 이름의 글롭 글자는 글자 그대로다: [386]은 3, 8, 6 가운데 한 글자가 아니다
fresh1
mkdir -p "$m/v[1]/kernel" "$m/v1/kernel"
echo a >"$m/v[1]/kernel/a.ko"
echo b >"$m/v1/kernel/a.ko"
pkg buntos-tb375fc-kernel-x 'install ok installed' "$m/v[1]" "$m/v[1]/kernel" "$m/v[1]/kernel/a.ko"
guard sums
check "글롭 글자가 든 폴더 이름도 그 폴더만 뺀다" '[[ $out != *"v[1]/kernel"* && $out == *"$m/v1/kernel/a.ko"* ]]'

echo "== 자체 컴포넌트 꾸러미가 가진 파일"
o=$r/opt/ours
fresh_owned() {
	fresh1
	echo hand >"$o/bunt-comp"
	echo 'GUARD_OWNED=(buntos-desktop buntos-foot)' >>"$w/etc/apt-guard.conf"
}
fresh_owned
guard pre
echo v1 >"$o/bunt-comp"
pkg buntos-desktop 'install ok installed' "$o" "$o/bunt-comp"
guard post
check "꾸러미가 손으로 덮은 파일을 넘겨받으면(꾸러미 이전 이미지에 처음 깔 때) 알리지 않는다" '[[ $rc == 0 ]] && quiet'
guard pre
echo v2 >"$o/bunt-comp"
guard post
check "꾸러미를 올려 그 파일이 바뀌어도 알리지 않는다" 'quiet'
guard pre
echo v3 >"$o/bunt-comp"
echo changed >"$o/bin"
guard post
check "같은 폴더의 꾸러미 밖 파일이 바뀌면 그 파일만 알린다" \
	'[[ $out == *"우리 파일을 바꿨다"* ]] && [[ $(cat "$w/state/changed") == "$o/bin" ]]'
rm -f "$w/state/changed"
guard pre
rm "$o/bunt-comp"
pkg buntos-desktop 'deinstall ok config-files'
guard post
check "꾸러미를 지워도 알리지 않는다" 'quiet'
fresh_owned
pkg buntos-desktop 'install ok installed' "$o" "$o/bunt-comp"
guard pre
echo other >"$o/bunt-comp"
pkg buntos-desktop 'deinstall ok not-installed'
pkg evil 'install ok installed' "$o" "$o/bunt-comp"
guard post
check "앞에서 우리 꾸러미 것이던 파일을 다른 꾸러미가 넘겨받아도 알리지 않는다(앞뒤 어느 쪽이든 빼는 규칙)" 'quiet'
fresh_owned
guard pre
echo debian >"$o/bunt-comp"
pkg evil 'install ok installed' "$o" "$o/bunt-comp"
guard post
check "GUARD_OWNED에 없는 꾸러미가 손으로 덮은 파일을 덮으면 알린다" \
	'[[ $out == *"우리 파일을 바꿨다"* ]] && grep -qx "$o/bunt-comp" "$w/state/changed"'
fresh_owned
ln -s bunt-comp "$o/link"
pkg buntos-desktop 'install ok installed' "$o" "$o/bunt-comp" "$o/link" "$o/gone"
guard sums
check "꾸러미 목록의 고리와 없는 경로는 건너뛰고, 꾸러미 밖 파일은 잰다" \
	'[[ $out != *"$o/bunt-comp"* && $out == *"$o/bin"* && $rc == 0 ]]'

# install: 꾸러미가 돌린 경로(buntos-foot의 /usr/bin/foot)에 지역 돌리기를 더하지 않는다. 바이너리가 없어 refresh에서
# 멈추지만(의존성이 하나도 없다) 돌리기는 그 앞에서 끝난다
fresh_owned
echo ours >"$o/foot"
echo ours >"$o/os-release"
: >"$adm/diversions"
DPKG_ADMINDIR=$adm dpkg-divert --quiet --package buntos-foot --no-rename --divert "$o/foot.dpkg-dist" --add "$o/foot"
echo "GUARD_DIVERT=(\"$o/foot\" \"$o/os-release\")" >>"$w/etc/apt-guard.conf"
guard install
check "install은 꾸러미가 돌린 경로를 그대로 두고 다른 경로에는 지역 돌리기를 건다" \
	'[[ $out != *"돌리지 못했다"* && $(DPKG_ADMINDIR=$adm dpkg-divert --listpackage "$o/foot") == buntos-foot &&
	    $(DPKG_ADMINDIR=$adm dpkg-divert --listpackage "$o/os-release") == LOCAL ]]'
guard install
check "install을 다시 돌려도(지역 돌리기가 이미 있어도) 돌리기에서 멈추지 않는다" '[[ $out != *"돌리지 못했다"* ]]'

echo "== rollback"
guard rollback ../buntos-full
check "스냅숏 이름이 apt-YYYYMMDD-HHMMSS 꼴이 아니면 멈춘다" '[[ $rc != 0 && $out == *"꼴이다"* ]]'
guard rollback apt-2026121-010000
check "자리 수가 틀린 이름도 멈춘다" '[[ $rc != 0 && $out == *"꼴이다"* ]]'

# 루프 장치의 btrfs: 맨 위에 buntos-full(루트)과 스냅숏 하나. 루트를 $w/rootmnt에 붙여 apt-guard의 루트로 준다
truncate -s 300M "$w/disk.img"
loop=$(losetup -f --show "$w/disk.img")
mkdir -p "$w/top" "$w/rootmnt"
boot=$w/boot_b
# 부트 이미지 흉내(머리 v4, 무작위 몸)
mkimg() {
	python3 -I - "$1" <<'EOF'
import os, struct, sys
head = bytearray(4096)
head[0:8] = b'ANDROID!'
struct.pack_into('<I', head, 40, 4)
open(sys.argv[1], 'wb').write(bytes(head) + os.urandom(100000))
EOF
}
# 계정 파일 넷: accounts_in <루트> <암호 표시> [더할 계정]
accounts_in() {
	local e=$1/etc
	mkdir -p "$e"
	printf 'root:x:0:0:root:/root:/bin/bash\nuser:x:1000:1000::/home/user:/bin/bash\n' >"$e/passwd"
	printf 'root:x:0:\nuser:x:1000:\n' >"$e/group"
	printf 'root:*::0:99999:7:::\nuser:$y$%s:20000:0:99999:7:::\n' "$2" >"$e/shadow"
	printf 'root:*::\nuser:!::\n' >"$e/gshadow"
	if [[ -n ${3:-} ]]; then
		printf '%s:x:1001:1001::/home/%s:/bin/bash\n' "$3" "$3" >>"$e/passwd"
		printf '%s:x:1001:\n' "$3" >>"$e/group"
		printf '%s:$y$N:20400:0:99999:7:::\n' "$3" >>"$e/shadow"
		printf '%s:!::\n' "$3" >>"$e/gshadow"
	fi
	chmod 640 "$e/shadow" "$e/gshadow"
}
# fresh2 <켜진 커널> : 스냅숏(apt-20261211-192144)에는 384 모듈만, 그 뒤 루트에 386을 깔고 boot_b에 구운 것처럼
fresh2() {
	grep -q " $w/rootmnt " /proc/mounts && umount "$w/rootmnt"
	mkfs.btrfs -q -f "$loop"
	mount -t btrfs "$loop" "$w/top"
	btrfs -q subvolume create "$w/top/buntos-full"
	local rr=$w/top/buntos-full
	mkdir -p "$rr/usr/lib/modules/7.2.12-tb375fc-384" "$rr/var/lib/buntos/boot"
	echo x >"$rr/usr/lib/modules/7.2.12-tb375fc-384/modules.dep"
	echo v1 >"$rr/marker"
	accounts_in "$rr" OLD
	mkdir -p "$w/top/snapshots"
	btrfs -q subvolume snapshot -r "$rr" "$w/top/snapshots/apt-20261211-192144"
	echo v2 >"$rr/marker"
	# 스냅숏 뒤에 암호를 바꾸고 계정 new를 만들었다
	accounts_in "$rr" NEW new
	mkdir -p "$rr/usr/lib/modules/7.2.12-tb375fc-386"
	echo x >"$rr/usr/lib/modules/7.2.12-tb375fc-386/modules.dep"
	# 386을 구웠다: boot_b 앞은 386, 이전 커널은 384(굽기 전 boot_b 전체)
	head -c 1048576 /dev/urandom >"$boot"
	mkimg "$w/k384.img"
	cp "$boot" "$rr/var/lib/buntos/boot/prev.img"
	"$(command -v dd)" if="$w/k384.img" of="$rr/var/lib/buntos/boot/prev.img" conv=notrunc 2>/dev/null
	printf 'build=384\nrelease=7.2.12-tb375fc-384\nsha256=%s\nprofile=dev\n' \
		"$(sha256sum <"$rr/var/lib/buntos/boot/prev.img" | cut -d' ' -f1)" >"$rr/var/lib/buntos/boot/prev.info"
	mkimg "$w/k386.img"
	"$(command -v dd)" if="$w/k386.img" of="$boot" conv=notrunc 2>/dev/null
	printf 'release=7.2.12-tb375fc-386\nbuild=386\nsha256=%s\nsize=%s\nprofile=dev\n' \
		"$(sha256sum <"$w/k386.img" | cut -d' ' -f1)" "$(stat -c %s "$w/k386.img")" >"$rr/var/lib/buntos/boot/cur.info"
	cp "$boot" "$w/boot_b.before"
	cp "$rr/var/lib/buntos/boot/prev.img" "$w/prev.before"
	umount "$w/top"
	mount -t btrfs -o subvol=buntos-full "$loop" "$w/rootmnt"
	echo 'console=tty0 root=PARTLABEL=buntos buntos.profile=dev' >"$w/cmdline"
	running=$1
	groot=$w/rootmnt
	# 보드 설정과 같은 훅. buntos-bootimg는 시험 값으로 루프 장치의 루트(붙인 곳)와 boot_b 파일을 본다
	printf '#!/bin/sh\nexec dash %s fit-root "$@"\n' "$bootimg" >"$w/hook"
	chmod +x "$w/hook"
	cat >"$w/etc/conf.d/50-board.conf" <<EOF
GUARD_ROLLBACK_HOOK=("$w/hook")
EOF
	genv=(BUNTOS_BOOTIMG_CMDLINE="$w/cmdline" BUNTOS_BOOTIMG_DIR="$w/rootmnt/var/lib/buntos/boot"
		BUNTOS_BOOTIMG_MODULES="$w/rootmnt/usr/lib/modules" BUNTOS_BOOTIMG_BOOT="$boot" BUNTOS_BOOTIMG_RELEASE="$running")
}
on_top() {
	local rc=0
	mount -t btrfs -o subvolid=5 "$loop" "$w/top"
	(cd "$w/top" && eval "$1") || rc=$?
	umount "$w/top"
	return $rc
}
fresh1

fresh2 7.2.12-tb375fc-384
guard rollback apt-20261211-192144
umount "$w/rootmnt"
check "꾸러미를 깐 뒤 다시 켜기 전에 되돌리면(켜진 384, boot_b 386): 성공한다" '[[ $rc == 0 && $out == *"다음 부팅부터"* ]]'
check "/home이 루트 안이면 /home도 그때로 돌아간다고 알린다" '[[ $out == *"/home도 그때로 돌아간다"* ]]'
check "그때 계정 파일은 옮기지 않는다(스냅숏의 것)" 'on_top "grep -q OLD buntos-full/etc/shadow && ! grep -q ^new: buntos-full/etc/passwd"'
check "그때 boot_b는 이전 커널 384다" 'cmp -s -n 104096 "$boot" "$w/k384.img"'
check "그때 루트는 스냅숏(v1)이고 옛 루트(v2)는 남는다" \
	'on_top "grep -qx v1 buntos-full/marker && grep -qx v2 buntos-full.before-rollback-*/marker"'

fresh2 7.2.12-tb375fc-386
guard rollback apt-20261211-192144
umount "$w/rootmnt"
check "386으로 다시 켠 뒤 되돌려도: boot_b는 384, 옛 루트의 이전 커널은 386" \
	'[[ $rc == 0 ]] && cmp -s -n 104096 "$boot" "$w/k384.img" &&
	 on_top "grep -qx release=7.2.12-tb375fc-386 buntos-full.before-rollback-*/var/lib/buntos/boot/prev.info"'

fresh2 7.2.12-tb375fc-386
umount "$w/rootmnt"
on_top 'rm buntos-full/var/lib/buntos/boot/prev.img'
mount -t btrfs -o subvol=buntos-full "$loop" "$w/rootmnt"
guard rollback apt-20261211-192144
umount "$w/rootmnt"
check "맞는 이전 커널이 없으면 멈추고 아무것도 바꾸지 않는다" \
	'[[ $rc != 0 && $out == *"되돌리지 않았다"* ]] && cmp -s "$boot" "$w/boot_b.before" &&
	 on_top "grep -qx v2 buntos-full/marker && ! ls -d buntos-full.before-* 2>/dev/null"'

# 스냅숏에도 지금 커널(386)의 모듈이 있으면(꾸러미 뒤에 뜬 스냅숏) 커널은 그대로 두고 루트만 돌린다
fresh2 7.2.12-tb375fc-386
umount "$w/rootmnt"
on_top 'btrfs -q subvolume delete snapshots/apt-20261211-192144 && btrfs -q subvolume snapshot -r buntos-full snapshots/apt-20261211-200000'
mount -t btrfs -o subvol=buntos-full "$loop" "$w/rootmnt"
guard rollback apt-20261211-200000
umount "$w/rootmnt"
check "스냅숏에 지금 커널의 모듈이 있으면 boot_b는 그대로 두고 루트만 돌린다" \
	'[[ $rc == 0 && $out == *"그대로 둔다"* ]] && cmp -s "$boot" "$w/boot_b.before"'

# 훅이 없는 루트(데스크톱)는 지금처럼 루트만 돌린다
fresh2 7.2.12-tb375fc-386
rm "$w/etc/conf.d/50-board.conf"
guard rollback apt-20261211-192144
umount "$w/rootmnt"
check "훅이 없으면 루트만 돌린다(boot_b는 건드리지 않는다)" '[[ $rc == 0 ]] && cmp -s "$boot" "$w/boot_b.before"'

echo "== rollback과 /home"
# @home을 만들어 루트의 /home에 붙인다(initramfs가 하는 것과 같다)
home_on() {
	umount "$w/rootmnt"
	on_top 'btrfs -q subvolume create @home && mkdir -p @home/user buntos-full/home'
	mount -t btrfs -o subvol=buntos-full "$loop" "$w/rootmnt"
	mount -t btrfs -o subvol=@home "$loop" "$w/rootmnt/home"
}
home_off() {
	umount "$w/rootmnt/home"
	umount "$w/rootmnt"
}
fresh2 7.2.12-tb375fc-386
home_on
guard rollback apt-20261211-192144
home_off
check "/home이 따로 붙었으면 /home과 계정은 그대로라고 알린다" '[[ $rc == 0 && $out == *"/home과 계정은 지금 그대로다"* ]]'
check "되돌린 루트의 계정 파일은 지금 것이다(바꾼 암호, 새 계정)" \
	'on_top "grep -q NEW buntos-full/etc/shadow && grep -q ^new: buntos-full/etc/passwd && grep -q ^new: buntos-full/etc/gshadow"'
check "옮긴 shadow의 권한은 640" 'on_top "[ \$(stat -c %a buntos-full/etc/shadow) = 640 ]"'
check "루트는 스냅숏(v1)이고 옛 루트(v2)와 그 계정은 남는다" \
	'on_top "grep -qx v1 buntos-full/marker && grep -q NEW buntos-full.before-rollback-*/etc/shadow"'
check "@home은 그대로다" 'on_top "[ -d @home/user ]"'

fresh2 7.2.12-tb375fc-386
home_on
printf 'root:x:0:\n' >"$w/rootmnt/etc/shadow"
guard rollback apt-20261211-192144
home_off
check "지금 계정 파일이 이상하면 되돌리기는 하되 계정은 그때로 돌아간다고 알린다" \
	'[[ $rc == 0 && $out == *"계정 파일을 옮기지 못했다"* && $out == *"/home은 지금 그대로지만 계정과 암호는 그때로 돌아간다"* ]]'
check "그때 되돌린 루트의 계정 파일은 스냅숏의 것이다" \
	'on_top "grep -q OLD buntos-full/etc/shadow && ! grep -q ^new: buntos-full/etc/passwd && ! ls -A buntos-full/etc | grep -q buntos-carry"'

fresh2 7.2.12-tb375fc-386
home_on
guard_accounts=$accounts
accounts=$w/no-such-accounts.sh
guard rollback apt-20261211-192144
accounts=$guard_accounts
home_off
check "라이브러리가 없으면 계정은 그때로 돌아간다고 알린다" \
	'[[ $rc == 0 && $out == *"계정과 암호는 그때로 돌아간다"* ]] && on_top "grep -q OLD buntos-full/etc/shadow"'
groot=''

echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

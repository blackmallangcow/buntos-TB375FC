#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 커널 꾸러미(../package.sh, 꾸러미 스크립트 postinst·prerm·postrm, 2026-12-11)의 시험. 커널 빌드도 기기도 없이 돈다.
# 1) 만들기: 가짜 모듈과 두 프로필의 가짜 부트 이미지(머리 v4)로 꾸러미를 만들고 이름, 판, 내용(색인과 build 고리를 뺐는지,
#    이미지와 boot.info가 그대로인지, 권한과 소유자, md5sums), 꾸러미 스크립트를 본다. 같은 입력이면 같은 .deb가 나오고,
#    같은 이름의 다른 꾸러미는 만들지 않는다. 잘못된 입력(프로필, 판, 해시, 크기, 머리, 모듈)은 막는다
# 2) dpkg로 깔고 지우기(통합): dpkg --root … --force-script-chrootless로 다른 루트에 깐다. 이때 DPKG_ROOT가 있어 꾸러미
#    스크립트가 굽지 않아야 하고(이미지 빌드와 같은 길), depmod는 그 루트에만 돌고, 지우면 색인과 폴더까지 치운다
# 3) 기기 길(통합): 꾸러미에서 꺼낸 스크립트를 진짜 buntos-bootimg(../../../bsp/.../usr/sbin)와 이어 돌린다. boot_b는
#    보통 파일, 모듈과 명령줄은 임시 디렉터리다. 프로필 고르기, 새 판만 굽기, 지우기 막기를 본다
# root가 아니어도 돈다. 바뀐 곳(2026-12-11, 맥 빌드 VM): 처음에는 dpkg가 root를 요구해 sudo 없이 돌리면 2)의 여섯이
# 실패했다. 다른 루트에 까는 시험이라 --force-not-root를 준다. depmod는 PATH 앞의 대역이 부른 인자를 적는다.
# 사용법: package/test.sh
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀고, 그 안에서 읽는 값은 안 쓰는 것처럼 보인다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
pkg=$here/../package.sh
tool=$(cd "$here/../../../bsp/lenovo-tb375fc/mkosi.extra/usr/sbin" && pwd)/buntos-bootimg
# shellcheck source-path=SCRIPTDIR source=../test-kernel/build-checks.sh
. "$here/../test-kernel/build-checks.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for t in dpkg-deb python3 sha256sum dash shellcheck; do
	command -v "$t" >/dev/null || { echo "$t이 없다" >&2; exit 1; }
done

pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }
check() {
	local _ok=0
	eval "$2" || _ok=1
	if [[ $_ok == 0 ]]; then ok "$1"; else bad "$1 ($2)"; fi
}

rel=7.2.12-tb375fc-385
name=buntos-tb375fc-kernel-385
deb=$work/out/${name}_7.2.12-385_arm64.deb

# 부트 이미지 흉내(bootimg-test.sh와 같다): 머리 v4와 무작위 몸. mkimg <파일> <몸 크기> [머리 판]
mkimg() {
	python3 -I - "$@" <<'EOF'
import os, struct, sys
path, size = sys.argv[1], int(sys.argv[2])
ver = int(sys.argv[3]) if len(sys.argv) > 3 else 4
head = bytearray(4096)
head[0:8] = b'ANDROID!'
struct.pack_into('<I', head, 40, ver)
open(path, 'wb').write(bytes(head) + os.urandom(size))
EOF
}

# 입력을 처음 상태로: modules_install의 꼴과 build-test.sh가 내는 두 프로필
fresh_inputs() {
	rm -rf "$work/mods" "$work/img" "$work/out"
	local m=$work/mods/lib/modules/$rel
	mkdir -p "$m/kernel/drivers/x" "$work/img"
	head -c 5000 /dev/urandom >"$m/kernel/drivers/x/x.ko.xz"
	printf 'kernel/drivers/x/x.ko\n' >"$m/modules.order"
	printf 'kernel/fs/y.ko\n' >"$m/modules.builtin"
	: >"$m/modules.builtin.modinfo"
	printf 'kernel/drivers/x/x.ko.xz:\n' >"$m/modules.dep"
	printf 'alias x x\n' >"$m/modules.alias"
	ln -s /nonexistent/out "$m/build"
	touch -d '2026-12-11 12:00:00' "$m/modules.order"
	mkimg "$work/img/boot.img" 200000
	mkimg "$work/img/boot-release.img" 200000
	write_boot_info "$work/img/boot.img" "$rel" dev cb22d30 >"$work/img/boot.info"
	write_boot_info "$work/img/boot-release.img" "$rel" release cb22d30 >"$work/img/boot-release.info"
}

run_pkg() {
	set +e
	out=$("$pkg" --images "$work/img" --modules "$work/mods" --out "$work/out" 2>"$work/err")
	rc=$?
	err=$(tail -n 1 "$work/err")
	set -e
}

echo "1. 만들기"
fresh_inputs
run_pkg
check "꾸러미를 만든다" '[[ $rc == 0 && -s $deb ]]'
field() { dpkg-deb -f "$deb" "$1"; }
check "이름·판·아키텍처" '[[ $(field Package) == "$name" && $(field Version) == 7.2.12-385 && $(field Architecture) == arm64 ]]'
check "depmod가 든 kmod에 기댄다" '[[ $(field Depends) == kmod ]]'
check "설치 크기를 적는다" '[[ $(field Installed-Size) =~ ^[0-9]+$ ]]'
rm -rf "$work/x"
dpkg-deb -R "$deb" "$work/x"
b=$work/x/usr/lib/buntos/boot/$rel
check "두 프로필의 이미지가 바이트까지 그대로" \
	'cmp -s "$b/boot-dev.img" "$work/img/boot.img" && cmp -s "$b/boot-release.img" "$work/img/boot-release.img"'
check "boot.info도 그대로(buntos-bootimg가 해시를 맞댄다)" \
	'cmp -s "$b/boot-dev.info" "$work/img/boot.info" && cmp -s "$b/boot-release.info" "$work/img/boot-release.info"'
m=$work/x/usr/lib/modules/$rel
check "모듈과 목록은 넣는다" '[[ -f $m/kernel/drivers/x/x.ko.xz && -f $m/modules.order && -f $m/modules.builtin && -f $m/modules.builtin.modinfo ]]'
check "depmod 색인과 build 고리는 빼다" '[[ ! -e $m/modules.dep && ! -e $m/modules.alias && ! -L $m/build ]]'
list=$(dpkg-deb -c "$deb")
check "소유자는 모두 root/root" '! grep -v " root/root " <<<"$list"'
check "파일은 0644, 디렉터리는 0755" \
	'! grep -E "^-" <<<"$list" | grep -v "^-rw-r--r-- " && ! grep -E "^d" <<<"$list" | grep -v "^drwxr-xr-x "'
check "md5sums가 맞다" '(cd "$work/x" && md5sum --quiet -c DEBIAN/md5sums)'
for s in postinst prerm postrm; do
	check "$s: 판 이름이 들어가고 실행 권한이 있다" \
		'grep -qx "rel=$rel" "$work/x/DEBIAN/$s" && ! grep -q @RELEASE@ "$work/x/DEBIAN/$s" && [[ -x $work/x/DEBIAN/$s ]]'
done
check "꾸러미 스크립트가 shellcheck를 지난다" 'shellcheck -s sh "$work/x/DEBIAN/postinst" "$work/x/DEBIAN/prerm" "$work/x/DEBIAN/postrm"'

cp "$deb" "$work/first.deb"
rm -f "$deb"
touch "$work/img/boot.img" "$work/img/boot.info"
run_pkg
check "같은 입력이면 바이트까지 같은 꾸러미(파일 시각이 달라도)" '[[ $rc == 0 ]] && cmp -s "$deb" "$work/first.deb"'
run_pkg
check "같은 꾸러미가 이미 있으면 그대로 두고 0" '[[ $rc == 0 && $out == *"이미 같은 내용"* ]]'
mkimg "$work/img/boot.img" 200000
write_boot_info "$work/img/boot.img" "$rel" dev cb22d30 >"$work/img/boot.info"
run_pkg
check "같은 이름의 다른 꾸러미는 만들지 않는다" '[[ $rc != 0 && $err == *"바꾸지 않는다"* ]] && cmp -s "$deb" "$work/first.deb"'

refuse() { # refuse <설명> <기대 오류 글귀>  (입력은 미리 망가뜨려 둔다)
	rm -rf "$work/out"
	run_pkg
	if [[ $rc != 0 && $err == *"$2"* && ! -e $work/out/${name}_7.2.12-385_arm64.deb ]]; then
		ok "막는다: $1"
	else
		bad "막는다: $1 (rc=$rc, $err)"
	fi
}
fresh_inputs
rm "$work/img/boot-release.img"
refuse "출시용 이미지가 없다" "boot-release.img이 없다"
fresh_inputs
write_boot_info "$work/img/boot-release.img" 7.2.12-tb375fc-386 release cb22d30 >"$work/img/boot-release.info"
refuse "두 프로필의 커널이 다르다" "두 프로필의 커널이 다르다"
fresh_inputs
write_boot_info "$work/img/boot.img" "$rel" release cb22d30 >"$work/img/boot.info"
refuse "개발용 자리에 출시용 이미지" "프로필이 dev가 아니다"
fresh_inputs
for r in 7.2.12-tb375fc-38a '7.2.12-tb375fc-385;rm' 7.2.12-tb375fc-0 7.2.12-generic-385 ../385; do
	write_boot_info "$work/img/boot.img" "$r" dev cb22d30 >"$work/img/boot.info"
	refuse "판 이름 '$r'" "우리 커널 것이 아니다"
done
fresh_inputs
printf 'X' | dd of="$work/img/boot.img" bs=1 seek=5000 conv=notrunc 2>/dev/null
refuse "이미지 해시가 boot.info와 다르다" "해시가"
fresh_inputs
head -c 100 /dev/urandom >>"$work/img/boot-release.img"
refuse "크기가 boot.info와 다르다" "크기가"
fresh_inputs
mkimg "$work/img/boot.img" 200000 3
write_boot_info "$work/img/boot.img" "$rel" dev cb22d30 >"$work/img/boot.info"
refuse "머리 판이 4가 아니다" "머리 판이 4가 아니다"
fresh_inputs
rm -r "$work/mods/lib/modules/$rel"
refuse "모듈 폴더가 없다" "modules.order가 없다"
fresh_inputs
find "$work/mods" -name '*.ko*' -delete
refuse "모듈이 없다" "모듈(.ko)이 없다"

echo "2. dpkg로 깔고 지우기(다른 루트, DPKG_ROOT)"
fresh_inputs
run_pkg
r=$work/root
mkdir -p "$r/var/lib/dpkg/info" "$r/var/lib/dpkg/updates" "$r/usr/lib" "$work/fakebin"
# 기대는 kmod는 깔려 있는 것으로 적는다. Multi-Arch: foreign이라 클라우드(amd64)의 dpkg에서도 arm64 꾸러미의 기댐을 채운다
printf 'Package: kmod\nStatus: install ok installed\nVersion: 34-1\nArchitecture: all\nMulti-Arch: foreign\nMaintainer: x\nDescription: x\n' \
	>"$r/var/lib/dpkg/status"
: >"$r/var/lib/dpkg/info/kmod.list"
ln -s usr/lib "$r/lib"
# depmod 대역: 인자를 적고, -b 루트의 모듈 폴더에 색인을 만든다. buntos-bootimg 대역: 불리면 적는다(불리면 안 된다)
cat >"$work/fakebin/depmod" <<EOF
#!/bin/sh
echo "\$*" >>"$work/depmod.calls"
while [ \$# -gt 1 ]; do [ "\$1" = -b ] && base=\$2; shift; done
echo x >"\$base/usr/lib/modules/\$1/modules.dep"
EOF
printf '#!/bin/sh\necho "$*" >>%s\n' "$work/bootimg.calls" >"$work/fakebin/buntos-bootimg"
chmod +x "$work/fakebin/depmod" "$work/fakebin/buntos-bootimg"
rm -f "$work/depmod.calls" "$work/bootimg.calls"
# 클라우드(amd64)에서도 돌게 아키텍처는 보지 않는다(빌드 VM은 arm64라 같다)
dpkgr() { PATH="$work/fakebin:$PATH" dpkg --root="$r" --force-script-chrootless --force-architecture --force-not-root --log=/dev/null "$@"; }
set +e
dpkgr -i "$deb" >"$work/dpkg.out" 2>&1
rc=$?
set -e
check "dpkg -i가 0으로 끝난다" '[[ $rc == 0 ]] || { cat "$work/dpkg.out"; false; }'
check "설치됨으로 적힌다" '[[ $(dpkg --root="$r" -s "$name" 2>/dev/null | sed -n "s/^Status: //p") == "install ok installed" ]]'
check "파일이 그 루트에 깔린다" '[[ -s $r/usr/lib/buntos/boot/$rel/boot-release.img && -f $r/usr/lib/modules/$rel/kernel/drivers/x/x.ko.xz ]]'
check "depmod는 그 루트를 기준으로 그 판만" '[[ $(cat "$work/depmod.calls") == "-a -b $r $rel" ]]'
check "DPKG_ROOT이면 굽지 않는다(buntos-bootimg를 부르지 않는다)" '[[ ! -e $work/bootimg.calls ]] && grep -q "굽지 않는다" "$work/dpkg.out"'
set +e
dpkgr -r "$name" >"$work/dpkg.out" 2>&1
rc=$?
set -e
check "dpkg -r이 0으로 끝난다(DPKG_ROOT이면 지우기를 막지 않는다)" '[[ $rc == 0 && ! -e $work/bootimg.calls ]]'
check "지우면 색인과 모듈 폴더까지 치운다" '[[ ! -e $r/usr/lib/modules/$rel && ! -e $r/usr/lib/buntos/boot/$rel ]]'
check "dpkg가 비지 않은 폴더를 못 지웠다고 하지 않는다" '! grep -q "not empty" "$work/dpkg.out"'

echo "3. 기기 길(꾸러미 스크립트 + 진짜 buntos-bootimg)"
# boot_b에는 384, 모듈은 384·385(depmod 뒤), 켜진 커널 384
x=$work/x
d=$work/dev
dev_fresh() {
	rm -rf "$d"
	mkdir -p "$d/state" "$d/bin" "$d/modules"
	for v in 384 385; do
		mkdir -p "$d/modules/7.2.12-tb375fc-$v"
		echo x >"$d/modules/7.2.12-tb375fc-$v/modules.dep"
	done
	head -c 1048576 /dev/urandom >"$d/boot_b"
	cp "$d/boot_b" "$d/boot_b.before"
	printf '#!/bin/sh\necho "$*" >>%s\n' "$d/depmod.calls" >"$d/bin/depmod"
	ln -s "$tool" "$d/bin/buntos-bootimg"
	chmod +x "$d/bin/depmod"
	cmdline='console=tty0 root=PARTLABEL=buntos rootflags=subvol=buntos-full rw'
	running=7.2.12-tb375fc-384
}
# 꾸러미 스크립트 하나. out, err, rc에 담는다
script() {
	echo "$cmdline" >"$d/cmdline"
	set +e
	out=$(env -u DPKG_ROOT PATH="$d/bin:$PATH" BUNTOS_BOOTIMG_CMDLINE="$d/cmdline" BUNTOS_BOOTIMG_DIR="$d/state" \
		BUNTOS_BOOTIMG_MODULES="$d/modules" BUNTOS_BOOTIMG_BOOT="$d/boot_b" BUNTOS_BOOTIMG_RELEASE="$running" \
		BUNTOS_BOOTIMG_KERNELS="$x/usr/lib/buntos/boot" BUNTOS_BOOTIMG_PROFILE="$d/boot-profile" \
		dash "$x/DEBIAN/$1" "${@:2}" 2>"$d/err")
	rc=$?
	err=$(tail -n 1 "$d/err")
	set -e
}
head_is() { cmp -s -n 204096 "$d/boot_b" "$1"; }
dpkg-deb -R "$deb" "$x.new" && rm -rf "$x" && mv "$x.new" "$x"

dev_fresh
cmdline="$cmdline buntos.profile=dev buntos.usbdebug=1"
script postinst configure
check "개발용으로 켜진 기기: 개발용 이미지를 굽는다" '[[ $rc == 0 ]] && head_is "$x/usr/lib/buntos/boot/$rel/boot-dev.img"'
check "depmod를 그 판으로 먼저 돌린다" '[[ $(cat "$d/depmod.calls") == "-a -b / $rel" ]]'
check "cur.info는 385·dev, prev.info는 384·dev와 굽기 전 boot_b" \
	'grep -qx profile=dev "$d/state/cur.info" && grep -qx release=$rel "$d/state/cur.info" &&
	 grep -qx release=7.2.12-tb375fc-384 "$d/state/prev.info" && grep -qx profile=dev "$d/state/prev.info" &&
	 cmp -s "$d/state/prev.img" "$d/boot_b.before"'
cp "$d/boot_b" "$d/boot_b.after"
script postinst configure
check "다시 configure하면(같은 꾸러미) 그대로 둔다" '[[ $rc == 0 && $out == *"이미"* ]] && cmp -s "$d/boot_b" "$d/boot_b.after"'
# prerm이 지우는 색인은 DPKG_ROOT가 없으면 진짜 /usr/lib/modules에 있어 여기서는 막는지만 본다(지우기는 2에서 본다)
script prerm remove
check "boot_b에 구운 커널의 꾸러미는 지우지 못한다" '[[ $rc != 0 && $err == *"boot_b에 구운 커널"* ]]'

dev_fresh
cmdline="$cmdline buntos.profile=release"
script postinst configure
check "출시용으로 켜진 기기: 출시용 이미지를 굽는다" '[[ $rc == 0 ]] && head_is "$x/usr/lib/buntos/boot/$rel/boot-release.img"'

dev_fresh
cmdline="$cmdline buntos.usbdebug=1"
script postinst configure
check "프로필 낱말이 없던 개발용 커널(#385까지): usbdebug로 개발용" '[[ $rc == 0 ]] && head_is "$x/usr/lib/buntos/boot/$rel/boot-dev.img"'

dev_fresh
cmdline="$cmdline buntos.profile=dev buntos.usbdebug=1"
printf '# 이 기기는 출시용으로 굽는다\nrelease\n' >"$d/boot-profile"
script postinst configure
check "/etc/buntos/boot-profile이 켜진 프로필보다 앞선다" '[[ $rc == 0 ]] && head_is "$x/usr/lib/buntos/boot/$rel/boot-release.img"'

dev_fresh
echo releas >"$d/boot-profile"
script postinst configure
check "설정 값이 틀리면 짐작하지 않고 실패한다(굽지 않는다)" '[[ $rc != 0 && $err == *"release나 dev"* ]] && cmp -s "$d/boot_b" "$d/boot_b.before"'

dev_fresh
running=7.2.12-tb375fc-386
mkdir -p "$d/modules/7.2.12-tb375fc-386" && echo x >"$d/modules/7.2.12-tb375fc-386/modules.dep"
script postinst configure
check "켜진 커널(386)보다 옛 꾸러미는 굽지 않고 굽는 명령을 알린다" \
	'[[ $rc == 0 && $out == *"buntos-bootimg install"*boot-release.img* ]] && cmp -s "$d/boot_b" "$d/boot_b.before"'
script prerm remove
check "쓰지 않는 옛 커널의 꾸러미는 지울 수 있다" '[[ $rc == 0 ]]'

dev_fresh
running=7.2.12-generic-1
script postinst configure
check "우리 커널로 켜지지 않은 기계(빌드 VM): 굽지 않고 0" \
	'[[ $rc == 0 && $out == *"켜진 buntOS가 아니라"* ]] && cmp -s "$d/boot_b" "$d/boot_b.before"'

dev_fresh
rm "$d/bin/buntos-bootimg"
printf '#!/bin/sh\necho "사용법: buntos-bootimg status | install <boot.img> <boot.info>" >&2\nexit 2\n' >"$d/bin/buntos-bootimg"
chmod +x "$d/bin/buntos-bootimg"
script postinst configure
check "옛 buntos-bootimg(kernel-installed를 모름): 굽지 않고 알리며 0" \
	'[[ $rc == 0 && $err == *"옛 판이라"* ]] && cmp -s "$d/boot_b" "$d/boot_b.before"'
script prerm remove
check "옛 buntos-bootimg면 지우기를 막는다(지워도 되는지 모른다)" '[[ $rc != 0 ]]'
printf '#!/bin/sh\necho "buntos-bootimg: boot_b 파티션을 찾지 못했다" >&2\nexit 1\n' >"$d/bin/buntos-bootimg"
script postinst configure
check "buntos-bootimg가 실패하면 postinst도 실패한다(꾸러미가 설정되지 않은 채 남는다)" '[[ $rc == 1 ]]'

echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

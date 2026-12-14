#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# buntos-factory(../mkosi.extra/usr/sbin/buntos-factory)의 시험(2026-12-12, 설치기·복구 설계안 4.1b절). 기기 없이 돈다.
# 루프 장치에 btrfs를 만들고 루트 서브볼륨 buntos-full을 붙인다(지금 기기와 같은 배치, boot.conf default=buntos-full).
# - receive: 진짜 btrfs send로 만든 흐름을 받는다. 해시·크기 틀림, 잘린 흐름, 쓰레기, 여유 부족, 서브볼륨 둘, 쓸 수 없는
#   이미지(모듈·부트 이미지·판 이름), 옛 판 갈기, 같은 판 다시 받기, 멈춘 receive의 찌꺼기. 쓸 수 없는 것을 받아도 있던 판은 그대로인지
# - firmware: dpkg-query만 흉내 낸다(꾸러미가 가진 파일 목록). 꾸러미에 없는 파일만, 링크·빈 칸 이름도, 목록 해시, 다시 돌리기,
#   거절할 때 옛 firmware/가 그대로인지
# - try: 한 번 켜 보기(trial)를 적고, bootconf.sh로 켜기와 boot-ok를 흉내 내 그다음 켜기가 원래 루트인지 본다
# - 끝으로 buntos-recovery가 있으면(cargo build -p buntos-recovery), 이 도구가 마련한 맨 위에서 recovery-action probe·factory를
#   돌려 공장 초기화까지 잇는다(통합)
# 루트 권한이 필요하다(루프 장치와 mount). 맥 빌드 VM에서는 sudo로 돌린다.
# 사용법: bsp/lenovo-tb375fc/initramfs/factory-test.sh [도구를 돌릴 셸, 기본 dash(기기의 /bin/sh)] [--bin buntos-recovery 경로]
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀어, 그 안에서만 쓰는 값이 있다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../../.." && pwd)
tool=$here/../mkosi.extra/usr/sbin/buntos-factory
action=$here/../mkosi.extra/usr/libexec/buntos/recovery-action
bootconf=$here/../mkosi.extra/usr/lib/buntos/bootconf.sh
sh_under_test=dash
rbin=$repo/target/debug/buntos-recovery
while [[ $# -gt 0 ]]; do
	case $1 in
	--bin) rbin=$2; shift 2 ;;
	*) sh_under_test=$1; shift ;;
	esac
done
[[ $(id -u) == 0 ]] || { echo "루트 권한이 필요하다(루프 장치와 mount)" >&2; exit 1; }
for t in "$sh_under_test" mkfs.btrfs btrfs losetup findmnt flock sha256sum; do
	command -v "$t" >/dev/null || { echo "$t이 없다" >&2; exit 1; }
done
real_cp=$(command -v cp)

w=$(mktemp -d)
loop='' holder=''
cleanup() {
	set +e
	[[ -n $holder ]] && kill "$holder" 2>/dev/null
	wait 2>/dev/null
	awk -v w="$w" 'index($5, w "/") == 1 { print $5 }' /proc/self/mountinfo | sort -r | while read -r m; do
		umount -l "$m"
	done
	[[ -n $loop ]] && losetup -d "$loop"
	rm -rf "$w"
}
trap cleanup EXIT
cd "$w"

pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }
check() {
	local _ok=0
	eval "$2" || _ok=1
	if [[ $_ok == 0 ]]; then ok "$1"; else bad "$1 ($2) — out: ${out:-}"; fi
}

top=$w/top   # 시험이 따로 붙인 맨 위
r=$w/rootmnt # 기기의 /
mkdir -p "$top" "$r" "$w/bin" "$w/run"
truncate -s 1G "$w/disk"
loop=$(losetup -f --show "$w/disk")
mkfs.btrfs -q "$loop"
mount -t btrfs -o subvolid=5 "$loop" "$top"
btrfs -q subvolume create "$top/buntos-full"
printf '# 시험\ndefault=buntos-full\npending=0\n' >"$top/boot.conf"
mount -t btrfs -o subvol=buntos-full "$loop" "$r"
# 보낼 이미지를 만드는 자리(맨 위의 src/. 통합 시험의 공장 초기화가 지운다)
src=$top/src
mkdir -p "$src"

# 기기의 /usr/lib/firmware: 꾸러미 것(owned.bin, 옛 /lib/firmware 경로로 적힌 legacy/old.bin)과 손으로 넣은 것
fw=$r/usr/lib/firmware
mkdir -p "$fw/mediatek" "$fw/lenovo/tb375fc" "$fw/legacy" "$r/root/.ssh" "$r/var/lib/dpkg"
echo packaged >"$fw/mediatek/owned.bin"
echo legacy >"$fw/legacy/old.bin"
head -c 4096 /dev/urandom >"$fw/mediatek/WIFI_RAM_CODE_soc7_0.bin"
head -c 2048 /dev/urandom >"$fw/lenovo/tb375fc/wifi-nvram.bin"
echo amp >"$fw/lenovo/tb375fc/with space.bin"
chmod 0600 "$fw/lenovo/tb375fc/wifi-nvram.bin"
ln -s WIFI_RAM_CODE_soc7_0.bin "$fw/mediatek/link.bin"
# 바뀐 곳(2026-12-13 기기 공장 초기화가 멈춤): update-alternatives가 만든 링크. 어느 꾸러미도 갖지 않지만 옮기지 않는다
ln -s /etc/alternatives/regulatory.db "$fw/regulatory.db"
echo 'ssh-ed25519 AAAA factory-test' >"$r/root/.ssh/authorized_keys"
chmod 0644 "$r/root/.ssh/authorized_keys"

# 흉내: dpkg-query(꾸러미가 가진 파일), id(root가 아닌 경우), cp(복사 실패)
cat >"$w/bin/dpkg-query" <<EOF
#!/bin/sh
[ "\$1" = "--admindir=$r/var/lib/dpkg" ] || { echo "dpkg-query: unexpected \$1" >&2; exit 9; }
case \${FAKE_DPKG:-} in
fail) echo "dpkg-query: fake failure" >&2; exit 2 ;;
all) (cd "$fw" && find . -mindepth 1 -printf ' /usr/lib/firmware/%P\n'); exit 0 ;;
esac
printf ' /.\n /usr/lib/firmware\n /usr/lib/firmware/mediatek\n /usr/lib/firmware/mediatek/owned.bin\n /lib/firmware/legacy/old.bin\n /usr/bin/true\n'
EOF
printf '#!/bin/sh\n[ "$1" = -u ] && [ -n "${FAKE_UID:-}" ] && { echo "$FAKE_UID"; exit 0; }\nexec /usr/bin/id "$@"\n' >"$w/bin/id"
# FAKE_CP=corrupt: 복사한 뒤 -t 자리의 파일 하나를 바꾼다(복사본을 원본 해시로 맞대는지)
cat >"$w/bin/cp" <<EOF
#!/bin/sh
[ "\${FAKE_CP:-}" = fail ] && { echo "cp: fake failure" >&2; exit 1; }
"$real_cp" "\$@" || exit
[ "\${FAKE_CP:-}" = corrupt ] || exit 0
while [ \$# -gt 0 ]; do
	[ "\$1" = -t ] && { echo x >>"\$2/lenovo/tb375fc/with space.bin"; exit 0; }
	shift
done
EOF
chmod +x "$w/bin/dpkg-query" "$w/bin/id" "$w/bin/cp"
echo 'console=ttyS0 buntos.profile=dev' >"$w/cmdline.dev"
echo 'console=ttyS0 buntos.profile=release' >"$w/cmdline.release"
cp "$w/cmdline.dev" "$w/cmdline"
# trial을 모르는 옛 bootconf.sh(함수를 뺀 사본)
sed '/^bootconf_set_trial()/,/^}/d' "$bootconf" >"$w/bootconf-old.sh"

release=7.2.12-tb375fc-389
fb() {
	env PATH="$w/bin:$PATH" BUNTOS_FACTORY_ROOT="$r" BUNTOS_FACTORY_RUN="$w/run" \
		BUNTOS_FACTORY_BOOTCONF="${lib_under_test:-$bootconf}" BUNTOS_FACTORY_CMDLINE="$w/cmdline" \
		BUNTOS_FACTORY_RELEASE="$release" "$sh_under_test" "$tool" "$@"
}
run() { out=$(fb "$@" 2>&1) && rc=0 || rc=$?; }
# 흐름 파일을 받는다. $1 흐름, $2 해시(기본 진짜), $3 크기(기본 진짜)
recv() {
	local h s
	h=${2:-$(sha256sum <"$1" | cut -d' ' -f1)}
	s=${3:-$(stat -c %s "$1")}
	out=$(fb receive "$h" "$s" <"$1" 2>&1) && rc=0 || rc=$?
}

# 이미지 하나를 만들어 흐름으로 낸다. $1 판, $2 커널 판, 나머지는 망가뜨릴 것:
# no-modules, no-release-img, version=<값>, kernel=<값>, old-bootconf
mkimage() {
	local name=$1 k=$2 s=$src/$1 opt
	shift 2
	btrfs -q subvolume create "$s"
	mkdir -p "$s/usr/lib/buntos/boot/$k" "$s/usr/lib/modules/$k" "$s/usr/lib/firmware/mediatek" "$s/etc"
	printf 'version=%s\ncommit=%s\nkernel=%s\n' "$name" "${name#*-}" "$k" >"$s/usr/lib/buntos/image.info"
	echo "kernel/x.ko:" >"$s/usr/lib/modules/$k/modules.dep"
	head -c 300000 /dev/urandom >"$s/usr/lib/buntos/boot/$k/boot-dev.img"
	head -c 300000 /dev/urandom >"$s/usr/lib/buntos/boot/$k/boot-release.img"
	cp "$bootconf" "$s/usr/lib/buntos/bootconf.sh"
	echo "image packaged" >"$s/usr/lib/firmware/mediatek/owned.bin"
	# 바뀐 곳(2026-12-13): 이미지에도 firmware/와 같은 이름의 링크가 있다(기기에서 busybox cp -a가 덮지 못해 공장 초기화가 멈췄다)
	ln -s owned.bin "$s/usr/lib/firmware/mediatek/link.bin"
	ln -s /etc/alternatives/regulatory.db "$s/usr/lib/firmware/regulatory.db"
	echo "$name" >"$s/marker"
	for opt; do
		case $opt in
		no-modules) rm -r "$s/usr/lib/modules/$k" ;;
		no-release-img) rm "$s/usr/lib/buntos/boot/$k/boot-release.img" ;;
		version=* | kernel=*) sed -i "s|^${opt%%=*}=.*|$opt|" "$s/usr/lib/buntos/image.info" ;;
		old-bootconf) cp "$w/bootconf-old.sh" "$s/usr/lib/buntos/bootconf.sh" ;;
		esac
	done
	btrfs property set -ts "$s" ro true
	btrfs send -q -f "$w/$name.stream" "$s"
}

is_subvol() { [[ -d $1 && $(stat -c %i "$1") == 256 ]]; }
ro_of() { btrfs property get -ts "$1" ro; }
images() { find "$top/images" -mindepth 1 -maxdepth 1 -printf '%f\n' 2>/dev/null | LC_ALL=C sort | tr '\n' ' '; }
conf() { grep -v '^#' "$top/boot.conf" | tr '\n' ' '; }
says() { case $out in *"$1"*) true ;; *) false ;; esac; }

K1=7.2.12-tb375fc-388 K2=$release
mkimage 20261213-aaaaaaa "$K1"
mkimage 20261214-bbbbbbb "$K2"
mkimage 20261215-nomods "$K2" no-modules
mkimage 20261215-norel "$K2" no-release-img
mkimage 20261215-badver "$K2" version=20261215-other
mkimage 20261215-badkern "$K2" "kernel=../x"
mkimage 20261216-oldlib "$K2" old-bootconf
btrfs send -q -f "$w/two.stream" "$src/20261213-aaaaaaa" "$src/20261214-bbbbbbb"
head -c "$(($(stat -c %s "$w/20261214-bbbbbbb.stream") / 2))" "$w/20261214-bbbbbbb.stream" >"$w/half.stream"
head -c 100000 /dev/urandom >"$w/junk.stream"
A=20261213-aaaaaaa B=20261214-bbbbbbb

echo "== status (빈 맨 위)"
run status
check "status: 이미지·펌웨어가 없고 공장 초기화가 안 된다" \
	'[ $rc = 0 ] && says "images/: none" && says "firmware/: none" && says "factory reset: not available" && says "/ is buntos-full"'
check "status: 맨 위를 읽기만 하고 자리를 치운다" '[ ! -e "$top/images" ] && [ -z "$(ls "$w/run")" ] && ! grep -q " $w/run/" /proc/mounts'

echo "== receive: 거절"
h=$(sha256sum <"$w/$A.stream" | cut -d' ' -f1)
s=$(stat -c %s "$w/$A.stream")
for args in "${h:1} $s" "${h^^} $s" "${h:1}g $s" "$h 0" "$h 012" "$h 1x" "$h" "$h $s extra" "$h 1234567890123456"; do
	# shellcheck disable=SC2086 # 인자를 낱말로 나눈다
	out=$(fb receive $args <"$w/$A.stream" 2>&1) && rc=0 || rc=$?
	[[ $rc == 2 ]] || bad "receive $args: rc $rc"
done
check "receive: 잘못된 해시·크기·인자 아홉 가지는 사용법(2), 맨 위에 아무것도 만들지 않는다" '[ ! -e "$top/images" ]'
recv "$w/$A.stream" "$(printf '%064d' 0)"
check "receive: 해시가 다르면 지운다" '[ $rc = 1 ] && says "does not match" && [ -z "$(images)" ]'
recv "$w/$A.stream" "" "$((s + 1))"
check "receive: 크기가 다르면 지운다" '[ $rc = 1 ] && says "bytes, not" && [ -z "$(images)" ]'
recv "$w/$A.stream" "" "$((s / 2))"
check "receive: 말한 크기보다 긴 흐름은 그 크기 + 1바이트까지만 읽고 거절한다" \
	'[ $rc = 1 ] && [ -z "$(images)" ] && { says "got $((s / 2 + 1)) bytes" || says "btrfs receive failed"; }'
recv "$w/half.stream"
check "receive: 잘린 흐름은 btrfs receive가 실패하고 남기지 않는다" '[ $rc = 1 ] && says "btrfs receive failed" && [ -z "$(images)" ]'
recv "$w/junk.stream"
check "receive: 쓰레기 흐름도 남기지 않는다" '[ $rc = 1 ] && [ -z "$(images)" ]'
recv "$w/$A.stream" "$h" 999999999999999
check "receive: 여유가 모자라면 읽기 전에 멈춘다" '[ $rc = 1 ] && says "MiB free" && [ -z "$(images)" ]'
out=$(FAKE_UID=1000 fb receive "$h" "$s" <"$w/$A.stream" 2>&1) && rc=0 || rc=$?
check "receive: root가 아니면 멈춘다" '[ $rc = 1 ] && says "as root" && [ -z "$(images)" ]'

echo "== receive: 받기"
recv "$w/$A.stream"
check "receive: 받은 판은 images/<판>, 읽기 전용 서브볼륨" \
	'[ $rc = 0 ] && says "images/$A: ready (kernel $K1" && [ "$(images)" = "$A " ] && is_subvol "$top/images/$A" && [ "$(ro_of "$top/images/$A")" = ro=true ]'
# 바뀐 곳(2026-12-13): 이미지에 /etc/alternatives를 가리키는 링크가 생겨 링크를 따라가지 않고 견준다
check "receive: 내용이 보낸 것과 같다" 'diff -r --no-dereference "$src/$A" "$top/images/$A" >/dev/null'
for bad_img in 20261215-nomods 20261215-norel 20261215-badver 20261215-badkern two; do
	recv "$w/$bad_img.stream"
	if [[ $rc != 1 ]] || ! says "nothing kept"; then bad "receive $bad_img: rc $rc: $out"; fi
	[[ $(images) == "$A " ]] || bad "receive $bad_img: images/ = $(images)"
done
check "receive: 쓸 수 없는 이미지 넷과 서브볼륨 둘인 흐름은 지우고, 있던 판은 그대로" \
	'[ "$(images)" = "$A " ] && diff -r --no-dereference "$src/$A" "$top/images/$A" >/dev/null'
recv "$w/20261215-nomods.stream"
check "receive: 까닭을 알린다(모듈)" 'says "no modules for kernel $K2"'
recv "$w/20261215-badver.stream"
check "receive: 까닭을 알린다(판 이름)" "says \"says version '20261215-other'\""
recv "$w/$B.stream"
check "receive: 새 판을 받으면 옛 판을 지운다" '[ $rc = 0 ] && [ "$(images)" = "$B " ] && says "deleted the older images/$A"'
recv "$w/$B.stream"
check "receive: 같은 판을 다시 받으면 바꿔 둔다(옆으로 옮긴 옛것을 남기지 않는다)" \
	'[ $rc = 0 ] && [ "$(images)" = "$B " ] && diff -r --no-dereference "$src/$B" "$top/images/$B" >/dev/null'
# 멈춘 receive의 찌꺼기: .incoming 안의 서브볼륨, .<판>.new, 그리고 옆으로 옮긴 채 남은 .<판>.old
btrfs -q subvolume create "$top/images/.incoming/../.20261299-x.new" 2>/dev/null || true
mkdir -p "$top/images/.incoming"
btrfs -q subvolume create "$top/images/.incoming/junk"
run status
check "status: 멈춘 receive의 찌꺼기를 알린다" 'says "images/.incoming: left by a receive"'
mv "$top/images/$B" "$top/images/.$B.old"
recv "$w/junk.stream"
check "receive: 옆으로 옮긴 채 남은 판을 되돌리고 찌꺼기를 치운다(받기는 실패해도)" \
	'[ $rc = 1 ] && [ "$(images)" = "$B " ] && [ "$(ro_of "$top/images/$B")" = ro=true ]'
# 잠금을 쥔 프로세스 자체가 sleep이 되게 한다(flock 명령만 죽이면 자식 sleep이 잠금을 쥔 채 남는다)
(exec 9>"$w/run/factory.lock" && flock 9 && exec sleep 30) &
holder=$!
sleep 0.3
recv "$w/$B.stream"
check "receive: 다른 buntos-factory가 돌면 멈춘다" '[ $rc = 1 ] && says "another buntos-factory"'
kill "$holder"
wait "$holder" 2>/dev/null || true
holder=''

echo "== firmware"
run firmware
check "firmware: 꾸러미에 없는 파일만 옮긴다" \
	'[ $rc = 0 ] && [ "$(cd "$top/firmware/files" && find . -mindepth 1 ! -type d -printf "%P\n" | LC_ALL=C sort | tr "\n" ",")" = "lenovo/tb375fc/wifi-nvram.bin,lenovo/tb375fc/with space.bin,mediatek/WIFI_RAM_CODE_soc7_0.bin,mediatek/link.bin," ]'
check "firmware: 옛 /lib/firmware 경로로 적힌 꾸러미 파일도 꾸러미 것으로 본다" '[ ! -e "$top/firmware/files/legacy" ]'
check "firmware: update-alternatives의 링크는 옮기지 않는다" '[ ! -L "$top/firmware/files/regulatory.db" ] && ! says regulatory'
check "firmware: 목록에는 보통 파일 셋, 해시가 맞는다" \
	'[ "$(wc -l <"$top/firmware/SHA256SUMS")" = 3 ] && (cd "$top/firmware/files" && sha256sum -c --quiet --strict ../SHA256SUMS)'
if command -v busybox >/dev/null; then
	check "firmware: busybox sha256sum(복구 쪽)도 목록을 읽는다" '(cd "$top/firmware/files" && busybox sha256sum -c -s ../SHA256SUMS)'
fi
check "firmware: 링크는 링크로, 권한은 그대로" \
	'[ "$(readlink "$top/firmware/files/mediatek/link.bin")" = WIFI_RAM_CODE_soc7_0.bin ] && [ "$(stat -c %a "$top/firmware/files/lenovo/tb375fc/wifi-nvram.bin")" = 600 ]'
check "firmware: 옮긴 목록을 보인다, 임시 것을 남기지 않는다" \
	'says "firmware/: 3 files" && says "lenovo/tb375fc/wifi-nvram.bin" && [ ! -e "$top/firmware.new" ] && [ ! -e "$top/firmware.old" ]'
head -c 4096 /dev/urandom >"$fw/mediatek/WIFI_RAM_CODE_soc7_0.bin"
mkdir -p "$top/firmware.new/files" "$top/firmware.old"
run firmware
check "firmware: 다시 돌리면 바뀐 것을 받고, 멈춘 지난번의 firmware.new·.old를 치운다" \
	'[ $rc = 0 ] && cmp -s "$fw/mediatek/WIFI_RAM_CODE_soc7_0.bin" "$top/firmware/files/mediatek/WIFI_RAM_CODE_soc7_0.bin" && [ ! -e "$top/firmware.new" ] && [ ! -e "$top/firmware.old" ]'
cp "$top/firmware/SHA256SUMS" "$w/sums.before"
fw_same() { cmp -s "$w/sums.before" "$top/firmware/SHA256SUMS" && [[ ! -e $top/firmware.new && ! -e $top/firmware.old ]]; }
out=$(FAKE_DPKG=all fb firmware 2>&1) && rc=0 || rc=$?
check "firmware: 모두 꾸러미 것이면 거절하고 옛 firmware/를 둔다" '[ $rc = 1 ] && says "nothing to keep" && fw_same'
out=$(FAKE_DPKG=fail fb firmware 2>&1) && rc=0 || rc=$?
check "firmware: dpkg-query가 실패하면 멈춘다" '[ $rc = 1 ] && says "dpkg-query" && fw_same'
out=$(FAKE_CP=fail fb firmware 2>&1) && rc=0 || rc=$?
check "firmware: 복사가 실패하면 옛 firmware/를 둔다" '[ $rc = 1 ] && says "copy failed" && fw_same'
out=$(FAKE_CP=corrupt fb firmware 2>&1) && rc=0 || rc=$?
check "firmware: 복사본이 원본과 다르면 옛 firmware/를 둔다" '[ $rc = 1 ] && says "does not match the originals" && fw_same'
echo x >"$fw/lenovo/back\\slash.bin"
run firmware
check "firmware: 역빗금이 든 이름은 받지 않는다(busybox가 목록을 못 읽는다)" '[ $rc = 1 ] && says "backslash" && fw_same'
rm "$fw/lenovo/back\\slash.bin"
printf 'x' >"$fw/lenovo/new
line.bin"
run firmware
check "firmware: 줄바꿈이 든 이름도 받지 않는다" '[ $rc = 1 ] && fw_same'
rm "$fw/lenovo/new
line.bin"

echo "== status"
release=7.2.12-tb375fc-387
run status
check "status: 판과 펌웨어가 맞으면 공장 초기화가 된다" \
	'says "images/$B: kernel $K2" && says "firmware/: 3 files, matching" && says "factory reset: available (images/$B, kernel $K2)"'
check "status: 커널이 다르면 try가 그 커널을 먼저 깔라고 한다" 'says "try: needs kernel $K2"'
release=$K2
run status
check "status: 커널이 같으면 try가 된다" 'says "try: available"'
echo bad >>"$top/firmware/files/lenovo/tb375fc/with space.bin"
run status
check "status: 펌웨어가 목록과 다르면 알리고 공장 초기화가 안 된다" 'says "do not match" && says "factory reset: not available"'
run firmware
touch "$top/factory.pending"
run status
check "status: 끝나지 않은 초기화를 알린다" 'says "not finished"'
rm "$top/factory.pending"

echo "== try"
cp "$top/boot.conf" "$w/conf.before"
conf_same() { cmp -s "$w/conf.before" "$top/boot.conf"; }
release=7.2.12-tb375fc-387
run try
check "try: 이미지 커널이 지금 커널과 다르면 거절하고 아무것도 만들지 않는다" \
	'[ $rc = 1 ] && says "install kernel $K2 first" && conf_same && [ ! -e "$top/roots" ]'
release=$K2
out=$(lib_under_test=$w/bootconf-old.sh fb try 2>&1) && rc=0 || rc=$?
check "try: trial을 모르는 bootconf.sh면 거절한다" '[ $rc = 1 ] && says "too old" && conf_same'
printf 'default=buntos-full\ntry=buntos-full-x\ntries=2\npending=0\n' >"$top/boot.conf"
run try
check "try: 다른 try가 있으면 거절한다" '[ $rc = 1 ] && says "try=buntos-full-x already" && grep -qx tries=2 "$top/boot.conf"'
mv "$top/boot.conf" "$w/conf.moved"
run try
check "try: boot.conf가 없으면 init을 먼저 하라고 한다" '[ $rc = 1 ] && says "buntos-bootconf init"'
mv "$w/conf.before" "$top/boot.conf"
cp "$top/boot.conf" "$w/conf.before"
cp "$w/cmdline.dev" "$w/cmdline"
run try
T=roots/$B-try
check "try: roots/<판>-try를 쓸 수 있는 서브볼륨으로 만든다" \
	'[ $rc = 0 ] && is_subvol "$top/$T" && [ "$(ro_of "$top/$T")" = ro=false ] && grep -qx "$B" "$top/$T/marker" && [ ! -e "$top/$T.part" ]'
check "try: 펌웨어를 넣고, 이미지의 꾸러미 파일은 덮지 않는다" \
	'cmp -s "$fw/lenovo/tb375fc/wifi-nvram.bin" "$top/$T/usr/lib/firmware/lenovo/tb375fc/wifi-nvram.bin" && grep -qx "image packaged" "$top/$T/usr/lib/firmware/mediatek/owned.bin"'
check "try(dev): root의 SSH 공개 키를 0600으로 옮긴다" \
	'cmp -s "$r/root/.ssh/authorized_keys" "$top/$T/root/.ssh/authorized_keys" && [ "$(stat -c %a "$top/$T/root/.ssh/authorized_keys")" = 600 ] && [ "$(stat -c %a "$top/$T/root/.ssh")" = 700 ]'
check "try: boot.conf에 한 번 켜 보기를 적고 default는 그대로" \
	'[ "$(conf)" = "default=buntos-full try=$T tries=1 trial=1 pending=0 " ] && says "buntos-full again"'
check "try: 이미지는 그대로 읽기 전용" '[ "$(ro_of "$top/images/$B")" = ro=true ]'
# 바뀐 곳(2026-12-12): 이 시험의 이미지에는 /home이 없다. initramfs가 @home을 붙일 자리를 만들어 둔다
check "try: 이미지에 없던 /home을 만든다" '[ -d "$top/$T/home" ] && [ ! -e "$top/images/$B/home" ]'
# 켜기(initramfs)와 boot-ok를 진짜 라이브러리로 흉내 낸다: 켜 본 뒤 그다음 켜기는 buntos-full이어야 한다
boot_once() {
	"$sh_under_test" -c '
		. "$1"
		bootconf_read "$2/boot.conf"
		bootconf_choose "$2" 0
		[ -z "$bc_changed" ] || bootconf_write "$2/boot.conf"
		echo "$bc_kind $bc_choice"
		if [ "$3" = good ] && [ "$bc_kind" = try ]; then
			bootconf_read "$2/boot.conf"
			bootconf_bless "$bc_choice" try 2>/dev/null || bootconf_bless "$(sed -n "s/^try=//p" "$2/boot.conf")" try
			bootconf_write "$2/boot.conf"
		fi' sh "$bootconf" "$top" "$1"
}
first=$(boot_once good)
second=$(boot_once good)
check "try: 다음 켜기는 그 루트, 잘 켜져도 그다음은 buntos-full" \
	'[ "$first" = "try $T" ] && [ "$second" = "default buntos-full" ] && ! grep -q "^tr" "$top/boot.conf"'
printf 'default=buntos-full\npending=0\n' >"$top/boot.conf"
echo scratch >"$top/$T/scratch"
# 켜 본 루트가 처음 켤 때 만드는 /swap 서브볼륨(swapfile)과 그 안의 서브볼륨
btrfs -q subvolume create "$top/$T/swap"
btrfs -q subvolume create "$top/$T/swap/inner"
cp "$w/cmdline.release" "$w/cmdline"
run try
check "try: 다시 하면 지난 try 루트를(안의 서브볼륨까지) 지우고 새로 뜬다" \
	'[ $rc = 0 ] && [ ! -e "$top/$T/scratch" ] && [ ! -e "$top/$T/swap/inner" ] && grep -qx trial=1 "$top/boot.conf"'
check "try(release): SSH 키를 옮기지 않는다" '[ ! -e "$top/$T/root/.ssh/authorized_keys" ]'
first=$(boot_once bad)
second=$(boot_once bad)
check "try: 안 뜨면 그다음 켜기는 buntos-full(trial도 지운다)" \
	'[ "$first" = "try $T" ] && [ "$second" = "default buntos-full" ] && ! grep -q "^tr" "$top/boot.conf"'
mkdir -p "$w/trymnt"
mount -t btrfs -o "subvol=$T" "$loop" "$w/trymnt"
out=$(env PATH="$w/bin:$PATH" BUNTOS_FACTORY_ROOT="$w/trymnt" BUNTOS_FACTORY_RUN="$w/run" BUNTOS_FACTORY_BOOTCONF="$bootconf" \
	BUNTOS_FACTORY_CMDLINE="$w/cmdline" BUNTOS_FACTORY_RELEASE="$release" "$sh_under_test" "$tool" try 2>&1) && rc=0 || rc=$?
umount "$w/trymnt"
check "try: 그 try 루트로 켠 채로는 거절한다" '[ $rc = 1 ] && says "/ is $T now"'
echo bad >>"$top/firmware/files/mediatek/WIFI_RAM_CODE_soc7_0.bin"
cp "$top/boot.conf" "$w/conf.before"
run try
check "try: 펌웨어가 목록과 다르면 거절한다" '[ $rc = 1 ] && says "firmware/" && conf_same'
run firmware
recv "$w/20261216-oldlib.stream"
run try
check "try: 이미지의 boot-ok가 trial을 모르면 거절한다(그 루트가 default가 된다)" '[ $rc = 1 ] && says "needs a newer image" && conf_same'
recv "$w/$B.stream"
check "try 시험 뒤 이미지를 되돌린다" '[ $rc = 0 ] && [ "$(images)" = "$B " ]'
for a in "" bogus "status x" "firmware x" "try x"; do
	# shellcheck disable=SC2086 # 인자를 낱말로 나눈다
	out=$(fb $a 2>&1) && rc=0 || rc=$?
	[[ $rc == 2 ]] || bad "'$a': rc $rc"
done
check "모르는 명령, 빈 명령, 남는 인자는 사용법" 'true'
check "끝에 임시 자리(마운트·작업 폴더)를 남기지 않는다" \
	'[ "$(ls "$w/run" | grep "^factory")" = factory.lock ] && ! grep -q " $w/run/" /proc/mounts'

echo "== 이름 규칙"
a=$(sed -n '/^factory_name_ok() {/,/^}/p' "$tool")
b=$(sed -n '/^factory_name_ok() {/,/^}/p' "$action")
check "factory_name_ok가 recovery-action의 것과 같다" '[ -n "$a" ] && [ "$a" = "$b" ]'

echo "== 통합: recovery-action probe·factory"
# 바뀐 곳(2026-12-12): 소스보다 오래된 빌드로 돌면 새 명령이 없어 코드 문제처럼 틀린다(맥 빌드 VM, 12-10의 옛 바이너리)
stale=''
[[ ! -x $rbin ]] || stale=$(find "$repo/recovery/src" "$repo/recovery/fonts" "$repo/recovery/Cargo.toml" -type f -newer "$rbin" -print -quit)
if [[ -n $stale ]]; then
	bad "통합: $rbin이 소스보다 오래됐다($stale). cargo build -p buntos-recovery"
elif [[ -x $rbin ]]; then
	umount "$r"
	rw=$w/rec
	mkdir -p "$rw/run"
	echo "root_dev=$loop" >"$rw/run/recovery.env"
	head -c 65536 /dev/zero >"$rw/misc"
	head -c 1048576 /dev/urandom >"$rw/boot_b"
	cp "$rw/boot_b" "$rw/boot_a"
	printf '#!/bin/sh\nexit 0\n' >"$rw/gadget"
	chmod +x "$rw/gadget"
	# 바뀐 곳(2026-12-13): 기기의 복구 쪽은 busybox cp다(GNU cp와 달리 -f 없이는 이미 있는 링크를 덮지 못한다). 있으면 그것으로 돈다
	mkdir -p "$rw/bin"
	if command -v busybox >/dev/null; then
		printf '#!/bin/sh\nexec busybox cp "$@"\n' >"$rw/bin/cp"
		chmod +x "$rw/bin/cp"
	else
		echo "  알림: busybox가 없어 통합 시험의 cp는 GNU cp다"
	fi
	ract() {
		out=$(env BUNTOS_RECOVERY_PATH="$rw/bin:$PATH" BUNTOS_RECOVERY_RUN="$rw/run" BUNTOS_RECOVERY_BIN="$rbin" BUNTOS_RECOVERY_GADGET="$rw/gadget" \
			BUNTOS_RECOVERY_CMDLINE="$w/cmdline.release" BUNTOS_RECOVERY_BOOTCONF="$bootconf" BUNTOS_RECOVERY_KMSG=/dev/null \
			BUNTOS_RECOVERY_MISC="$rw/misc" BUNTOS_RECOVERY_BOOT="$rw/boot_b" BUNTOS_RECOVERY_BOOT_A="$rw/boot_a" \
			BUNTOS_RECOVERY_RELEASE=7.2.12-tb375fc-387 "$sh_under_test" "$action" "$@" 2>&1) && rc=0 || rc=$?
	}
	# 바뀐 곳(2026-12-13 기기 공장 초기화가 "snapshots/…/swap is a mount point"로 멈춤): 기기처럼 루트 안에 겹친 서브볼륨(/swap)이
	# 있고, 그 루트를 뜬 읽기 전용 스냅숏(apt-guard)에는 그 자리에 빈 자리표시 디렉터리가 남는다
	btrfs -q subvolume create "$top/buntos-full/swap"
	mkdir -p "$top/snapshots"
	btrfs -q subvolume snapshot -r "$top/buntos-full" "$top/snapshots/apt-20261211-204338"
	check "통합: 스냅숏 안의 /swap은 서브볼륨이 아닌 빈 자리표시다(inode 2)" \
		'[ "$(stat -c %i "$top/snapshots/apt-20261211-204338/swap")" = 2 ] && [ -z "$(ls -A "$top/snapshots/apt-20261211-204338/swap")" ]'
	ract probe
	check "통합: 이 도구가 마련한 맨 위를 복구 메뉴가 공장 초기화로 보인다" 'printf "%s\n" "$out" | grep -qx factory=1'
	ract factory
	newroot=$(sed -n 's/^default=//p' "$top/boot.conf")
	check "통합: 공장 초기화가 그 판으로 새 루트를 만들고 나머지를 지운다" \
		'[ $rc = 0 ] && says "next=reboot" && [ "$(ls -A "$top" | tr "\n" " ")" = "@home boot.conf firmware images roots " ] && [ "$(ls -A "$top/roots")" = "${newroot#roots/}" ]'
	check "통합: 새 루트에 펌웨어가 들고, boot_b는 그 판의 출시용 부트 이미지다" \
		'cmp -s "$top/firmware/files/lenovo/tb375fc/wifi-nvram.bin" "$top/$newroot/usr/lib/firmware/lenovo/tb375fc/wifi-nvram.bin" && cmp -n 300000 "$rw/boot_b" "$top/images/$B/usr/lib/buntos/boot/$K2/boot-release.img"'
	check "통합: 이미지에도 있는 링크는 firmware/의 것으로 덮고, alternatives 링크는 이미지 것 그대로다" \
		'[ "$(readlink "$top/$newroot/usr/lib/firmware/mediatek/link.bin")" = WIFI_RAM_CODE_soc7_0.bin ] && [ "$(readlink "$top/$newroot/usr/lib/firmware/regulatory.db")" = /etc/alternatives/regulatory.db ]'
else
	echo "  건너뜀: $rbin이 없다(cargo build -p buntos-recovery)"
fi

echo
echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

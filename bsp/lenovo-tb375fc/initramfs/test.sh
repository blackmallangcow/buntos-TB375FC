#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# init의 루트 전환을 QEMU virt(KVM)에서 시험한다. 빌드 VM에서 돈다. 기기 없이 볼 수 있는 것만 본다(README).
# 1. 이미지용 커널 꾸러미를 풀고, 모듈을 넣은 initramfs를 만든다. virtio_blk(디스크)와 dummy_hcd(가짜 UDC)는 시험에만 쓰므로
#    --extra-modules로 더한다
# 2. UFS처럼 쪽 4096바이트인 GPT 디스크를 만든다. 안드로이드를 흉내 낸 boot_a·nvdata·userdata, btrfs 루트 buntos(작은 busybox
#    루트), init이 없는 btrfs noinit, 파일 시스템이 아닌 garbage, /run이 없는 btrfs norun이 있다
# 3. 명령줄을 바꿔 가며 띄운다. 넘어가면 루트의 init이 PID 1로 사실을 찍고 끈다. 못 넘어가면 패닉 없이 셸이 떠서 까닭을 읽는다.
#    끝날 때마다 GPT와 안드로이드 파티션의 해시가 그대로인지 본다
# 3a. boot.conf(2026-12-09): 서브볼륨 셋(buntos-full, roots/a, roots/b)과 서브볼륨이 아닌 roots/plain을 둔 btrfs로, 고르기·횟수·
#    try 올리기·복구·꺼진 채 충전·LK 복구를 본다. mkfs.btrfs에 --subvol이 없으면(btrfs-progs 6.11 앞) 건너뛴다
# 3a'. @home(2026-12-12, 설계안 4.1a절): 맨 위의 서브볼륨 @home이 어느 루트로 켜도 /home에 붙는지, 없거나 서브볼륨이 아니면
#    붙이지 않는지, 붙지 않으면 복구로 가는지, 꺼진 채 충전과 boot.conf 없는 루트에서도 붙는지 본다(경우 이름 home)
# 3b. 복구 메뉴(2026-12-09): virtio-gpu(화면)와 virtio-keyboard(음량·전원 키)를 붙이고 QMP로 키를 누르고 화면을 뜬다.
#    화면은 같은 사실로 그린 buntos-recovery preview와 픽셀까지 맞댄다. 자동(boot.conf 세 번 실패)·LK 복구 모드·손(음량 아래 키)
#    으로 들어가 이전 시스템, 안드로이드, 파일 꺼내기를 고르고 디스크가 바뀐 것을 본다. 바뀐 곳(2026-12-12): 스냅숏에 지금
#    커널의 모듈이 없으면 이전 시스템이 아무것도 바꾸지 않고 멈추는지, 그 뒤 메뉴로 돌아와 다시 시도하기가 되는지도 본다
#    (경우 rec-nomods). 디스크 일 자체는 recovery-action-test.sh가 진짜 btrfs에서 더 자세히 본다
# 3b'. 공장 초기화(2026-12-12, 설계안 4.1b절): 메뉴에서 고르고 전원 키를 3초 누르기, 끊긴 초기화를 루트로 넘어가지 않고
#    마저 하기, 메뉴 없이 마저 하기, 꺼진 채 충전에서는 손대지 않기. 다음 부팅에서 새 루트, 맨 위에 남은 것, boot_b를 본다
#    (경우 이름 factory. mkfs.btrfs의 --subvol ro:가 있어야 한다, btrfs-progs 6.12 이상)
# 4. --root를 주면 그 루트 파티션 파일(mkosi의 buntos.root-arm64.raw, test-image/mkosi.conf)로 systemd까지 간다. /run/buntos
#    기록, 디스크 안전, 파일 시스템 늘리기, 가짜 UDC 위의 USB 가젯(호스트 쪽 ttyACM 셸, DHCP, SSH)을 본다
# 사용법: test.sh [--deb 파일] [--root raw 파일] [--work 디렉터리] [--only 경우 이름...] [--keep]
#   --deb   linux-image 꾸러미 (기본 ~/buntos-build/tb375fc/deb/linux-image-*_arm64.deb)
#   --work  작업 디렉터리 (기본 ~/buntos-build/tb375fc/initramfs-verify/test). 끝나면 기록(log/)만 남기고 지운다
#   --only  이 이름의 경우만 돈다 (여러 번 줄 수 있다)
#   --keep  작업 디렉터리를 지우지 않는다
# shellcheck disable=SC2016 # send의 글은 기기 안의 셸이 푼다
set -euo pipefail
umask 022

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
deb='' rootraw='' keep='' only=()
work="$HOME/buntos-build/tb375fc/initramfs-verify/test"
while [[ $# -gt 0 ]]; do
	case $1 in
	--deb) deb=$2; shift 2 ;;
	--root) rootraw=$2; shift 2 ;;
	--work) work=$2; shift 2 ;;
	--only) only+=("$2"); shift 2 ;;
	--keep) keep=1; shift ;;
	*) echo "모르는 인자: $1" >&2; exit 2 ;;
	esac
done
if [[ -z $deb ]]; then
	debs=("$HOME"/buntos-build/tb375fc/deb/linux-image-7*_arm64.deb)
	deb=${debs[0]}
fi
for tool in qemu-system-aarch64 mkfs.btrfs mkfs.ext4 sfdisk dpkg-deb lz4 sha256sum; do
	command -v "$tool" >/dev/null || { echo "$tool이 없다" >&2; exit 1; }
done

rm -rf "$work"
mkdir -p "$work/log"
cleanup() {
	[[ -n ${qemu:-} ]] && kill -9 "$qemu" 2>/dev/null
	if [[ -z $keep ]]; then
		find "$work" -mindepth 1 -maxdepth 1 ! -name log -exec rm -rf {} +
	fi
}
trap cleanup EXIT

pass=0 fail=0
ok() {
	echo "  통과: $1"
	pass=$((pass + 1))
}
bad() {
	echo "  실패: $1"
	fail=$((fail + 1))
}
# 기록에 무늬가 있는가 / 없는가
has() { if grep -aqE -- "$2" "$log"; then ok "$1"; else bad "$1 (무늬: $2)"; fi; }
hasnt() { if grep -aqE -- "$2" "$log"; then bad "$1 (나온 줄: $(grep -aE -m 1 -- "$2" "$log"))"; else ok "$1"; fi; }

echo "커널과 initramfs"
dpkg-deb -x "$deb" "$work/pkg"
rel=$(ls "$work/pkg/lib/modules")
image="$work/pkg/boot/vmlinuz-$rel"
# 바뀐 곳(2026-12-09): 복구 메뉴 시험의 화면과 키(virtio_gpu, virtio_input)도 시험에만 쓴다
printf 'virtio_blk\ndummy_hcd\nvirtio_gpu\nvirtio_input\n' >"$work/extra.list"
"$here/mkinitramfs.sh" --modules "$work/pkg" --extra-modules "$work/extra.list" --out "$work/initramfs.cpio.lz4" | sed 's/^/  /'
initrd="$work/initramfs.cpio.lz4"
# 복구 메뉴 시험이 화면을 맞댈 preview는 initramfs에 넣은 바로 그 바이너리로 그린다
lz4 -dc "$initrd" | (cd "$work" && cpio -i --quiet --to-stdout usr/bin/buntos-recovery >"$work/buntos-recovery") || true
chmod +x "$work/buntos-recovery"
# 바뀐 곳(2026-12-09): recovery-action의 build_of와 같은 규칙으로 뽑는다. 예전 ${rel##*-}은 번호 없는 이미지용 커널
# (7.2.12-tb375fc)에서 "tb375fc"가 되어 preview에만 "지금 커널 #tb375fc"가 그려졌다(맥 빌드 VM, 613픽셀)
case $rel in
*-tb375fc-[0-9]*) build=${rel##*-} ;;
*) build= ;;
esac

# 작은 busybox 루트. init은 PID 1일 때만 사실을 찍고 끈다. check_init이 정적 링크한 인터프리터의 스크립트를 실제로 돌리므로
# PID 1이 아니면 곧 끝낸다
mkroot() {
	local t=$1 a
	mkdir -p "$t"/{bin,sbin,proc,sys,dev,run,etc}
	install -m 0755 /bin/busybox "$t/bin/busybox"
	for a in $(/bin/busybox --list); do
		[[ $a == busybox ]] || ln -sf busybox "$t/bin/$a"
	done
	cat >"$t/sbin/init" <<-'EOF'
		#!/bin/sh
		[ $$ = 1 ] || exit 0
		echo "TINY pid=$$ args=[$*] ENV=[$ENV] HOME=[$HOME]"
		sed 's/^/TINY mount: /' /proc/self/mountinfo
		ls / | tr '\n' ' ' | sed 's/^/TINY ls: /'; echo
		sed 's/^/TINY log: /' /run/buntos/boot.log
		ps | sed 's/^/TINY ps: /'
		ls -l /run/systemd/system /run/systemd/system-generators /run/repart.d | sed 's/^/TINY guard: /'
		echo TINY-END
		poweroff -f
	EOF
	chmod 755 "$t/sbin/init"
}
mkroot "$work/tiny"

# init이 없는 루트와, 실행되지 못하는 init들
# 새 루트에 /bin/sh가 있어야 시험이 된다. chroot(execvp)가 ENOEXEC이면 그것으로 다시 돌리기 때문이다
n="$work/noinit"
mkdir -p "$n"/{bin,proc,sys,dev,run,bad/dir,lib}
install -m 0755 /bin/busybox "$n/bin/busybox"
ln -s busybox "$n/bin/sh"
ln -s /nonexistent "$n/bad/dangling"
install -m 0644 /dev/null "$n/bad/noexec"
printf 'no shebang here\n' >"$n/bad/text"
chmod 755 "$n/bad/text"
install -m 0755 /dev/null "$n/bad/empty"
printf '#!/nonexistent/sh\n' >"$n/bad/badshebang"
chmod 755 "$n/bad/badshebang"
# x86-64 ELF 머리
printf '\177ELF\002\001\001\000\000\000\000\000\000\000\000\000\002\000\076\000\001\000\000\000' >"$n/bad/x86"
head -c 64 /dev/zero >>"$n/bad/x86"
chmod 755 "$n/bad/x86"
# 동적 링크한 빌드 VM의 true. 로더를 이 루트에 넣고 libc는 넣지 않는다. 인터프리터 경로를 고친 사본은 로더가 없는 꼴이다
loader=$(readelf -l /bin/true | sed -n 's/.*interpreter: \(.*\)]$/\1/p')
install -D -m 0755 "$(readlink -f "$loader")" "$n$loader"
install -m 0755 /bin/true "$n/bad/nolib"
LC_ALL=C sed "s|$loader|${loader/ld-/xx-}|" /bin/true >"$n/bad/nointerp"
chmod 755 "$n/bad/nointerp"
# 시간 제한: 정적 링크한 busybox 스크립트는 check_init에서 실제로 돈다
cat >"$work/tiny/sbin/hang" <<-'EOF'
	#!/bin/sh
	[ $$ = 1 ] || exec sleep 1000
	echo "HANG-ROOT pid=$$"
	poweroff -f
EOF
chmod 755 "$work/tiny/sbin/hang"
# 읽기 전용이면 /run을 만들 수 없는 루트: 옮기다가 실패하고 되돌린다
mkroot "$work/norun"
rmdir "$work/norun/run"

# 쪽 4096바이트 GPT 디스크
sfdisk_script() {
	cat <<-EOF
		label: gpt
		sector-size: 4096
		first-lba: 256
		name=boot_a, size=8MiB, type=ebd0a0a2-b9e5-4433-87c0-68b6b72699c7
		name=nvdata, size=32MiB, type=0fc63daf-8483-4772-8e79-3d69d8477de4
		name=userdata, size=16MiB, type=ebd0a0a2-b9e5-4433-87c0-68b6b72699c7
		name=$1, size=$2, type=b921b045-1df0-41c3-af44-4c6f280d3fae, attrs="GUID:59"
	EOF
	shift 2
	while [[ $# -gt 0 ]]; do
		echo "name=$1, size=$2, type=0fc63daf-8483-4772-8e79-3d69d8477de4"
		shift 2
	done
}
# 파티션 시작과 크기(4096바이트 단위). $1 디스크, $2 번호
part_start() { sfdisk --sector-size 4096 -d "$1" | awk -v n="$2" '$1 ~ n" *$" || $1 ~ "[^0-9]"n"$" {gsub(/[^0-9]/,"",$4); print $4}'; }
part_size() { sfdisk --sector-size 4096 -d "$1" | awk -v n="$2" '$1 ~ "[^0-9]"n"$" {gsub(/[^0-9]/,"",$6); print $6}'; }
# 파일을 파티션에 쓴다. dd의 sparse는 0인 블록을 건너뛰므로 먼저 그 자리를 비운다(앞에 쓴 내용이 남으면 파일 시스템이 깨진다)
put() {
	local start
	start=$(part_start "$1" "$2")
	fallocate -p -o $((start * 4096)) -l "$(stat -c %s "$3")" "$1"
	dd if="$3" of="$1" bs=4096 seek="$start" conv=notrunc,sparse status=none
}
# 안드로이드를 흉내 낸 파티션을 채운다
fill_android() {
	local d=$1 v="$work/nvtree"
	head -c $((8 << 20)) /dev/urandom >"$work/boot_a.bin"
	put "$d" 1 "$work/boot_a.bin"
	mkdir -p "$v/APCFG/APRDEB"
	head -c 2048 /dev/urandom >"$v/APCFG/APRDEB/WIFI"
	mkfs.ext4 -q -F -b 4096 -d "$v" "$work/nvdata.ext4" 32M
	put "$d" 2 "$work/nvdata.ext4"
	head -c $((16 << 20)) /dev/urandom >"$work/userdata.bin"
	put "$d" 3 "$work/userdata.bin"
}
# GPT 앞뒤와 안드로이드 파티션의 해시. 파티션 번호를 더 주면 그것도 본다
disk_hash() {
	local d=$1 total p
	shift
	total=$(($(stat -c %s "$d") / 4096))
	{
		dd if="$d" bs=4096 count=6 status=none
		dd if="$d" bs=4096 skip=$((total - 6)) status=none
		for p in 1 2 3 "$@"; do
			dd if="$d" bs=4096 skip="$(part_start "$d" "$p")" count="$(part_size "$d" "$p")" status=none
		done
	} | sha256sum | cut -d' ' -f1
}

echo "디스크"
disk="$work/disk.img"
truncate -s 1100M "$disk"
# 바뀐 곳(2026-12-09): 복구 메뉴가 쓰는 misc(9)와 boot_b(10)를 끝에 더한다. 앞 파티션의 번호는 그대로다
sfdisk_script buntos 200MiB noinit 200MiB garbage 16MiB norun 200MiB bconf 200MiB misc 1MiB boot_b 8MiB |
	sfdisk -q --sector-size 4096 "$disk"
fill_android "$disk"
mkbtrfs() {
	truncate -s 200M "$2"
	mkfs.btrfs -q -f -m single -r "$1" "$2"
}
mkbtrfs "$work/tiny" "$work/tiny.btrfs"
put "$disk" 4 "$work/tiny.btrfs"
mkbtrfs "$n" "$work/noinit.btrfs"
put "$disk" 5 "$work/noinit.btrfs"
head -c $((16 << 20)) /dev/urandom >"$work/garbage.bin"
put "$disk" 6 "$work/garbage.bin"
mkbtrfs "$work/norun" "$work/norun.btrfs"
put "$disk" 7 "$work/norun.btrfs"
disk_sum=$(disk_hash "$disk")
# 해시가 정말 GPT와 안드로이드 파티션을 보는지 먼저 본다. 한 바이트를 바꿔 보고 되돌린다
hash_sees() {
	local d=$1 off=$2 old rc=0
	old=$(od -An -tx1 -j "$off" -N 1 "$d" | tr -d ' ')
	if [[ $old == ff ]]; then printf '\xfe'; else printf '\xff'; fi | dd of="$d" bs=1 seek="$off" conv=notrunc status=none
	[[ $(disk_hash "$d") != "$disk_sum" ]] || rc=1
	# shellcheck disable=SC2059 # 값은 위에서 읽은 16진수 두 자리다
	printf "\\x$old" | dd of="$d" bs=1 seek="$off" conv=notrunc status=none
	return $rc
}
if hash_sees "$disk" $(($(stat -c %s "$disk") - 4096)) && hash_sees "$disk" 4096 &&
	hash_sees "$disk" $(($(part_start "$disk" 3) * 4096 + 5)) && [[ $(disk_hash "$disk") == "$disk_sum" ]]; then
	ok "해시가 GPT 앞뒤와 안드로이드 파티션의 변화를 알아본다"
else
	bad "해시가 GPT 앞뒤와 안드로이드 파티션의 변화를 알아보지 못한다"
fi
fs_uuid=$(blkid -p -o value -s UUID "$work/tiny.btrfs" 2>/dev/null || btrfs inspect-internal dump-super "$work/tiny.btrfs" | awk '/^fsid/{print $2}')
part_uuid=$(sfdisk --sector-size 4096 -d "$disk" | awk -F'uuid=' 'NR>0 && /name="buntos"/{split($2,a,","); print a[1]}')
echo "  $disk, GPT와 안드로이드 파티션 $disk_sum"

# 띄우기 ------------------------------------------------------------------------------------------------------------
qemu='' log='' guest_drive=() qemu_extra=()
want() {
	local c
	[[ ${#only[@]} -eq 0 ]] && return 0
	for c in "${only[@]}"; do
		[[ $c == "$1" ]] && return 0
	done
	return 1
}
start() {
	local name=$1 d=$2 append=$3 mem=${4:-1024} fifo="$work/in"
	log="$work/log/$name.log"
	rm -f "$fifo"
	mkfifo "$fifo"
	qemu-system-aarch64 -M virt -cpu host -accel kvm -smp 2 -m "$mem" -display none -serial stdio -monitor none -no-reboot \
		-kernel "$image" -initrd "$initrd" -append "console=ttyAMA0 $append" \
		-drive if=none,id=d0,file="$d",format=raw \
		-device virtio-blk-pci,drive=d0,logical_block_size=4096,physical_block_size=4096 "${guest_drive[@]}" \
		"${qemu_extra[@]}" <"$fifo" >"$log" 2>&1 &
	qemu=$!
	exec 8>"$fifo"
}
send() { printf '%s\n' "$*" >&8; }
# 기록에 무늬가 나오기를 기다린다. QEMU가 끝났거나 시간이 다 되면 실패한다
wait_for() {
	local pat=$1 t=${2:-60} end
	end=$((SECONDS + t))
	while ! grep -aqE -- "$pat" "$log"; do
		if ((SECONDS >= end)) || ! kill -0 "$qemu" 2>/dev/null; then
			return 1
		fi
		sleep 0.2
	done
}
stop() {
	for _ in $(seq 1 100); do
		kill -0 "$qemu" 2>/dev/null || break
		sleep 0.2
	done
	kill -9 "$qemu" 2>/dev/null || true
	wait "$qemu" 2>/dev/null || true
	qemu=''
	exec 8>&-
	rm -f "$work/in"
}

# 넘어가서 작은 루트의 init이 돌아야 한다
case_switch() {
	local name=$1 append=$2 dev=${3:-/dev/vda4}
	want "$name" || return 0
	echo "경우 $name: $append"
	start "$name" "$disk" "$append"
	if wait_for 'TINY-END' 60; then ok "넘어가서 루트의 init이 끝까지 돌았다"; else bad "루트의 init이 끝나지 않았다"; fi
	stop
	has "init이 PID 1이다" 'TINY pid=1 '
	has "ENV가 넘어가지 않았다" 'ENV=\[\] HOME=\[/\]'
	has "루트가 $dev의 btrfs다" "TINY mount: .* / / (rw|ro),.*btrfs $dev"
	has "boot.log가 /run/buntos에 남았다" 'TINY log: root: switching to'
	has "/run이 tmpfs로 옮겨졌다" 'TINY mount: .* / /run .* tmpfs tmpfs'
	has "/dev/pts가 옮겨졌다" 'TINY mount: .* /dev/pts .*devpts'
	has "configfs가 옮겨졌다" 'TINY mount: .* /sys/kernel/config '
	has "debugfs가 옮겨졌다" 'TINY mount: .* /sys/kernel/debug '
	has "pstore가 옮겨졌다" 'TINY mount: .* /sys/fs/pstore '
	hasnt "initramfs의 파일이 지워졌다(/init 없음)" 'TINY ls: [a-z ]*\binit\b'
	hasnt "/sysroot가 남지 않았다" 'TINY mount: .*sysroot'
	hasnt "initramfs의 다른 프로세스가 남지 않았다(udhcpd, late)" 'TINY ps: .*(udhcpd|--late)'
	has "systemd-repart를 가렸다" 'TINY guard: .*systemd-repart.service -> /dev/null'
	has "gpt-auto 생성기를 가렸다" 'TINY guard: .*systemd-gpt-auto-generator -> /dev/null'
	hasnt "패닉이 없다" 'Kernel panic|Attempted to kill init'
	if [[ $(disk_hash "$disk") == "$disk_sum" ]]; then ok "GPT와 안드로이드 파티션이 그대로다"; else bad "GPT나 안드로이드 파티션이 바뀌었다"; fi
}

# 넘어가지 못하고 셸이 떠야 한다. $3의 무늬가 boot.log에 있어야 한다
case_fail() {
	local name=$1 append=$2 reason=$3 t=${4:-90}
	want "$name" || return 0
	echo "경우 $name: $append"
	start "$name" "$disk" "$append buntos.wait=3"
	if wait_for 'shells on:' "$t" && wait_for 'tb375fc:/# ' 15; then ok "패닉 없이 셸이 떴다"; else bad "셸이 뜨지 않았다"; fi
	# 애플릿 이름이 명령 줄의 메아리와 섞이지 않게 표지를 계산해서 찍는다.
	# 바뀐 곳(2026-12-12): 커널 기록(가짜 UDC의 USB 줄)이 찍는 줄 한가운데 끼어 무늬가 어긋났다(init-nolib, 맥 VM). 먼저 콘솔
	# 기록 수준을 낮춘다(bc_stay와 같다)
	send "dmesg -n 1; sed 's/^/LOG: /' /run/buntos/boot.log; mount | sed 's/^/MNT: /'; ps | sed 's/^/PS: /'; grep ttyGS0 /etc/inittab | sed 's/^/TAB: /'; echo DONE\$((40 + 2))"
	wait_for 'DONE42' 15 || bad "셸이 답하지 않았다"
	send 'poweroff -f'
	stop
	has "까닭이 boot.log에 남았다" "LOG: $reason"
	has "까닭이 커널 기록에 남았다" "bunt-init: $reason"
	has "머무른다고 알렸다" 'LOG: root: staying in the initramfs'
	hasnt "/sysroot를 뗐다" 'MNT: .*/sysroot'
	has "/proc·/sys·/dev·/run이 제자리다" 'MNT: tmpfs on /run '
	has "실패 길의 --late가 돌았다" 'LOG: usb gadget: dummy_udc.0'
	has "실패 길에서 nvdata를 읽기 전용으로 붙였다" 'LOG: nvdata: /dev/vda2 mounted read-only'
	# 바뀐 곳(2026-12-09): 화면이 없으면 복구 메뉴 대신 셸로 남고, USB 셸은 buntos.usbshell=1 없이는 열지 않는다
	has "화면이 없으면 복구 메뉴 대신 셸로 남는다" 'LOG: recovery: the menu did not run'
	# 바뀐 곳(2026-12-09): ".*USB"로 보면 콘솔 줄 끝에 끼어든 커널 기록("usb 1-1: new high-speed USB device")에 걸렸다(맥 빌드
	# VM에서 가끔). init이 내는 글 그대로와 inittab을 본다
	hasnt "USB 셸이 있다고 알리지 않았다" 'LOG: root: staying in the initramfs \(shells on the consoles and USB\)'
	hasnt "USB 셸을 열지 않았다" 'TAB: ttyGS0'
	hasnt "패닉이 없다" 'Kernel panic|Attempted to kill init'
	if [[ $(disk_hash "$disk") == "$disk_sum" ]]; then ok "GPT와 안드로이드 파티션이 그대로다"; else bad "GPT나 안드로이드 파티션이 바뀌었다"; fi
}

echo "넘어가는 경우"
case_switch partlabel "root=PARTLABEL=buntos rootfstype=btrfs rw"
case_switch auto-fstype "root=PARTLABEL=buntos rw"
case_switch partuuid "root=PARTUUID=$part_uuid rootfstype=btrfs rw"
case_switch partuuid-upper "root=PARTUUID=${part_uuid^^} rootfstype=btrfs rw"
case_switch uuid "root=UUID=$fs_uuid rootfstype=btrfs rw"
case_switch path "root=/dev/vda4 rootfstype=btrfs rw"
case_switch lk-after "root=PARTLABEL=buntos rootfstype=btrfs rw root=/dev/ram"
case_switch lk-before "root=/dev/ram root=PARTLABEL=buntos rootfstype=btrfs rw"
case_switch lk-tabs "$(printf 'root=PARTLABEL=buntos rootfstype=btrfs rw root=/dev/ram\t\t\t  ro init=/init')"
case_switch lk-dm "root=PARTLABEL=buntos root=/dev/dm-0 rootfstype=btrfs rw"

if want rootflags; then
	echo "경우 rootflags: rootflags를 mount에 넘긴다"
	start rootflags "$disk" "root=PARTLABEL=buntos rootfstype=btrfs rootflags=noatime,compress=zstd rw"
	wait_for 'TINY-END' 60 || bad "루트의 init이 끝나지 않았다"
	stop
	has "옵션이 붙었다" 'TINY mount: .* / / rw,noatime .*compress=zstd'
fi
if want rw-ro; then
	echo "경우 rw-ro: ro만 있으면 읽기 전용이다"
	start rw-ro "$disk" "root=PARTLABEL=buntos rootfstype=btrfs ro"
	wait_for 'TINY-END' 60 || bad "루트의 init이 끝나지 않았다"
	stop
	has "루트가 읽기 전용이다" 'TINY mount: .* / / ro,'
fi
if want hang; then
	echo "경우 hang: 확인 때 끝나지 않는 init은 시간 제한 뒤 그대로 넘어간다"
	start hang "$disk" "root=PARTLABEL=buntos rootfstype=btrfs rw init=/sbin/hang"
	if wait_for 'HANG-ROOT pid=1' 60; then ok "시간 제한 뒤 넘어갔다"; else bad "넘어가지 않았다"; fi
	stop
	has "시간 제한을 알렸다" 'bunt-init: root: init /sbin/hang: the check timed out'
	hasnt "패닉이 없다" 'Kernel panic|Attempted to kill init'
fi

echo "넘어가지 못하는 경우"
case_fail norun-ro "root=PARTLABEL=norun rootfstype=btrfs ro" 'root: could not move /run to the new root'
case_fail no-partition "root=PARTLABEL=nonexistent rootfstype=btrfs rw" 'root: PARTLABEL=nonexistent not found within 3s'
case_fail no-partuuid "root=PARTUUID=00000000-0000-0000-0000-000000000000 rw" 'root: PARTUUID=0+-0+-0+-0+-0+ not found within 3s'
case_fail no-uuid "root=UUID=00000000-0000-0000-0000-000000000000 rw" 'root: UUID=0+-0+-0+-0+-0+ not found within 3s'
case_fail no-path "root=/dev/nonexistent rw" 'root: /dev/nonexistent not found within 3s'
case_fail bad-fs "root=PARTLABEL=garbage rootfstype=btrfs rw" 'root: could not mount /dev/vda6'
case_fail bad-fs-auto "root=PARTLABEL=garbage rw" 'root: could not mount /dev/vda6'
case_fail bad-fstype "root=PARTLABEL=buntos rootfstype=nosuchfs rw" 'root: could not mount /dev/vda4'
case_fail no-init "root=PARTLABEL=noinit rootfstype=btrfs rw" "root: init /sbin/init: .*can't execute"
case_fail init-dangling "root=PARTLABEL=noinit rootfstype=btrfs rw init=/bad/dangling" "root: init /bad/dangling: .*can't execute"
case_fail init-noexec "root=PARTLABEL=noinit rootfstype=btrfs rw init=/bad/noexec" "root: init /bad/noexec: .*can't execute"
case_fail init-dir "root=PARTLABEL=noinit rootfstype=btrfs rw init=/bad/dir" 'root: init /bad/dir is not an arm64 program'
case_fail init-x86 "root=PARTLABEL=noinit rootfstype=btrfs rw init=/bad/x86" 'root: init /bad/x86 is not an arm64 program'
case_fail init-text "root=PARTLABEL=noinit rootfstype=btrfs rw init=/bad/text" 'root: init /bad/text is not an arm64 program'
case_fail init-empty "root=PARTLABEL=noinit rootfstype=btrfs rw init=/bad/empty" 'root: init /bad/empty is not an arm64 program'
case_fail init-shebang "root=PARTLABEL=noinit rootfstype=btrfs rw init=/bad/badshebang" 'root: init /bad/badshebang cannot run'
case_fail init-nointerp "root=PARTLABEL=noinit rootfstype=btrfs rw init=/bad/nointerp" 'root: init /bad/nointerp cannot run'
case_fail init-nolib "root=PARTLABEL=noinit rootfstype=btrfs rw init=/bad/nolib" 'root: init /bad/nolib cannot run: .*not found'
case_fail only-ram "root=/dev/ram rw" 'root: no usable root='
# norun-ro가 먼저 돈 뒤에 돈다. 쓸 수 있으면 /run을 만들고 넘어간다
case_switch norun-rw "root=PARTLABEL=norun rootfstype=btrfs rw" /dev/vda7

if want no-root; then
	echo "경우 no-root: root=가 없으면 전과 같다"
	start no-root "$disk" "buntos.wait=3"
	if wait_for 'shells on:' 60 && wait_for 'tb375fc:/# ' 15; then ok "셸이 떴다"; else bad "셸이 뜨지 않았다"; fi
	send "sed 's/^/LOG: /' /run/buntos/boot.log; echo DONE\$((40 + 2))"
	wait_for 'DONE42' 15 || bad "셸이 답하지 않았다"
	send 'poweroff -f'
	stop
	hasnt "루트 전환 기록이 없다" 'LOG: root: |bunt-init: root: '
	has "--late가 돌았다" 'LOG: usb gadget: dummy_udc.0'
	has "nvdata를 읽기 전용으로 붙였다" 'LOG: nvdata: /dev/vda2 mounted read-only'
	has "Wi-Fi 보정값을 찾았다" 'LOG: wifi calibration: /mnt/vendor/nvdata/APCFG/APRDEB/WIFI \(2048 bytes\)'
	if [[ $(disk_hash "$disk") == "$disk_sum" ]]; then ok "GPT와 안드로이드 파티션이 그대로다"; else bad "GPT나 안드로이드 파티션이 바뀌었다"; fi
fi

if want no-root-ecm; then
	echo "경우 no-root-ecm: initramfs의 ECM, telnetd, ttyGS0 셸"
	start no-root-ecm "$disk" "buntos.wait=3 buntos.usbnet=ecm buntos.telnet=1 buntos.usbshell=1"
	if wait_for 'shells on:' 60 && wait_for 'tb375fc:/# ' 15 && wait_for 'telnetd: 172' 15; then ok "셸과 telnetd가 떴다"; else bad "셸이나 telnetd가 뜨지 않았다"; fi
	sleep 2
	send "sed 's/^/LOG: /' /run/buntos/boot.log; grep ttyGS0 /etc/inittab | sed 's/^/TAB: /'; ls -l /proc/[0-9]*/fd/0 2>/dev/null | grep -c ttyGS0 | sed 's/^/GSHELLS: /'; echo DONE\$((40 + 2))"
	wait_for 'DONE42' 15 || bad "셸이 답하지 않았다"
	send 'poweroff -f'
	stop
	has "ECM으로 띄웠다" 'LOG: usb gadget: dummy_udc.0, acm \(ttyGS0\) \+ ecm'
	has "telnetd를 띄웠다" 'LOG: telnetd: 172\.16\.42\.1:23'
	has "inittab에 ttyGS0 셸을 더했다" 'TAB: ttyGS0::respawn:/bin/sh'
	has "ttyGS0에 셸이 돈다" 'GSHELLS: [1-9]'
fi

# boot.conf ------------------------------------------------------------------------------------------------------------
# 파티션 8(bconf)을 경우마다 새로 만든다. 루트의 init은 어느 서브볼륨인지, boot-choice, 마운트, boot.log, 그리고 맨 위를
# 다시 붙여 읽은 boot.conf를 찍는다(boot.conf는 서브볼륨 밖이라 루트에서 보이지 않는다)
mkroot_bc() {
	mkroot "$1"
	cat >"$1/sbin/init" <<-EOF
		#!/bin/sh
		[ \$\$ = 1 ] || exit 0
		# 커널 기록이 BC 줄 사이에 끼지 않게 한다(2026-12-09)
		dmesg -n 1 2>/dev/null
		echo "BC root=$2"
		sed 's/^/BC choice: /' /run/buntos/boot-choice
		sed 's/^/BC mount: /' /proc/self/mountinfo
		sed 's/^/BC log: /' /run/buntos/boot.log
		# 바뀐 곳(2026-12-12): 맨 위에 무엇이 있는지도 찍는다(BC top. 이전 시스템이 옛 루트를 남겼는지 본다)
		mkdir -p /tmp/top && mount -t btrfs -o subvolid=5 /dev/vda8 /tmp/top &&
			grep -v '^#' /tmp/top/boot.conf | tr '\n' ' ' | sed 's/^/BC conf: /' && echo &&
			ls /tmp/top | tr '\n' ' ' | sed 's/^/BC top: /' && echo && umount /tmp/top
		# 바뀐 곳(2026-12-12): /home에 무엇이 보이는지(@home 경우가 쓴다)
		cat /home/*/marker 2>/dev/null | sed 's/^/BC marker: /'
		echo BC-END
		poweroff -f
	EOF
	chmod 755 "$1/sbin/init"
}
# $@: boot.conf의 줄들. "-" 하나면 boot.conf 없이 만든다
mk_bconf() {
	local t="$work/bc"
	rm -rf "$t"
	mkdir -p "$t/roots"
	mkroot_bc "$t/buntos-full" FULL
	mkroot_bc "$t/roots/a" A
	mkroot_bc "$t/roots/b" B
	mkroot_bc "$t/roots/plain" PLAIN
	[[ $1 == - ]] || printf '%s\n' "$@" >"$t/boot.conf"
	truncate -s 200M "$work/bc.btrfs"
	mkfs.btrfs -q -f -m single -r "$t" --subvol buntos-full --subvol roots/a --subvol roots/b "$work/bc.btrfs"
	put "$disk" 8 "$work/bc.btrfs"
}
bc_args="root=PARTLABEL=bconf rootfstype=btrfs rw rootflags=subvol=buntos-full,noatime buntos.wait=5"
# 루트까지 넘어가는 경우. $1 이름, $2 더할 명령줄
bc_boot() {
	start "$1" "$disk" "$bc_args $2"
	wait_for 'BC-END' 90 || bad "루트의 init이 끝나지 않았다"
	stop
}
# 복구로 가서 initramfs 셸에 머무는 경우. 셸에서 맨 위를 붙여 boot.conf를 찍는다
bc_stay() {
	start "$1" "$disk" "$bc_args $2"
	if wait_for 'shells on:' 90 && wait_for 'tb375fc:/# ' 15; then ok "패닉 없이 셸이 떴다"; else bad "셸이 뜨지 않았다"; fi
	# 바뀐 곳(2026-12-09): 커널 기록이 같은 콘솔 줄에 끼어들어 무늬가 어긋나던 것을 막으려고 콘솔 기록 수준을 낮춘다
	send "dmesg -n 1; mkdir -p /tmp/top; mount -t btrfs -o subvolid=5 /dev/vda8 /tmp/top; grep -v '^#' /tmp/top/boot.conf | tr '\\n' ' ' | sed 's/^/BC conf: /'; echo; sed 's/^/BC choice: /' /run/buntos/boot-choice; umount /tmp/top; echo DONE\$((40 + 2))"
	wait_for 'DONE42' 15 || bad "셸이 답하지 않았다"
	send 'poweroff -f'
	stop
}
if [[ ${#only[@]} -gt 0 ]] && ! want bootconf; then
	:
# 바뀐 곳(2026-12-09): grep -q는 첫 줄에서 끝나 mkfs.btrfs가 SIGPIPE로 죽고, pipefail 아래에서는 그것이 실패로 읽혀
# --subvol이 있어도 건너뛰었다(맥 빌드 VM의 btrfs-progs 6.14에서 찾았다). 끝까지 읽는다
elif ! mkfs.btrfs --help 2>&1 | grep -- '--subvol' >/dev/null; then
	echo "boot.conf: mkfs.btrfs에 --subvol이 없어 건너뛴다 (btrfs-progs 6.11 이상)"
else
	echo "boot.conf (경우 이름 bootconf)"
	mk_bconf -
	bc_boot bc-none ""
	has "boot.conf가 없으면 명령줄의 buntos-full" '^BC root=FULL'
	has "boot-choice는 legacy" 'BC choice: kind=legacy'
	has "boot.conf 없음을 알렸다" 'BC log: boot.conf: none'
	has "rootflags를 그대로 썼다" 'BC mount: [0-9]+ [0-9]+ [0-9:]+ /buntos-full / rw,noatime'
	hasnt "맨 위를 새 루트로 가져가지 않았다" 'BC mount: .*/run/buntos/top'

	mk_bconf default=roots/a
	bc_boot bc-default ""
	has "default로 켰다" '^BC root=A'
	has "boot-choice" 'BC choice: root=roots/a'
	has "subvol만 바꾸고 다른 옵션은 남겼다" 'BC mount: [0-9]+ [0-9]+ [0-9:]+ /roots/a / rw,noatime'
	hasnt "맨 위를 새 루트로 가져가지 않았다" 'BC mount: .*/run/buntos/top'
	has "넘어가기 전에 pending=1을 적었다" 'BC conf: default=roots/a pending=1[[:space:]]*$'

	mk_bconf default=roots/a try=roots/b tries=1 pending=0
	bc_boot bc-try ""
	has "try를 먼저 켰다" '^BC root=B'
	has "kind=try" 'BC choice: kind=try'
	has "tries를 하나 썼다" 'BC conf: default=roots/a try=roots/b tries=0 pending=0[[:space:]]*$'
	bc_boot bc-try-back ""
	has "try가 잘 켜졌다는 표시 없이 tries를 다 쓰면 default" '^BC root=A'
	has "까닭을 남겼다" "BC log: boot.conf: try 'roots/b' did not come up in its tries"
	has "try를 지우고 default를 셌다" 'BC conf: default=roots/a pending=1[[:space:]]*$'

	mk_bconf default=roots/a try=roots/gone tries=2
	bc_boot bc-try-gone ""
	has "없는 try는 건너뛴다" '^BC root=A'
	has "까닭" "BC log: boot.conf: try 'roots/gone' is not a subvolume"

	mk_bconf default=roots/plain pending=0
	bc_boot bc-broken ""
	has "서브볼륨이 아닌 default는 믿지 않고 명령줄로" '^BC root=FULL'
	# 바뀐 곳(2026-12-09): 콘솔의 bunt-init 줄은 루트 init의 dmesg -n 1이 아직 내보내지 않은 것을 버려 흔들린다.
	# 같은 글이 남는 boot.log(BC log)로 본다
	has "알렸다" 'BC log: boot.conf: not usable, using the command line'
	has "고쳐 쓰지 않았다" 'BC conf: default=roots/plain pending=0[[:space:]]*$'

	mk_bconf default=roots/a try=roots/b tries=2 pending=3
	bc_boot bc-charger "buntos.lk_bootmode=8"
	has "꺼진 채 충전은 default로" '^BC root=A'
	has "kind=charger" 'BC choice: kind=charger'
	has "세지 않았다" 'BC conf: default=roots/a try=roots/b tries=2 pending=3[[:space:]]*$'

	mk_bconf default=roots/a pending=3
	bc_stay bc-recovery ""
	hasnt "루트로 넘어가지 않았다" '^BC root='
	has "복구로 간다고 알렸다" 'bunt-init: boot: roots/a did not come up 3 times in a row, starting recovery'
	has "boot-choice에 까닭" 'BC choice: why=boot-failed'
	has "횟수를 더 올리지 않았다" 'BC conf: default=roots/a pending=3[[:space:]]*$'
	hasnt "패닉이 없다" 'Kernel panic|Attempted to kill init'

	mk_bconf default=roots/a pending=0
	bc_stay bc-lk-recovery "buntos.lk_bootmode=2"
	hasnt "루트로 넘어가지 않았다" '^BC root='
	has "LK 복구를 알렸다" 'bunt-init: boot: the bootloader started recovery'
	has "boot.conf를 건드리지 않았다" 'BC conf: default=roots/a pending=0[[:space:]]*$'
	if [[ $(disk_hash "$disk") == "$disk_sum" ]]; then ok "GPT와 안드로이드 파티션이 그대로다"; else bad "GPT나 안드로이드 파티션이 바뀌었다"; fi
fi

# @home ----------------------------------------------------------------------------------------------------------------
# 바뀐 곳(2026-12-12, 설치기·복구 설계안 4.1a절). 파티션 8(bconf)에 루트 buntos-full(FULL)과 roots/a(A), 그리고 @home을 둔다.
# 루트 안의 /home에는 옛 홈(ROOT-HOME), @home에는 새 홈(HOME-SUB) 표시를 둔다. 루트의 init이 /home/*/marker를 찍는다
# mk_home <boot.conf 줄(빈 칸으로 나눔, 없으면 -)> <@home: subvol|plain|none> <루트의 /home: dir|file>
mk_home() {
	local t="$work/bc" sub=(--subvol buntos-full --subvol roots/a)
	rm -rf "$t"
	mkdir -p "$t/roots"
	mkroot_bc "$t/buntos-full" FULL
	mkroot_bc "$t/roots/a" A
	mkdir -p "$t/roots/a/home"
	case $3 in
	dir) mkdir -p "$t/buntos-full/home/old" && echo ROOT-HOME >"$t/buntos-full/home/old/marker" ;;
	file) echo not-a-directory >"$t/buntos-full/home" ;;
	esac
	case $2 in
	subvol | plain) mkdir -p "$t/@home/user" && echo HOME-SUB >"$t/@home/user/marker" ;;
	esac
	[[ $2 == subvol ]] && sub+=(--subvol @home)
	# shellcheck disable=SC2086 # 줄들을 낱말로 나눈다
	[[ $1 == - ]] || printf '%s\n' $1 >"$t/boot.conf"
	truncate -s 200M "$work/bc.btrfs"
	mkfs.btrfs -q -f -m single -r "$t" "${sub[@]}" "$work/bc.btrfs"
	put "$disk" 8 "$work/bc.btrfs"
}
if [[ ${#only[@]} -gt 0 ]] && ! want home; then
	:
elif ! mkfs.btrfs --help 2>&1 | grep -- '--subvol' >/dev/null; then
	echo "@home: mkfs.btrfs에 --subvol이 없어 건너뛴다 (btrfs-progs 6.11 이상)"
else
	echo "@home (경우 이름 home)"
	mk_home "default=buntos-full pending=0" subvol dir
	bc_boot home-sub ""
	has "루트는 buntos-full" '^BC root=FULL'
	has "@home을 /home에 붙였다(루트의 다른 옵션도 같다)" 'BC mount: [0-9]+ [0-9]+ [0-9:]+ /@home /home rw,noatime'
	has "/home에 새 홈이 보인다" 'BC marker: HOME-SUB'
	hasnt "루트 안의 옛 홈은 가려졌다" 'BC marker: ROOT-HOME'
	has "boot-choice에 home=@home" 'BC choice: home=@home'
	has "기록에 남겼다" 'BC log: home: @home on /home'
	has "boot.conf 셈은 그대로 한다" 'BC conf: default=buntos-full pending=1[[:space:]]*$'

	mk_home "default=roots/a" subvol dir
	bc_boot home-other-root ""
	has "다른 루트(되돌린 스냅숏 자리)로 켜도" '^BC root=A'
	has "같은 홈이 붙는다" 'BC marker: HOME-SUB'

	mk_home - subvol dir
	bc_boot home-legacy ""
	has "boot.conf가 없어도(명령줄의 루트)" 'BC choice: kind=legacy'
	has "@home을 붙인다" 'BC mount: [0-9]+ [0-9]+ [0-9:]+ /@home /home rw,noatime'

	mk_home "default=buntos-full pending=3" subvol dir
	bc_boot home-charger "buntos.lk_bootmode=8"
	has "꺼진 채 충전도" 'BC choice: kind=charger'
	has "@home을 붙인다" 'BC marker: HOME-SUB'

	mk_home "default=buntos-full pending=0" none dir
	bc_boot home-none ""
	has "@home이 없으면 home=none" 'BC choice: home=none'
	hasnt "/home에 아무것도 붙이지 않았다" 'BC mount: .* /home '
	has "루트 안의 홈이 그대로 보인다" 'BC marker: ROOT-HOME'

	mk_home "default=buntos-full pending=0" plain dir
	bc_boot home-plain ""
	has "서브볼륨이 아닌 @home 폴더는 쓰지 않는다" 'BC choice: home=none'
	hasnt "붙이지 않았다" 'BC mount: .* /home '

	mk_home "default=buntos-full pending=0" subvol file
	bc_stay home-fail ""
	hasnt "@home이 붙지 않으면 루트로 넘어가지 않는다" '^BC root='
	has "까닭을 알렸다" 'bunt-init: home: could not mount @home on /home'
	has "boot-choice에 까닭" 'BC choice: why=home'
	has "그 시동도 실패로 셌다" 'BC conf: default=buntos-full pending=1[[:space:]]*$'
	hasnt "패닉이 없다" 'Kernel panic|Attempted to kill init'
	if [[ $(disk_hash "$disk") == "$disk_sum" ]]; then ok "GPT와 안드로이드 파티션이 그대로다"; else bad "GPT나 안드로이드 파티션이 바뀌었다"; fi
fi

# 복구 메뉴 ------------------------------------------------------------------------------------------------------------
# 바뀐 곳(2026-12-09, 설치기·복구 설계안 5절). 파티션 8(bconf)에 buntos-full(FULL)과 apt-guard 스냅숏(SNAP)을, 9(misc)에
# bootloader_control(_b 활성)을 둔다. 화면은 1280x800 virtio-gpu다. QMP로 키를 누르고 화면을 뜬다.
# $@: boot.conf의 줄들. 맨 앞이 --no-modules면 스냅숏에 지금 커널의 모듈 디렉터리를 두지 않는다(커널 꾸러미를 깔기 전의 스냅숏)
# 바뀐 곳(2026-12-12): 스냅숏에 지금 커널($rel)의 모듈 디렉터리를 둔다. PR 24(1ff9ce7)부터 prev-system은 스냅숏에 지금 커널의
# 모듈이 없고 맞는 이전 커널도 없으면 아무것도 바꾸지 않고 멈춘다. 이 준비물은 그 전에 만들어 모듈이 없었고, 그래서 rec-auto가
# 그때부터 멈췄다(2026-12-12 맥 빌드 VM의 전체 실행에서 드러났다)
mk_rec() {
	local t="$work/rec" mods=1
	if [[ ${1-} == --no-modules ]]; then
		mods=''
		shift
	fi
	rm -rf "$t"
	mkdir -p "$t/snapshots"
	mkroot_bc "$t/buntos-full" FULL
	mkdir -p "$t/buntos-full/home/user"
	echo hi >"$t/buntos-full/home/user/a.txt"
	mkroot_bc "$t/snapshots/apt-20261201-031500" SNAP
	[[ -z $mods ]] || mkdir -p "$t/snapshots/apt-20261201-031500/usr/lib/modules/$rel"
	printf '%s\n' "$@" >"$t/boot.conf"
	truncate -s 200M "$work/bc.btrfs"
	mkfs.btrfs -q -f -m single -r "$t" --subvol buntos-full --subvol snapshots/apt-20261201-031500 "$work/bc.btrfs"
	put "$disk" 8 "$work/bc.btrfs"
	python3 -I - "$work/misc.bin" <<-'PY'
		import sys, zlib
		b = bytearray(1 << 20)
		bc = bytearray(32)
		bc[0:3] = b"_b\0"
		bc[4:8] = b"BCAB"
		bc[8], bc[9] = 1, 2
		bc[12] = 14 | (7 << 4) | 0x80
		bc[14] = 15 | (6 << 4)
		bc[28:32] = zlib.crc32(bytes(bc[:28])).to_bytes(4, "little")
		b[0x800:0x820] = bc
		open(sys.argv[1], "wb").write(b)
	PY
	put "$disk" 9 "$work/misc.bin"
}
# misc 파티션의 활성 슬롯과 명령 칸("a -"처럼)
misc_state() {
	dd if="$disk" bs=4096 skip="$(part_start "$disk" 9)" count=1 status=none | python3 -I -c '
import sys
b = sys.stdin.buffer.read()
bc = b[0x800:0x820]
print(("a" if (bc[12] & 15) >= (bc[14] & 15) else "b") + " " + (b[:13].decode(errors="replace").strip("\0") or "-"))'
}
# QMP 명령을 차례로 보낸다(JSON 한 줄씩). 오류면 1
qmp() {
	python3 -I - "$work/qmp.sock" "$@" <<-'PY'
		import json, socket, sys
		s = socket.socket(socket.AF_UNIX)
		s.settimeout(20)
		s.connect(sys.argv[1])
		f = s.makefile("rw")
		def reply():
		    while True:
		        m = json.loads(f.readline())
		        if "event" not in m:
		            return m
		reply()
		for c in ['{"execute": "qmp_capabilities"}'] + sys.argv[2:]:
		    f.write(c + "\n")
		    f.flush()
		    r = reply()
		    if "error" in r:
		        print("QMP:", r["error"], file=sys.stderr)
		        sys.exit(1)
	PY
}
# 키 하나를 눌렀다 뗀다. $1 qcode(volumeup, volumedown, power)
press() {
	qmp "{\"execute\": \"send-key\", \"arguments\": {\"keys\": [{\"type\": \"qcode\", \"data\": \"$1\"}], \"hold-time\": 150}}"
	sleep 0.5
}
# 바뀐 곳(2026-12-09): 켤 때 누르고 있는 키. QMP 연결 하나로 20ms마다 누름을 다시 보내다가 $2 파일이 생기면 뗀다.
# 장치가 생기기 전의 키는 QEMU가 버리고 init의 keys-held는 키 장치가 생기고 0.1초 안팎에 돌아, 0.3초마다 QMP에 새로
# 붙어 보내던 예전 방식은 그 틈을 놓쳤다. QMP는 한 번에 하나만 붙으므로 그동안 다른 qmp를 부르지 않는다
hold_key() {
	python3 -I - "$work/qmp.sock" "$1" "$2" <<-'PY'
		import json, os, socket, sys, time
		sock, key, stop = sys.argv[1:4]
		s = socket.socket(socket.AF_UNIX)
		s.settimeout(20)
		s.connect(sock)
		f = s.makefile("rw")
		def call(c):
		    f.write(json.dumps(c) + "\n")
		    f.flush()
		    while True:
		        m = json.loads(f.readline())
		        if "event" not in m:
		            return m
		f.readline()
		call({"execute": "qmp_capabilities"})
		def ev(down):
		    return {"execute": "input-send-event", "arguments": {"events": [
		        {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": key}}}]}}
		end = time.monotonic() + 120
		while not os.path.exists(stop) and time.monotonic() < end:
		    call(ev(True))
		    time.sleep(0.02)
		call(ev(False))
	PY
}
# 화면을 $1(PPM)로 뜬다
shot() {
	rm -f "$1"
	qmp "{\"execute\": \"screendump\", \"arguments\": {\"filename\": \"$1\"}}" && [[ -s $1 ]]
}
# 뜬 화면(PPM)과 preview(PNG)의 다른 픽셀 수. 크기가 다르면 -1
diff_pixels() {
	python3 -I - "$1" "$2" <<-'PY'
		import sys, zlib, struct
		ppm = open(sys.argv[1], "rb").read()
		parts = ppm.split(maxsplit=4)
		w, h = int(parts[1]), int(parts[2])
		a = parts[4][: w * h * 3]
		png = open(sys.argv[2], "rb").read()
		pos, idat, pw, ph = 8, b"", 0, 0
		while pos < len(png):
		    n, kind = struct.unpack(">I4s", png[pos : pos + 8])
		    body = png[pos + 8 : pos + 8 + n]
		    if kind == b"IHDR":
		        pw, ph = struct.unpack(">II", body[:8])
		    elif kind == b"IDAT":
		        idat += body
		    pos += 12 + n
		if (pw, ph) != (w, h):
		    print(-1)
		    sys.exit(0)
		raw = zlib.decompress(idat)
		stride = 1 + w * 3
		b = b"".join(raw[y * stride + 1 : (y + 1) * stride] for y in range(h))
		print(sum(1 for i in range(0, len(a), 3) if a[i : i + 3] != b[i : i + 3]))
	PY
}
# 화면이 preview($1 화면 이름, $2 사실 파일)와 같아지기를 $3초까지 기다린다. 끝내 다르면 둘 다 기록에 남긴다
screen_is() {
	local want="$work/want-$1.png" got="$work/log/$name-$1.ppm" end d=''
	"$work/buntos-recovery" preview "$1" "$want" 1280x800 --facts "$2" || return 1
	end=$((SECONDS + ${3:-20}))
	while ((SECONDS < end)); do
		if shot "$got" && d=$(diff_pixels "$got" "$want") && [[ $d == 0 ]]; then
			rm -f "$got"
			return 0
		fi
		sleep 1
	done
	cp "$want" "$work/log/$name-$1-want.png"
	echo "  (다른 픽셀 ${d:-?}개: $got, $work/log/$name-$1-want.png)"
	return 1
}
rec_args="root=PARTLABEL=bconf rootfstype=btrfs rw rootflags=subvol=buntos-full buntos.wait=5"
# 복구 메뉴 시험용으로 띄운다: 화면, 키보드, QMP
rec_start() {
	name=$1
	rm -f "$work/qmp.sock"
	qemu_extra=(-device virtio-gpu-pci -device virtio-keyboard-pci -qmp "unix:$work/qmp.sock,server=on,wait=off")
	start "$1" "$disk" "$rec_args $2"
	qemu_extra=()
	local _
	for _ in $(seq 1 50); do
		[[ -S $work/qmp.sock ]] && break
		sleep 0.1
	done
}
# 기대하는 사실(probe가 낼 것). 메뉴 그림을 맞대는 데 쓴다
rec_facts() {
	printf '%s\n' model=TB375FC slot=b "kernel=$build" terminal=1 android=1 export=1 "$@" >"$work/facts"
}

if [[ ${#only[@]} -gt 0 ]] && ! want recovery; then
	:
elif ! mkfs.btrfs --help 2>&1 | grep -- '--subvol' >/dev/null; then
	echo "복구 메뉴: mkfs.btrfs에 --subvol이 없어 건너뛴다 (btrfs-progs 6.11 이상)"
elif [[ ! -x $work/buntos-recovery ]]; then
	bad "복구 메뉴: initramfs에 buntos-recovery가 없다"
else
	echo "복구 메뉴 (경우 이름 recovery)"

	# 자동: 같은 루트가 세 번 켜지지 않았다 → 이전 시스템을 미리 골라 둔다 → 전원 키 → 스냅숏으로 바꾸고 다시 켠다
	mk_rec default=buntos-full pending=3
	rec_facts prev_system=2026-12-01 prev_system_home=revert
	rec_start rec-auto ""
	if wait_for 'bunt-init: recovery: menu \(auto\)' 90; then ok "자동으로 메뉴를 띄웠다"; else bad "메뉴를 띄우지 않았다"; fi
	if screen_is menu "$work/facts" 30; then ok "화면이 preview와 픽셀까지 같다(이전 시스템을 미리 골랐다)"; else bad "화면이 preview와 다르다"; fi
	press volumedown
	if ! screen_is menu "$work/facts" 2; then ok "음량 아래 키로 고른 줄이 움직였다"; else bad "음량 아래 키가 듣지 않았다"; fi
	press volumeup
	if screen_is menu "$work/facts" 10; then ok "음량 위 키로 돌아왔다"; else bad "음량 위 키가 듣지 않았다"; fi
	press power
	if wait_for 'bunt-init: recovery: rebooting' 60; then ok "이전 시스템으로 바꾸고 다시 켠다"; else bad "다시 켜지 않았다"; fi
	stop
	has "스냅숏으로 바꿨다고 알렸다" 'recovery: root: buntos-full is now apt-20261201-031500'
	hasnt "패닉이 없다" 'Kernel panic|Attempted to kill init'
	bc_boot rec-auto-after ""
	has "다음 부팅은 스냅숏(SNAP)으로 켠다" '^BC root=SNAP'
	has "실패 횟수를 0으로 되돌렸다" 'BC conf: default=buntos-full pending=1[[:space:]]*$'
	has "옛 루트를 이름을 바꿔 남겼다" '^BC top: .*buntos-full\.before-rollback-[0-9]{8}-[0-9]{6} '

	# 바뀐 곳(2026-12-12): 스냅숏에 지금 커널의 모듈이 없고 맞는 이전 커널(prev.img)도 없다 → 이전 시스템이 아무것도 바꾸지
	# 않고 멈춘다 → 실패 화면에서 전원 키로 메뉴에 돌아온다 → 다시 시도하기 → 그대로 buntos-full로 켠다
	mk_rec --no-modules default=buntos-full pending=3
	rec_facts prev_system=2026-12-01 prev_system_home=revert
	rec_start rec-nomods ""
	if wait_for 'bunt-init: recovery: menu \(auto\)' 90 && screen_is menu "$work/facts" 30; then
		ok "자동으로 메뉴를 띄웠다(모듈 없는 스냅숏)"
	else
		bad "메뉴를 띄우지 않았다(모듈 없는 스냅숏)"
	fi
	press power
	if wait_for 'recovery: apt-20261201-031500 has no modules for kernel [^ ]+ and no previous kernel fits it' 60; then
		ok "모듈이 없는 스냅숏에서 멈췄다"
	else
		bad "모듈이 없는 스냅숏에서 멈추지 않았다"
	fi
	# 위 줄은 recovery-action이 끝나기 직전에 낸다. 메뉴가 끝난 것을 알아채고 실패 화면을 그릴 때까지 기다린다(그 전의
	# 전원 키는 동작 중 화면이 버린다. 메뉴의 기록은 콘솔이 아니라 /run/buntos/recovery.log로 가서 기다릴 줄이 없다)
	sleep 2
	press power
	if screen_is menu "$work/facts" 15; then ok "실패 화면에서 전원 키로 메뉴에 돌아왔다(사실도 그대로다)"; else bad "메뉴로 돌아오지 않았다"; fi
	press volumeup
	press power
	if wait_for 'bunt-init: recovery: rebooting' 60; then ok "다시 시도하기를 골랐다"; else bad "다시 켜지 않았다"; fi
	stop
	hasnt "루트를 바꾸지 않았다" 'recovery: root: .* is now '
	hasnt "패닉이 없다" 'Kernel panic|Attempted to kill init'
	bc_boot rec-nomods-after ""
	has "그대로 buntos-full(FULL)로 켰다" '^BC root=FULL'
	has "실패 횟수를 0으로 되돌렸다" 'BC conf: default=buntos-full pending=1[[:space:]]*$'
	hasnt "옛 루트를 옮겨 두지 않았다" '^BC top: .*before-rollback'
	if [[ $(disk_hash "$disk") == "$disk_sum" ]]; then ok "GPT와 안드로이드 파티션이 그대로다"; else bad "GPT나 안드로이드 파티션이 바뀌었다"; fi

	# LK 복구 모드: 다시 시도하기를 미리 고른다 → 위로 두 번(안드로이드) → 슬롯 a
	mk_rec default=buntos-full pending=0
	rec_facts prev_system=2026-12-01 prev_system_home=revert
	rec_start rec-lk "buntos.lk_bootmode=2"
	if wait_for 'bunt-init: recovery: menu \(bootloader\)' 90; then ok "LK 복구 모드에서 메뉴를 띄웠다"; else bad "메뉴를 띄우지 않았다"; fi
	if screen_is menu-bootloader "$work/facts" 30; then ok "화면이 preview와 같다(다시 시도하기를 골랐다)"; else bad "화면이 preview와 다르다"; fi
	press volumeup
	press volumeup
	press power
	if wait_for 'bunt-init: recovery: rebooting' 60; then ok "안드로이드로 다시 켠다"; else bad "다시 켜지 않았다"; fi
	stop
	if [[ $(misc_state) == "a -" ]]; then ok "misc에서 슬롯 a가 활성이다"; else bad "misc: $(misc_state)"; fi
	if [[ $(disk_hash "$disk") == "$disk_sum" ]]; then ok "GPT와 안드로이드 파티션이 그대로다"; else bad "GPT나 안드로이드 파티션이 바뀌었다"; fi

	# 파일 꺼내기: 켜 둔 화면 → 전원 키로 끄고 메뉴로 → 다시 시도하기
	mk_rec default=buntos-full pending=0
	rec_start rec-export "buntos.lk_bootmode=2"
	wait_for 'bunt-init: recovery: menu \(bootloader\)' 90 || bad "메뉴를 띄우지 않았다"
	sleep 3
	press volumedown
	press volumedown
	press power
	if wait_for 'recovery: export: .* on http://172\.16\.42\.1:80 \(read-only\)' 60; then ok "파일 꺼내기를 켰다"; else bad "파일 꺼내기가 켜지지 않았다"; fi
	sleep 2
	if screen_is export "$work/facts" 10 || screen_is export-waiting "$work/facts" 5; then ok "켜 둔 화면이 preview와 같다"; else bad "켜 둔 화면이 다르다"; fi
	press power
	if wait_for 'recovery: export: stopped' 30; then ok "전원 키로 껐다"; else bad "끄지 않았다"; fi
	press volumeup
	press volumeup
	press power
	if wait_for 'bunt-init: recovery: rebooting' 60; then ok "메뉴로 돌아와 다시 시도하기를 골랐다"; else bad "메뉴로 돌아오지 않았다"; fi
	stop

	# 손: 켤 때 음량 아래 키를 누르고 있다 → 60초 동안 아무것도 고르지 않으면 그대로 켠다
	mk_rec default=buntos-full pending=0
	rm -f "$work/keys.stop"
	rec_start rec-manual ""
	hold_key volumedown "$work/keys.stop" >"$work/log/$name-keys.log" 2>&1 &
	keys=$!
	# 메뉴가 뜨거나 보통으로 넘어가면 뗀다. 메뉴는 뜰 때 눌려 있던 키를 뗄 때까지 받지 않는다
	wait_for 'bunt-init: recovery: menu|root: switching' 60 || true
	touch "$work/keys.stop"
	wait "$keys" || echo "  (키 보내기가 실패했다: $work/log/$name-keys.log)"
	if wait_for 'bunt-init: recovery: menu \(manual\)' 5; then ok "음량 아래 키로 메뉴를 띄웠다"; else bad "손으로 들어가지 못했다"; fi
	if wait_for 'BC-END' 100; then ok "60초 뒤 그대로 켰다"; else bad "그대로 켜지 않았다"; fi
	stop
	has "아무것도 고르지 않았다고 알렸다" 'bunt-init: recovery: nothing chosen, booting'
	has "보통처럼 buntos-full로 켰다" '^BC root=FULL'
	has "보통처럼 횟수를 셌다" 'BC conf: default=buntos-full pending=1[[:space:]]*$'

	# buntos.recovery=0: 예전처럼 셸
	mk_rec default=buntos-full pending=3
	rec_start rec-off "buntos.recovery=0"
	if wait_for 'shells on:' 90 && wait_for 'tb375fc:/# ' 15; then ok "메뉴 없이 셸로 남았다"; else bad "셸이 뜨지 않았다"; fi
	send 'poweroff -f'
	stop
	hasnt "메뉴를 띄우지 않았다" 'recovery: menu'
fi

# 공장 초기화 ----------------------------------------------------------------------------------------------------------
# 바뀐 곳(2026-12-12, 설치기·복구 설계안 4.1b절). recovery-action-test.sh가 디스크 일을 진짜 btrfs에서 자세히 보므로, 여기서는
# initramfs가 그 일을 부르는 길만 본다: 메뉴에서 고르고 전원 키를 3초 누르기, 끊긴 초기화를 루트로 넘어가지 않고 마저 하기
# (메뉴의 --entry factory), 메뉴 없이(buntos.recovery=0) 마저 하기, 꺼진 채 충전에서는 손대지 않기. 그다음 부팅에서
# 새 루트가 켜지고 맨 위에 남길 것만 남았는지, boot_b에 그 판의 부트 이미지가 들어갔는지 본다.
# 파티션 8(bconf)의 맨 위: buntos-full(FULL, 안에 서브볼륨 swap과 root의 SSH 키, 지금 커널의 모듈), apt-guard 스냅숏, 옛 루트
# roots/before, 옛 평평한 트리(usr/), 옛 홈이 든 @home, 읽기 전용 이미지 images/$fac_img(IMG, 다른 커널 판의 모듈과 두
# 프로필의 부트 이미지), firmware/. 이미지의 init은 펌웨어·SSH 키·모듈 목록도 찍는다
fac_img=20261212-a74e934
fac_krel=7.2.12-tb375fc-999
# 이미지 루트의 init에 펌웨어·키·모듈 목록과 맨 위 roots/·images/ 안을 찍는 줄을 더한다. $1 루트
fac_init_facts() {
	local f="$1/sbin/init"
	grep -vx -e 'echo BC-END' -e 'poweroff -f' "$f" >"$f.new"
	cat >>"$f.new" <<-'EOF'
		ls /usr/lib/firmware | tr '\n' ' ' | sed 's/^/BC fw: /'; echo
		cat /root/.ssh/authorized_keys 2>/dev/null | sed 's/^/BC keys: /'
		ls /usr/lib/modules | tr '\n' ' ' | sed 's/^/BC mods: /'; echo
		if mount -t btrfs -o subvolid=5 /dev/vda8 /tmp/top; then
			ls -a /tmp/top/roots | tr '\n' ' ' | sed 's/^/BC roots: /'; echo
			ls -a /tmp/top/images | tr '\n' ' ' | sed 's/^/BC images: /'; echo
			umount /tmp/top
		fi
		echo BC-END
		poweroff -f
	EOF
	mv "$f.new" "$f"
	chmod 755 "$f"
}
# 이미지 루트의 판 정보·모듈·부트 이미지. $1 루트
fac_image_files() {
	mkdir -p "$1/usr/lib/buntos/boot/$fac_krel" "$1/usr/lib/modules/$fac_krel"
	printf 'version=%s\ncommit=a74e934\nkernel=%s\n' "$fac_img" "$fac_krel" >"$1/usr/lib/buntos/image.info"
	cp "$work/fac-boot-dev.img" "$1/usr/lib/buntos/boot/$fac_krel/boot-dev.img"
	cp "$work/fac-boot-release.img" "$1/usr/lib/buntos/boot/$fac_krel/boot-release.img"
	echo dep >"$1/usr/lib/modules/$fac_krel/modules.dep"
	fac_init_facts "$1"
}
# $1: before(초기화 전 그대로) 또는 cleaned(지우기까지 끝나고 부트 이미지만 남은 맨 위). 나머지: 맨 위에 둘 "경로=내용" 파일
# (내용의 ;는 줄바꿈)
mk_fac() {
	local t="$work/fac" kind=$1 sub=(--subvol "ro:images/$fac_img") kv
	shift
	rm -rf "$t"
	mkdir -p "$t/images" "$t/roots" "$t/firmware/files/mediatek" "$t/@home"
	mkroot_bc "$t/images/$fac_img" IMG
	fac_image_files "$t/images/$fac_img"
	echo fw-a >"$t/firmware/files/fw-a.bin"
	echo fw-b >"$t/firmware/files/mediatek/fw-b.bin"
	(cd "$t/firmware/files" && sha256sum fw-a.bin mediatek/fw-b.bin) >"$t/firmware/SHA256SUMS"
	if [[ $kind == before ]]; then
		mkroot_bc "$t/buntos-full" FULL
		# 바뀐 곳(2026-12-12): @home을 붙일 자리. 이미지(IMG)에는 일부러 두지 않는다: 초기화가 새 루트에 만들어야 한다
		mkdir -p "$t/buntos-full/home"
		mkdir -p "$t/buntos-full/swap" "$t/buntos-full/root/.ssh" "$t/buntos-full/usr/lib/modules/$rel"
		echo 'ssh-ed25519 AAAA test@mac' >"$t/buntos-full/root/.ssh/authorized_keys"
		mkdir -p "$t/snapshots"
		mkroot_bc "$t/snapshots/apt-20261201-031500" SNAP
		mkroot_bc "$t/roots/before" BEFORE
		mkdir -p "$t/usr/lib"
		echo old-flat >"$t/usr/lib/old-file"
		mkdir -p "$t/@home/user"
		echo HOME-OLD >"$t/@home/user/marker"
		echo default=buntos-full >"$t/boot.conf"
		sub+=(--subvol buntos-full --subvol buntos-full/swap --subvol snapshots/apt-20261201-031500 --subvol roots/before)
	else
		# 새 루트는 이미지의 쓰기 가능한 사본에 펌웨어를 넣고 지금 커널의 모듈을 잠깐 옮겨 둔 것이다
		cp -a "$t/images/$fac_img" "$t/roots/$fac_img-20261212-120000"
		mkdir -p "$t/roots/$fac_img-20261212-120000/usr/lib/modules/$rel" "$t/roots/$fac_img-20261212-120000/home"
		cp -a "$t/firmware/files/." "$t/roots/$fac_img-20261212-120000/usr/lib/firmware/"
		echo "default=roots/$fac_img-20261212-120000" >"$t/boot.conf"
		sub+=(--subvol "roots/$fac_img-20261212-120000")
	fi
	sub+=(--subvol @home)
	for kv in "$@"; do
		mkdir -p "$(dirname "$t/${kv%%=*}")"
		printf '%s\n' "${kv#*=}" | tr ';' '\n' >"$t/${kv%%=*}"
	done
	truncate -s 200M "$work/bc.btrfs"
	mkfs.btrfs -q -f -m single -r "$t" "${sub[@]}" "$work/bc.btrfs"
	put "$disk" 8 "$work/bc.btrfs"
	# boot_b는 경우마다 비운다
	fallocate -p -o $(($(part_start "$disk" 10) * 4096)) -l $(($(part_size "$disk" 10) * 4096)) "$disk"
}
# boot_b 앞쪽이 $1 파일과 같은가
boot_b_is() {
	[[ $(dd if="$disk" bs=4096 skip="$(part_start "$disk" 10)" count=$(($(stat -c %s "$1") / 4096)) status=none |
		sha256sum | cut -d' ' -f1) == $(sha256sum <"$1" | cut -d' ' -f1) ]]
}
# 초기화 뒤의 부팅: 새 루트(IMG)가 켜지고 맨 위에 남길 것만 있다. $1 이름, $2 새 루트 이름의 무늬.
# 바뀐 곳(2026-12-12): 직렬 줄은 \r\n으로 끝나므로(맥 VM) 줄 끝은 [[:space:]]*$로 맞댄다
fac_after() {
	bc_boot "$1" ""
	has "새 루트(이미지의 사본)로 켰다" '^BC root=IMG'
	has "boot.conf의 default가 새 루트다" "BC conf: default=roots/$2 pending=1[[:space:]]*\$"
	has "맨 위에는 남길 것만 있다" 'BC top: @home boot\.conf firmware images roots[[:space:]]*$'
	has "roots/에는 새 루트만 있다(옛 루트와 .part는 지웠다)" "BC roots: \\. \\.\\. ${2}[[:space:]]*\$"
	has "images/의 판은 그대로다" "BC images: \\. \\.\\. ${fac_img}[[:space:]]*\$"
	has "새 루트에 펌웨어가 들어갔다" 'BC fw: fw-a\.bin mediatek[[:space:]]*$'
	has "옮겨 둔 지금 커널의 모듈은 치웠다" "BC mods: ${fac_krel}[[:space:]]*\$"
	has "빈 @home을 /home에 붙였다" 'BC mount: [0-9]+ [0-9]+ [0-9:]+ /@home /home rw'
	hasnt "옛 홈은 남지 않았다" 'BC marker: '
	hasnt "패닉이 없다" 'Kernel panic|Attempted to kill init'
}

if [[ ${#only[@]} -gt 0 ]] && ! want factory; then
	:
elif ! mkfs.btrfs --help 2>&1 | grep -- '--subvol' >/dev/null; then
	echo "공장 초기화: mkfs.btrfs에 --subvol이 없어 건너뛴다 (btrfs-progs 6.12 이상)"
elif [[ ! -x $work/buntos-recovery ]]; then
	bad "공장 초기화: initramfs에 buntos-recovery가 없다"
else
	echo "공장 초기화 (경우 이름 factory)"
	head -c 65536 /dev/urandom >"$work/fac-boot-dev.img"
	head -c 65536 /dev/urandom >"$work/fac-boot-release.img"

	# 메뉴: LK 복구 모드 → 공장 초기화 줄이 보인다 → 위로 두 번(다시 시도하기 → 터미널 → 공장 초기화) → 전원 키 → 확인 화면에서
	# 전원 키를 3초 넘게 누른다 → 출시용 부트 이미지를 쓰고 다시 켠다. 출시용이라 root의 SSH 키는 옮기지 않는다
	mk_fac before
	rec_facts prev_system=2026-12-01 prev_system_home=keep factory=1
	rec_start fac-menu "buntos.lk_bootmode=2"
	if wait_for 'bunt-init: recovery: menu \(bootloader\)' 90; then ok "LK 복구 모드에서 메뉴를 띄웠다"; else bad "메뉴를 띄우지 않았다"; fi
	if screen_is menu-bootloader "$work/facts" 30; then ok "공장 초기화 줄이 있는 메뉴가 preview와 같다"; else bad "화면이 preview와 다르다"; fi
	press volumeup
	press volumeup
	press power
	sleep 1
	shot "$work/log/fac-menu-confirm.ppm" || true
	rm -f "$work/keys.stop"
	hold_key power "$work/keys.stop" >"$work/log/fac-menu-keys.log" 2>&1 &
	keys=$!
	sleep 5
	touch "$work/keys.stop"
	# 초기화가 끝나 다시 켜면(-no-reboot라 QEMU가 끝난다) 아직 누르고 있던 QMP 연결이 끊긴다. 여기서는 그것이 정상이고,
	# 결과는 아래 줄들이 본다
	wait "$keys" || true
	if wait_for 'bunt-init: recovery: rebooting' 120; then ok "초기화하고 다시 켠다"; else bad "다시 켜지 않았다"; fi
	stop
	if boot_b_is "$work/fac-boot-release.img"; then ok "boot_b에 그 판의 출시용 부트 이미지를 썼다"; else bad "boot_b가 그 판의 출시용 부트 이미지가 아니다"; fi
	if [[ $(disk_hash "$disk") == "$disk_sum" ]]; then ok "GPT와 안드로이드 파티션이 그대로다"; else bad "GPT나 안드로이드 파티션이 바뀌었다"; fi
	fac_after fac-menu-after "$fac_img-[0-9]{8}-[0-9]{6}"
	hasnt "출시용은 SSH 키를 옮기지 않았다" 'BC keys: '

	# 끊긴 초기화(새 루트를 만들다 꺼졌다): 보통으로 켜도 루트로 넘어가지 않고 진행 화면부터 마저 한다. 같은 루트 이름,
	# 적어 둔 프로필(개발용)의 부트 이미지, 적어 둔 SSH 키
	mk_fac before "factory.pending=image=$fac_img;root=roots/$fac_img-20261212-120000;profile=dev;release=$rel;old=buntos-full" \
		"factory.keys=ssh-ed25519 AAAA test@mac" "roots/$fac_img-20261212-120000.part/usr/half-done=x"
	rec_start fac-resume "buntos.profile=dev"
	if wait_for 'bunt-init: recovery: menu \(factory\)' 90; then ok "끊긴 초기화를 보고 메뉴(진행 화면)로 갔다"; else bad "메뉴로 가지 않았다"; fi
	if wait_for 'bunt-init: recovery: rebooting' 120; then ok "키 없이 마저 하고 다시 켠다"; else bad "다시 켜지 않았다"; fi
	stop
	has "루트로 넘어가지 않는다고 알렸다" 'bunt-init: boot: a factory reset did not finish, finishing it'
	hasnt "그 부팅은 루트로 넘어가지 않았다" '^BC root='
	if boot_b_is "$work/fac-boot-dev.img"; then ok "boot_b에 적어 둔 프로필(개발용)의 부트 이미지를 썼다"; else bad "boot_b가 개발용 부트 이미지가 아니다"; fi
	fac_after fac-resume-after "$fac_img-20261212-120000"
	has "개발용은 적어 둔 SSH 키를 옮겼다" 'BC keys: ssh-ed25519 AAAA test@mac'

	# 메뉴 없이(buntos.recovery=0): 지우기까지 끝나고 부트 이미지 맞추기만 남았다(factory.kernel)
	mk_fac cleaned "factory.kernel=image=$fac_img;root=roots/$fac_img-20261212-120000;profile=release;release=$rel"
	start fac-headless "$disk" "$rec_args buntos.recovery=0"
	if wait_for 'bunt-init: recovery: factory reset finished without the menu, rebooting' 90; then
		ok "메뉴 없이 마저 하고 다시 켠다"
	else
		bad "메뉴 없이 마저 하지 않았다"
	fi
	stop
	if boot_b_is "$work/fac-boot-release.img"; then ok "boot_b에 출시용 부트 이미지를 썼다"; else bad "boot_b에 부트 이미지를 쓰지 않았다"; fi
	fac_after fac-headless-after "$fac_img-20261212-120000"

	# 꺼진 채 충전: 끊긴 초기화가 있어도 손대지 않고 충전만 한다(옛 루트로 켜고 표시 파일은 남는다)
	mk_fac before "factory.pending=image=$fac_img;root=roots/$fac_img-20261212-120000;profile=release;release=$rel;old=buntos-full"
	bc_boot fac-charger "buntos.lk_bootmode=8"
	has "충전만 한다고 알렸다" 'BC log: boot: a factory reset is not finished; charging only'
	has "옛 루트로 켰다" '^BC root=FULL'
	has "맨 위를 지우지 않았고 표시 파일이 남았다" 'BC top: .*buntos-full .*factory\.pending .*snapshots '
	has "옛 홈이 그대로다" 'BC marker: HOME-OLD'
	if boot_b_is "$work/fac-boot-release.img"; then bad "boot_b를 썼다"; else ok "boot_b를 쓰지 않았다"; fi
	if [[ $(disk_hash "$disk") == "$disk_sum" ]]; then ok "GPT와 안드로이드 파티션이 그대로다"; else bad "GPT나 안드로이드 파티션이 바뀌었다"; fi
fi

# systemd까지 가는 경우 ---------------------------------------------------------------------------------------------
# 진짜 이미지의 루트 파티션 파일을 디스크에 쓴다. 파티션은 파일 시스템보다 1GiB 크고 뒤에 빈 자리가 있어, systemd-repart가 돌면
# GPT를 고친다. 스왑 형식의 파티션도 있어 gpt-auto 생성기가 돌면 붙인다. 기기에서 볼 수 없는 호스트 쪽은 같은 커널의 dummy_hcd로
# 대신한다: 호스트 쪽 네트워크를 netns에 넣어 DHCP와 SSH를 가젯 너머로 한다
if [[ -n $rootraw ]]; then
	echo "진짜 이미지의 루트"
	disk2="$work/disk2.img"
	raw_mib=$(($(stat -c %s "$rootraw") / 1048576 + 1))
	truncate -s $((raw_mib + 1024 + 1024 + 128))M "$disk2"
	sfdisk_script buntos $((raw_mib + 1024))MiB | sed 's/^name=buntos/name=fakeswap, size=8MiB, type=0657fd6d-a4ab-43c4-84e5-0933c84b4f4f\n&/' |
		sfdisk -q --sector-size 4096 "$disk2"
	fill_android "$disk2"
	head -c $((8 << 20)) /dev/zero >"$work/swap.bin"
	mkswap -q -p 4096 "$work/swap.bin"
	put "$disk2" 4 "$work/swap.bin"
	put "$disk2" 5 "$rootraw"
	disk2_sum=$(disk_hash "$disk2" 4)
	ssh-keygen -q -t ed25519 -N '' -C test -f "$work/key"
	cred=$(base64 -w0 "$work/key.pub")
	# 시험 도구는 둘째 디스크(tar)로 넘긴다. 첫째 디스크의 파티션 번호를 흔들지 않는다
	mkdir -p "$work/guest"
	install -m 0600 "$work/key" "$work/guest/key"
	cat >"$work/guest/run.sh" <<-'EOF'
		#!/bin/bash
		# 기기 안에서 돈다. 사실을 찍기만 한다. 판단은 test.sh가 한다. 읽기 전용 루트에서도 돌도록 /run에만 쓴다
		T=/run/guest
		echo "STATE: $(timeout "${STATE_WAIT:-150}" systemctl is-system-running --wait)"
		systemctl list-jobs --no-legend | sed 's/^/JOB: /'
		systemctl --failed --no-legend | sed 's/^/FAILED: /'
		sed 's/^/LOG: /' /run/buntos/boot.log
		findmnt -rno TARGET,SOURCE,FSTYPE,OPTIONS | sed 's/^/MNT: /'
		echo "PID1: $(cat /proc/1/comm) $(systemctl --version | head -n 1)"
		for u in systemd-repart.service systemd-repart.socket systemd-repart@x.service; do
			echo "LOAD $u: $(systemctl show -p LoadState --value "$u")"
		done
		for u in ssh.service ssh.socket buntos-usb-gadget.service buntos-usb-shell.service buntos-usb-sshd.service systemd-growfs-root.service; do
			echo "ACTIVE $u: $(systemctl is-active "$u") $(systemctl is-enabled "$u" 2>&1)"
		done
		ls -l /etc/systemd/system-generators/ /run/systemd/system-generators/ | sed 's/^/GENMASK: /'
		ls /run/systemd/generator /run/systemd/generator.late 2>/dev/null | sed 's/^/GENOUT: /'
		grep -v '^Filename' /proc/swaps | sed 's/^/SWAP: /'
		echo "FS: $(stat -f -c '%S %b' /) PART: $(blockdev --getsize64 /dev/vda5)"
		btrfs filesystem show / | sed 's/^/BTRFS: /'
		journalctl -b -u systemd-growfs-root.service --no-pager | tail -n 3 | sed 's/^/GROWFS: /'
		# 가려 두었으므로 할 일이 없어야 한다
		systemd-repart --dry-run=no 2>&1 | sed 's/^/REPART: /'
		echo "REPART-RC: ${PIPESTATUS[0]}"
		# 대조: 가리지 않았다면 파티션 표를 고친다 (시험 운전이라 쓰지 않는다)
		systemd-repart --dry-run=yes --definitions=/usr/lib/repart.d 2>&1 | sed 's/^/CONTROL: /'
		# 대조: EFI가 아니어도 생성기는 GPT를 읽어 유닛을 만든다
		mkdir -p $T/g1 $T/g2 $T/g3
		/usr/lib/systemd/system-generators/systemd-gpt-auto-generator $T/g1 $T/g2 $T/g3
		find $T/g1 $T/g2 $T/g3 -type f,l | sed 's/^/GPTAUTO: /'
		ls -l /sys/firmware/efi 2>&1 | head -n 1 | sed 's/^/EFI: /'
		# 가젯
		g=/sys/kernel/config/usb_gadget/buntos
		echo "UDC: $(cat "$g/UDC" 2>&1) PRODUCT: $(cat "$g/strings/0x409/product" 2>&1)"
		ss -ltnH | sed 's/^/LISTEN: /'
		if [ -d "$g" ]; then
			ifn=$(cat "$g/functions/ncm.0/ifname")
			ip -br addr show "$ifn" | sed 's/^/GADGET: /'
			udevadm info "/sys/class/net/$ifn" | grep -E 'DEVTYPE|NM_UNMANAGED' | sed 's/^/UDEV: /'
			nmcli -t -f DEVICE,STATE device 2>&1 | sed 's/^/NM: /'
			# 호스트 쪽 (같은 커널)
			modprobe cdc_acm
			modprobe cdc_ncm
			sleep 3
			hostif=$(ip -o link | awk -F': ' '/02:62:75:6e:74:02/ {print $2}' | cut -d@ -f1)
			echo "HOSTIF: $hostif"
			ip netns add host
			ip link set "$hostif" netns host
			ip netns exec host ip link set lo up
			ip netns exec host ip link set "$hostif" up
			cat >$T/dhcp.sh <<-'DH'
				#!/bin/sh
				if [ "$1" = bound ]; then
					echo "DHCP: $ip/$mask"
					ip addr add "$ip/$mask" dev "$interface"
				fi
			DH
			chmod 755 $T/dhcp.sh
			ip netns exec host busybox udhcpc -i "$hostif" -n -q -f -t 10 -T 2 -s $T/dhcp.sh 2>&1 | grep -E 'DHCP|lease of' | sed 's/^/HOST: /'
			chmod 600 $T/key
			ip netns exec host timeout 30 ssh -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes -i $T/key root@172.16.42.1 \
				'echo "SSH-OK $(id -un) $(cat /proc/1/comm) $(hostname)"' 2>&1 | grep -v '^Warning' | sed 's/^/HOST: /'
			# 직렬 포트의 셸. cdc-acm은 포트를 닫으면 termios를 되돌리므로 열어 둔 채로 raw로 둔다. 그러지 않으면 호스트 쪽 줄 규율이
			# 셸의 글을 되돌려 보내 입력이 깨진다 (screen과 minicom은 스스로 raw로 둔다)
			exec 9<>/dev/ttyACM0
			stty -F /dev/ttyACM0 raw -echo 115200
			printf '\n' >&9
			sleep 1
			timeout 6 cat <&9 >$T/acm.out &
			printf 'echo "ACM-OK $(id -un) $$ $((40 + 2))"\n' >&9
			sleep 3
			printf 'exit\n' >&9
			wait
			exec 9>&-
			tr -d '\r' <$T/acm.out | sed 's/^/ACM: /'
			echo
			sleep 2
			echo "ACM-AFTER: $(systemctl is-active buntos-usb-shell.service)"
			# 케이블을 뽑았다 꽂는다. 호스트가 없는 동안 셸이 바쁘게 다시 뜨면 안 되고, 다시 꽂으면 주소가 그대로여야 한다
			udc=$(cat "$g/UDC")
			n0=$(systemctl show -p NRestarts --value buntos-usb-shell.service)
			echo disconnect >"/sys/class/udc/$udc/soft_connect"
			sleep 6
			n1=$(systemctl show -p NRestarts --value buntos-usb-shell.service)
			echo connect >"/sys/class/udc/$udc/soft_connect"
			sleep 3
			echo "UNPLUG: restarts=$((n1 - n0)) shell=$(systemctl is-active buntos-usb-shell.service) $(ip -br addr show "$ifn" | awk '{print $3}')"
			# 서비스를 다시 시작해도 있는 가젯을 다시 쓴다
			systemctl restart buntos-usb-gadget.service buntos-usb-shell.service buntos-usb-sshd.service
			sleep 1
			echo "RESTART: $(systemctl is-active buntos-usb-gadget.service buntos-usb-shell.service buntos-usb-sshd.service | tr '\n' ' ')UDC=$(cat "$g/UDC") DHCPD=$(pgrep -fc udhcpd)"
		fi
	EOF
	(cd "$work/guest" && tar -cf "$work/guest.tar" key run.sh)
	truncate -s 1M "$work/guest.tar"
	# shellcheck disable=SC2054 # 쉼표는 QEMU 인자의 일부다
	guest_drive=(-drive if=none,id=d1,file="$work/guest.tar",format=raw,readonly=on -device virtio-blk-pci,drive=d1
		-device virtio-serial-pci -chardev null,id=c1 -device virtconsole,chardev=c1)
	# 시험에서만 쓰는 값: ttyAMA0의 systemd debug shell로 들어가고, 콘솔 글이 답에 섞이지 않게 줄인다. /dev/console은 hvc0로 나눈다.
	# debug shell이 /dev/console을 쥐면 그것을 기다리는 systemd-firstboot가 끝나지 않는다
	debug_args="loglevel=3 systemd.show_status=0 systemd.debug_shell=ttyAMA0 systemd.mask=serial-getty@ttyAMA0.service"
	test_args="console=hvc0 $debug_args"
	real_args="root=PARTLABEL=buntos rootfstype=btrfs rw systemd.firstboot=no buntos.wait=10"

	# 띄우고 기기 안의 run.sh를 돌려 답을 OUT: 줄로 받는다. $3은 run.sh의 STATE_WAIT
	boot_guest() {
		local name=$1 append=$2 state_wait=${3:-150}
		start "$name" "$disk2" "$append" 2048
		if wait_for 'root@[a-z]*:|bash-[0-9.]*#' 120; then ok "셸까지 왔다"; else bad "셸까지 오지 못했다"; return 1; fi
		sleep 1
		send "mkdir -p /run/guest && tar -xf /dev/vdb -C /run/guest && STATE_WAIT=$state_wait bash /run/guest/run.sh >/run/guest/out 2>&1; sed 's/^/OUT: /' /run/guest/out; echo DONE\$((40 + 2))"
		if wait_for 'DONE42' 300; then ok "확인을 끝냈다"; else bad "확인이 끝나지 않았다"; return 1; fi
	}
	disk2_same() {
		hasnt "패닉이 없다" 'Kernel panic|Attempted to kill init'
		if [[ $(disk_hash "$disk2" 4) == "$disk2_sum" ]]; then
			ok "GPT와 안드로이드 파티션, 스왑 파티션이 그대로다"
		else
			bad "GPT나 안드로이드 파티션이 바뀌었다"
		fi
	}
	poweroff_guest() {
		send 'systemctl poweroff'
		if wait_for 'reboot: Power down' 120; then ok "깨끗이 꺼졌다"; else bad "꺼지지 않았다"; fi
		stop
		disk2_same
	}
	force_off_guest() {
		send 'sync; poweroff -f'
		stop
		disk2_same
	}
	usb_reachable() {
		has "가젯 서비스가 돈다" 'OUT: ACTIVE buntos-usb-gadget.service: active'
		has "ttyGS0 셸 서비스가 돈다" 'OUT: ACTIVE buntos-usb-shell.service: active'
		has "SSH 서비스가 돈다" 'OUT: ACTIVE buntos-usb-sshd.service: active'
		has "호스트가 DHCP로 주소를 받았다" 'OUT: HOST: DHCP: 172\.16\.42\.2/24'
		has "호스트에서 SSH로 들어갔다" 'OUT: HOST: SSH-OK root systemd '
		has "호스트에서 ttyACM의 셸이 답했다" 'ACM-OK root [0-9]+ 42'
		has "셸이 끝나면 다시 뜬다" 'OUT: ACM-AFTER: active'
		has "케이블을 뽑아도 셸이 바쁘게 다시 뜨지 않고, 다시 꽂으면 주소가 그대로다" 'OUT: UNPLUG: restarts=[0-2] shell=active 172\.16\.42\.1/24'
		has "서비스를 다시 시작해도 된다" 'OUT: RESTART: active active active UDC=dummy_udc.0 DHCPD=1'
	}

	if want systemd; then
		echo "경우 systemd: 처음 켜기, 가젯, SSH"
		boot_guest systemd "$real_args buntos.usbdebug=1 systemd.set_credential_binary=ssh.authorized_keys.root:$cred $test_args"
		has "PID 1이 systemd다" 'OUT: PID1: systemd systemd '
		has "부팅이 끝났다" 'OUT: STATE: running'
		hasnt "실패한 유닛이 없다" 'OUT: FAILED: '
		has "/run/buntos의 기록이 남았다" 'OUT: LOG: root: switching to /dev/vda5'
		has "루트가 쓰기 가능한 btrfs다" 'OUT: MNT: / /dev/vda5 btrfs rw'
		has "pstore가 붙어 있다" 'OUT: MNT: /sys/fs/pstore '
		has "configfs가 붙어 있다" 'OUT: MNT: /sys/kernel/config '
		has "systemd-repart.service를 가렸다" 'OUT: LOAD systemd-repart.service: masked'
		has "systemd-repart.socket을 가렸다" 'OUT: LOAD systemd-repart.socket: masked'
		has "systemd-repart@.service를 가렸다" 'OUT: LOAD systemd-repart@x.service: masked'
		has "손으로 돌린 systemd-repart도 할 일이 없다" 'OUT: REPART: No changes\.'
		has "손으로 돌린 systemd-repart가 성공했다" 'OUT: REPART-RC: 0'
		has "대조: 가리지 않으면 systemd-repart가 파티션을 늘린다" 'OUT: CONTROL: root-arm64 .*(→|->)'
		has "대조: EFI가 없어도 gpt-auto가 스왑 유닛을 만든다" 'OUT: GPTAUTO: .*\.swap'
		has "대조: EFI가 없어도 gpt-auto가 속성 59를 따른다" 'OUT: GPTAUTO: .*systemd-growfs-root'
		has "EFI 부팅이 아니다" 'OUT: EFI: ls: .*No such file'
		hasnt "gpt-auto 생성기가 돌지 않았다" 'OUT: GENOUT: .*(\.swap|gpt-auto)'
		hasnt "스왑을 켜지 않았다" 'OUT: SWAP: '
		has "/etc의 gpt-auto 가림" 'OUT: GENMASK: .*systemd-gpt-auto-generator -> /dev/null'
		has "ssh.service가 꺼져 있다" 'OUT: ACTIVE ssh.service: inactive disabled'
		has "ssh.socket이 꺼져 있다" 'OUT: ACTIVE ssh.socket: inactive disabled'
		has "가젯 서비스가 켜져 있다" 'OUT: ACTIVE buntos-usb-gadget.service: active enabled'
		has "파일 시스템을 늘리는 서비스가 돌았다" 'OUT: GROWFS: .*Finished systemd-growfs-root.service'
		has "가젯이 dummy_udc에 붙었다" 'OUT: UDC: dummy_udc.0 PRODUCT: TB375FC'
		has "sshd가 가젯 주소에서만 듣는다" 'OUT: LISTEN: .*172\.16\.42\.1:22'
		hasnt "다른 주소의 22번은 듣지 않는다" 'OUT: LISTEN: .*(0\.0\.0\.0|\*|\[::\]):22 '
		has "기기 주소가 붙었다" 'OUT: GADGET: .*172\.16\.42\.1/24'
		has "NetworkManager가 가젯을 맡지 않는다" 'OUT: UDEV: E: NM_UNMANAGED=1'
		has "NetworkManager가 가젯을 unmanaged로 본다" 'OUT: NM: usb0:unmanaged'
		usb_reachable
		poweroff_guest
		# 파일 시스템이 파티션만큼 늘어났는지는 기록의 값으로 본다
		read -r fs_bsize fs_blocks part_size_b < <(sed -n 's/.*OUT: FS: \([0-9]*\) \([0-9]*\) PART: \([0-9]*\).*/\1 \2 \3/p' "$log" | head -n 1)
		if ((fs_bsize * fs_blocks > part_size_b - (64 << 20))); then
			ok "파일 시스템이 파티션 끝까지 늘었다 ($((fs_bsize * fs_blocks)) / $part_size_b 바이트)"
		else
			bad "파일 시스템이 늘지 않았다 ($((fs_bsize * fs_blocks)) / $part_size_b 바이트)"
		fi
	fi

	if want systemd-again; then
		echo "경우 systemd-again: 다시 켜기"
		boot_guest systemd-again "$real_args buntos.usbdebug=1 $test_args"
		has "부팅이 끝났다" 'OUT: STATE: running'
		hasnt "실패한 유닛이 없다" 'OUT: FAILED: '
		has "명령줄 없이도 넣어 둔 키로 들어간다" 'OUT: HOST: SSH-OK root systemd '
		poweroff_guest
	fi

	if want systemd-nodebug; then
		echo "경우 systemd-nodebug: buntos.usbdebug=1이 없으면 USB 길이 돌지 않는다"
		boot_guest systemd-nodebug "$real_args $test_args"
		has "부팅이 끝났다" 'OUT: STATE: running'
		has "가젯 서비스가 돌지 않았다" 'OUT: ACTIVE buntos-usb-gadget.service: inactive enabled'
		has "셸 서비스가 돌지 않았다" 'OUT: ACTIVE buntos-usb-shell.service: inactive enabled'
		has "SSH 서비스가 돌지 않았다" 'OUT: ACTIVE buntos-usb-sshd.service: inactive enabled'
		has "UDC에 가젯이 없다" 'OUT: UDC: .*No such file'
		hasnt "22번을 듣지 않는다" 'OUT: LISTEN: .*:22 '
		poweroff_guest
	fi

	if want systemd-ro; then
		echo "경우 systemd-ro: 읽기 전용 루트 (호스트 키는 앞 경우에서 만들었다)"
		boot_guest systemd-ro "root=PARTLABEL=buntos rootfstype=btrfs ro systemd.firstboot=no buntos.wait=10 buntos.usbdebug=1 $test_args" 60
		has "루트가 읽기 전용이다" 'OUT: MNT: / /dev/vda5 btrfs ro'
		usb_reachable
		poweroff_guest
	fi

	if want systemd-stuck; then
		echo "경우 systemd-stuck: sysinit이 멈춰도 USB로 들어간다"
		# systemd.extra-unit 자격 증명으로 끝나지 않는 유닛을 sysinit 앞에 넣는다 (systemd-debug-generator)
		stuck=$(printf '[Unit]\nDefaultDependencies=no\nBefore=sysinit.target\n[Service]\nType=oneshot\nExecStart=/usr/bin/sleep infinity\nTimeoutStartSec=infinity\n' | base64 -w0)
		boot_guest systemd-stuck "$real_args buntos.usbdebug=1 systemd.set_credential_binary=systemd.extra-unit.buntos-stuck.service:$stuck systemd.wants=buntos-stuck.service systemd.set_credential_binary=ssh.authorized_keys.root:$cred $test_args" 10
		has "시험 유닛이 멈춰 있다" 'OUT: JOB: .*buntos-stuck.service +start running'
		has "sysinit이 끝나지 않았다" 'OUT: JOB: .*sysinit.target +start waiting'
		usb_reachable
		force_off_guest
	fi

	if want systemd-emergency; then
		# sysinit이 돌지 않아 자격 증명의 키가 들어가지 않는다. 앞의 systemd 경우가 넣어 둔 키를 쓴다
		echo "경우 systemd-emergency: emergency.target에서도 USB로 들어간다"
		boot_guest systemd-emergency "$real_args buntos.usbdebug=1 systemd.unit=emergency.target $test_args" 3
		has "emergency.target이다" 'OUT: STATE: maintenance'
		usb_reachable
		force_off_guest
	fi

	if want generic-root; then
		# 보드 프로필의 가림이 없는 루트(다른 보드의 이미지를 잘못 구운 때)에서도 initramfs의 가림이 듣는지 본다
		if command -v sudo >/dev/null && sudo -n true 2>/dev/null; then
			echo "경우 generic-root: 보드의 가림을 뺀 루트에서도 GPT가 그대로다"
			mkdir -p "$work/mnt"
			cp --sparse=always "$rootraw" "$work/generic.raw"
			sudo mount -o loop "$work/generic.raw" "$work/mnt"
			sudo rm -rf "$work/mnt/etc/repart.d" "$work/mnt/etc/systemd/system-generators"
			sudo rm -f "$work/mnt/etc/systemd/system/systemd-repart.service" "$work/mnt/etc/systemd/system/systemd-repart.socket" \
				"$work/mnt/etc/systemd/system/systemd-repart@.service"
			sudo umount "$work/mnt"
			put "$disk2" 5 "$work/generic.raw"
			rm -f "$work/generic.raw"
			disk2_sum=$(disk_hash "$disk2" 4)
			boot_guest generic-root "$real_args buntos.usbdebug=1 $test_args"
			has "systemd-repart.service를 가렸다(/run)" 'OUT: LOAD systemd-repart.service: masked'
			hasnt "gpt-auto 생성기가 돌지 않았다" 'OUT: GENOUT: .*(\.swap|gpt-auto)'
			hasnt "스왑을 켜지 않았다" 'OUT: SWAP: '
			poweroff_guest
		else
			echo "경우 generic-root: sudo가 없어 건너뛴다"
		fi
	fi
fi

echo "결과: 통과 $pass, 실패 $fail"
((fail == 0))

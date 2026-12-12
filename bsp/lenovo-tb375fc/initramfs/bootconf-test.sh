#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# boot.conf 라이브러리(../mkosi.extra/usr/lib/buntos/bootconf.sh)의 단위 시험. 기기도 QEMU도 없이 돈다.
# initramfs와 같은 busybox sh, 그리고 dash가 있으면 dash로도 같은 사례를 돈다. 서브볼륨은 보통 디렉터리로 흉내 낸다
# (bootconf_is_subvol을 다시 정의한다). 실제 btrfs와 켜기 차례는 test.sh(QEMU)가 본다.
# 끝에 루트의 boot-ok(../mkosi.extra/usr/libexec/buntos/boot-ok)를 dash로, buntos-bootconf(../mkosi.extra/usr/sbin)도 dash로 돌린다. findmnt·mount·umount·systemctl·sleep을 흉내 내고,
# 맨 위는 디렉터리 링크로 대신한다.
# 사용법: bootconf-test.sh
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
lib=$here/../mkosi.extra/usr/lib/buntos/bootconf.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

shells=()
command -v busybox >/dev/null && shells+=("busybox sh")
command -v dash >/dev/null && shells+=(dash)
if [[ ${#shells[@]} -eq 0 ]]; then
	echo "busybox도 dash도 없다" >&2
	exit 1
fi

# 사례 하나를 그 셸에서 돌린다. 본문은 sh로 쓴다. ok/bad가 결과를 낸다
cat >"$work/prelude.sh" <<'EOF'
set -u
. "$LIB"
bootconf_is_subvol() { [ -d "$1/$2" ]; }
fails=0
ok() { echo "  통과: $*"; }
bad() { echo "  실패: $*"; fails=$((fails + 1)); }
top=$WORK/top
conf=$top/boot.conf
reset() {
	rm -rf "$top"
	mkdir -p "$top/roots/a" "$top/roots/b" "$top/buntos-full"
}
put() { printf '%s\n' "$@" >"$conf"; }
# 읽고 골라서, 고칠 것이 있으면 쓴다(initramfs와 같은 차례). 결과는 r에 담는다(bc_note를 잃지 않게 하위 셸에서 부르지 않는다)
boot() {
	r=''
	bootconf_read "$conf" || { r="(no conf)"; return 0; }
	bootconf_choose "$top" "${1:-}"
	if [ -n "$bc_changed" ]; then bootconf_write "$conf" || r="(write failed) "; fi
	r="$r$bc_kind $bc_choice"
}
EOF

cat >"$work/cases.sh" <<'EOF'
reset
boot; [ "$r" = "(no conf)" ] && ok "boot.conf가 없으면 아무것도 하지 않는다" || bad "없는 boot.conf"
[ ! -e "$conf" ] && ok "없을 때 새로 만들지 않는다" || bad "boot.conf를 만들었다"

put default=roots/a
boot; [ "$r" = "default roots/a" ] && ok "default로 켠다" || bad "default: $r"
grep -qx pending=1 "$conf" && ok "켜기 전에 pending을 1로 적는다" || bad "pending: $(cat "$conf")"
boot >/dev/null; boot >/dev/null
grep -qx pending=3 "$conf" && ok "세 번 잘 켜지지 않으면 pending=3" || bad "pending 3"
boot; [ "$r" = "recovery roots/a" ] && ok "넷째에는 복구 화면(다시 시도하기는 roots/a)" || bad "복구: $r"
grep -qx pending=3 "$conf" && ok "복구로 갈 때는 횟수를 더 늘리지 않는다" || bad "복구 뒤 pending: $(cat "$conf")"

bootconf_read "$conf"; bootconf_bless roots/a default && bootconf_write "$conf"
grep -qx pending=0 "$conf" && ok "잘 켜짐(boot-ok)이 pending을 0으로" || bad "bless default"
bootconf_read "$conf"
if bootconf_bless roots/a default; then bad "이미 0인데 다시 쓰려 했다"; else ok "이미 0이면 쓰지 않는다"; fi
if bootconf_bless roots/b default; then bad "다른 루트를 default로 적었다"; else ok "다른 루트로 켠 표시는 받지 않는다"; fi

put default=roots/a try=roots/b tries=2 pending=0
boot; [ "$r" = "try roots/b" ] && ok "try가 있으면 먼저 켠다" || bad "try: $r"
grep -qx tries=1 "$conf" && grep -qx pending=0 "$conf" && ok "try를 켤 때 tries만 준다" || bad "tries: $(cat "$conf")"
boot; [ "$r" = "try roots/b" ] && grep -qx tries=0 "$conf" && ok "둘째 try, tries=0" || bad "둘째 try: $r"
boot; [ "$r" = "default roots/a" ] && ok "tries를 다 쓰면 default로 돌아간다" || bad "try 끝: $r"
! grep -q '^try=' "$conf" && ! grep -q '^tries=' "$conf" && grep -qx pending=1 "$conf" &&
	ok "돌아갈 때 try를 지우고 default를 센다" || bad "try 지우기: $(cat "$conf")"
case $bc_note in *"did not come up"*) ok "까닭을 남긴다: $bc_note" ;; *) bad "까닭: $bc_note" ;; esac

put default=roots/a try=roots/b tries=3 pending=2
boot >/dev/null
bootconf_read "$conf"; bootconf_bless roots/b try && bootconf_write "$conf"
grep -qx default=roots/b "$conf" && ! grep -q '^try=' "$conf" && grep -qx pending=0 "$conf" &&
	ok "try가 잘 켜지면 default로 올리고 횟수를 지운다" || bad "try 올리기: $(cat "$conf")"
put default=roots/a try=roots/b tries=3 pending=0
bootconf_read "$conf"
if bootconf_bless roots/a try; then bad "try가 아닌 루트를 올렸다"; else ok "켠 루트가 try가 아니면 올리지 않는다"; fi

# 바뀐 곳(2026-12-12): 한 번 켜 보기(trial=1, buntos-factory try)
put default=roots/a pending=0
bootconf_read "$conf"; bootconf_set_trial roots/b; bootconf_write "$conf"
grep -qx try=roots/b "$conf" && grep -qx tries=1 "$conf" && grep -qx trial=1 "$conf" && grep -qx default=roots/a "$conf" &&
	ok "set_trial: try 한 번과 trial=1" || bad "set_trial: $(cat "$conf")"
boot; [ "$r" = "try roots/b" ] && grep -qx trial=1 "$conf" && grep -qx tries=0 "$conf" &&
	ok "trial도 try처럼 켜고 trial을 남긴다" || bad "trial 켜기: $r $(cat "$conf")"
bootconf_read "$conf"; bootconf_bless roots/b try && bootconf_write "$conf"
grep -qx default=roots/a "$conf" && ! grep -q '^try' "$conf" && ! grep -q '^trial' "$conf" && grep -qx pending=0 "$conf" &&
	ok "trial이 잘 켜지면 default로 올리지 않고 try·trial만 지운다" || bad "trial 올리기: $(cat "$conf")"
boot; [ "$r" = "default roots/a" ] && ok "그다음 켜기는 원래 default" || bad "trial 뒤: $r"
put default=roots/a try=roots/b tries=1 trial=1 pending=2
boot >/dev/null; boot
[ "$r" = "default roots/a" ] && ! grep -q '^trial' "$conf" && ! grep -q '^try' "$conf" && grep -qx pending=3 "$conf" &&
	ok "trial이 안 뜨면 try와 함께 trial도 지우고 default를 센다" || bad "trial 실패: $r $(cat "$conf")"
put default=roots/a try=roots/b tries=1 trial=1 pending=0
bootconf_read "$conf"; bc_try='' bc_tries=''; bootconf_write "$conf"
! grep -q '^trial' "$conf" && ok "try를 지운 쪽이 trial을 몰라도 trial이 남지 않는다" || bad "trial이 남았다: $(cat "$conf")"
put default=roots/a try=roots/b tries=2 trial=0 pending=0
bootconf_read "$conf"; bootconf_bless roots/b try && bootconf_write "$conf"
grep -qx default=roots/b "$conf" && ok "trial이 1이 아니면 보통 try처럼 올린다" || bad "trial=0: $(cat "$conf")"

put default=roots/a try=roots/gone tries=3
boot; [ "$r" = "default roots/a" ] && ok "없는 try는 건너뛴다" || bad "없는 try: $r"
case $bc_note in *"not a subvolume"*) ok "까닭: $bc_note" ;; *) bad "까닭: $bc_note" ;; esac

put default=roots/a try=roots/b tries=x
boot; [ "$r" = "default roots/a" ] && ok "tries가 숫자가 아니면 try를 버린다" || bad "tries=x: $r"

put default=roots/a pending=-1
boot; [ "$r" = "default roots/a" ] && grep -qx pending=1 "$conf" && ok "pending이 숫자가 아니면 0부터 센다" ||
	bad "pending=-1: $r $(cat "$conf")"

for d in "" /roots/a ../x roots/../buntos-full roots/a/ "roots//a" . "roots/a b" 'roots/$(reboot)' roots/gone; do
	put "default=$d"
	boot; [ "${r%% *}" = broken ] && ok "default '$d'면 믿지 않는다(명령줄로 켠다)" || bad "default '$d': $r"
done
put "default=roots/a"
cp "$conf" "$WORK/before"
put try=roots/b tries=1
boot; [ "${r%% *}" = broken ] && ok "default가 없으면 try도 켜지 않는다" || bad "default 없음: $r"
grep -qx try=roots/b "$conf" && ok "믿지 못하는 boot.conf는 고쳐 쓰지 않는다" || bad "broken인데 썼다"

put default=roots/a try=roots/b tries=2 pending=2
boot 8; [ "$r" = "charger roots/a" ] && ok "꺼진 채 충전(8)은 default로, try는 건드리지 않는다" || bad "충전: $r"
grep -qx tries=2 "$conf" && grep -qx pending=2 "$conf" && ok "충전 부팅은 세지 않는다" || bad "충전이 셌다: $(cat "$conf")"
put default=roots/a pending=3
boot 9; [ "$r" = "charger roots/a" ] && ok "pending이 꽉 차도 충전(9)은 충전 화면으로" || bad "충전 9: $r"

put "# 메모" default=roots/a "future=1" "flag=a=b" pending=0
boot >/dev/null
grep -qx future=1 "$conf" && grep -qx flag=a=b "$conf" && ok "모르는 줄을 남긴다" || bad "모르는 줄: $(cat "$conf")"
[ "$(grep -c '^future=' "$conf")" = 1 ] && ok "모르는 줄을 겹쳐 쓰지 않는다" || bad "겹침"
printf 'default=roots/a\npending=0' >"$conf"
boot; [ "$r" = "default roots/a" ] && ok "끝 줄바꿈이 없어도 읽는다" || bad "끝 줄: $r"
printf 'default=roots/a\r\npending=0\r\n' >"$conf"
boot; [ "${r%% *}" = broken ] && ok "CRLF 줄은 믿지 않는다" || bad "CRLF: $r"
printf 'default=roots/b\ndefault=roots/a\npending=0\n' >"$conf"
boot; [ "$r" = "default roots/a" ] && ok "같은 키가 둘이면 뒤엣것" || bad "겹친 키: $r"

put default=roots/a pending=0
ls "$top" | grep -q 'boot.conf.new' && bad "임시 파일이 남았다" || ok "임시 파일을 남기지 않는다"
chmod 0555 "$top"
if [ "$(id -u)" != 0 ]; then
	boot; case $r in *"(write failed)"*) ok "쓸 수 없으면 알리고 그대로 켠다" ;; *) bad "쓰기 실패: $r" ;; esac
	grep -qx pending=0 "$conf" && ok "쓰지 못하면 옛 boot.conf가 그대로" || bad "옛것이 깨졌다"
fi
chmod 0755 "$top"
bc_default=roots/a bc_try='' bc_tries='' bc_pending=x bc_extra=''
if bootconf_write "$conf"; then bad "숫자가 아닌 pending을 썼다"; else ok "올바르지 않은 값은 쓰지 않는다"; fi
bc_pending=0 bc_try=../x bc_tries=1
if bootconf_write "$conf"; then bad "이상한 try를 썼다"; else ok "이상한 try는 쓰지 않는다"; fi

[ "$(bootconf_flags 'subvol=buntos-full,compress=zstd' roots/a)" = "compress=zstd,subvol=roots/a" ] &&
	ok "rootflags의 subvol을 바꾼다" || bad "flags: $(bootconf_flags 'subvol=buntos-full,compress=zstd' roots/a)"
[ "$(bootconf_flags '' roots/a)" = "subvol=roots/a" ] && ok "rootflags가 없으면 subvol만" || bad "빈 flags"
[ "$(bootconf_flags 'subvolid=5,,noatime,subvol=x' roots/b)" = "noatime,subvol=roots/b" ] &&
	ok "subvolid와 빈 칸도 뺀다" || bad "subvolid: $(bootconf_flags 'subvolid=5,,noatime,subvol=x' roots/b)"
exit "$fails"
EOF

# boot-ok: 경로만 시험 디렉터리로 바꾼 사본을 흉내 명령과 함께 돌린다
bootok_cases() {
	local b=$work/bo fails=0 out
	ok() { echo "  통과: $*"; }
	bad() { echo "  실패: $*"; fails=$((fails + 1)); }
	rm -rf "$b"
	mkdir -p "$b/bin" "$b/run" "$b/top/roots/a" "$b/top/roots/b"
	sed -e "s|/usr/lib/buntos/bootconf.sh|$lib|" -e "s|/run/buntos/|$b/run/|g" \
		"$here/../mkosi.extra/usr/libexec/buntos/boot-ok" >"$b/boot-ok"
	# 흉내: findmnt는 FSROOT·SOURCE, mount는 맨 위 디렉터리를 링크로 붙이고 umount는 뗀다
	cat >"$b/bin/findmnt" <<-'F'
		#!/bin/sh
		case "$*" in *FSROOT*) echo "$FAKE_FSROOT" ;; *SOURCE*) echo /dev/vda8 ;; esac
	F
	cat >"$b/bin/mount" <<-'F'
		#!/bin/sh
		echo "mount $*" >>"$FAKE_LOG"
		[ -n "${FAKE_MOUNT_FAIL:-}" ] && exit 32
		for t; do :; done
		rmdir "$t" && ln -s "$FAKE_TOP" "$t"
	F
	cat >"$b/bin/umount" <<-'F'
		#!/bin/sh
		echo "umount $*" >>"$FAKE_LOG"
		for t; do :; done
		rm "$t" && mkdir "$t"
	F
	cat >"$b/bin/systemctl" <<-'F'
		#!/bin/sh
		n=$(cat "$FAKE_SC" 2>/dev/null || echo 0); echo $((n + 1)) >"$FAKE_SC"
		[ "$n" -ge "${FAKE_GREETD_AFTER:-0}" ] && [ "$n" -lt "${FAKE_GREETD_UNTIL:-9999}" ]
	F
	printf '#!/bin/sh\nexit 0\n' >"$b/bin/sleep"
	chmod 755 "$b"/bin/*
	export FAKE_LOG=$b/log FAKE_TOP=$b/top FAKE_SC=$b/sc
	run() { PATH=$b/bin:$PATH dash "$b/boot-ok" "$@" 2>&1; }

	printf 'kind=default\nroot=roots/a\n' >"$b/run/boot-choice"
	printf 'default=roots/a\npending=2\n' >"$b/top/boot.conf"
	out=$(FAKE_FSROOT=/roots/a run)
	grep -qx pending=0 "$b/top/boot.conf" && ok "default로 잘 켜지면 pending=0: $out" || bad "default: $out"
	[ -z "$(ls "$b/run" | grep boot-ok)" ] && ok "임시 마운트 자리를 치웠다" || bad "boot-ok.* 가 남았다"
	grep -q 'mount -t btrfs -o subvolid=5 /dev/vda8' "$FAKE_LOG" && ok "맨 위를 subvolid=5로 붙였다" || bad "마운트 인자"

	printf 'kind=try\nroot=roots/b\n' >"$b/run/boot-choice"
	printf 'default=roots/a\ntry=roots/b\ntries=1\npending=1\nfuture=x\n' >"$b/top/boot.conf"
	out=$(FAKE_FSROOT=/roots/b run)
	grep -qx default=roots/b "$b/top/boot.conf" && ! grep -q '^try' "$b/top/boot.conf" && grep -qx future=x "$b/top/boot.conf" &&
		ok "try가 잘 켜지면 default로 올린다: $out" || bad "try: $out / $(cat "$b/top/boot.conf")"

	printf 'kind=try\nroot=roots/b\n' >"$b/run/boot-choice"
	printf 'default=roots/a\ntry=roots/b\ntries=0\ntrial=1\npending=0\n' >"$b/top/boot.conf"
	out=$(FAKE_FSROOT=/roots/b run)
	grep -qx default=roots/a "$b/top/boot.conf" && ! grep -q '^tr' "$b/top/boot.conf" &&
		case $out in *one-time*) true ;; *) false ;; esac &&
		ok "한 번 켜 보기(trial)는 default로 올리지 않는다: $out" || bad "trial: $out / $(cat "$b/top/boot.conf")"

	printf 'kind=try\nroot=roots/b\n' >"$b/run/boot-choice"
	printf 'default=roots/a\ntry=roots/b\ntries=1\npending=0\n' >"$b/top/boot.conf"
	cp "$b/top/boot.conf" "$b/before"
	if out=$(FAKE_FSROOT=/buntos-full run); then bad "다른 루트인데 성공했다"; else
		cmp -s "$b/before" "$b/top/boot.conf" && ok "지금 루트가 boot-choice와 다르면 적지 않는다: $out" || bad "다른 루트인데 썼다"
	fi
	: >"$FAKE_LOG"
	if out=$(FAKE_FSROOT=/roots/b FAKE_MOUNT_FAIL=1 run); then bad "마운트 실패인데 성공했다"; else
		ok "맨 위를 못 붙이면 실패: $out"
	fi
	[ -z "$(ls "$b/run" | grep boot-ok)" ] && ok "마운트 실패에도 자리를 치웠다" || bad "마운트 실패 뒤 자리가 남았다"

	printf 'kind=legacy\nroot=\n' >"$b/run/boot-choice"
	: >"$FAKE_LOG"
	out=$(run) && [ ! -s "$FAKE_LOG" ] && ok "boot.conf 없이 켠 기기(legacy)는 붙이지도 않는다: $out" || bad "legacy: $out"
	printf 'kind=charger\nroot=roots/a\n' >"$b/run/boot-choice"
	out=$(run) && [ ! -s "$FAKE_LOG" ] && ok "꺼진 채 충전은 적지 않는다" || bad "charger: $out"
	printf 'kind=default\nroot=../x\n' >"$b/run/boot-choice"
	if out=$(run); then bad "이상한 root를 받았다"; else ok "boot-choice의 이상한 root는 받지 않는다"; fi

	printf 'kind=default\nroot=roots/a\n' >"$b/run/boot-choice"
	rm -f "$b/top/boot.conf"
	out=$(FAKE_FSROOT=/roots/a run) && [ ! -e "$b/top/boot.conf" ] && ok "boot.conf가 사라졌으면 새로 만들지 않는다" || bad "없는 boot.conf: $out"

	rm -f "$FAKE_SC"
	out=$(FAKE_GREETD_AFTER=3 run --check) && ok "--check: greetd가 뜨면 통과: $out" || bad "--check: $out"
	rm -f "$FAKE_SC"
	if out=$(FAKE_GREETD_AFTER=100000 run --check); then bad "--check: greetd가 없는데 통과"; else ok "--check: 5분 안에 안 뜨면 실패"; fi
	rm -f "$FAKE_SC"
	out=$(FAKE_GREETD_AFTER=2 FAKE_GREETD_UNTIL=3 run --check)
	case $out in *"stopped again"*) ok "--check: 떴다가 곧 죽으면 다시 기다린다" ;; *) bad "--check 깜빡임: $out" ;; esac
	if run --bogus >/dev/null 2>&1; then bad "모르는 인자를 받았다"; else ok "모르는 인자는 받지 않는다"; fi
	return "$fails"
}

# 바뀐 곳(2026-12-10): buntos-bootconf(boot.conf를 만들고 고치는 도구). boot-ok처럼 경로만 바꾼 사본을 흉내 명령과 돌린다.
# 서브볼륨은 디렉터리로 흉내 낸다(bootconf_is_subvol을 source 뒤에 다시 정의한다). $1은 셸
tool_cases() {
	local sh=$1 b=$work/bc fails=0 out conf
	ok() { echo "  통과: $*"; }
	bad() { echo "  실패: $*"; fails=$((fails + 1)); }
	rm -rf "$b"
	mkdir -p "$b/bin" "$b/run" "$b/top/roots/b" "$b/top/buntos-full" "$b/top/plain"
	conf=$b/top/boot.conf
	sed -e "s|/usr/lib/buntos/bootconf.sh|$lib|" -e "s|^RUN=/run/buntos$|RUN=$b/run|" \
		-e '/^\. .*bootconf\.sh$/a bootconf_is_subvol() { [ -d "$1/$2" ] && [ "$2" != plain ]; }' \
		"$here/../mkosi.extra/usr/sbin/buntos-bootconf" >"$b/tool"
	grep -q '^bootconf_is_subvol()' "$b/tool" && grep -q "^RUN=$b/run$" "$b/tool" || { bad "시험 사본을 만들지 못했다"; return 1; }
	cat >"$b/bin/findmnt" <<-'F'
		#!/bin/sh
		case "$*" in *FSTYPE*) echo "${FAKE_FSTYPE:-btrfs}" ;; *FSROOT*) echo "$FAKE_FSROOT" ;; *SOURCE*) echo /dev/vda8 ;; esac
	F
	cat >"$b/bin/mount" <<-'F'
		#!/bin/sh
		echo "mount $*" >>"$FAKE_LOG"
		[ -n "${FAKE_MOUNT_FAIL:-}" ] && exit 32
		for t; do :; done
		rmdir "$t" && ln -s "$FAKE_TOP" "$t"
	F
	cat >"$b/bin/umount" <<-'F'
		#!/bin/sh
		echo "umount $*" >>"$FAKE_LOG"
		for t; do :; done
		rm "$t" && mkdir "$t"
	F
	# is-enabled: FAKE_DISABLED에 든 유닛만 꺼져 있다
	cat >"$b/bin/systemctl" <<-'F'
		#!/bin/sh
		for u; do :; done
		case " ${FAKE_DISABLED:-} " in *" $u "*) exit 1 ;; esac
		exit 0
	F
	printf '#!/bin/sh\necho "${FAKE_UID:-0}"\n' >"$b/bin/id"
	chmod 755 "$b"/bin/*
	export FAKE_LOG=$b/log FAKE_TOP=$b/top
	# shellcheck disable=SC2086 # "busybox sh"는 낱말 둘이다
	run() { PATH=$b/bin:$PATH FAKE_FSROOT=${FAKE_FSROOT:-/buntos-full} $sh "$b/tool" "$@" 2>&1; }
	left() { ls "$b/run" | grep -c '^bootconf\.' || true; }

	out=$(run status)
	case $out in *"boot.conf: none"*"/ is: buntos-full"*) ok "status: boot.conf가 없다고 알린다" ;; *) bad "status: $out" ;; esac
	if out=$(run init); then bad "boot-choice 없이 만들었다"; else
		[ ! -e "$conf" ] && ok "boot.conf를 읽지 못하는 initramfs면 만들지 않는다: ${out##*: }" || bad "만들었다"
	fi
	printf 'kind=legacy\nroot=\n' >"$b/run/boot-choice"
	if out=$(FAKE_DISABLED=buntos-boot-ok.service run init); then bad "boot-ok가 꺼졌는데 만들었다"; else
		[ ! -e "$conf" ] && ok "boot-ok가 꺼져 있으면 만들지 않는다(켜기마다 실패로 센다)" || bad "만들었다"
	fi
	if out=$(FAKE_FSROOT=/plain run init); then bad "서브볼륨이 아닌 /로 만들었다"; else ok "/가 서브볼륨이 아니면 만들지 않는다"; fi
	if out=$(FAKE_FSROOT=/ run init); then bad "맨 위를 default로 적었다"; else ok "/가 맨 위면 만들지 않는다"; fi
	if out=$(FAKE_FSTYPE=ext4 run init); then bad "btrfs가 아닌데 만들었다"; else ok "/가 btrfs가 아니면 멈춘다"; fi
	if out=$(FAKE_UID=1000 run init); then bad "root가 아닌데 돌았다"; else ok "root가 아니면 멈춘다"; fi
	[ ! -e "$conf" ] && ok "실패한 init은 아무것도 남기지 않는다" || bad "boot.conf가 생겼다"
	out=$(run init)
	grep -qx default=buntos-full "$conf" && grep -qx pending=0 "$conf" && ! grep -q '^try' "$conf" &&
		ok "init: 지금 루트를 default로, pending=0" || bad "init: $out / $(cat "$conf" 2>/dev/null)"
	cp "$conf" "$b/before"
	out=$(run init) && cmp -s "$b/before" "$conf" && case $out in *exists*) true ;; *) false ;; esac &&
		ok "두 번째 init은 건드리지 않는다" || bad "두 번째 init: $out"

	out=$(run try roots/b 2)
	grep -qx try=roots/b "$conf" && grep -qx tries=2 "$conf" && grep -qx default=buntos-full "$conf" &&
		ok "try: roots/b를 두 번" || bad "try: $out / $(cat "$conf")"
	printf 'future=1\n' >>"$conf"
	out=$(run try roots/b)
	grep -qx tries=3 "$conf" && grep -qx future=1 "$conf" && ok "횟수를 빼면 3, 모르는 줄은 남긴다" || bad "try 기본: $(cat "$conf")"
	# 바뀐 곳(2026-12-12): 한 번 켜 보기가 남긴 trial은 보통 try가 지운다
	printf 'trial=1\n' >>"$conf"
	out=$(run try roots/b)
	! grep -q '^trial' "$conf" && grep -qx future=1 "$conf" && ok "보통 try는 trial을 지운다" || bad "trial 남음: $(cat "$conf")"
	cp "$conf" "$b/before"
	for bad_try in "buntos-full" "../x" "roots/gone" "plain" "/roots/b" "roots/b 0" "roots/b 10" "roots/b x" "roots/b 2 3" ""; do
		# shellcheck disable=SC2086 # 인자 여러 개를 낱말로 나눈다
		if run try $bad_try >/dev/null; then bad "try '$bad_try'를 받았다"; fi
	done
	cmp -s "$b/before" "$conf" && ok "잘못된 try 열 가지는 boot.conf를 건드리지 않는다" || bad "잘못된 try가 고쳤다: $(cat "$conf")"
	out=$(run status)
	case $out in *"try=roots/b"*"tries=3"*) ok "status: try와 횟수를 보인다" ;; *) bad "status: $out" ;; esac
	out=$(run cancel)
	! grep -q '^try' "$conf" && grep -qx default=buntos-full "$conf" && grep -qx future=1 "$conf" &&
		ok "cancel: try를 지운다" || bad "cancel: $out / $(cat "$conf")"
	cp "$conf" "$b/before"
	out=$(run cancel) && cmp -s "$b/before" "$conf" && ok "지울 try가 없으면 그대로" || bad "빈 cancel: $out"

	: >"$FAKE_LOG"
	if out=$(FAKE_MOUNT_FAIL=1 run status); then bad "마운트 실패인데 성공했다"; else ok "맨 위를 못 붙이면 멈춘다: ${out##*: }"; fi
	grep -q 'mount -t btrfs -o subvolid=5 /dev/vda8' "$FAKE_LOG" && ok "맨 위를 subvolid=5로 붙인다" || bad "마운트 인자"
	[ "$(left)" = 0 ] && ok "임시 마운트 자리를 남기지 않는다" || bad "bootconf.* 가 남았다"
	rm -f "$conf"
	if run try roots/b >/dev/null; then bad "boot.conf 없이 try를 받았다"; else ok "boot.conf가 없으면 try는 init을 먼저 하라고 한다"; fi
	if run bogus >/dev/null 2>&1 || run >/dev/null 2>&1 || run status extra >/dev/null 2>&1; then bad "모르는 명령을 받았다"; else
		ok "모르는 명령, 빈 명령, 남는 인자는 사용법"
	fi
	[ "$(left)" = 0 ] && ok "끝에도 임시 자리가 없다" || bad "bootconf.* 가 남았다"
	return "$fails"
}

total=0
for sh in "${shells[@]}"; do
	echo "== $sh"
	# shellcheck disable=SC2086 # "busybox sh"는 낱말 둘이다
	if LIB=$lib WORK=$work/$RANDOM $sh -c '. "$0"; . "$1"' "$work/prelude.sh" "$work/cases.sh"; then
		:
	else
		total=$((total + $?))
	fi
done
if command -v dash >/dev/null; then
	echo "== boot-ok (dash)"
	bootok_cases || total=$((total + $?))
else
	echo "== boot-ok: dash가 없어 건너뛴다"
fi
# 루트에서 도는 도구라 루트의 /bin/sh(dash)로만 돈다. busybox sh는 mount 같은 애플릿을 PATH의 흉내보다 먼저 쓴다
if command -v dash >/dev/null; then
	echo "== buntos-bootconf (dash)"
	tool_cases dash || total=$((total + $?))
else
	echo "== buntos-bootconf: dash가 없어 건너뛴다"
fi
if ((total)); then
	echo "실패 $total개"
	exit 1
fi
echo "모두 통과"

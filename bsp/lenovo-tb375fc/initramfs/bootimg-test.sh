#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# buntos-bootimg(../mkosi.extra/usr/sbin/buntos-bootimg, 2026-12-11)의 단위 시험. 기기도 root도 없이 돈다.
# boot_b는 보통 파일(1 MiB)로, 모듈 폴더와 명령줄은 임시 디렉터리로 바꾼다. 루트에서 도는 도구라 루트의 sh인 dash로
# 돌리고, busybox가 있으면 busybox sh로도 돌린다(명령은 coreutils).
# 다시 읽기가 틀리는 장치는 dd 대역(쓴 뒤 한 바이트를 바꾼다)으로, 자리 모자람은 df 대역으로 흉내 낸다.
# 복구 메뉴의 "이전 커널로 켜기"(recovery-action prev-kernel)와 이어 붙인 시험은 recovery-action-test.sh에 있다(진짜 btrfs).
# 사용법: bootimg-test.sh
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀고, out은 그 안에서 읽는다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
tool=$here/../mkosi.extra/usr/sbin/buntos-bootimg
work=$(mktemp -d)
trap 'kill "${holder:-}" 2>/dev/null || true; rm -rf "$work"' EXIT
for t in python3 flock sha256sum; do
	command -v "$t" >/dev/null || { echo "$t이 없다" >&2; exit 1; }
done

shells=()
command -v dash >/dev/null && shells+=(dash)
command -v busybox >/dev/null && shells+=("busybox sh")
[[ ${#shells[@]} -gt 0 ]] || { echo "dash도 busybox도 없다" >&2; exit 1; }

pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }
check() {
	local _ok=0
	eval "$2" || _ok=1
	if [[ $_ok == 0 ]]; then ok "$1"; else bad "$1 ($2)"; fi
}

real_dd=$(command -v dd)
# 장치 흉내 파일($1)의 4100번째 바이트를 지금과 다른 값으로 바꾼다. $2는 진짜 dd(대역 dd가 부르므로 PATH의 dd를 쓰면
# 자기를 다시 부른다). 바뀐 곳(2026-12-11): 처음에는 늘 'Z'를 써서, 무작위 이미지의 그 바이트가 원래 'Z'면(1/256)
# 아무것도 바뀌지 않아 다시 읽기 시험 셋이 가끔 실패했다
flip=$work/flip
cat >"$flip" <<'EOF'
#!/bin/sh
b=$(od -An -tu1 -j4100 -N1 "$1" | tr -d ' ')
printf "\\$(printf %o $(((b + 1) % 256)))" | "$2" of="$1" bs=1 seek=4100 conv=notrunc 2>/dev/null
EOF
chmod +x "$flip"
d=$work/dir
mods=$work/modules
boot=$work/boot_b

# 부트 이미지 흉내: 머리 v4(앞 8바이트 ANDROID!, 40바이트 자리에 판)와 무작위 몸
# mkimg <파일> <몸 크기> [머리 판] [마법 글자]
mkimg() {
	python3 -I - "$@" <<'EOF'
import os, struct, sys
path, size = sys.argv[1], int(sys.argv[2])
ver = int(sys.argv[3]) if len(sys.argv) > 3 else 4
magic = sys.argv[4].encode() if len(sys.argv) > 4 else b'ANDROID!'
head = bytearray(4096)
head[0:8] = magic
struct.pack_into('<I', head, 8, size)
struct.pack_into('<I', head, 40, ver)
open(path, 'wb').write(bytes(head) + os.urandom(size))
EOF
}

# build-test.sh가 내는 것과 같은 꼴. mkinfo <이미지> <판> [키=값 덮어쓰기...]
mkinfo() {
	local img=$1 rel=$2
	shift 2
	{
		echo "release=$rel"
		echo "build=${rel##*-}"
		echo "sha256=$(sha256sum <"$img" | cut -d' ' -f1)"
		echo "size=$(stat -c %s "$img")"
		echo "profile=dev"
		echo "commit=0000000"
		printf '%s\n' "$@"
	} >"$img.info"
}

# 경우마다 새로: boot_b(옛 커널 382가 든 1 MiB), 모듈 382·384·385, 슬롯 b, 빈 DIR
fresh() {
	rm -rf "$d" "$mods" "$work/fake"
	mkdir -p "$d" "$work/fake"
	for r in 382 384 385; do
		mkdir -p "$mods/7.2.12-tb375fc-$r"
		echo "kernel/x.ko:" >"$mods/7.2.12-tb375fc-$r/modules.dep"
	done
	head -c 1048576 /dev/urandom >"$boot"
	cp "$boot" "$work/boot_b.before"
	# 바뀐 곳(2026-12-11): 기기의 명령줄과 같게 슬롯 낱말을 두지 않는다(LK가 넘기지 않는다). 처음에는 _b를 넣어 시험해
	# 기기에서만 드러난 멈춤(슬롯 낱말이 없으면 멈춤)을 못 봤다
	echo 'console=tty0 root=PARTLABEL=buntos rootflags=subvol=buntos-full rootfstype=btrfs rw' >"$work/cmdline"
	running=7.2.12-tb375fc-382
	boards=$here/../board
	fakepath=''
}

# 도구 한 번. out, err, rc에 담는다
run() {
	set +e
	# shellcheck disable=SC2086 # $shell은 "busybox sh"처럼 낱말 둘일 수 있다
	out=$(env TMPDIR="$work" BUNTOS_BOOTIMG_CMDLINE="$work/cmdline" BUNTOS_BOOTIMG_DIR="$d" BUNTOS_BOOTIMG_MODULES="$mods" \
		BUNTOS_BOOTIMG_BOOT="$boot" BUNTOS_BOOTIMG_RELEASE="$running" BUNTOS_BOOTIMG_BOARDS="$boards" PATH="${fakepath:+$fakepath:}$PATH" \
		$shell "$tool" "$@" 2>"$work/err")
	rc=$?
	err=$(tail -n 1 "$work/err")
	set -e
}

unchanged() { cmp -s "$boot" "$work/boot_b.before"; }
no_new() { ! ls "$d"/*.new >/dev/null 2>&1; }

mkimg "$work/k384.img" 300000
mkinfo "$work/k384.img" 7.2.12-tb375fc-384
mkimg "$work/k385.img" 200000
mkinfo "$work/k385.img" 7.2.12-tb375fc-385

for shell in "${shells[@]}"; do
	echo "== $shell"

	fresh
	run status
	check "status: 이전 커널이 없다고 말한다" '[[ $rc == 0 ]] && grep -q "^이전 커널: 없음" <<<"$out"'
	check "status: boot_b의 커널을 모른다고 말한다(cur.info 없음)" 'grep -q "^boot_b의 커널: 모름" <<<"$out"'

	run install "$work/k384.img" "$work/k384.img.info"
	check "install: 0으로 끝난다" '[[ $rc == 0 ]]'
	check "install: boot_b 앞이 새 이미지다" 'cmp -s -n 304096 "$boot" "$work/k384.img"'
	check "install: boot_b의 크기와 뒤쪽은 그대로" \
		'[[ $(stat -c %s "$boot") == 1048576 ]] && cmp -s -i 304096 "$boot" "$work/boot_b.before"'
	check "install: 옛 boot_b 전체가 prev.img다" 'cmp -s "$d/prev.img" "$work/boot_b.before"'
	check "install: prev.info는 켜져 있던 커널(382)과 prev.img의 해시" \
		'grep -qx build=382 "$d/prev.info" && grep -qx release=7.2.12-tb375fc-382 "$d/prev.info" &&
		 grep -qx "sha256=$(sha256sum <"$d/prev.img" | cut -d" " -f1)" "$d/prev.info"'
	check "install: cur.info는 새 이미지(384)" \
		'grep -qx release=7.2.12-tb375fc-384 "$d/cur.info" && grep -qx size=304096 "$d/cur.info"'
	check "install: cur.info가 없어 켜져 있는 커널로 적었다고 말한다" 'grep -q "켜져 있는 커널로 적었다" <<<"$out"'
	check "install: 임시 파일을 남기지 않는다" 'no_new'

	run status
	check "status: boot_b의 커널은 384(cur.info와 같다)" 'grep -qx "boot_b의 커널: 7.2.12-tb375fc-384 (cur.info와 같다)" <<<"$out"'
	check "status: 이전 커널 382를 복구 메뉴가 쓸 수 있다" 'grep -q "^이전 커널: 7.2.12-tb375fc-382 (복구 메뉴" <<<"$out"'

	# 같은 이미지를 다시: 아무것도 바꾸지 않는다(멱등)
	# 앞의 install이 실패했으면 prev.img가 없다. 그때는 시험을 멈추지 않고 아래 조건이 실패로 알린다
	cp "$d/prev.img" "$work/prev.keep" 2>/dev/null || rm -f "$work/prev.keep"
	cp "$boot" "$work/boot_b.before"
	run install "$work/k384.img" "$work/k384.img.info"
	check "같은 이미지를 다시 쓰면 바꾸지 않는다" \
		'[[ $rc == 0 ]] && grep -q "이미 이 이미지" <<<"$out" && unchanged && cmp -s "$d/prev.img" "$work/prev.keep"'

	# 다시 켜지 않고 한 번 더(켜져 있는 커널은 아직 382)
	# 바뀐 곳(2026-12-11, 커널 꾸러미): 처음에는 이전 커널이 cur.info의 384(켜 본 적 없는 커널)가 되는 것을 기대했다.
	# 이제는 켜져 있는 382가 이전 커널로 남아야 한다
	run install "$work/k385.img" "$work/k385.img.info"
	check "켜기 전에 또 구우면 켜 보지 않은 384는 이전 커널이 되지 않고 켜져 있는 382가 남는다" \
		'[[ $rc == 0 ]] && cmp -s -n 204096 "$boot" "$work/k385.img" && grep -qx release=7.2.12-tb375fc-382 "$d/prev.info" &&
		 cmp -s "$d/prev.img" "$work/prev.keep" && grep -qx release=7.2.12-tb375fc-385 "$d/cur.info" && no_new'
	check "그때는 384를 켜 보지 않아 이전 커널로 두지 않는다고 말한다" \
		'grep -q "384은 아직 켜 보지 않아" <<<"$out" && grep -q "이전 커널(7.2.12-tb375fc-382)" <<<"$out" &&
		 ! grep -q "켜져 있는 커널로 적었다" <<<"$out"'
	run kernel-removable 7.2.12-tb375fc-384
	check "그 뒤 켜 보지 않은 384는 어디에도 쓰이지 않아 지울 수 있다" '[[ $rc == 0 ]]'

	# 이전 커널이 켜져 있는 커널이 아니거나 쓸 수 없으면 예전처럼 boot_b(cur.info의 커널)를 떠 둔다
	for spoil in 'rm "$d/prev.img"' 'echo sha256=0000 >>"$d/prev.info"' 'rm -r "$mods/7.2.12-tb375fc-382"' \
		'sed -i s/release=7.2.12-tb375fc-382/release=7.2.12-tb375fc-380/ "$d/prev.info"'; do
		fresh
		run install "$work/k384.img" "$work/k384.img.info"
		eval "$spoil"
		cp "$boot" "$work/boot_b.384"
		run install "$work/k385.img" "$work/k385.img.info"
		check "이전 커널을 쓸 수 없으면($spoil) 켜기 전에 또 구울 때 boot_b의 384를 떠 둔다" \
			'[[ $rc == 0 ]] && grep -qx release=7.2.12-tb375fc-384 "$d/prev.info" && cmp -s "$d/prev.img" "$work/boot_b.384" && no_new'
	done

	# 복구 메뉴에서 맞바꾼 뒤처럼 boot_b가 cur.info와 다르면 켜져 있는 커널로 안다
	fresh
	run install "$work/k384.img" "$work/k384.img.info"
	cp "$work/boot_b.before" "$boot"
	running=7.2.12-tb375fc-382
	run status
	check "boot_b가 cur.info와 다르면(복구에서 맞바꿈) 모른다고 하고 켜져 있는 커널을 쓴다" \
		'grep -q "^boot_b의 커널: 모름.*(7.2.12-tb375fc-382)" <<<"$out"'

	# 막는 경우: 모두 실패로 끝나고 boot_b와 이전 커널을 건드리지 않는다
	refuse() { # refuse <설명> <기대하는 오류 글귀> <install 인자 둘>
		local what=$1 want=$2
		shift 2
		cp "$boot" "$work/boot_b.before"
		rm -f "$work/prev.keep"
		if [[ -e $d/prev.img ]]; then cp "$d/prev.img" "$work/prev.keep"; fi
		run install "$@"
		if [[ $rc != 0 && $err == *"$want"* ]] && unchanged && no_new &&
			{ [[ ! -e $work/prev.keep ]] || cmp -s "$d/prev.img" "$work/prev.keep"; }; then
			ok "막는다: $what"
		else
			bad "막는다: $what (rc=$rc, $err)"
		fi
	}
	fresh
	echo 'console=tty0 androidboot.slot_suffix=_a' >"$work/cmdline"
	refuse "슬롯 a(안드로이드의 boot_a)" "슬롯이 b가 아니다" "$work/k384.img" "$work/k384.img.info"
	echo 'console=tty0 androidboot.slot_suffix=_c' >"$work/cmdline"
	refuse "슬롯 c" "슬롯이 b가 아니다(c)" "$work/k384.img" "$work/k384.img.info"
	# 명령줄에 _b가 있으면 그대로 쓴다(없을 때는 위의 모든 경우가 본다)
	fresh
	echo 'console=tty0 androidboot.slot_suffix=_b' >"$work/cmdline"
	run install "$work/k384.img" "$work/k384.img.info"
	check "명령줄에 _b가 있어도 쓴다" '[[ $rc == 0 ]] && cmp -s -n 304096 "$boot" "$work/k384.img"'
	fresh
	rm -r "$mods/7.2.12-tb375fc-384"
	refuse "새 판의 모듈이 없다" "modules.dep가 없다" "$work/k384.img" "$work/k384.img.info"
	fresh
	rm "$mods/7.2.12-tb375fc-382/modules.dep"
	refuse "지금 판의 모듈이 없다(떠 두어도 못 쓴다)" "모듈이 없다" "$work/k384.img" "$work/k384.img.info"
	fresh
	running=''
	refuse "지금 판을 모른다" "커널을 구울 곳을 모른다" "$work/k384.img" "$work/k384.img.info"
	fresh
	cp "$work/k384.img" "$work/bad.img"
	printf 'X' | "$real_dd" of="$work/bad.img" bs=1 seek=5000 conv=notrunc 2>/dev/null
	cp "$work/k384.img.info" "$work/bad.img.info"
	refuse "이미지 해시가 boot.info와 다르다" "해시가 boot.info와 다르다" "$work/bad.img" "$work/bad.img.info"
	mkinfo "$work/k384.img" 7.2.12-tb375fc-384 size=1
	refuse "크기가 boot.info와 다르다" "크기가 boot.info" "$work/k384.img" "$work/k384.img.info"
	for rel in 7.2.12-tb375fc-38a ../../etc 7.2.12-tb375fc- 7.2.12-tb375fc-0 '' '7.2.12-tb375fc-384 x' 7.2.12-TB-384 6.12.0-1-arm64; do
		mkinfo "$work/k384.img" "$rel"
		refuse "판 이름 '$rel'" "판 이름이 우리 커널 것이 아니다" "$work/k384.img" "$work/k384.img.info"
	done
	mkinfo "$work/k384.img" 7.2.12-generic-384
	refuse "다른 보드의 커널" "다른 보드의 커널이다(이 기기는 tb375fc)" "$work/k384.img" "$work/k384.img.info"
	mkinfo "$work/k384.img" 7.2.12-tb375fc-384 build=383
	refuse "빌드 번호가 판 이름과 다르다" "빌드 번호" "$work/k384.img" "$work/k384.img.info"
	mkinfo "$work/k384.img" 7.2.12-tb375fc-384 sha256=ABC
	refuse "sha256 모양이 틀렸다" "sha256이 잘못됐다" "$work/k384.img" "$work/k384.img.info"
	refuse "boot.info가 없다" "boot.info" "$work/k384.img" "$work/none.info"
	mkinfo "$work/k384.img" 7.2.12-tb375fc-384
	mkimg "$work/v3.img" 1000 3
	mkinfo "$work/v3.img" 7.2.12-tb375fc-384
	refuse "머리 판이 4가 아니다" "머리 판이 4가 아니다" "$work/v3.img" "$work/v3.img.info"
	mkimg "$work/nomagic.img" 1000 4 ANDROIX!
	mkinfo "$work/nomagic.img" 7.2.12-tb375fc-384
	refuse "안드로이드 부트 이미지가 아니다" "안드로이드 부트 이미지가 아니다" "$work/nomagic.img" "$work/nomagic.img.info"
	mkimg "$work/big.img" 1048576
	mkinfo "$work/big.img" 7.2.12-tb375fc-384
	refuse "boot_b보다 크다" "보다 크다" "$work/big.img" "$work/big.img.info"
	# boot_b의 커널(cur.info로 384)과 판 이름이 같은 다른 이미지
	run install "$work/k384.img" "$work/k384.img.info"
	mkimg "$work/k384b.img" 1000
	mkinfo "$work/k384b.img" 7.2.12-tb375fc-384
	refuse "boot_b의 커널과 판 이름이 같은 다른 이미지" "판 이름이 같은 다른 이미지" "$work/k384b.img" "$work/k384b.img.info"
	# 다른 것이 돌고 있다
	fresh
	flock "$d/.lock" sleep 30 &
	holder=$!
	for _ in 1 2 3 4 5 6 7 8 9 10; do
		flock -n "$d/.lock" true 2>/dev/null || break
		sleep 0.1
	done
	refuse "다른 buntos-bootimg가 돌고 있다" "다른 buntos-bootimg가 돌고 있다" "$work/k384.img" "$work/k384.img.info"
	kill "$holder" 2>/dev/null || true
	wait "$holder" 2>/dev/null || true
	holder=''

	# 바뀐 곳(2026-12-11): 프로필(설계안 7.2a절). cur.info·prev.info에 적고, 같은 판의 다른 프로필로 바꾸기를 받는다
	fresh
	echo 'console=tty0 root=PARTLABEL=buntos buntos.usbdebug=1' >"$work/cmdline"
	run install "$work/k384.img" "$work/k384.img.info"
	check "install: cur.info에 boot.info의 프로필(dev)" '[[ $rc == 0 ]] && grep -qx profile=dev "$d/cur.info"'
	check "install: prev.info에 켜진 커널의 프로필(usbdebug=1이라 dev)" 'grep -qx profile=dev "$d/prev.info"'
	mkimg "$work/k384r.img" 250000
	mkinfo "$work/k384r.img" 7.2.12-tb375fc-384 profile=release
	cp "$boot" "$work/boot_b.384dev"
	# 384 개발용으로 다시 켰다(기기 시험과 같다). 켜지 않았으면 켜 보지 않은 384 dev는 이전 커널이 되지 않는다(위)
	running=7.2.12-tb375fc-384
	run install "$work/k384r.img" "$work/k384r.img.info"
	check "같은 판(384)의 다른 프로필(release)로 바꿀 수 있다" \
		'[[ $rc == 0 ]] && cmp -s -n 254096 "$boot" "$work/k384r.img" && grep -qx profile=release "$d/cur.info"'
	check "그때 이전 커널은 같은 판의 dev(바꾸기 전 boot_b)" \
		'grep -qx release=7.2.12-tb375fc-384 "$d/prev.info" && grep -qx profile=dev "$d/prev.info" && cmp -s "$d/prev.img" "$work/boot_b.384dev"'
	run status
	check "status: boot_b·이전 커널의 프로필과 꾸러미가 구울 프로필을 보인다" \
		'grep -qx "boot_b의 프로필: release" <<<"$out" && grep -qx "이전 커널의 프로필: dev" <<<"$out" &&
		 grep -qx "꾸러미가 구울 프로필: dev" <<<"$out"'
	# 같은 판, 같은 프로필의 다른 이미지는 지금처럼 막는다
	mkimg "$work/k384r2.img" 1000
	mkinfo "$work/k384r2.img" 7.2.12-tb375fc-384 profile=release
	refuse "같은 판, 같은 프로필의 다른 이미지" "판 이름이 같은 다른 이미지" "$work/k384r2.img" "$work/k384r2.img.info"
	# 프로필을 모르면(옛 cur.info) 같은 판은 막는다
	sed -i '/^profile=/d' "$d/cur.info"
	mkinfo "$work/k384b.img" 7.2.12-tb375fc-384 profile=dev
	refuse "boot_b의 프로필을 모르면 같은 판은 막는다(옛 cur.info)" "판 이름이 같은 다른 이미지" "$work/k384b.img" "$work/k384b.img.info"
	mkinfo "$work/k384b.img" 7.2.12-tb375fc-384 profile=beta
	refuse "boot.info의 프로필 값이 틀렸다" "프로필('beta')" "$work/k384b.img" "$work/k384b.img.info"
	mkinfo "$work/k384b.img" 7.2.12-tb375fc-384

	# 개발용 384에서 출시용 384로 바꾸고 다시 켠 뒤(boot_b = 켜진 출시용 384, 이전 커널 = 개발용 384) 385를 구우면 이전
	# 커널은 켜져 있는 출시용 384(boot_b)여야 한다. prev.info의 판이 켜진 커널과 같아도 켜진 것은 boot_b다
	fresh
	echo 'console=tty0 root=PARTLABEL=buntos buntos.profile=release' >"$work/cmdline"
	run install "$work/k384.img" "$work/k384.img.info"
	running=7.2.12-tb375fc-384
	run install "$work/k384r.img" "$work/k384r.img.info"
	cp "$boot" "$work/boot_b.384rel"
	run install "$work/k385.img" "$work/k385.img.info"
	check "프로필을 바꿔 켠 뒤 또 구우면 이전 커널은 켜져 있는 출시용 384(boot_b)" \
		'[[ $rc == 0 ]] && grep -qx profile=release "$d/prev.info" && cmp -s "$d/prev.img" "$work/boot_b.384rel"'
	running=7.2.12-tb375fc-382

	# kernel-installed(꾸러미 postinst가 부른다). 꾸러미 자리에 385의 두 프로필
	kd=$work/kernels/7.2.12-tb375fc-385
	rm -rf "$work/kernels"
	mkdir -p "$kd"
	for p in dev release; do
		mkimg "$kd/boot-$p.img" 150000
		mkinfo "$kd/boot-$p.img" 7.2.12-tb375fc-385 profile=$p
		mv "$kd/boot-$p.img.info" "$kd/boot-$p.info"
	done
	kinst() { # kinst <명령줄 덧붙임> <프로필 파일 내용|-> <하위 명령과 인자...>
		echo "console=tty0 root=PARTLABEL=buntos $1" >"$work/cmdline"
		if [[ $2 == - ]]; then rm -f "$work/boot-profile"; else printf '%s\n' "$2" >"$work/boot-profile"; fi
		shift 2
		BUNTOS_BOOTIMG_KERNELS=$work/kernels BUNTOS_BOOTIMG_PROFILE=$work/boot-profile run "$@"
	}
	fresh
	kinst buntos.profile=release - kernel-installed 7.2.12-tb375fc-385
	check "kernel-installed: 새 판(385 > 382)이면 켜진 프로필(release)의 이미지를 굽는다" \
		'[[ $rc == 0 ]] && cmp -s -n 154096 "$boot" "$kd/boot-release.img" && grep -qx profile=release "$d/cur.info"'
	cp "$boot" "$work/boot_b.before"
	kinst buntos.profile=release - kernel-installed 7.2.12-tb375fc-385
	check "kernel-installed: 이미 그 이미지면 그대로" '[[ $rc == 0 && $out == *"이미"* ]] && unchanged'
	kinst buntos.profile=release dev kernel-installed 7.2.12-tb375fc-385
	check "kernel-installed: 같은 판이면 프로필 설정이 달라도 굽지 않고 명령을 알린다" \
		'[[ $rc == 0 && $out == *"buntos-bootimg install $kd/boot-dev.img"* ]] && unchanged'
	fresh
	kinst 'buntos.usbdebug=1' - kernel-installed 7.2.12-tb375fc-385
	check "kernel-installed: 프로필 낱말이 없으면 usbdebug=1로 dev" '[[ $rc == 0 ]] && cmp -s -n 154096 "$boot" "$kd/boot-dev.img"'
	fresh
	kinst 'buntos.profile=dev' '  # 설명
release' kernel-installed 7.2.12-tb375fc-385
	check "kernel-installed: 설정 파일(설명 줄 다음 낱말)이 켜진 프로필보다 앞선다" \
		'[[ $rc == 0 ]] && cmp -s -n 154096 "$boot" "$kd/boot-release.img"'
	for bad in 'releas' 'dev release' ''; do
		fresh
		kinst 'buntos.profile=dev' "$bad" kernel-installed 7.2.12-tb375fc-385
		check "kernel-installed: 설정 값 '$bad'이면 실패하고 굽지 않는다" '[[ $rc != 0 && $err == *"release나 dev"* ]] && unchanged'
	done
	fresh
	running=7.2.12-tb375fc-386
	mkdir -p "$mods/7.2.12-tb375fc-386" && echo x >"$mods/7.2.12-tb375fc-386/modules.dep"
	kinst '' - kernel-installed 7.2.12-tb375fc-385
	check "kernel-installed: boot_b(켜진 386)보다 옛 판은 굽지 않는다" '[[ $rc == 0 && $out == *"새것이거나 같아"* ]] && unchanged'
	fresh
	running=6.12.0-generic
	kinst '' - kernel-installed 7.2.12-tb375fc-385
	check "kernel-installed: 우리 커널로 켜지지 않은 기계에서는 굽지 않고 0" '[[ $rc == 0 && $out == *"켜진 buntOS가 아니라"* ]] && unchanged'
	fresh
	kinst '' - kernel-installed 7.2.12-tb375fc-399
	check "kernel-installed: 꾸러미 자리가 없으면 실패" '[[ $rc != 0 && $err == *"꾸러미가 깨졌다"* ]] && unchanged'
	rm "$kd/boot-release.img"
	kinst '' - kernel-installed 7.2.12-tb375fc-385
	check "kernel-installed: 그 프로필의 이미지가 없으면 실패" '[[ $rc != 0 && $err == *"release 프로필 부트 이미지가 없다"* ]] && unchanged'
	kinst '' - kernel-installed '../../etc'
	check "kernel-installed: 판 이름이 틀리면 실패" '[[ $rc != 0 && $err == *"우리 커널 것이 아니다"* ]]'

	# kernel-removable(꾸러미 prerm이 부른다)
	fresh
	run install "$work/k384.img" "$work/k384.img.info"
	run kernel-removable 7.2.12-tb375fc-382
	check "kernel-removable: 켜져 있는 커널(382)은 막는다" '[[ $rc != 0 && $err == *"켜져 있는 커널"* ]]'
	running=7.2.12-tb375fc-385
	run kernel-removable 7.2.12-tb375fc-384
	check "kernel-removable: boot_b에 구운 커널(384)은 막는다" '[[ $rc != 0 && $err == *"boot_b에 구운 커널"* ]]'
	run kernel-removable 7.2.12-tb375fc-382
	check "kernel-removable: 이전 커널(382, prev.info)은 막는다" '[[ $rc != 0 && $err == *"이전 커널로 켜기"* ]]'
	run kernel-removable 7.2.12-tb375fc-380
	check "kernel-removable: 쓰지 않는 판은 0" '[[ $rc == 0 ]]'
	rm "$d/prev.img"
	run kernel-removable 7.2.12-tb375fc-382
	check "kernel-removable: prev.img가 없으면 prev.info의 판도 지울 수 있다" '[[ $rc == 0 ]]'
	running=7.2.12-generic
	run kernel-removable 7.2.12-tb375fc-384
	check "kernel-removable: 우리 커널로 켜지지 않은 기계(이미지 빌드)에서는 막지 않는다" '[[ $rc == 0 ]]'
	running=7.2.12-tb375fc-382

	# fit-root(apt-guard rollback의 훅, 2026-12-11). 스냅숏 흉내: 모듈 폴더만 있는 디렉터리
	sroot=$work/snaproot
	snap_mods() { rm -rf "$sroot"; mkdir -p "$sroot/usr/lib/modules"; local v; for v in "$@"; do
		mkdir -p "$sroot/usr/lib/modules/$v" && echo x >"$sroot/usr/lib/modules/$v/modules.dep"; done; }
	# boot_b 앞에 382의 부트 이미지 머리를 둔다(fit-root는 install처럼 이전 커널이 부트 이미지인지 본다)
	kfresh() {
		fresh
		"$real_dd" if="$work/k382.img" of="$boot" conv=notrunc 2>/dev/null
		cp "$boot" "$work/boot_b.before"
	}
	mkimg "$work/k382.img" 100000
	kfresh
	run install "$work/k384.img" "$work/k384.img.info"
	cp "$boot" "$work/boot_b.384"
	snap_mods 7.2.12-tb375fc-382 7.2.12-tb375fc-384
	run fit-root "$sroot"
	check "fit-root: 그 루트에 boot_b 커널(384)의 모듈이 있으면 그대로" '[[ $rc == 0 && $out == *"그대로 둔다"* ]] && cmp -s "$boot" "$work/boot_b.384"'
	snap_mods 7.2.12-tb375fc-382
	run fit-root "$sroot"
	check "fit-root: 없으면 이전 커널(382, 그 루트에 모듈이 있다)을 굽는다" \
		'[[ $rc == 0 && $out == *"이전 커널(7.2.12-tb375fc-382)로 바꾼다"* ]] && cmp -s "$boot" "$work/boot_b.before"'
	check "fit-root: 켜 보지 않은 384는 이전 커널이 되지 않고 382가 남는다" \
		'grep -qx release=7.2.12-tb375fc-382 "$d/prev.info" && grep -qx release=7.2.12-tb375fc-382 "$d/cur.info" && no_new'
	for spoil in 'snap_mods 7.2.12-tb375fc-380' 'rm -r "$mods/7.2.12-tb375fc-382"' 'rm "$d/prev.img"' \
		'echo sha256=0000000000000000000000000000000000000000000000000000000000000000 >>"$d/prev.info"' 'rm -r "$sroot/usr"'; do
		kfresh
		run install "$work/k384.img" "$work/k384.img.info"
		snap_mods 7.2.12-tb375fc-382
		eval "$spoil"
		cp "$boot" "$work/boot_b.384"
		run fit-root "$sroot"
		check "fit-root: 맞출 수 없으면($spoil) 실패하고 boot_b를 건드리지 않는다" \
			'[[ $rc != 0 ]] && cmp -s "$boot" "$work/boot_b.384" && no_new && ! ls "$work"/buntos-bootimg-fit.* >/dev/null 2>&1'
	done
	run fit-root
	check "fit-root 인자가 없으면 사용법(2)" '[[ $rc == 2 ]]'

	run
	check "인자가 없으면 사용법(2)" '[[ $rc == 2 && $err == 사용법:* ]]'
	run install "$work/k384.img"
	check "install 인자가 모자라면 사용법(2)" '[[ $rc == 2 ]]'
	# 보드 설명(bsp/README.md). 1.0.5의 tb375fc.conf(recovery-key뿐)나 파일이 없는 기기에서도 TB375FC는 전과 같이 돈다
	for old in 'recovery-key=volume-down' ''; do
		fresh
		boards=$work/boards
		if [[ -n $old ]]; then mkdir -p "$boards" && echo "$old" >"$boards/tb375fc.conf"; else rm -rf "$boards"; fi
		run install "$work/k384.img" "$work/k384.img.info"
		check "보드 설명이 '${old:-없음}'인 TB375FC에서는 boot_b에 굽는다" \
			'[[ $rc == 0 ]] && cmp -s -n 304096 "$boot" "$work/k384.img" && grep -q "^boot_b에 7.2.12-tb375fc-384" <<<"$out"'
	done
	# 다른 보드: 자리와 머리 판을 그 보드의 것으로 본다. 판 2 이미지를 recovery_a에 굽는 기기
	fresh
	boards=$work/boards
	mkdir -p "$boards"
	printf 'kernel-partition=recovery_a\nkernel-header=2\n' >"$boards/demo.conf"
	running=7.3.6-demo-1
	for r in 1 2; do
		mkdir -p "$mods/7.3.6-demo-$r"
		echo "kernel/x.ko:" >"$mods/7.3.6-demo-$r/modules.dep"
	done
	mkimg "$work/demo2.img" 1000 2
	mkinfo "$work/demo2.img" 7.3.6-demo-2
	mkimg "$work/demo4.img" 1000 4
	mkinfo "$work/demo4.img" 7.3.6-demo-2
	refuse "다른 보드: 머리 판이 그 보드의 것이 아니다" "머리 판이 2가 아니다" "$work/demo4.img" "$work/demo4.img.info"
	echo 'console=tty0 androidboot.slot_suffix=_b' >"$work/cmdline"
	refuse "다른 보드: 켜진 슬롯이 kernel-partition의 것이 아니다" "슬롯이 a가 아니다(b)" "$work/demo2.img" "$work/demo2.img.info"
	echo 'console=tty0 androidboot.slot_suffix=_a' >"$work/cmdline"
	run install "$work/demo2.img" "$work/demo2.img.info"
	check "다른 보드: 그 보드의 자리(recovery_a)에 굽는다" \
		'[[ $rc == 0 ]] && cmp -s -n 5096 "$boot" "$work/demo2.img" && grep -q "^recovery_a에 7.3.6-demo-2" <<<"$out"'
	run status
	check "다른 보드: status가 그 자리를 말한다" \
		'grep -q "^커널 자리: recovery_a " <<<"$out" && grep -q "^recovery_a의 커널: 7.3.6-demo-2" <<<"$out"'
	fresh
	boards=$work/boards
	running=7.3.6-demo-1
	printf 'kernel-partition=boot_a\nkernel-header=2\nandroid-partition=boot_a\n' >"$boards/demo.conf"
	refuse "kernel-partition이 안드로이드의 자리다" "안드로이드의 자리라 쓰지 않는다" "$work/demo2.img" "$work/demo2.img.info"
	echo 'recovery-key=volume-up' >"$boards/demo.conf"
	refuse "TB375FC가 아닌 보드에 kernel-partition이 없다" "커널을 구울 곳을 모른다" "$work/demo2.img" "$work/demo2.img.info"

	# 아래는 PATH 앞의 대역(df, dd)을 쓴다. busybox sh는 PATH보다 자기 애플릿을 먼저 불러 대역이 먹지 않으므로
	# dash에서만 본다(루트의 /bin/sh가 dash다)
	if [[ $shell != dash ]]; then
		continue
	fi
	# 떠 둘 자리가 모자라다(df 대역이 남은 자리 1 MiB를 말한다)
	fresh
	printf '#!/bin/sh\necho "Filesystem 1024-blocks Used Available Capacity Mounted"\necho "fake 9999999 9998975 1024 99%% /"\n' >"$work/fake/df"
	chmod +x "$work/fake/df"
	fakepath=$work/fake
	refuse "떠 둘 자리가 모자라다" "자리" "$work/k384.img" "$work/k384.img.info"

	# 다시 읽으니 다르다: dd 대역이 새 이미지를 boot_b에 쓴 뒤 한 바이트를 바꾼다. 원래 것을 되써 둬야 한다
	fresh
	cat >"$work/fake/dd" <<EOF
#!/bin/sh
"$real_dd" "\$@" || exit \$?
case " \$* " in
*" if=$work/k384.img of=$boot "*) "$flip" "$boot" "$real_dd" ;;
esac
EOF
	chmod +x "$work/fake/dd"
	fakepath=$work/fake
	refuse "다시 읽으니 새 이미지와 다르면 원래 것을 되써 둔다" "원래 것(7.2.12-tb375fc-382)을 되써 두었다" "$work/k384.img" "$work/k384.img.info"
	check "그때 prev.info·cur.info를 만들지 않는다" '[[ ! -e $d/prev.info && ! -e $d/cur.info ]]'
	# 되쓰기도 틀리면(boot_b에 쓰는 것마다 바뀐다) 떠 둔 것을 남기고 다시 켜지 말라고 한다
	fresh
	cat >"$work/fake/dd" <<EOF
#!/bin/sh
"$real_dd" "\$@" || exit \$?
case " \$* " in
*" of=$boot "*) "$flip" "$boot" "$real_dd" ;;
esac
EOF
	chmod +x "$work/fake/dd"
	fakepath=$work/fake
	run install "$work/k384.img" "$work/k384.img.info"
	check "되쓰기도 틀리면 실패하고, 떠 둔 prev.img.new를 남긴다" \
		'[[ $rc != 0 && $err == *"다시 켜지 말고"* ]] && cmp -s "$d/prev.img.new" "$work/boot_b.before"'
	fakepath=''

done

echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

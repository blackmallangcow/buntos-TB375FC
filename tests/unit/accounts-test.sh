#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 계정 파일 옮기기 라이브러리(image/mkosi.extra/usr/lib/buntos/accounts.sh)의 단위 시험(2026-12-12, 설치기·복구 설계안 4.1a절).
# 기기도 루트 권한도 없이 돈다. 라이브러리를 source하는 셸(initramfs의 busybox sh, 루트의 dash, apt-guard의 bash)마다 같은
# 사례를 돈다. busybox로 돌 때는 cp·mv·awk·rm도 busybox 애플릿을 쓴다(initramfs와 같다).
# 되돌리기에 이은 통합 시험은 tests/unit/apt-guard-test.sh와 bsp/lenovo-tb375fc/initramfs/recovery-action-test.sh다.
# 사용법: tests/unit/accounts-test.sh
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
lib=$here/../../image/mkosi.extra/usr/lib/buntos/accounts.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

runs=("bash|")
command -v dash >/dev/null && runs+=("dash|")
if command -v busybox >/dev/null; then
	mkdir -p "$work/bb"
	for a in cp mv awk rm sync; do ln -s "$(command -v busybox)" "$work/bb/$a"; done
	runs+=("busybox sh|$work/bb:")
fi

# 사례는 sh로 쓴다. $LIB, $WORK를 받는다. ok/bad가 결과를 내고 실패 수로 끝난다
cat >"$work/cases.sh" <<'EOF'
set -u
. "$LIB"
fails=0
ok() { echo "  통과: $*"; }
bad() { echo "  실패: $*"; fails=$((fails + 1)); }
# 루트 둘: now(지금 루트), old(되돌린 루트). now는 스냅숏 뒤에 암호를 바꾸고 계정 new를 더했다
mkroots() {
	rm -rf "$WORK/now" "$WORK/old"
	mkdir -p "$WORK/now/etc" "$WORK/old/etc"
	for r in old now; do
		e=$WORK/$r/etc
		printf 'root:x:0:0:root:/root:/bin/bash\nuser:x:1000:1000:User:/home/user:/bin/bash\n' >"$e/passwd"
		printf 'root:x:0:\nshadow:x:42:\nuser:x:1000:\n' >"$e/group"
		printf 'root:*::0:99999:7:::\nuser:$y$OLD:20000:0:99999:7:::\n' >"$e/shadow"
		printf 'root:*::\nshadow:*::\nuser:!::\n' >"$e/gshadow"
		printf 'user:100000:65536\n' >"$e/subuid"
		printf 'user:100000:65536\n' >"$e/subgid"
		chmod 640 "$e/shadow" "$e/gshadow"
	done
	e=$WORK/now/etc
	printf 'root:x:0:0:root:/root:/bin/bash\nuser:x:1000:1000:User:/home/user:/bin/bash\nnew:x:1001:1001::/home/new:/bin/bash\n' >"$e/passwd"
	printf 'root:x:0:\nshadow:x:42:\nuser:x:1000:\nnew:x:1001:\n' >"$e/group"
	printf 'root:*::0:99999:7:::\nuser:$y$NEW:20400:0:99999:7:::\nnew:$y$N2:20400:0:99999:7:::\n' >"$e/shadow"
	printf 'root:*::\nshadow:*::\nuser:!::\nnew:!::\n' >"$e/gshadow"
	printf 'user:100000:65536\nnew:165536:65536\n' >"$e/subuid"
	printf 'user:100000:65536\nnew:165536:65536\n' >"$e/subgid"
	touch -d '2026-12-01 00:00:00' "$e/shadow"
}
same() { cmp -s "$WORK/now/etc/$1" "$WORK/old/etc/$1"; }
all_now() { for f in passwd shadow group gshadow subuid subgid; do same "$f" || return 1; done; }
old_kept() { grep -q 'OLD' "$WORK/old/etc/shadow" && ! grep -q '^new:' "$WORK/old/etc/passwd" && ! grep -q '^new:' "$WORK/old/etc/group"; }
no_tmp() { ! ls -A "$WORK/old/etc" | grep -q buntos-carry; }

for f in passwd group shadow gshadow subuid subgid; do
	mkroots
	accounts_file_ok "$WORK/now/etc/$f" "$f" && ok "$f: 멀쩡한 파일" || bad "$f: 멀쩡한 파일을 거부했다"
done
mkroots
printf '\nroot:x:0:0:root:/root:/bin/bash\n\n' >"$WORK/now/etc/passwd"
accounts_file_ok "$WORK/now/etc/passwd" passwd && ok "빈 줄은 넘긴다" || bad "빈 줄"
: >"$WORK/now/etc/subuid"
accounts_file_ok "$WORK/now/etc/subuid" subuid && ok "빈 subuid는 받는다" || bad "빈 subuid"
for c in 'passwd|user:x:1000:1000:User:/home/user:/bin/bash' 'passwd|root:x:1:0:root:/root:/bin/bash' \
	'passwd|root:x:0:0:root:/root' 'passwd|root:x:0:0:root:/root:/bin/bash:extra' 'passwd|:x:0:0::/:/bin/sh' \
	'group|user:x:1000:' 'group|root:x:0' 'shadow|user:$y$X:1:0:99999:7:::' 'shadow|root:*::0:99999:7::' \
	'gshadow|user:!::' 'subuid|user:100000' 'passwd|' 'shadow|'; do
	f=${c%%|*}
	printf '%s\n' "${c#*|}" >"$WORK/now/etc/$f"
	if accounts_file_ok "$WORK/now/etc/$f" "$f"; then bad "$f '${c#*|}'를 받았다"; else ok "$f '${c#*|}'는 거부한다"; fi
done
accounts_file_ok "$WORK/none" passwd && bad "없는 파일을 받았다" || ok "없는 파일은 거부한다"
accounts_file_ok "$WORK/now/etc/passwd" hosts && bad "모르는 이름을 받았다" || ok "모르는 이름은 거부한다"

mkroots
if accounts_carry "$WORK/now" "$WORK/old" 2>"$WORK/err"; then
	all_now && ok "옮긴다: 여섯 파일이 지금 것과 같다" || bad "옮긴 파일이 다르다"
else
	bad "옮기지 못했다: $(cat "$WORK/err")"
fi
[ "$(stat -c %a "$WORK/old/etc/shadow")" = 640 ] && ok "shadow의 권한(640)을 지킨다" || bad "권한: $(stat -c %a "$WORK/old/etc/shadow")"
[ "$(stat -c %Y "$WORK/old/etc/shadow")" = "$(stat -c %Y "$WORK/now/etc/shadow")" ] && ok "고친 시각을 지킨다" || bad "시각"
no_tmp && ok "임시 파일을 남기지 않는다" || bad "임시 파일: $(ls -A "$WORK/old/etc")"
cp -p "$WORK/old/etc/passwd" "$WORK/before"
accounts_carry "$WORK/now" "$WORK/old" 2>/dev/null && cmp -s "$WORK/before" "$WORK/old/etc/passwd" &&
	ok "두 번 옮겨도 같다" || bad "두 번째"

# 하나라도 이상하면 하나도 옮기지 않는다
for spoil in 'rm passwd' 'rm gshadow' 'printf "root:x:0:\n" >shadow' 'printf "user:x:1000:1000\n" >passwd' \
	'printf "user:100000\n" >subuid' 'printf "x\n" >>group'; do
	mkroots
	(cd "$WORK/now/etc" && eval "$spoil")
	if accounts_carry "$WORK/now" "$WORK/old" 2>"$WORK/err"; then
		bad "($spoil) 옮겼다"
	else
		old_kept && no_tmp && ok "($spoil) 하나도 옮기지 않는다: $(cat "$WORK/err")" || bad "($spoil) 일부를 옮겼다"
	fi
done

# subuid·subgid가 지금 루트에 없으면 되돌린 루트의 것을 두고 나머지 넷만 옮긴다
mkroots
rm "$WORK/now/etc/subuid" "$WORK/now/etc/subgid"
accounts_carry "$WORK/now" "$WORK/old" 2>/dev/null && same passwd && same shadow && same group && same gshadow &&
	[ -f "$WORK/old/etc/subuid" ] && ok "subuid·subgid가 없으면 넷만 옮기고 되돌린 루트의 것을 둔다" || bad "subuid 없음"

# 복사가 중간에 실패하면 하나도 바꾸지 않고 임시 파일을 치운다(cp가 group에서 실패하는 대역)
mkroots
mkdir -p "$WORK/failbin"
real_cp=$(command -v cp)
printf '#!/bin/sh\ncase "$2" in *group*) exit 1 ;; esac\nexec %s "$@"\n' "$real_cp" >"$WORK/failbin/cp"
chmod +x "$WORK/failbin/cp"
# busybox sh는 cp 같은 애플릿을 PATH보다 먼저 써서 대역을 쓸 수 없다. 대역이 듣는 셸에서만 본다(같은 코드다)
if PATH="$WORK/failbin:$PATH" cp /dev/null "$WORK/x-group" 2>/dev/null; then
	echo "  건너뜀: 이 셸은 cp 대역을 쓰지 않는다(애플릿을 먼저 쓴다)"
elif PATH="$WORK/failbin:$PATH" accounts_carry "$WORK/now" "$WORK/old" 2>"$WORK/err"; then
	bad "복사 실패인데 옮겼다고 했다"
else
	old_kept && no_tmp && ok "복사가 실패하면 하나도 바꾸지 않고 임시 파일을 치운다: $(cat "$WORK/err")" || bad "복사 실패 뒤 일부가 바뀌었다"
fi

mkroots
rm -r "$WORK/old/etc"
accounts_carry "$WORK/now" "$WORK/old" 2>/dev/null && bad "/etc 없는 루트에 옮겼다" || ok "/etc가 없으면 하지 않는다"
exit "$fails"
EOF

total=0
for run in "${runs[@]}"; do
	sh=${run%%|*}
	pre=${run#*|}
	echo "== $sh"
	# shellcheck disable=SC2086 # "busybox sh"는 낱말 둘이다
	if PATH="$pre$PATH" LIB=$lib WORK=$work/$RANDOM $sh "$work/cases.sh"; then
		:
	else
		total=$((total + $?))
	fi
done
if ((total)); then
	echo "실패 $total개"
	exit 1
fi
echo "모두 통과"

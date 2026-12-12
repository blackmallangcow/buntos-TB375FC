#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# first-run(greeter/data/root/usr/libexec/buntos/first-run)의 시험(2026-12-12, 설치기·복구 설계안 6.6절 ④). 루트 권한 없이
# 돈다. 가짜 홈과 가짜 bunt-settings로, 표시가 있을 때만 얼굴 카드를 한 번 띄우고(표시를 먼저 지운다) 표시가 없거나
# 파일이 아니면(폴더) 아무것도 띄우지 않는지, 표시를 지우지 못하면 띄우지 않는지 본다.
# 사용법: tests/unit/first-run-test.sh [스크립트를 돌릴 셸, 기본 dash(기기의 /bin/sh)]
# shellcheck disable=SC2016 # check의 조건은 작은따옴표 글을 eval로 푼다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
tool=$here/../../greeter/data/root/usr/libexec/buntos/first-run
sh_under_test=${1:-dash}
command -v "$sh_under_test" >/dev/null || { echo "$sh_under_test이 없다" >&2; exit 1; }

w=$(mktemp -d)
trap 'chmod -R u+w "$w" 2>/dev/null; rm -rf "$w"' EXIT
pass=0 fail=0
check() {
	if eval "$2"; then
		echo "  통과: $1"
		pass=$((pass + 1))
	else
		echo "  실패: $1 ($2)"
		fail=$((fail + 1))
	fi
}

# 가짜 bunt-settings: 받은 인자와, 그때 표시가 아직 있었는지 적는다
mkdir -p "$w/bin"
cat >"$w/bin/bunt-settings" <<'END'
#!/bin/sh
if [ -e "$HOME/.local/state/buntos/first-run-face" ]; then mark=left; else mark=gone; fi
echo "$* $mark" >>"$HOME/.launched"
END
chmod +x "$w/bin/bunt-settings"
for t in "$sh_under_test" rm cat; do
	ln -s "$(PATH=/usr/sbin:/usr/bin:/sbin:/bin command -v "$t")" "$w/bin/$t"
done

run() {
	HOME=$1 PATH=$w/bin "$sh_under_test" "$tool"
}
mark_of() { echo "$1/.local/state/buntos/first-run-face"; }

echo "== 표시가 없으면 띄우지 않는다"
home=$w/none
mkdir -p "$home"
run "$home"
check "카드를 띄우지 않음" '[[ ! -e $home/.launched ]]'

echo "== 표시가 있으면 지우고 한 번 띄운다"
home=$w/once
mkdir -p "$home/.local/state/buntos"
echo face >"$(mark_of "$home")"
run "$home"
check "카드를 띄움" '[[ $(cat "$home/.launched") == "--first-run-face gone" ]]'
check "표시를 지움" '[[ ! -e $(mark_of "$home") ]]'
run "$home"
check "두 번째 로그인에는 띄우지 않음" '[[ $(wc -l <"$home/.launched") == 1 ]]'

echo "== 표시 자리가 폴더면 띄우지 않고 그대로 둔다"
home=$w/dir
mkdir -p "$(mark_of "$home")"
run "$home"
check "카드를 띄우지 않음" '[[ ! -e $home/.launched ]]'
check "폴더를 지우지 않음" '[[ -d $(mark_of "$home") ]]'

echo "== 표시를 지우지 못하면 띄우지 않는다 (다음 로그인마다 다시 뜨지 않게)"
if [[ $(id -u) == 0 ]]; then
	echo "  건너뜀: root는 쓰기 금지 폴더에서도 지울 수 있다"
else
	home=$w/stuck
	mkdir -p "$home/.local/state/buntos"
	echo face >"$(mark_of "$home")"
	chmod a-w "$home/.local/state/buntos"
	run "$home" 2>/dev/null || true
	check "카드를 띄우지 않음" '[[ ! -e $home/.launched ]]'
	chmod u+w "$home/.local/state/buntos"
fi

echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

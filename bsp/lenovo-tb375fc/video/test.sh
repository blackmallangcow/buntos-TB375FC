#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# video-up(../mkosi.extra/usr/libexec/buntos/video-up)을 가짜 sysfs와 가짜 modprobe·systemctl·sleep으로 시험한다.
# 기기도 루트 권한도 필요 없다.
# - 시계는 가짜다. sleep 한 번이 받은 만큼(0.1초 단위) 시계를 돌리고, modprobe 한 번은 0.3초 걸린 것으로 친다
# - 내장 화면(card0-DSI-1/enabled)은 경우마다 준 시간표를 따른다: 줄마다 "<때> on|off|none", 때는 0.1초 단위
# - modprobe는 부를 때마다 그때의 화면 상태와 화면이 줄곧 켜져 있던 시간을 적는다. 화면이 꺼졌거나 3초 넘게 켜져
#   있지 않은 채 올린 모듈이 없는지 본다(덮개를 닫은 채 켜면 기기가 다시 켜지던 까닭, video-decode.md 7.4)
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀고, ALL·rc·out은 그 안에서 읽는다
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
tool=$here/../mkosi.extra/usr/libexec/buntos/video-up
w=$(mktemp -d)
trap 'rm -rf "$w"' EXIT
pass=0 fail=0
STABLE=30
ALL="mtk-smi mtk_iommu mtk-dvfsrc mt6897-vcp mt6897-vdec mt6897-seninf mt6897-camsv"

# 가짜 도구가 함께 쓰는 것. FAKE는 경우마다의 디렉터리다
mkdir -p "$w/bin"
cat >"$w/bin/lib.sh" <<'EOF'
SYS=$FAKE/sys
now() { cat "$FAKE/clock"; }
# 때 t의 화면 상태
state_at() { awk -v t="$1" '$1 <= t { s = $2 } END { print s }' "$FAKE/timeline"; }
# 때 t에 화면이 줄곧 켜져 있던 시간(꺼져 있으면 -1)
on_for() {
	awk -v t="$1" '$1 <= t { if ($2 == "on") { if (s != "on") start = $1 } s = $2 }
		END { print (s == "on") ? t - start : -1 }' "$FAKE/timeline"
}
# 지금 때의 상태를 가짜 sysfs에 둔다
apply() {
	local dir=$SYS/class/drm/card0-DSI-1
	case $(state_at "$(now)") in
	none) rm -rf "$dir" ;;
	on) mkdir -p "$dir" && echo enabled >"$dir/enabled" ;;
	off) mkdir -p "$dir" && echo disabled >"$dir/enabled" ;;
	esac
}
advance() {
	echo $(($(now) + $1)) >"$FAKE/clock"
	apply
}
EOF
cat >"$w/bin/sleep" <<'EOF'
#!/bin/bash
. "$(dirname "$0")/lib.sh"
whole=${1%%.*} frac=0
[ "$1" = "$whole" ] || frac=${1#*.}
advance $((whole * 10 + frac))
EOF
cat >"$w/bin/modprobe" <<'EOF'
#!/bin/bash
. "$(dirname "$0")/lib.sh"
[ "$1" = -q ] && shift
t=$(now)
echo "$t $1 $(state_at "$t") $(on_for "$t")" >>"$FAKE/loads"
grep -qsx "$1" "$FAKE/fails" && exit 1
case $1 in
mtk-dvfsrc) mkdir -p "$SYS/bus/platform/drivers/mtk-dvfsrc/1c00f000.system-controller" ;;
mt6897-vdec)
	if [ ! -e "$FAKE/no-vdec" ]; then
		mkdir -p "$SYS/class/video4linux/video0"
		echo mt6897-vdec >"$SYS/class/video4linux/video0/name"
	fi
	;;
esac
advance 3
EOF
cat >"$w/bin/systemctl" <<'EOF'
#!/bin/bash
echo "$*" >>"$FAKE/systemctl"
[ ! -e "$FAKE/systemctl-fails" ]
EOF
chmod +x "$w/bin/sleep" "$w/bin/modprobe" "$w/bin/systemctl"

# 경우 하나를 차린다: setup <시간표 줄...>. 디코더 노드는 켜져 있고, 바깥 화면(DP)은 늘 켜져 있다
setup() {
	export FAKE=$w/case
	rm -rf "$FAKE"
	mkdir -p "$FAKE/sys/firmware/devicetree/base/soc/video-codec@16000000" "$FAKE/sys/class/drm/card0-DP-1"
	printf 'okay\0' >"$FAKE/sys/firmware/devicetree/base/soc/video-codec@16000000/status"
	echo enabled >"$FAKE/sys/class/drm/card0-DP-1/enabled"
	echo 0 >"$FAKE/clock"
	: >"$FAKE/loads"
	: >"$FAKE/systemctl"
	printf '%s\n' "$@" >"$FAKE/timeline"
	bash -c '. "$1/lib.sh"; apply' _ "$w/bin"
}

# video-up을 돌린다(인자 그대로). rc와 out에 결과를 둔다
run() {
	rc=0
	out=$(BUNTOS_VIDEO_SYS=$FAKE/sys BUNTOS_VIDEO_MODPROBE=$w/bin/modprobe \
		BUNTOS_VIDEO_SYSTEMCTL=$w/bin/systemctl BUNTOS_VIDEO_SLEEP=$w/bin/sleep \
		timeout 60 "$tool" "$@" 2>&1) || rc=$?
}

loaded() { awk '{ printf "%s%s", sep, $2; sep = " " }' "$FAKE/loads"; }
# 올린 모듈마다 화면이 켜져 있었고 STABLE 넘게 줄곧 켜져 있었는가. 화면 커넥터가 없는 경우는 none으로 친다
safe() { awk -v s=$STABLE '$3 != "none" && ($3 != "on" || $4 < s) { bad = 1 } END { exit bad }' "$FAKE/loads"; }
first_load_at() { awk 'NR == 1 { print $1 }' "$FAKE/loads"; }
handed_over() { [ "$(cat "$FAKE/systemctl")" = "--no-block start buntos-video-late.service" ]; }
nothing_started() { [ ! -s "$FAKE/systemctl" ]; }

check() {
	if eval "$2"; then
		echo "  통과: $1"
		pass=$((pass + 1))
	else
		echo "  실패: $1 ($2)"
		echo "    rc=$rc out=$out"
		sed 's/^/    load: /' "$FAKE/loads"
		fail=$((fail + 1))
	fi
}

echo "디코더 노드가 꺼진 커널"
setup "0 on"
printf 'disabled\0' >"$FAKE/sys/firmware/devicetree/base/soc/video-codec@16000000/status"
run
check "아무것도 올리지 않고 끝난다" '[ $rc = 0 ] && [ -z "$(loaded)" ] && nothing_started'

echo "내장 화면 커넥터가 없는 커널(화면 노드가 꺼짐)"
setup "0 none"
run
check "기다리지 않고 차례대로 다 올린다" '[ $rc = 0 ] && [ "$(loaded)" = "$ALL" ] && [ "$(first_load_at)" = 0 ] && nothing_started'

echo "덮개를 연 채 켰다: 5초에 화면이 켜진다"
setup "0 off" "50 on"
run
check "다 올린다" '[ $rc = 0 ] && [ "$(loaded)" = "$ALL" ] && nothing_started'
check "화면이 3초 줄곧 켜진 뒤에 올리기 시작한다" 'safe && [ "$(first_load_at)" = 80 ]'

echo "덮개를 닫은 채 켰다: 5초에 화면이 0.5초 깜빡이고 꺼진다"
setup "0 off" "50 on" "55 off"
run
check "아무것도 올리지 않는다" '[ $rc = 0 ] && [ -z "$(loaded)" ]'
check "60초를 기다린 뒤 buntos-video-late에 넘긴다" 'handed_over && [ "$(cat "$FAKE/clock")" = 600 ]'

echo "덮개를 닫은 채 켜고 20초에 덮개를 열었다"
setup "0 off" "50 on" "55 off" "200 on"
run
check "화면이 3초 줄곧 켜진 뒤 다 올린다" '[ $rc = 0 ] && [ "$(loaded)" = "$ALL" ] && safe && [ "$(first_load_at)" = 230 ] && nothing_started'

echo "경계: 화면이 2.9초 켜졌다 꺼진다"
setup "0 off" "50 on" "79 off"
run
check "올리지 않고 넘긴다" '[ $rc = 0 ] && [ -z "$(loaded)" ] && handed_over'

echo "경계: 화면이 3초 켜졌다가 첫 모듈을 올리는 사이에 꺼진다"
setup "0 off" "50 on" "81 off"
run
check "첫 모듈만 켜진 화면에서 올리고 나머지는 넘긴다" '[ $rc = 0 ] && [ "$(loaded)" = mtk-smi ] && safe && handed_over'

echo "올리는 도중에 덮개를 닫았다가 10초에 연다"
# 0~3초 켜짐 → 3초에 smi, 3.3초에 iommu, 3.6초에 dvfsrc → 3.8초에 꺼짐 → 10초에 다시 켜짐
setup "0 on" "38 off" "100 on"
run
check "다 올린다" '[ $rc = 0 ] && [ "$(loaded)" = "$ALL" ] && nothing_started'
check "꺼진 동안 올린 것이 없고 다시 3초 켜진 뒤 코프로세서를 올린다" 'safe && [ "$(awk '\''$2 == "mt6897-vcp" { print $1 }'\'' "$FAKE/loads")" = 130 ]'

echo "클램쉘로 켰다: 바깥 화면만 켜져 있다"
setup "0 off"
run
check "바깥 화면만으로는 올리지 않고 넘긴다" '[ $rc = 0 ] && [ -z "$(loaded)" ] && handed_over'

echo "buntos-video-late를 띄우지 못했다"
setup "0 off"
touch "$FAKE/systemctl-fails"
run
check "실패로 끝나 서비스가 실패로 보인다" '[ $rc = 1 ] && [ -z "$(loaded)" ] && [[ $out == *"failed to start buntos-video-late.service"* ]]'

echo "--late: 덮개를 5분 닫아 두었다가 연다"
setup "0 off" "3005 on"
run --late
check "60초에 그만두지 않고 화면이 켜진 뒤 다 올린다" '[ $rc = 0 ] && [ "$(loaded)" = "$ALL" ] && safe && nothing_started'
check "1초마다 본다(켜진 것을 301초에 보고 304초에 올린다)" '[ "$(first_load_at)" = 3040 ]'

echo "--late: 이미 화면이 켜져 있다(부팅이 늦어 60초를 넘겼다)"
setup "0 on"
run --late
check "3초 뒤 다 올린다" '[ $rc = 0 ] && [ "$(loaded)" = "$ALL" ] && safe && [ "$(first_load_at)" = 30 ]'

echo "전압 요청 블록 드라이버가 실패한다"
setup "0 on"
echo mtk-dvfsrc >"$FAKE/fails"
run
check "코프로세서와 디코더를 올리지 않고 실패로 끝난다" '[ $rc = 1 ] && [ "$(loaded)" = "mtk-smi mtk_iommu mtk-dvfsrc" ]'

echo "디코더 장치가 나오지 않는다"
setup "0 on"
touch "$FAKE/no-vdec"
run
check "다 올린 뒤 실패로 끝난다" '[ $rc = 1 ] && [ "$(loaded)" = "$ALL" ] && [[ $out == *"no mt6897-vdec video device"* ]]'

echo "카메라 모듈이 실패한다(카메라 노드가 꺼진 커널)"
setup "0 on"
printf 'mt6897-seninf\nmt6897-camsv\n' >"$FAKE/fails"
run
check "디코더가 있으면 성공으로 끝난다" '[ $rc = 0 ] && [ "$(loaded)" = "$ALL" ]'

echo "모르는 인자"
setup "0 on"
run --wait
check "아무것도 하지 않고 2로 끝난다" '[ $rc = 2 ] && [ -z "$(loaded)" ]'

echo "통과 $pass, 실패 $fail"
[ "$fail" = 0 ]

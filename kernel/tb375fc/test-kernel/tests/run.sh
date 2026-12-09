#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 시험 커널 도구의 단위 시험. 기기도 커널 빌드도 없이 돈다. 빌드 VM에서는 작업 트리를 그대로 쓴다.
# 1) 부트 프로필(profile.sh): 개발용이 옛 내장 명령줄과 같은지, 출시용이 개발용에서 개발용 낱말만 뺀 것인지,
#    잘못된 프로필(개발용 낱말, 빠진 root=, 따옴표, 너무 긴 줄, 모르는 이름)을 막는지, fdtput으로 넣고 읽으면 같은지
# 2) builtin-dtb.py: 커널 작업 트리의 setup.c 사본에 적용되는지 보고, 넣은 C 코드만 떠서 커널 함수 흉내(kshim.h)와
#    작업 트리의 libfdt로 컴파일해 lk-fdt-test.c의 경계 조건을 돌린다
# 사용법: tests/run.sh [커널 작업 트리]   (기본 ${BUNTOS_BUILD_DIR:-~/buntos-build}/tb375fc/linux-7.2.12-tb375fc)
#         작업 트리에는 arch/arm64/kernel/{setup.c,Makefile}과 scripts/dtc/libfdt만 있으면 된다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
tk=$(cd "$here/.." && pwd)
T=${1:-${BUNTOS_BUILD_DIR:-$HOME/buntos-build}/tb375fc/linux-7.2.12-tb375fc}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "  통과: $*"; }
bad() { echo "  실패: $*"; fails=$((fails + 1)); }

echo "1. 부트 프로필"
# 2026-12-09까지 시험 dts에 박혀 있던 명령줄. 개발용 프로필은 이것과 바이트까지 같아야 한다(기기 동작이 바뀌지 않게)
old='console=tty0 ignore_loglevel log_buf_len=1M root=PARTLABEL=buntos rootflags=subvol=buntos-full rootfstype=btrfs rw systemd.firstboot=no drm_client_lib.active= buntos.usbdebug=1 buntos.wait=10 buntos.telnet=1 buntos.autoreboot=30 modprobe.blacklist=mt7921soc,mtk_connsys,btmtkbeif,panthor,mt6375,mt6375_charger,tcpci_mt6375,mediatek_drm,mtk_mmsys,phy_mtk_mipi_dsi_drv,panel_novatek_nt36532,snd_soc_mt6897_afe,mt6897_mt6368,snd_soc_mt6368,snd_soc_aw88395,mtk_smi,mtk_iommu,mtk_dvfsrc,mt6897_vcp,mt6897_vdec,mt6897_seninf,mt6897_camsv buntos.dump=1 panic=30 clk_ignore_unused pd_ignore_unused regulator_ignore_unused arm64.nomte'
dev=$("$tk/profile.sh" dev)
rel=$("$tk/profile.sh" release)
[[ $dev == "$old" ]] && ok "개발용 = 옛 내장 명령줄" || bad "개발용이 옛 명령줄과 다르다"
# 출시용 = 개발용 - 개발용 낱말 (낱말 차례까지)
want=$(tr ' ' '\n' <<<"$dev" | grep -Ev '^(buntos\.usbdebug|buntos\.telnet|buntos\.autoreboot|buntos\.dump|ignore_loglevel)(=|$)' | paste -sd' ')
[[ $rel == "$want" ]] && ok "출시용 = 개발용에서 개발용 낱말만 뺀 것" || bad "출시용이 개발용과 개발용 낱말 말고도 다르다: $rel"

mkdir -p "$work/p/profiles"
cp "$tk/profile.sh" "$work/p/"
expect_fail() {
	local what=$1 name=$2 body=$3
	printf '%s\n' "$body" >"$work/p/profiles/$name.cmdline"
	if "$work/p/profile.sh" "$name" >/dev/null 2>"$work/err"; then
		bad "$what: 막지 않았다"
	else
		ok "$what: $(cat "$work/err")"
	fi
}
expect_fail "출시용의 telnet" release "root=PARTLABEL=buntos buntos.telnet=1"
expect_fail "출시용의 usbdebug" release "# 설명
root=PARTLABEL=buntos
buntos.usbdebug=1"
expect_fail "출시용의 ignore_loglevel" release "ignore_loglevel root=PARTLABEL=buntos"
expect_fail "root= 없음" dev "console=tty0 rw"
expect_fail "비슷한 root=" dev "root=PARTLABEL=buntos2"
expect_fail "따옴표" dev 'root=PARTLABEL=buntos foo="a b"'
expect_fail "빈 프로필" dev "# 설명만"
expect_fail "너무 긴 줄" dev "root=PARTLABEL=buntos $(printf 'x%.0s' $(seq 1 1900))"
if "$work/p/profile.sh" ../dev >/dev/null 2>&1; then bad "모르는 이름을 받았다"; else ok "모르는 이름을 막는다"; fi
printf 'console=tty0\n\n  root=PARTLABEL=buntos\t rw  \n' >"$work/p/profiles/dev.cmdline"
[[ $("$work/p/profile.sh" dev) == "console=tty0 root=PARTLABEL=buntos rw" ]] && ok "빈 줄·탭·끝 공백을 정리한다" || bad "공백 정리"

if command -v dtc >/dev/null && command -v fdtput >/dev/null; then
	printf '/dts-v1/;\n/ { chosen { stdout-path = "serial0"; }; };\n' | dtc -q -I dts -O dtb -o "$work/t.dtb" -
	for p in dev release; do
		c=$("$tk/profile.sh" "$p")
		fdtput -t s "$work/t.dtb" /chosen bootargs "$c"
		[[ $(fdtget -t s "$work/t.dtb" /chosen bootargs) == "$c" ]] && ok "$p: fdtput으로 넣고 읽으면 같다" || bad "$p: fdtput 왕복"
	done
else
	echo "  건너뜀: dtc·fdtput이 없다 (device-tree-compiler)"
fi

echo "2. builtin-dtb.py"
if [[ ! -f $T/arch/arm64/kernel/setup.c || ! -d $T/scripts/dtc/libfdt ]]; then
	bad "커널 작업 트리가 없다: $T"
else
	k=$work/k
	mkdir -p "$k/arch/arm64/kernel"
	cp "$T/arch/arm64/kernel/setup.c" "$T/arch/arm64/kernel/Makefile" "$k/arch/arm64/kernel/"
	# 작업 트리가 이미 고쳐져 있으면(build-test.sh 도중) 원본이 아니라서 멈춘다
	if grep -q tb375fc "$k/arch/arm64/kernel/setup.c"; then
		bad "작업 트리의 setup.c가 이미 고쳐져 있다. build.sh prepare로 되돌린 뒤 돌린다"
	else
		printf 'x' >"$work/dummy.dtb"
		python3 -I "$tk/builtin-dtb.py" "$k" "$work/dummy.dtb" >/dev/null && ok "원본 setup.c에 적용된다" || bad "적용되지 않는다"
		grep -q 'obj-y += tb375fc-dtb.o' "$k/arch/arm64/kernel/Makefile" && ok "Makefile에 내장 트리 목적 파일을 더했다" || bad "Makefile"
		# 두 번 돌리면 앵커가 없어 멈춰야 한다(두 번 고치지 않는다)
		if python3 -I "$tk/builtin-dtb.py" "$k" "$work/dummy.dtb" >/dev/null 2>&1; then bad "두 번 적용했다"; else ok "두 번 적용하지 않는다"; fi
		# 넣은 코드: 내장 트리 선언부터 setup_machine_fdt 앞까지
		awk '/^extern const char __tb375fc_dtb\[\];/ {on = 1} /^static void __init setup_machine_fdt\(/ {on = 0} on' \
			"$k/arch/arm64/kernel/setup.c" >"$work/extracted.c"
		grep -q 'late_initcall(tb375fc_lk_fdt_init);' "$work/extracted.c" && ok "넣은 코드를 떴다 ($(wc -l <"$work/extracted.c")줄)" || bad "넣은 코드를 뜨지 못했다"
		lf=$T/scripts/dtc/libfdt
		if cc -std=gnu11 -Wall -Wextra -Werror -Wno-unused-function -Wno-unused-parameter -Wno-sign-compare \
			-fsanitize=address,undefined -fno-sanitize-recover=all -g -I "$work" -I "$here" -I "$lf" \
			"$here/lk-fdt-test.c" "$lf"/fdt.c "$lf"/fdt_ro.c "$lf"/fdt_sw.c "$lf"/fdt_rw.c "$lf"/fdt_wip.c "$lf"/fdt_strerror.c \
			-o "$work/lk-fdt-test" 2>"$work/cc.log"; then
			ok "넣은 코드가 흉내 함수와 함께 컴파일된다 (-Wall -Wextra -Werror, ASan·UBSan)"
			if "$work/lk-fdt-test"; then ok "lk-fdt-test"; else bad "lk-fdt-test"; fi
		else
			bad "컴파일 실패"
			sed 's/^/    /' "$work/cc.log" | head -40
		fi
	fi
fi

if ((fails)); then
	echo "실패 $fails개"
	exit 1
fi
echo "모두 통과"

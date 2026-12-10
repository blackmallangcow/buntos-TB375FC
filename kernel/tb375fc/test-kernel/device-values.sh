# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# shellcheck shell=bash
#
# 바뀐 곳(2026-12-11, 설치기·복구 설계안 3.1절): 시험 커널의 내장 트리에는 어느 기기의 값도 없어야 한다. 커널이 부팅 때
# LK 트리에서 옮겨 받는다(builtin-dtb.py의 tb375fc_merge_lk). build-test.sh가 이것으로 만든 트리를 보고, tests/run.sh가 시험한다.
# fdt_device_values <dtb>: 남은 기기 값을 한 줄에 하나씩 낸다. 없으면 아무것도 내지 않는다.
# 보는 것(2026-12-10까지 gen_dts.py가 시험 dts에 적던 것): 퓨즈 사본(/chosen atag,devinfo), LK 예약 영역
# (/reserved-memory/mblock-*), 0이 아닌 connsys emi-addr, wifi memory-region, GPUEB 메모리. 노드 경로는 mt6897.dtsi의 것이다.
# connsys 노드가 없거나 emi-addr을 읽지 못하면 남은 것으로 낸다(모르면 멈추는 쪽).
fdt_device_values() {
	local dtb=$1
	local consys=/soc/consys@18001000 wifi=/soc/wifi@18000000 gpueb=/soc/gpueb@13c2fd1c
	fdtget -p "$dtb" /chosen 2>/dev/null | grep -x 'atag,devinfo' || true
	fdtget -l "$dtb" /reserved-memory 2>/dev/null | grep '^mblock-' || true
	[[ $(fdtget -t x "$dtb" "$consys" emi-addr 2>/dev/null) =~ ^0( 0)?$ ]] || echo "$consys emi-addr"
	fdtget -p "$dtb" "$wifi" 2>/dev/null | grep -x 'memory-region' | sed "s|^|$wifi |" || true
	fdtget -p "$dtb" "$gpueb" 2>/dev/null | grep -Ex 'gpueb_mem_(addr|size)' | sed "s|^|$gpueb |" || true
}

# fdt_merge_targets <dtb>: 합치기가 값을 넣을 노드 가운데 없는 것을 한 줄에 하나씩 낸다. 없는 노드가 있으면 커널이
# 합치지 못하고, 내장 트리에는 기기 값이 없으므로 그 커널은 기기에서 켜지지 않고 다시 켜진다(tb375fc_merged_fdt).
fdt_merge_targets() {
	local dtb=$1 want
	[[ $(fdtget -t s "$dtb" /memory@40000000 device_type 2>/dev/null) == memory ]] || echo "/memory@40000000 device_type"
	[[ $(fdtget "$dtb" /reserved-memory '#address-cells' 2>/dev/null) == 2 &&
		$(fdtget "$dtb" /reserved-memory '#size-cells' 2>/dev/null) == 2 ]] || echo "/reserved-memory #address-cells, #size-cells"
	fdtget -p "$dtb" /chosen >/dev/null 2>&1 || echo /chosen
	for want in /soc/consys@18001000:mediatek,mt6897-consys /soc/wifi@18000000:mediatek,mt6897-wifi \
		/soc/gpueb@13c2fd1c:mediatek,mt6897-gpufreq; do
		fdtget -t s "$dtb" "${want%%:*}" compatible 2>/dev/null | tr ' ' '\n' | grep -qx "${want#*:}" || echo "${want%%:*} compatible ${want#*:}"
	done
}

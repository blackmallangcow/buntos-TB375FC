#!/bin/sh
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 대기전력 조사(이슈 #56) 1단계: 잠들기 전 상태를 읽기만 한다. 아무 설정도 바꾸지 않는다
# (debugfs가 안 붙어 있으면 붙이는 것만 한다).
# 쓰기: standby-snapshot.sh [출력 폴더]   기본 /root/standby-snap-<시각>
set -u
out=${1:-/root/standby-snap-$(date +%Y%m%d-%H%M%S)}
mkdir -p "$out"
D=/sys/kernel/debug
grep -q " $D debugfs" /proc/mounts || mount -t debugfs none "$D" 2>/dev/null

run() { name=$1; shift; "$@" > "$out/$name" 2>&1; }

run uname.txt uname -a
run cmdline.txt cat /proc/cmdline
run sleep.txt sh -c 'for f in /sys/power/state /sys/power/mem_sleep /sys/power/pm_async /sys/power/wakeup_count; do printf "%s: " $f; cat $f 2>&1; done; ls /sys/power/suspend_stats 2>&1; for f in /sys/power/suspend_stats/*; do printf "%s: " $f; cat $f 2>&1; done'
run lsmod.txt lsmod
run power-supply.txt sh -c 'for d in /sys/class/power_supply/*; do echo "== $d"; cat $d/uevent; done'
run backlight.txt sh -c 'for d in /sys/class/backlight/*; do echo "$d brightness=$(cat $d/brightness) bl_power=$(cat $d/bl_power 2>/dev/null)"; done'
run clk_summary.txt cat $D/clk/clk_summary
run regulator_summary.txt cat $D/regulator/regulator_summary
run genpd_summary.txt cat $D/pm_genpd/pm_genpd_summary
run wakeup_sources.txt cat $D/wakeup_sources
run interrupts.txt cat /proc/interrupts
# 런타임 PM이 active인 장치
run runtime_active.txt sh -c 'find /sys/devices -path "*/power/runtime_status" 2>/dev/null | while read f; do s=$(cat $f 2>/dev/null); [ "$s" = active ] && echo "${f%/power/runtime_status}"; done'
run runtime_all.txt sh -c 'find /sys/devices -path "*/power/runtime_status" 2>/dev/null | while read f; do echo "$(cat $f 2>/dev/null) ${f%/power/runtime_status}"; done'
# 잠자기 깨우기를 켠 장치
run wakeup_enabled.txt sh -c 'find /sys/devices -path "*/power/wakeup" 2>/dev/null | while read f; do s=$(cat $f 2>/dev/null); [ "$s" = enabled ] && echo "${f%/power/wakeup}"; done'
# CPU 유휴 상태와 s2idle 동안의 쓰임
run cpuidle.txt sh -c 'for c in /sys/devices/system/cpu/cpu[0-9]*; do for s in $c/cpuidle/state*; do [ -d $s ] || continue; echo "$(basename $c) $(basename $s) name=$(cat $s/name) disable=$(cat $s/disable) usage=$(cat $s/usage) time=$(cat $s/time) s2idle_usage=$(cat $s/s2idle/usage 2>/dev/null) s2idle_time=$(cat $s/s2idle/time 2>/dev/null)"; done; done'
run radios.txt sh -c 'rfkill list 2>&1; echo; nmcli radio all 2>&1; nmcli -t device 2>&1; echo; for u in buntos-wifi buntos-bluetooth bluetooth buntos-charge buntos-sleep-keys; do echo "$u: $(systemctl is-active $u.service 2>&1)"; done'
run kernel-sleep-log.txt sh -c 'journalctl -k -b --no-pager 2>/dev/null | grep -iE "PM: |suspend|resume|wakeup|s2idle|spm|freez" | tail -300'
run charge-sleep-log.txt sh -c 'tail -80 /var/log/buntos-charge/sleep.log 2>&1'

# 요약: 켜진 PLL·클럭 수, 켜진 레일, 켜진 전원 도메인
{
  echo "## clk: enable_count>0 이거나 hardware enable=Y 인 것 가운데 이름에 pll이 든 것"
  # 소비자가 둘 이상인 클럭 밑의 이어짐 줄(필드 둘)은 셋째 필드가 숫자가 아니라 빠진다
  awk 'NR>3 && $3 ~ /^[0-9]+$/ && ($2+0>0 || $9=="Y") && tolower($1) ~ /pll/ {print}' "$out/clk_summary.txt"
  echo
  echo "## clk: enable_count>0 개수 / hardware enable=Y 개수"
  awk 'NR>3 && $3 ~ /^[0-9]+$/ && $2+0>0 {a++} NR>3 && $3 ~ /^[0-9]+$/ && $9=="Y" {b++} END {print a+0, b+0}' "$out/clk_summary.txt"
  echo
  echo "## regulator: use가 1 이상인 레일(소비자 줄은 빼고). use 0이어도 regulator_ignore_unused로 켜져 있을 수 있다"
  awk 'NR<=2 || ($2 ~ /^[0-9]+$/ && $3 ~ /^[0-9]+$/ && $4 ~ /^[0-9]+$/ && $2+0>0) {print}' "$out/regulator_summary.txt"
  echo
  echo "## genpd: on 인 도메인"
  awk '$2=="on" {print}' "$out/genpd_summary.txt"
} > "$out/SUMMARY.txt" 2>&1
echo "$out"

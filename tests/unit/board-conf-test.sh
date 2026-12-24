#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 보드 설명(bsp/<보드>/board/<보드 이름>.conf, 꼴은 bsp/README.md)의 시험. 기기도 루트 권한도 없이 돈다.
# 모든 보드의 파일에서 모르는 이름, 틀린 꼴, 서로 맞지 않는 값을 찾는다. 같은 사실이 적힌 다른 파일과도 맞댄다:
# - root-partition과 부트 프로필(kernel/<보드 이름>/test-kernel/profiles/)의 root=PARTLABEL=
# - firmware-sources와 firmware/manifest.tsv의 경로 앞마디
# 검사 자체는 일부러 틀리게 쓴 파일로 본다.
# 사용법: tests/unit/board-conf-test.sh
set -euo pipefail
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
w=$(mktemp -d)
trap 'rm -rf "$w"' EXIT
pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }

# 파일 하나($1)의 잘못을 한 줄에 하나씩 낸다. 없으면 아무것도 내지 않는다
problems() {
	local file=$1 board line name value item base slot kernel_slot n=0
	local part='[A-Za-z][A-Za-z0-9_]*' num='[1-9][0-9]*'
	local -A v=()
	board=$(basename "$file" .conf)
	[[ $board =~ ^[a-z][a-z0-9]*$ ]] || echo "파일 이름($board)이 커널 판에 적을 수 있는 보드 이름이 아니다"
	while IFS= read -r line || [[ -n $line ]]; do
		n=$((n + 1))
		[[ -z $line || $line == \#* ]] && continue
		if [[ ! $line =~ ^([a-z-]+)=([^[:space:]].*)?$ ]]; then
			echo "$n째 줄이 이름=값이 아니다: $line"
			continue
		fi
		name=${BASH_REMATCH[1]} value=${BASH_REMATCH[2]}
		[[ -z ${v[$name]+x} ]] || echo "$name이 두 번 있다"
		[[ -n $value && $value != *[[:space:]] ]] || echo "$name의 값이 비었거나 빈칸으로 끝난다"
		v[$name]=$value
		case $name in
		recovery-key) [[ $value =~ ^volume-(up|down)$ ]] ;;
		kernel-partition | android-partition | root-partition | root-from) [[ $value =~ ^$part$ ]] ;;
		kernel-header) [[ $value =~ ^[0-4]$ ]] ;;
		flash-partitions) [[ $value =~ ^$part:$num(\ $part:$num)*$ ]] ;;
		root-gib) [[ $value =~ ^$num$ ]] ;;
		erase-partitions) [[ $value =~ ^$part(\ $part)*$ ]] ;;
		firmware-sources) [[ $value =~ ^[a-z]+:$part:(erofs|ext4|vfat)(\ [a-z]+:$part:(erofs|ext4|vfat))*$ ]] ;;
		*) echo "모르는 이름이다: $name" ;;
		esac || echo "$name의 값이 틀린 꼴이다: $value"
	done <"$file"

	local kernel=${v[kernel-partition]:-} android=${v[android-partition]:-}
	if [[ -n $kernel ]]; then
		[[ -n ${v[kernel-header]:-} ]] || echo "kernel-partition이 있으면 kernel-header도 있어야 한다"
	elif [[ -n ${v[kernel-header]:-}$android${v[flash-partitions]:-} ]]; then
		echo "kernel-header, android-partition, flash-partitions는 kernel-partition과 함께 적는다"
	fi
	kernel_slot=
	[[ $kernel != *_[ab] ]] || kernel_slot=${kernel##*_}
	# 안드로이드를 남기는 보드는 두 시스템의 슬롯이 다르다
	if [[ -n $android && (-z $kernel_slot || $android != *_[ab] || ${android##*_} == "$kernel_slot") ]]; then
		echo "android-partition($android)과 kernel-partition($kernel)은 슬롯이 달라야 한다"
	fi
	if [[ -n ${v[flash-partitions]:-} ]]; then
		[[ " ${v[flash-partitions]}" == *" $kernel:"* ]] || echo "flash-partitions에 kernel-partition($kernel)이 없다"
		for item in ${v[flash-partitions]}; do
			base=${item%%:*} slot=
			[[ $base != *_[ab] ]] || { slot=${base##*_}; base=${base%_*}; }
			# buntos-flash의 FLASHABLE과 같다
			[[ $base =~ ^(boot|vendor_boot|dtbo|recovery)$ && $slot == "$kernel_slot" ]] ||
				echo "flash-partitions에 적을 수 없는 파티션이다: ${item%%:*}"
		done
	fi
	if [[ -n ${v[root-from]:-}${v[root-gib]:-} ]]; then
		[[ -n ${v[root-partition]:-} && -n ${v[root-from]:-} && -n ${v[root-gib]:-} ]] ||
			echo "root-from과 root-gib는 root-partition과 함께 셋을 모두 적는다"
		[[ ${v[root-from]:-} != "${v[root-partition]:-}" ]] || echo "root-from과 root-partition이 같다"
	fi
	if [[ -n ${v[erase-partitions]:-} ]]; then
		[[ -n ${v[root-from]:-} && " ${v[erase-partitions]} " == *" ${v[root-from]} "* ]] ||
			echo "erase-partitions에는 줄이는 파티션(root-from)이 있어야 한다"
		for item in ${v[erase-partitions]}; do
			# 안드로이드를 새로 만들 수 있는 것만 지운다. 보정값이나 부트로더는 되살릴 길이 없다
			[[ $item =~ ^(userdata|metadata|cache)$ ]] || echo "erase-partitions에 적을 수 없는 파티션이다: $item"
		done
	fi
}

value_of() { sed -n "s/^$2=//p" "$1"; }

echo "저장소의 보드 설명"
shopt -s nullglob
files=("$repo"/bsp/*/board/*.conf)
((${#files[@]} > 0)) || bad "보드 설명이 하나도 없다"
for f in "${files[@]}"; do
	board=$(basename "$f" .conf) dir=$(dirname "$(dirname "$f")")
	found=$(problems "$f")
	if [[ -z $found ]]; then ok "$board: 꼴과 값이 맞다"; else bad "$board: $found"; fi

	root=$(value_of "$f" root-partition)
	for p in "$repo/kernel/$board/test-kernel/profiles/"*.cmdline; do
		if grep -v '^#' "$p" | tr ' ' '\n' | grep -qx "root=PARTLABEL=$root"; then
			ok "$board: root-partition이 $(basename "$p")의 root=과 같다"
		else
			bad "$board: root-partition($root)이 $(basename "$p")의 root=과 다르다"
		fi
	done

	manifest=$dir/firmware/manifest.tsv
	[[ -f $manifest ]] || continue
	want=$(awk -F '\t' '$1 == "file" { sub("/.*", "", $2); print $2 }' "$manifest" | sort -u | xargs)
	have=$(value_of "$f" firmware-sources | tr ' ' '\n' | cut -d: -f1 | sort -u | xargs)
	if [[ $want == "$have" ]]; then
		ok "$board: firmware-sources가 manifest.tsv의 원천과 같다($have)"
	else
		bad "$board: firmware-sources($have)가 manifest.tsv의 원천($want)과 다르다"
	fi
done
# 보드 이름은 저장소에서 하나뿐이어야 한다(꾸러미가 한 폴더에 담는다)
dup=$(printf '%s\n' "${files[@]##*/}" | sort | uniq -d)
if [[ -z $dup ]]; then ok "보드 이름이 겹치지 않는다"; else bad "보드 이름이 겹친다: $dup"; fi

echo "검사"
# expect <설명> <기대하는 글귀, 비면 잘못이 없어야 한다> <줄...>
expect() {
	local what=$1 want=$2 found
	shift 2
	printf '%s\n' "$@" >"$w/demo.conf"
	found=$(problems "$w/demo.conf")
	if [[ (-z $want && -z $found) || (-n $want && $found == *"$want"*) ]]; then ok "$what"; else bad "$what: ${found:-잘못을 찾지 못했다}"; fi
}
expect "커널을 루트 안에 두고 복구 메뉴가 없는 보드" "" "# 설명만"
expect "안드로이드를 남기지 않고 userdata를 통째로 쓰는 보드" "" kernel-partition=recovery_a kernel-header=2 \
	root-partition=userdata "firmware-sources=vendor:vendor_a:ext4 persist:persist:ext4 modem:modem_b:vfat"
k=(kernel-partition=boot_b kernel-header=4)
expect "모르는 이름" "모르는 이름이다: kernel-slot" kernel-slot=b
expect "이름=값이 아닌 줄" "이름=값이 아니다" "kernel-partition = boot_b"
expect "빈 값" "비었거나" kernel-partition=
expect "빈칸으로 끝나는 값" "빈칸으로 끝난다" "kernel-partition=boot_b "
expect "두 번 적은 이름" "두 번 있다" "${k[@]}" kernel-header=4
expect "틀린 복구 키" "recovery-key의 값이 틀린 꼴" recovery-key=power
expect "파티션 이름에 경로" "kernel-partition의 값이 틀린 꼴" kernel-partition=/dev/sdc1 kernel-header=4
expect "머리 판이 없다" "kernel-header도 있어야" kernel-partition=boot_b
expect "kernel-partition 없이 적은 값" "kernel-partition과 함께" android-partition=boot_a
expect "안드로이드가 buntOS와 같은 슬롯" "슬롯이 달라야" "${k[@]}" android-partition=boot_b
expect "크기가 없는 flash-partitions" "flash-partitions의 값이 틀린 꼴" "${k[@]}" flash-partitions=boot_b
expect "커널 자리가 없는 flash-partitions" "kernel-partition(boot_b)이 없다" "${k[@]}" flash-partitions=dtbo_b:8
expect "안드로이드 슬롯에 쓰기" "적을 수 없는 파티션이다: boot_a" "${k[@]}" "flash-partitions=boot_b:64 boot_a:64"
expect "부트로더에 쓰기" "적을 수 없는 파티션이다: lk_b" "${k[@]}" "flash-partitions=boot_b:64 lk_b:16"
expect "크기가 없는 root-from" "셋을 모두" root-partition=buntos root-from=userdata
expect "자기에게서 떼어 내기" "root-from과 root-partition이 같다" root-partition=userdata root-from=userdata root-gib=80
split=(root-partition=buntos root-from=userdata root-gib=80)
expect "줄이는 파티션을 지우지 않는다" "root-from)이 있어야" "${split[@]}" erase-partitions=metadata
expect "줄이지 않으면서 지운다" "root-from)이 있어야" root-partition=userdata erase-partitions=userdata
expect "보정값을 지운다" "적을 수 없는 파티션이다: nvdata" "${split[@]}" "erase-partitions=userdata nvdata"
expect "모르는 파일 시스템" "firmware-sources의 값이 틀린 꼴" firmware-sources=vendor:vendor_a:f2fs

echo "통과 $pass, 실패 $fail"
((fail == 0))

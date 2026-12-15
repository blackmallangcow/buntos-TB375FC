# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# shellcheck shell=sh disable=SC2034 # bc_* 값은 부르는 쪽(init, boot-ok)이 읽는다
#
# boot.conf 읽기·고르기·쓰기 (설치기·복구 설계안 4.2절, 2026-12-09). initramfs의 /init(busybox sh)과 루트의
# boot-ok(sh)가 함께 source한다. POSIX sh와 local만 쓴다.
#
# boot.conf는 buntos btrfs의 맨 위(subvolid=5)에 있는 몇 줄이다. 없으면 아무것도 하지 않고 명령줄의 rootflags를 따른다
# (지금 기기처럼 서브볼륨 buntos-full 하나로 켜는 경우).
#   default=roots/2026.12.08   보통 켜는 루트(맨 위에서 본 서브볼륨 경로)
#   try=roots/2027.01          시험 중인 루트. 있으면 tries만큼 먼저 켜 본다
#   tries=2                    try를 켜 볼 남은 횟수
#   pending=1                  default로 켰는데 아직 잘 켜졌다는 표시(boot-ok)를 받지 못한 횟수
#   trial=1                    try가 잘 켜져도 default로 올리지 않고 try만 지운다(한 번 켜 보기, buntos-factory try).
#                              try와 함께만 쓴다
# 켜기마다 initramfs가 횟수를 먼저 줄이거나 늘려 적고 넘어간다. 잘 켜지면 루트의 boot-ok가 try를 default로 올리고
# pending을 0으로 되돌린다(systemd의 자동 부팅 평가와 같은 뜻). 그래서 패닉, 멈춤, 강제로 끈 부팅은 모두 실패로 남는다.
# - try의 횟수를 다 쓰면 try를 지우고 default로 켠다
# - default도 BOOTCONF_LIMIT번 이어서 잘 켜지지 않으면 복구 화면으로 간다
# - 꺼진 채 충전(LK 부팅 모드 8·9)은 default로 켜되 횟수를 세지 않는다. 충전 화면만 띄우고 로그인 화면을 띄우지 않는다
# 모르는 줄(key=value)은 그대로 남겨 쓴다. 뒤에 나올 도구가 더한 값을 지우지 않으려는 것이다.
# 바뀐 곳(2026-12-12, 설계안 4.1b절): trial을 더했다. 그것을 모르는 옛 boot-ok는 모르는 줄로 남기고 try를 default로 올리므로,
# 한 번 켜 볼 루트에는 이 판의 boot-ok가 있어야 한다(buntos-factory try가 본다).

BOOTCONF_LIMIT=3

# 서브볼륨 경로가 쓸 만한가. 맨 위에서 본 상대 경로만 받는다(빈 값, 절대 경로, ., .., 빈 칸, 이상한 글자를 막는다)
bootconf_name_ok() {
	case $1 in
	'' | /* | */ | *//* | . | .. | ./* | ../* | */. | */.. | */./* | */../*) return 1 ;;
	*[!A-Za-z0-9._@+/-]*) return 1 ;;
	esac
	[ "${#1}" -le 200 ]
}

# 횟수: 0~999
bootconf_num_ok() {
	case $1 in
	'' | *[!0-9]*) return 1 ;;
	esac
	[ "${#1}" -le 3 ]
}

# 맨 위($1) 아래의 경로($2)가 btrfs 서브볼륨인가. 서브볼륨의 맨 위 inode는 늘 256이다.
# 시험(bootconf-test.sh)은 이 함수를 다시 정의해 보통 디렉터리로 돈다
bootconf_is_subvol() {
	[ -d "$1/$2" ] && [ "$(stat -c %i "$1/$2" 2>/dev/null)" = 256 ]
}

# 파일($1)을 읽어 bc_default, bc_try, bc_tries, bc_trial, bc_pending, bc_extra(모르는 줄)에 담는다. 파일이 없으면 1
bootconf_read() {
	local line key
	bc_default='' bc_try='' bc_tries='' bc_trial='' bc_pending='' bc_extra=''
	[ -f "$1" ] || return 1
	while IFS= read -r line || [ -n "$line" ]; do
		case $line in
		'' | '#'*) continue ;;
		*=*) ;;
		*) continue ;;
		esac
		key=${line%%=*}
		case $key in
		default) bc_default=${line#*=} ;;
		try) bc_try=${line#*=} ;;
		tries) bc_tries=${line#*=} ;;
		trial) bc_trial=${line#*=} ;;
		pending) bc_pending=${line#*=} ;;
		*) bc_extra="$bc_extra$line
" ;;
		esac
	done <"$1"
	return 0
}

# bc_* 값을 파일($1)에 쓴다. 새 파일에 쓰고 디스크에 내린 뒤 이름을 바꾼다(전원이 나가도 옛것이나 새것 하나가 온전하다).
# 쓸 값이 올바르지 않으면 쓰지 않는다. trial은 try가 있고 값이 1일 때만 쓴다(try를 지운 쪽이 trial을 따로 지우지 않아도 된다)
bootconf_write() {
	local f="$1"
	bootconf_name_ok "$bc_default" || return 1
	[ -z "$bc_try" ] || bootconf_name_ok "$bc_try" || return 1
	[ -z "$bc_try" ] || bootconf_num_ok "$bc_tries" || return 1
	bootconf_num_ok "$bc_pending" || return 1
	{
		echo "# buntOS 시동 설정. 켜기마다 initramfs가 횟수를 고친다(/usr/lib/buntos/bootconf.sh)"
		echo "default=$bc_default"
		if [ -n "$bc_try" ]; then
			echo "try=$bc_try"
			echo "tries=$bc_tries"
			[ "${bc_trial:-}" != 1 ] || echo "trial=1"
		fi
		echo "pending=$bc_pending"
		printf '%s' "$bc_extra"
	} >"$f.new" || {
		rm -f "$f.new"
		return 1
	}
	sync
	mv -f "$f.new" "$f" || return 1
	sync
}

# 켤 루트를 고른다. $1 맨 위 디렉터리, $2 LK 부팅 모드. bc_*를 읽은 뒤에 부르고, 고친 값은 bc_*에 남긴다.
# 결과: bc_choice(켤 서브볼륨), bc_kind, bc_changed(1이면 boot.conf를 다시 써야 한다), bc_note(기록할 한 줄들)
#   bc_kind=try       시험 중인 루트를 켠다
#   bc_kind=default   보통 루트를 켠다
#   bc_kind=charger   꺼진 채 충전. default를 켜되 세지 않는다
#   bc_kind=recovery  복구 화면으로 간다(bc_choice는 "다시 시도하기"가 켤 default)
#   bc_kind=broken    boot.conf를 믿을 수 없다. 부른 쪽이 명령줄의 rootflags로 켠다
bootconf_choose() {
	local top="$1" mode="$2"
	bc_choice='' bc_kind='' bc_changed='' bc_note=''
	if ! bootconf_name_ok "$bc_default" || ! bootconf_is_subvol "$top" "$bc_default"; then
		bc_kind=broken
		bc_note="default '${bc_default}' is not a subvolume"
		return 0
	fi
	if ! bootconf_num_ok "$bc_pending"; then
		[ -z "$bc_pending" ] || bc_note="pending '$bc_pending' is not a number, counting from 0"
		bc_pending=0
		bc_changed=1
	fi
	case $mode in
	8 | 9)
		bc_kind=charger
		bc_choice=$bc_default
		return 0
		;;
	esac
	if [ -n "$bc_try" ]; then
		if ! bootconf_num_ok "$bc_tries"; then
			bc_tries=0
		fi
		if bootconf_name_ok "$bc_try" && bootconf_is_subvol "$top" "$bc_try" && [ "$bc_tries" -gt 0 ]; then
			bc_tries=$((bc_tries - 1))
			bc_kind=try
			bc_choice=$bc_try
			bc_changed=1
			return 0
		fi
		if [ "$bc_tries" -gt 0 ]; then
			bc_note="${bc_note:+$bc_note
}try '$bc_try' is not a subvolume, back to default"
		else
			bc_note="${bc_note:+$bc_note
}try '$bc_try' did not come up in its tries, back to default"
		fi
		bc_try='' bc_tries='' bc_trial=''
		bc_changed=1
	fi
	if [ "$bc_pending" -ge "$BOOTCONF_LIMIT" ]; then
		bc_kind=recovery
		bc_choice=$bc_default
		return 0
	fi
	bc_pending=$((bc_pending + 1))
	bc_kind=default
	bc_choice=$bc_default
	bc_changed=1
}

# 잘 켜졌다고 적는다(루트의 boot-ok). $1 켠 서브볼륨, $2 켠 길(try|default). bc_*를 읽은 뒤에 부른다.
# 바꿀 것이 있으면 0, 없으면(이미 적었거나 boot.conf가 그새 바뀌었으면) 1.
# trial=1인 try는 default로 올리지 않고 지우기만 한다. default의 pending도 그대로 둔다(그 루트로 켠 것이 아니다)
bootconf_bless() {
	case $2 in
	try)
		[ -n "$bc_try" ] && [ "$bc_try" = "$1" ] || return 1
		if [ "${bc_trial:-}" != 1 ]; then
			bc_default=$1
			bc_pending=0
		fi
		bc_try='' bc_tries='' bc_trial=''
		;;
	default)
		[ "$bc_default" = "$1" ] || return 1
		[ "$bc_pending" != 0 ] || return 1
		bc_pending=0
		;;
	*) return 1 ;;
	esac
}

# 다음 켜기 한 번만 $1을 켜 보고, 잘 켜져도 default로 올리지 않게 한다(buntos-factory try). bc_*를 읽은 뒤에 부르고
# bootconf_write로 쓴다. 이 함수가 있는지로 부르는 쪽이 trial을 아는 판인지 본다
bootconf_set_trial() {
	bc_try=$1 bc_tries=1 bc_trial=1
}

# rootflags($1)에서 subvol=·subvolid=를 빼고 subvol=$2를 더한다
bootconf_flags() {
	local out='' f rest="$1"
	while [ -n "$rest" ]; do
		f=${rest%%,*}
		if [ "$f" = "$rest" ]; then rest=''; else rest=${rest#*,}; fi
		case $f in
		'' | subvol=* | subvolid=*) ;;
		*) out="${out:+$out,}$f" ;;
		esac
	done
	echo "${out:+$out,}subvol=$2"
}

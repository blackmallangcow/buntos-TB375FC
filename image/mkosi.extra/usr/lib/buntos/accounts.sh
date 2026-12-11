# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# shellcheck shell=sh disable=SC3043 # busybox sh와 dash, bash는 local을 안다(bootconf.sh와 같다)
#
# 되돌린 루트로 계정 파일을 옮긴다(설치기·복구 설계안 4.1a절, 2026-12-12). apt-guard rollback(bash)과 initramfs의
# recovery-action prev-system(busybox sh)이 함께 source한다. POSIX sh와 local, 그리고 busybox에도 있는 cp -p·mv·awk만 쓴다.
#
# /home이 루트 밖(서브볼륨 @home)에 있으면 루트를 옛 스냅숏으로 돌려도 사용자 파일은 남는다. 그런데 계정과 암호는 루트의
# /etc에 있어 그날로 돌아간다. 그러면 스냅숏 뒤에 바꾼 암호가 듣지 않고, 스냅숏 뒤에 만든 계정은 홈 폴더만 남는다.
# 그래서 지금 루트의 계정 파일을 되돌린 루트에 그대로 옮긴다(macOS처럼 계정이 시스템이 아니라 사용자 쪽을 따른다).
# - passwd, shadow, group, gshadow는 넷이 맞물리므로 모두 멀쩡할 때만 한꺼번에 옮긴다. subuid, subgid는 있으면 함께 본다
# - 하나라도 이상하면(필드 수, root 줄) 하나도 옮기지 않는다. 깨진 루트에서 돌아가려는 길이라 깨진 계정을 옮기면 안 된다
# - 스냅숏 뒤에 꾸러미가 지운 시스템 사용자는 되돌린 루트에서도 없다(Debian 꾸러미는 시스템 사용자를 거의 지우지 않는다)

ACCOUNTS_CORE='passwd shadow group gshadow'
ACCOUNTS_MORE='subuid subgid'

# 계정 파일 하나($1 경로, $2 이름)가 그 꼴인가. 빈 줄은 넘긴다. passwd·group은 root(0) 줄이, shadow·gshadow는 root 줄이
# 있어야 한다. subuid·subgid는 비어도 된다
accounts_file_ok() {
	local n need_root
	case $2 in
	passwd) n=7 need_root=uid ;;
	group) n=4 need_root=uid ;;
	shadow) n=9 need_root=name ;;
	gshadow) n=4 need_root=name ;;
	subuid | subgid) n=3 need_root=no ;;
	*) return 1 ;;
	esac
	[ -f "$1" ] && [ -r "$1" ] || return 1
	awk -F: -v n="$n" -v need="$need_root" '
		NF == 0 { next }
		NF != n || $1 == "" { bad = 1; exit }
		(need == "uid" && $1 == "root" && $3 == "0") || (need == "name" && $1 == "root") { root = 1 }
		END { exit (bad || (need != "no" && !root)) ? 1 : 0 }
	' "$1"
}

# 지금 루트($1)의 계정 파일을 되돌린 루트($2)로 옮긴다. 옮겼으면 0, 옮기지 않았으면 1이고 까닭을 표준 에러에 낸다.
# 모두 임시 이름으로 먼저 복사한 뒤 이름을 바꾸므로, 복사가 실패하면 되돌린 루트의 계정은 그날 것 그대로다
accounts_carry() {
	local from="$1/etc" to="$2/etc" f list='' tmp
	[ -d "$from" ] && [ -d "$to" ] || {
		echo "accounts: no /etc in $1 or $2" >&2
		return 1
	}
	for f in $ACCOUNTS_CORE; do
		accounts_file_ok "$from/$f" "$f" || {
			echo "accounts: $f in $1 is missing or malformed" >&2
			return 1
		}
		list="$list $f"
	done
	for f in $ACCOUNTS_MORE; do
		[ -e "$from/$f" ] || continue
		accounts_file_ok "$from/$f" "$f" || {
			echo "accounts: $f in $1 is malformed" >&2
			return 1
		}
		list="$list $f"
	done
	for f in $list; do
		tmp="$to/.$f.buntos-carry"
		if ! cp -p "$from/$f" "$tmp"; then
			accounts_drop_tmp "$to" "$list"
			echo "accounts: could not copy $f" >&2
			return 1
		fi
	done
	sync
	for f in $list; do
		mv -f "$to/.$f.buntos-carry" "$to/$f" || {
			# 이름 바꾸기는 같은 폴더 안이라 거의 실패하지 않는다. 실패하면 남은 임시 파일을 치우고 알린다
			accounts_drop_tmp "$to" "$list"
			echo "accounts: could not put $f in place; the restored root has some of the current files" >&2
			return 1
		}
	done
	sync
}

# 옮기다 남은 임시 파일을 지운다. $1 되돌린 루트의 /etc, $2 파일 이름들
accounts_drop_tmp() {
	local g
	for g in $2; do
		rm -f "$1/.$g.buntos-carry"
	done
}

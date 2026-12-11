#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# user-dirs(image/mkosi.extra/usr/libexec/buntos/user-dirs)의 시험(2026-12-12, 설치기·복구 설계안 4.1a절). 루트 권한 없이 돈다.
# 가짜 홈에서 돌려 사용자 폴더의 경로(영문), GTK 북마크의 이름(세션 언어), 사용자가 단 이름과 다른 북마크를 그대로 두는지,
# 언어를 바꾸면 이름이 따라 바뀌는지, 다루지 않을 경로(한글, 홈 자체, 없는 폴더, 이상한 글자)를 건너뛰는지, 북마크 파일이
# 심볼릭 링크·폴더·빈 파일일 때와 권한을 본다. xdg-user-dirs-update는 기본 동작(파일이 없을 때만 영문 경로로 쓰고 폴더를
# 만듦)만 흉내 낸 가짜를 쓰고, 진짜가 깔려 있으면 진짜로도 한 번 돈다.
# 사용법: tests/unit/user-dirs-test.sh [스크립트를 돌릴 셸, 기본 dash(기기의 /bin/sh)] [awk, 기본 PATH의 awk]
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀어, 그 안에서만 쓰는 값이 있다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
tool=$here/../../image/mkosi.extra/usr/libexec/buntos/user-dirs
sh_under_test=${1:-dash}
awk_under_test=${2:-}
command -v "$sh_under_test" >/dev/null || { echo "$sh_under_test이 없다" >&2; exit 1; }

w=$(mktemp -d)
trap 'rm -rf "$w"' EXIT
pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }
check() {
	local _ok=0
	eval "$2" || _ok=1
	if [[ $_ok == 0 ]]; then ok "$1"; else bad "$1 ($2)"; fi
}

# 가짜 xdg-user-dirs-update: user-dirs.dirs가 없을 때만 영문 경로로 쓰고 폴더를 만든다. 받은 LC_ALL을 적는다
mkdir -p "$w/fake"
cat >"$w/fake/xdg-user-dirs-update" <<'EOF'
#!/bin/sh
echo "${LC_ALL:-}" >"$HOME/.fake-lc-all"
[ -n "${FAKE_FAIL:-}" ] && exit 1
c=${XDG_CONFIG_HOME:-$HOME/.config}
[ -f "$c/user-dirs.dirs" ] && exit 0
mkdir -p "$c"
for d in Desktop Downloads Templates Public Documents Music Pictures Videos; do mkdir -p "$HOME/$d"; done
cat >"$c/user-dirs.dirs" <<'END'
# This file is written by xdg-user-dirs-update
XDG_DESKTOP_DIR="$HOME/Desktop"
XDG_DOWNLOAD_DIR="$HOME/Downloads"
XDG_TEMPLATES_DIR="$HOME/Templates"
XDG_PUBLICSHARE_DIR="$HOME/Public"
XDG_DOCUMENTS_DIR="$HOME/Documents"
XDG_MUSIC_DIR="$HOME/Music"
XDG_PICTURES_DIR="$HOME/Pictures"
XDG_VIDEOS_DIR="$HOME/Videos"
END
EOF
chmod +x "$w/fake/xdg-user-dirs-update"
# 진짜 xdg-user-dirs-update가 없는 PATH: 스크립트가 쓰는 도구만 링크로 둔다
mkdir -p "$w/bare"
# cat은 가짜 xdg-user-dirs-update가 쓴다. 시스템 폴더에서 찾는다(셸 설정이 PATH 앞에 둔 감싸개를 피한다)
for t in "$sh_under_test" awk mkdir grep mktemp rm cmp chmod stat mv cat; do
	ln -s "$(PATH=/usr/sbin:/usr/bin:/sbin:/bin command -v "$t")" "$w/bare/$t"
done
# awk를 바꿔 볼 때(busybox awk 등)
if [[ -n $awk_under_test ]]; then
	rm "$w/bare/awk"
	printf '#!/bin/sh\nexec %s "$@"\n' "$awk_under_test" >"$w/bare/awk"
	chmod +x "$w/bare/awk"
fi
base_path=$w/bare

n=0
# 새 가짜 홈을 만들고 H에 둔다
newhome() {
	n=$((n + 1))
	H=$w/home$n
	mkdir -p "$H"
}
# ud [VAR=값...]: 가짜 도구로 돌린다. out에 출력, rc에 끝 값
ud() {
	out=$(env -i HOME="$H" PATH="$w/fake:$base_path" LANG=ko_KR.UTF-8 "$@" "$sh_under_test" "$tool" 2>&1) && rc=0 || rc=$?
}
# 가짜 도구 없이(xdg-user-dirs-update가 없는 시스템)
ud_bare() {
	out=$(env -i HOME="$H" PATH="$base_path" LANG=ko_KR.UTF-8 "$@" "$sh_under_test" "$tool" 2>&1) && rc=0 || rc=$?
}
B() { cat "$H/.config/gtk-3.0/bookmarks"; }
# 처음 만드는 다섯 줄: five <홈> <문서> <음악> <사진> <동영상> <다운로드>
five() { printf 'file://%s/Documents %s\nfile://%s/Music %s\nfile://%s/Pictures %s\nfile://%s/Videos %s\nfile://%s/Downloads %s' \
	"$1" "$2" "$1" "$3" "$1" "$4" "$1" "$5" "$1" "$6"; }
ko5() { five "$1" 문서 음악 사진 동영상 다운로드; }
ino() { stat -c %i "$1"; }

echo "== 처음 로그인 (한국어, 셸 $sh_under_test${awk_under_test:+, awk $awk_under_test})"
newhome
ud
check "끝 값 0, 출력 없음" '[[ $rc == 0 && -z $out ]]'
check "xdg-user-dirs-update를 LC_ALL=C.UTF-8로 불렀다" '[[ $(cat "$H/.fake-lc-all") == C.UTF-8 ]]'
check "다운로드 경로는 영문" 'grep -qx "XDG_DOWNLOAD_DIR=\"\$HOME/Downloads\"" "$H/.config/user-dirs.dirs" && [[ -d $H/Downloads ]]'
want=$(ko5 "$H")
check "북마크 다섯 줄(차례, 한글 이름)" '[[ $(B) == "$want" ]]'
check "북마크 권한 644" '[[ $(stat -c %a "$H/.config/gtk-3.0/bookmarks") == 644 ]]'
check "남은 임시 파일 없음" '[[ -z $(find "$H/.config/gtk-3.0" -name "bookmarks.*") ]]'
i1=$(ino "$H/.config/gtk-3.0/bookmarks")
ud
check "다시 돌면 파일을 바꾸지 않는다(같은 inode)" '[[ $rc == 0 && $(ino "$H/.config/gtk-3.0/bookmarks") == "$i1" && $(B) == "$want" ]]'

echo "== 언어 바꾸기"
ud LANG=en_US.UTF-8
check "영어: 폴더 이름을 단다" '[[ $(B) == "$(five "$H" Documents Music Pictures Videos Downloads)" ]]'
ud LANG=ko_KR.UTF-8
check "한국어로 돌아오면 한글 이름" '[[ $(B) == "$want" ]]'
ud LANG=ko_KR.UTF-8 LC_ALL=en_US.UTF-8
check "LC_ALL이 LANG보다 앞선다" '[[ $(sed -n 5p "$H/.config/gtk-3.0/bookmarks") == "file://$H/Downloads Downloads" ]]'
ud LANG=en_US.UTF-8 LC_MESSAGES=ko_KR.UTF-8
check "LC_MESSAGES가 LANG보다 앞선다" '[[ $(B) == "$want" ]]'
ud LANG=C
check "언어가 C면 영문" '[[ $(sed -n 2p "$H/.config/gtk-3.0/bookmarks") == "file://$H/Music Music" ]]'

echo "== 이미 있는 북마크"
newhome
mkdir -p "$H/.config/gtk-3.0" "$H/Downloads" "$H/Music" "$H/Pictures" "$H/Videos" "$H/Desktop" "$H/Documents"
cat >"$H/.config/gtk-3.0/bookmarks" <<EOF
file://$H/Downloads
file://$H/Music 음악 모음
file://$H/Pictures Pictures
sftp://server/home/u 서버
file:///tmp/x%20y
file://$H/Videos 다운로드
file://$H/Desktop
file://$H/Documents/ 문서
EOF
chmod 640 "$H/.config/gtk-3.0/bookmarks"
ud
want2="file://$H/Downloads 다운로드
file://$H/Music 음악 모음
file://$H/Pictures 사진
sftp://server/home/u 서버
file:///tmp/x%20y
file://$H/Videos 동영상
file://$H/Desktop 데스크탑
file://$H/Documents/ 문서"
check "이름 없는 줄·폴더 이름·우리 이름만 고치고 나머지는 그대로(차례도)" '[[ $rc == 0 && $(B) == "$want2" ]]'
check "있던 파일의 권한(640)을 지킨다" '[[ $(stat -c %a "$H/.config/gtk-3.0/bookmarks") == 640 ]]'
check "줄을 더하지 않는다" '[[ $(wc -l <"$H/.config/gtk-3.0/bookmarks") == 8 ]]'

# 영문이지만 표준이 아닌 폴더 이름: 이름이 폴더 이름과 같으면(GTK가 그냥 보이는 이름) 세션 언어로 바꾼다
newhome
mkdir -p "$H/.config/gtk-3.0" "$H/Photos"
printf 'XDG_PICTURES_DIR="$HOME/Photos"\n' >"$H/.config/user-dirs.dirs"
printf 'file://%s/Photos Photos\n' "$H" >"$H/.config/gtk-3.0/bookmarks"
ud_bare
check "폴더 이름과 같은 이름은 세션 언어로" '[[ $(B) == "file://$H/Photos 사진" ]]'
ud_bare LANG=en_US.UTF-8
check "영어로 돌아가면 폴더 이름" '[[ $(B) == "file://$H/Photos Photos" ]]'

newhome
mkdir -p "$H/.config/gtk-3.0"
printf 'sftp://server/x 서버\n' >"$H/.config/gtk-3.0/bookmarks"
ud
check "사용자 폴더가 없는 북마크 파일에는 더하지 않는다" '[[ $(B) == "sftp://server/x 서버" ]]'

newhome
mkdir -p "$H/.config/gtk-3.0"
printf '\n  \n\n' >"$H/.config/gtk-3.0/bookmarks"
ud
check "공백만 있으면 빈 파일로 보고 다섯 줄을 만든다" '[[ $(B) == "$(ko5 "$H")" ]]'

newhome
mkdir -p "$H/.config/gtk-3.0" "$H/Downloads"
printf 'file://%s/Downloads' "$H" >"$H/.config/gtk-3.0/bookmarks"
ud
check "끝 줄바꿈이 없어도 고친다" '[[ $(B) == "file://$H/Downloads 다운로드" ]]'

newhome
mkdir -p "$H/.config/gtk-3.0" "$H/dotfiles"
printf 'file://%s/Downloads\n' "$H" >"$H/dotfiles/bookmarks"
ln -s ../../dotfiles/bookmarks "$H/.config/gtk-3.0/bookmarks"
ud
check "북마크가 심볼릭 링크면 손대지 않는다" '[[ $rc == 0 && -L $H/.config/gtk-3.0/bookmarks && $(cat "$H/dotfiles/bookmarks") == "file://$H/Downloads" ]]'

newhome
mkdir -p "$H/.config/gtk-3.0/bookmarks"
ud
check "북마크 자리가 폴더면 손대지 않는다" '[[ $rc == 0 && -d $H/.config/gtk-3.0/bookmarks && -z $(ls -A "$H/.config/gtk-3.0/bookmarks") ]]'

echo "== 다루지 않을 경로"
# skipdirs <홈>: 키마다 조건 하나. 문서·동영상(절대 경로)만 다룬다
skipdirs() {
	mkdir -p "$1/.config" "$1/Documents" "$1/다운로드" "$1/Pic\"s" "$1/Foo" "$w/media$n/videos"
	cat >"$1/.config/user-dirs.dirs" <<EOF
XDG_DOCUMENTS_DIR="\$HOME/Documents"
XDG_DOWNLOAD_DIR="\$HOME/다운로드"
XDG_MUSIC_DIR="\$HOME/"
XDG_TEMPLATES_DIR="\$HOME/Nope"
XDG_PUBLICSHARE_DIR="\$HOME"
XDG_PICTURES_DIR="\$HOME/Pic\\"s"
XDG_FOO_DIR="\$HOME/Foo"
XDG_VIDEOS_DIR="$w/media$n/videos"
XDG_DESKTOP_DIR="\$HOME/../home$n/Documents"
# XDG_MUSIC_DIR="\$HOME/Documents"
EOF
}
newhome
skipdirs "$H"
ud_bare
check "처음 만들 때: 문서와 절대 경로의 동영상만" '[[ $rc == 0 && $(B) == "file://$H/Documents 문서
file://$w/media$n/videos 동영상" ]]'
newhome
skipdirs "$H"
mkdir -p "$H/.config/gtk-3.0"
lines="file://$H/Documents
file://$H/다운로드
file://$H
file://$H/
file://$H/Nope
file://$H/Pic\"s
file://$H/Foo
file://$w/media$n/videos
file://$H/../home$n/Documents"
printf '%s\n' "$lines" >"$H/.config/gtk-3.0/bookmarks"
ud_bare
want3=$(printf '%s\n' "$lines" | sed -e "s|^file://$H/Documents\$|& 문서|" -e "s|^file://$w/media$n/videos\$|& 동영상|")
check "고칠 때: 한글·홈 자체·없는 폴더·따옴표·모르는 키·..가 든 경로에는 이름을 달지 않는다" '[[ $rc == 0 && $(B) == "$want3" && $(grep -c " " "$H/.config/gtk-3.0/bookmarks") == 2 ]]'
newhome
mkdir -p "$H/.config" "$H/Downloads"
printf 'XDG_DOWNLOAD_DIR="$HOME/Downloads"' >"$H/.config/user-dirs.dirs"
ud_bare
check "user-dirs.dirs 끝 줄바꿈이 없어도 읽는다" '[[ $(B) == "file://$H/Downloads 다운로드" ]]'

newhome
ud_bare
check "xdg-user-dirs-update도 user-dirs.dirs도 없으면 아무것도 만들지 않는다" '[[ $rc == 0 && -z $out && ! -e $H/.config ]]'

newhome
mkdir -p "$H/.config"
printf 'XDG_DOWNLOAD_DIR="$HOME/Downloads"\n' >"$H/.config/user-dirs.dirs"
mkdir "$H/Downloads"
ud FAKE_FAIL=1
check "xdg-user-dirs-update가 실패해도 알리고 이어 간다" '[[ $rc == 0 && $out == *"xdg-user-dirs-update failed"* && $(B) == "file://$H/Downloads 다운로드" ]]'

echo "== 설정 폴더와 홈 경로"
newhome
ud XDG_CONFIG_HOME="$H/cfg"
check "XDG_CONFIG_HOME(절대 경로)를 따른다" '[[ -f $H/cfg/user-dirs.dirs && -f $H/cfg/gtk-3.0/bookmarks && ! -e $H/.config ]]'
newhome
mkdir -p "$H/.config" "$H/Downloads"
printf 'XDG_DOWNLOAD_DIR="$HOME/Downloads"\n' >"$H/.config/user-dirs.dirs"
ud_bare XDG_CONFIG_HOME=cfg
check "XDG_CONFIG_HOME가 상대 경로면 ~/.config" '[[ $(B) == "file://$H/Downloads 다운로드" && ! -e cfg ]]'
newhome
out=$(env -i HOME="$H/" PATH="$w/fake:$base_path" LANG=ko_KR.UTF-8 "$sh_under_test" "$tool" 2>&1) && rc=0 || rc=$?
check "HOME 끝의 /는 떼고 본다" '[[ $rc == 0 && $(sed -n 5p "$H/.config/gtk-3.0/bookmarks") == "file://$H/Downloads 다운로드" ]]'
out=$(env -i HOME="$w/없는홈" PATH="$w/fake:$base_path" LANG=ko_KR.UTF-8 "$sh_under_test" "$tool" 2>&1) && rc=0 || rc=$?
check "홈 폴더가 없으면 아무것도 하지 않는다" '[[ $rc == 0 && ! -e $w/없는홈 ]]'
newhome
mkdir -p "$H/.config/gtk-3.0"
chmod 500 "$H/.config/gtk-3.0"
printf 'XDG_DOWNLOAD_DIR="$HOME/Downloads"\n' >"$H/.config/user-dirs.dirs"
mkdir "$H/Downloads"
if [[ $(id -u) != 0 ]]; then
	ud_bare
	check "북마크를 쓸 수 없으면 실패로 끝나되 남기는 것이 없다" '[[ $rc != 0 && ! -e $H/.config/gtk-3.0/bookmarks ]]'
else
	echo "  건너뜀: 쓸 수 없는 폴더(root는 권한을 무시한다)"
fi
chmod 700 "$H/.config/gtk-3.0"

if real=$(command -v xdg-user-dirs-update 2>/dev/null); then
	echo "== 진짜 xdg-user-dirs-update ($real)"
	newhome
	out=$(env -i HOME="$H" PATH="$PATH" LANG=ko_KR.UTF-8 "$sh_under_test" "$tool" 2>&1) && rc=0 || rc=$?
	check "진짜 도구: 영문 경로" '[[ $rc == 0 ]] && grep -qx "XDG_DOWNLOAD_DIR=\"\$HOME/Downloads\"" "$H/.config/user-dirs.dirs" && [[ -d $H/Downloads && -d $H/Pictures ]]'
	check "진짜 도구: 한글 이름 북마크" '[[ $(B) == "$(ko5 "$H")" ]]'
	check "진짜 도구: 한글 폴더를 만들지 않는다" '[[ -z $(find "$H" -maxdepth 1 -name "*[!A-Za-z0-9._-]*" ! -name "home$n") ]]'
	rmdir "$H/Templates"
	out=$(env -i HOME="$H" PATH="$PATH" LANG=ko_KR.UTF-8 "$sh_under_test" "$tool" 2>&1) && rc=0 || rc=$?
	check "진짜 도구: 지운 폴더는 다시 만들지 않는다(홈으로 돌림, 표준 동작)" '[[ $rc == 0 && ! -e $H/Templates ]] && grep -q "^XDG_TEMPLATES_DIR=\"\$HOME/\"" "$H/.config/user-dirs.dirs"'
else
	echo "  건너뜀: 진짜 xdg-user-dirs-update가 없다"
fi

echo
echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

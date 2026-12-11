#!/bin/sh
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 서명한 apt 저장소 사이트를 GitHub Pages의 gh-pages 가지로 올린다(설치기·복구 설계안 7.1a절 (나), 2026-12-12).
# 사람의 맥에서 sign.sh 다음에 돈다.
# - 올리기 전에 다시 확인한다: InRelease·Release.gpg가 --keyring(기기가 믿는 공개 키, 기본은 이미지 안의 사본)으로
#   확인되는지, Release가 적은 목록 파일과 목록이 적은 .deb의 크기·SHA-256이 맞는지, pool에 목록 밖 파일이 없는지
# - gh-pages는 발행마다 커밋 하나짜리 새 이력으로 바꾼다. 옛 .deb가 git 이력에 쌓이지 않는다
# - 그 사이 다른 발행이 있었으면 멈춘다: build.py가 적은 지난 사이트의 커밋으로 --force-with-lease를 건다(처음
#   발행이면 gh-pages가 없어야 한다)
# - 덮어쓰기라 묻는다. --yes면 묻지 않는다(터미널이 아니면 --yes가 있어야 한다)
# POSIX sh(macOS /bin/sh, dash)로 돈다. 필요한 것: git, gpgv, tar, sha256sum이나 shasum.
# 사용법: tools/repo/publish.sh --site <사이트> --remote <git 원격 이름|주소> [--keyring <공개 키>] [--yes]
set -eu

die() {
	printf 'tools/repo/publish.sh: %s\n' "$*" >&2
	exit 1
}

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
site='' remote='' keyring='' yes=''
while [ $# -gt 0 ]; do
	case $1 in
	--site | --remote | --keyring)
		[ $# -ge 2 ] || die "$1 뒤에 값이 없다"
		case $1 in
		--site) site=$2 ;;
		--remote) remote=$2 ;;
		--keyring) keyring=$2 ;;
		esac
		shift 2
		;;
	--yes)
		yes=1
		shift
		;;
	*) die "사용법: publish.sh --site <사이트> --remote <git 원격 이름|주소> [--keyring <공개 키>] [--yes]" ;;
	esac
done
[ -d "$site" ] || die "--site가 디렉터리가 아니다: '$site'"
[ -n "$remote" ] || die "--remote가 없다"
site=$(cd "$site" && pwd)
keyring=${keyring:-$repo/bsp/lenovo-tb375fc/mkosi.extra/usr/share/keyrings/buntos-archive-keyring.pgp}
[ -f "$keyring" ] ||
	die "믿는 공개 키가 없다: $keyring (처음이면 지문을 확인하고 --keyring $site/apt/buntos-archive-keyring.pgp)"
keyring=$(cd "$(dirname "$keyring")" && pwd)/$(basename "$keyring")
for t in git gpgv tar; do
	command -v "$t" >/dev/null 2>&1 || die "$t이 없다"
done
if command -v sha256sum >/dev/null 2>&1; then
	sha256() { sha256sum "$1" | awk '{ print $1 }'; }
elif command -v shasum >/dev/null 2>&1; then
	sha256() { shasum -a 256 "$1" | awk '{ print $1 }'; }
else
	die "sha256sum이나 shasum이 없다"
fi

meta=$site/.buntos-publish
previous=$(sed -n 's/^previous=//p' "$meta" 2>/dev/null) || true
suite=$(sed -n 's/^suite=//p' "$meta" 2>/dev/null) || true
case $suite in
'' | *[!a-z0-9-]*) die "$meta에서 suite를 읽지 못했다. tools/repo/build.py로 만든 사이트가 아니다" ;;
esac
case $previous in
none) lease=refs/heads/gh-pages: ;;
unknown) die "지난 사이트가 git 체크아웃이 아니어서 그 사이 다른 발행을 확인할 수 없다. gh-pages를 git clone으로 받아 다시 만든다" ;;
*[!0-9a-f]* | '') die "$meta의 previous를 읽지 못했다: '$previous'" ;;
*) lease=refs/heads/gh-pages:$previous ;;
esac
apt=$site/apt
dists=$apt/dists/$suite

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

# 서명
for sig in InRelease Release.gpg; do
	[ -f "$dists/$sig" ] || die "$dists/$sig가 없다. 먼저 tools/repo/sign.sh"
done
gpgv --status-fd 1 --keyring "$keyring" --output "$tmp/Release" "$dists/InRelease" >"$tmp/s1" 2>"$tmp/err" ||
	die "InRelease가 믿는 키로 확인되지 않는다: $(cat "$tmp/err")"
gpgv --status-fd 1 --keyring "$keyring" "$dists/Release.gpg" "$dists/Release" >"$tmp/s2" 2>"$tmp/err" ||
	die "Release.gpg가 믿는 키로 확인되지 않는다: $(cat "$tmp/err")"
if grep -Eq '^\[GNUPG:\] (BADSIG|EXPSIG|EXPKEYSIG|REVKEYSIG|ERRSIG|NO_PUBKEY)' "$tmp/s1" "$tmp/s2"; then
	die "서명이 좋지 않다"
fi
cmp -s "$tmp/Release" "$dists/Release" || die "InRelease의 서명된 본문이 Release와 다르다"

# 목록과 꾸러미. 확인은 서명된 본문($tmp/Release)으로 한다
awk '/^SHA256:/ { s = 1; next } /^[^ ]/ { s = 0 } s { print $1, $2, $3 }' "$tmp/Release" >"$tmp/index"
[ -s "$tmp/index" ] || die "Release에 SHA256 목록이 없다"
while read -r h size path; do
	case $path in
	/* | *..*) die "Release에 이상한 경로: $path" ;;
	esac
	f=$dists/$path
	[ -f "$f" ] || die "Release가 적은 $path가 없다"
	[ "$(wc -c <"$f" | tr -d ' ')" = "$size" ] && [ "$(sha256 "$f")" = "$h" ] ||
		die "$path가 Release와 맞지 않는다"
done <"$tmp/index"
: >"$tmp/pool"
for p in "$dists"/main/binary-*/Packages; do
	[ -f "$p" ] || continue
	grep -q " main/${p#"$dists/main/"}\$" "$tmp/index" || die "${p#"$site/"}이 Release에 없다"
	awk '
		/^Filename: / { f = $2 } /^Size: / { s = $2 } /^SHA256: / { h = $2 }
		/^$/ { if (f != "") print h, s, f; f = ""; s = ""; h = "" }
		END { if (f != "") print h, s, f }' "$p" >>"$tmp/pool"
done
while read -r h size path; do
	case $path in
	pool/* | '') ;;
	*) die "Packages에 이상한 Filename: $path" ;;
	esac
	case $path in
	*..*) die "Packages에 이상한 Filename: $path" ;;
	esac
	f=$apt/$path
	[ -f "$f" ] || die "목록이 적은 $path가 없다"
	[ "$(wc -c <"$f" | tr -d ' ')" = "$size" ] && [ "$(sha256 "$f")" = "$h" ] ||
		die "$path가 목록과 맞지 않는다"
done <"$tmp/pool"
awk '{ print $3 }' "$tmp/pool" | sort -u >"$tmp/listed"
(cd "$apt" && find pool -type f | sort) >"$tmp/found"
cmp -s "$tmp/listed" "$tmp/found" || die "pool에 목록 밖 파일이 있거나 목록의 파일이 없다: $(diff "$tmp/listed" "$tmp/found" | grep '^[<>]' | tr '\n' ' ')"
count=$(wc -l <"$tmp/listed" | tr -d ' ')

# 올릴 트리: 사이트에서 .buntos-publish만 뺀다
url=$(git -C "$repo" remote get-url "$remote" 2>/dev/null) || url=$remote
mkdir "$tmp/w"
(cd "$site" && tar -cf - .) | (cd "$tmp/w" && tar -xf -)
rm -f "$tmp/w/.buntos-publish"
git -C "$tmp/w" init -q
git -C "$tmp/w" symbolic-ref HEAD refs/heads/gh-pages
git -C "$tmp/w" add -A
date=$(sed -n 's/^Date: //p' "$tmp/Release")
git -C "$tmp/w" -c core.autocrlf=false commit -q -m "apt 저장소 발행($suite, $date)" ||
	die "커밋하지 못했다(git user.name·user.email 설정을 본다)"
size=$(du -sk "$apt" | awk '{ print $1 }')

printf '올릴 곳: %s (gh-pages를 새 이력으로 덮음)\n' "$url"
printf '꾸러미 %s개, 약 %s KiB, 지난 발행 %s\n' "$count" "$size" "$previous"
if [ -z "$yes" ]; then
	[ -t 0 ] || die "터미널이 아니다. 확인했으면 --yes를 준다"
	printf '올릴까요? [y/N] '
	read -r answer
	case $answer in
	y | Y | yes) ;;
	*) die "그만둠" ;;
	esac
fi
git -C "$tmp/w" push --quiet --force-with-lease="$lease" "$url" HEAD:refs/heads/gh-pages ||
	die "올리지 못했다. 그 사이 다른 발행이 있었으면 gh-pages를 다시 받아 build.py부터 다시 한다"
printf '올림. Pages가 새 파일을 내기까지 몇 분 걸리고, 옛 InRelease는 10분까지 캐시될 수 있다\n'

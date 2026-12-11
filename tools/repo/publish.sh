#!/bin/sh
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 서명한 발행 묶음을 GitHub Release로 올린다(설치기·복구 설계안 7.1a절 (나), 2026-12-11). 사람의 맥에서 sign.sh
# 다음에 돈다. 저장소 꼴은 tools/repo/build.py 머리말(색인 Release apt, 발행마다 꾸러미 Release pkg-<날짜>-<시각>).
# - 올리기 전에 다시 확인한다: InRelease·Release.gpg가 --keyring(기기가 믿는 공개 키, 기본은 이미지 안의 사본)으로
#   확인되는지, Release가 적은 색인 파일과 Packages가 적은 새 .deb의 크기·SHA-256이 맞는지, upload에 목록 밖 파일이
#   없는지
# - 그 사이 다른 발행이 있었으면 멈춘다: 지금 올라 있는 InRelease가 build.py가 받은 것(previous)과 같아야 한다
#   (처음 발행이면 apt Release가 없어야 한다)
# - GitHub의 immutable releases로 apt Release가 잠기지 않게 한다: 만들 때는 저장소 설정이 꺼져 있어야 하고(못 읽어도
#   멈춘다), 이미 있으면 그 Release가 잠기지 않았어야 한다. 무엇이든 올리기 전에 본다
# - 차례: 꾸러미 Release를 초안으로 만들어 .deb를 올리고, GitHub가 붙인 자산 이름·크기가 Packages와 같은지 본 뒤
#   공개한다(이름이 바뀌면 초안을 지우고 멈춘다). 공개한 .deb를 기기가 받는 주소에서 apt와 같은 꼴(+ → %2b)로
#   받아 볼 수 있어야 다음으로 간다(못 받으면 색인을 바꾸지 않고 멈춘다). 다음에 색인 파일을 바꿔 올리고
#   InRelease를 맨 끝에 올린다.
#   by-hash가 없어 그 몇 초 동안 갱신하는 기기는 해시 오류를 볼 수 있다. 마지막으로 색인에서 빠진 옛 꾸러미
#   Release를 지운다(pkg-<날짜>-<시각> 꼴만)
# - 중간에 멈춘 발행은 같은 명령으로 다시 돌리면 이어 간다: 이미 올라 있는 꾸러미 Release는 자산이 같을 때만
#   그대로 쓰고, 올라 있는 InRelease가 이번 것이면 그 사이 다른 발행으로 보지 않는다. InRelease를 바꿔 올리다 멈춰
#   InRelease가 없으면 확인할 것이 없어 --resume을 줘야 이어 간다
# - 묻는다. --yes면 묻지 않는다(터미널이 아니면 --yes가 있어야 한다)
# POSIX sh(macOS /bin/sh, dash)로 돈다. 필요한 것: gh(로그인, 저장소 쓰기 권한), gpgv, curl, sha256sum이나 shasum.
# 사용법: tools/repo/publish.sh --out <묶음> [--keyring <공개 키>] [--yes] [--resume]
set -eu

die() {
	printf 'tools/repo/publish.sh: %s\n' "$*" >&2
	exit 1
}

here=$(cd "$(dirname "$0")" && pwd)
src=$(cd "$here/../.." && pwd)
out='' keyring='' yes='' resume=''
while [ $# -gt 0 ]; do
	case $1 in
	--out | --keyring)
		[ $# -ge 2 ] || die "$1 뒤에 값이 없다"
		case $1 in
		--out) out=$2 ;;
		--keyring) keyring=$2 ;;
		esac
		shift 2
		;;
	--yes)
		yes=1
		shift
		;;
	--resume)
		resume=1
		shift
		;;
	*) die "사용법: publish.sh --out <묶음> [--keyring <공개 키>] [--yes] [--resume]" ;;
	esac
done
[ -d "$out" ] || die "--out이 디렉터리가 아니다: '$out'"
out=$(cd "$out" && pwd)
keyring=${keyring:-$src/bsp/lenovo-tb375fc/mkosi.extra/usr/share/keyrings/buntos-archive-keyring.pgp}
[ -f "$keyring" ] ||
	die "믿는 공개 키가 없다: $keyring (처음이면 지문을 확인하고 --keyring $out/index/buntos-archive-keyring.pgp)"
keyring=$(cd "$(dirname "$keyring")" && pwd)/$(basename "$keyring")
for t in gh gpgv curl; do
	command -v "$t" >/dev/null 2>&1 || die "$t이 없다"
done
if command -v sha256sum >/dev/null 2>&1; then
	sha256() { sha256sum "$1" | awk '{ print $1 }'; }
elif command -v shasum >/dev/null 2>&1; then
	sha256() { shasum -a 256 "$1" | awk '{ print $1 }'; }
else
	die "sha256sum이나 shasum이 없다"
fi
size_of() { wc -c <"$1" | tr -d ' '; }
# apt가 요청 경로에서 바꾸는 글자를 똑같이 바꾼다: Acquire::URIEncode 기본값 "+~ "와 %(apt-pkg/acquire.cc. +는
# S3 때문에 바꾼다고 적혀 있다. apt 2.8.4로 /pkg-…/x_1.0%2br1_all.deb를 요청하는 것을 확인)
apt_quote() { printf '%s' "$1" | sed 's/%/%25/g; s/+/%2b/g; s/~/%7e/g; s/ /%20/g'; }

# build.py가 적은 발행 정보. 값은 모두 꼴을 확인한 뒤에만 쓴다
meta=$out/.buntos-publish
[ -f "$meta" ] || die "$meta가 없다. tools/repo/build.py로 만든 묶음이 아니다"
get() { sed -n "s/^$1=//p" "$meta"; }
repo=$(get repo) previous=$(get previous) tag=$(get tag) commit=$(get commit) delete=$(get delete)
case $repo in
*/*/* | *[!A-Za-z0-9._/-]*) die "repo가 <소유자>/<이름> 꼴이 아니다: '$repo'" ;;
[A-Za-z0-9]*/[A-Za-z0-9._-]*) ;;
*) die "repo가 <소유자>/<이름> 꼴이 아니다: '$repo'" ;;
esac
case $previous in
none) ;;
*[!0-9a-f]* | '') die "previous를 읽지 못했다: '$previous'" ;;
*) [ ${#previous} -eq 64 ] || die "previous를 읽지 못했다: '$previous'" ;;
esac
is_pkg_tag() {
	case $1 in
	pkg-[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]-[0-9][0-9][0-9][0-9][0-9][0-9]) return 0 ;;
	esac
	return 1
}
# Packages의 Filename은 <꾸러미 태그>/<파일> 꼴이고, 파일 이름은 비지 않고 /나 .로 시작하지 않는다
is_filename() {
	is_pkg_tag "${1%%/*}" || return 1
	case ${1#*/} in
	'' | */* | .*) return 1 ;;
	esac
	return 0
}
[ -z "$tag" ] || is_pkg_tag "$tag" || die "tag가 pkg-<날짜>-<시각> 꼴이 아니다: '$tag'"
for t in $delete; do
	is_pkg_tag "$t" || die "지울 태그가 pkg-<날짜>-<시각> 꼴이 아니다: '$t'"
done
case $commit in
'') ;;
*[!0-9a-f]*) die "commit을 읽지 못했다: '$commit'" ;;
esac
download=${BUNTOS_REPO_DOWNLOAD:-https://github.com/$repo/releases/download}
index=$out/index

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

# 서명
for f in InRelease Release.gpg Release Packages Packages.xz buntos-archive-keyring.pgp; do
	[ -f "$index/$f" ] || die "$index/$f가 없다. 먼저 tools/repo/sign.sh"
done
gpgv --status-fd 1 --keyring "$keyring" --output "$tmp/Release" "$index/InRelease" >"$tmp/s1" 2>"$tmp/err" ||
	die "InRelease가 믿는 키로 확인되지 않는다: $(cat "$tmp/err")"
gpgv --status-fd 1 --keyring "$keyring" "$index/Release.gpg" "$index/Release" >"$tmp/s2" 2>"$tmp/err" ||
	die "Release.gpg가 믿는 키로 확인되지 않는다: $(cat "$tmp/err")"
if grep -Eq '^\[GNUPG:\] (BADSIG|EXPSIG|EXPKEYSIG|REVKEYSIG|ERRSIG|NO_PUBKEY)' "$tmp/s1" "$tmp/s2"; then
	die "서명이 좋지 않다"
fi
cmp -s "$tmp/Release" "$index/Release" || die "InRelease의 서명된 본문이 Release와 다르다"

# 색인 파일. 확인은 서명된 본문($tmp/Release)으로 한다
awk '/^SHA256:/ { s = 1; next } /^[^ ]/ { s = 0 } s { print $1, $2, $3 }' "$tmp/Release" >"$tmp/index"
grep -q ' Packages$' "$tmp/index" || die "Release에 Packages가 없다"
while read -r h size path; do
	case $path in
	*/* | .*) die "Release에 이상한 경로: $path" ;;
	esac
	f=$index/$path
	[ -f "$f" ] || die "Release가 적은 $path가 없다"
	[ "$(size_of "$f")" = "$size" ] && [ "$(sha256 "$f")" = "$h" ] || die "$path가 Release와 맞지 않는다"
done <"$tmp/index"

# 새 꾸러미: Packages에서 Filename이 이번 태그인 것은 upload에 있어야 하고 크기·해시가 맞아야 한다
awk '
	/^Filename: / { f = $2 } /^Size: / { s = $2 } /^SHA256: / { h = $2 }
	/^$/ { if (f != "") print h, s, f; f = ""; s = ""; h = "" }
	END { if (f != "") print h, s, f }' "$index/Packages" >"$tmp/listed"
: >"$tmp/new"
while read -r h size path; do
	is_filename "$path" || die "Packages에 이상한 Filename: $path"
	t=${path%%/*} name=${path#*/}
	for d in $delete; do
		[ "$d" != "$t" ] || die "지울 태그 $t의 꾸러미가 색인에 남아 있다: $path"
	done
	[ "$t" = "$tag" ] || continue
	f=$out/upload/$path
	[ -f "$f" ] || die "올릴 $path가 없다"
	[ "$(size_of "$f")" = "$size" ] && [ "$(sha256 "$f")" = "$h" ] || die "$path가 Packages와 맞지 않는다"
	printf '%s %s\n' "$name" "$size" >>"$tmp/new"
done <"$tmp/listed"
sort "$tmp/new" -o "$tmp/new"
: >"$tmp/found"
if [ -n "$tag" ]; then
	for f in "$out/upload/$tag"/*; do
		[ -f "$f" ] && [ ! -L "$f" ] || die "upload/$tag에 보통 파일이 아닌 것이 있거나 비어 있다: $f"
		printf '%s %s\n' "${f##*/}" "$(size_of "$f")" >>"$tmp/found"
	done
	sort "$tmp/found" -o "$tmp/found"
else
	if [ -e "$out/upload" ] || [ -L "$out/upload" ]; then
		die "새 꾸러미가 없는데 upload가 있다"
	fi
fi
cmp -s "$tmp/new" "$tmp/found" ||
	die "upload에 Packages 밖 파일이 있거나 Packages의 파일이 없다: $(diff "$tmp/new" "$tmp/found" | grep '^[<>]' | tr '\n' ' ')"
count=$(wc -l <"$tmp/new" | tr -d ' ')

# 그 사이 다른 발행이 없었는지. 올라 있는 InRelease가 지난 것(previous)이면 이번 발행을, 이번 것이면 멈춘 발행을
# 이어 간다
assets() { # assets <태그> <파일>: "<이름> <크기>" 줄, Release가 없으면 1
	gh release view "$1" --repo "$repo" --json assets --jq '.assets[] | "\(.name) \(.size)"' >"$2" 2>/dev/null
}
mine=$(sha256 "$index/InRelease")
index_release=''
if assets apt "$tmp/apt-assets"; then
	index_release=1
fi
if [ -z "$index_release" ] || ! awk '$1 == "InRelease" { f = 1 } END { exit !f }' "$tmp/apt-assets"; then
	if [ "$previous" != none ] && [ -z "$resume" ]; then
		die "apt 색인에 InRelease가 없다(멈춘 발행이면 확인하고 --resume으로 이어 간다)"
	fi
else
	mkdir "$tmp/remote"
	gh release download apt --repo "$repo" --pattern InRelease --dir "$tmp/remote" ||
		die "지금 올라 있는 InRelease를 받지 못했다"
	remote=$(sha256 "$tmp/remote/InRelease")
	if [ "$remote" = "$mine" ]; then
		printf '올라 있는 InRelease가 이번 것이다. 멈춘 발행을 이어 간다\n'
	elif [ "$previous" = none ]; then
		die "처음 발행으로 만든 묶음인데 apt 색인이 이미 올라 있다. --previous github로 다시 만든다"
	elif [ "$remote" != "$previous" ]; then
		die "그 사이 다른 발행이 있었다(올라 있는 InRelease가 build.py가 받은 것과 다르다). build.py부터 다시 한다"
	fi
fi

# immutable releases(GitHub 저장소 설정): 켠 뒤에 공개한 Release는 자산을 바꾸거나 지울 수 없고, Release를 지워도
# 그 태그 이름을 다시 쓸 수 없다. 켜기 전에 공개한 Release는 그대로 바꿀 수 있다. apt 색인 Release는 발행마다
# 자산을 바꾸므로, 잠긴 채 만들어지면 기기 원천(Suites apt/)을 바꾸지 않고는 더 낼 수 없다. 그래서 색인 Release를
# 만들 때는 설정이 꺼져 있음을 확인하고(못 읽으면 만들지 않는다), 이미 있으면 그 Release가 잠기지 않았는지 본다.
# 꾸러미 Release는 초안에 자산을 다 올린 뒤 공개하므로 잠겨도 된다
if [ -z "$index_release" ]; then
	immutable=$(gh api "repos/$repo/immutable-releases" --jq .enabled 2>/dev/null) || immutable=''
	case $immutable in
	false) ;;
	true) die "$repo는 immutable releases가 켜져 있어 apt 색인 Release를 만들면 잠긴다(다음 발행부터 색인을 못 바꾸고 apt 태그도 다시 못 쓴다). 저장소 Settings의 Releases 칸에서 끄고 다시 한다. 색인 Release를 만든 뒤에는 켜도 된다" ;;
	*) die "immutable releases 설정을 읽지 못했다(gh api repos/$repo/immutable-releases). 꺼져 있음을 확인하지 못하면 apt 색인 Release를 만들지 않는다" ;;
	esac
else
	locked=$(gh api "repos/$repo/releases/tags/apt" --jq .immutable 2>/dev/null) || locked=''
	[ "$locked" != true ] ||
		die "apt 색인 Release가 잠겨(immutable) 있어 색인을 바꿀 수 없다. apt 태그도 다시 쓸 수 없으니 기기 원천을 바꾸는 일이다(설계안 7.1a)"
fi

# 꾸러미 Release의 태그는 그 꾸러미를 만든 커밋에 단다(GPL 대응 소스). GitHub에 그 커밋이 있을 때만
target=''
if [ -n "$tag" ] && [ -n "$commit" ]; then
	full=$(git -C "$src" rev-parse --verify -q "$commit^{commit}" 2>/dev/null) || full=''
	if [ -n "$full" ] && gh api "repos/$repo/commits/$full" >/dev/null 2>&1; then
		target=$full
	else
		printf '알림: 커밋 %s를 GitHub에서 찾지 못해 꾸러미 Release 태그를 기본 가지 끝에 단다\n' "$commit" >&2
	fi
fi

printf '올릴 곳: %s\n' "$repo"
if [ -n "$tag" ]; then
	printf '새 꾸러미 Release: %s (꾸러미 %s개, 약 %s KiB%s)\n' "$tag" "$count" \
		"$(du -sk "$out/upload/$tag" | awk '{ print $1 }')" "${target:+, 커밋 $target}"
fi
printf '색인: apt Release를 바꿈(지난 발행 %s)\n' "$previous"
[ -z "$delete" ] || printf '지울 꾸러미 Release: %s\n' "$delete"
if [ -z "$yes" ]; then
	[ -t 0 ] || die "터미널이 아니다. 확인했으면 --yes를 준다"
	printf '올릴까요? [y/N] '
	read -r answer
	case $answer in
	y | Y | yes) ;;
	*) die "그만둠" ;;
	esac
fi

# 1) 꾸러미 Release: 초안으로 올리고 자산을 맞대 본 뒤 공개한다. 멈춘 발행이 이미 만든 것은 자산이 같을 때만 쓴다
if [ -n "$tag" ]; then
	if assets "$tag" "$tmp/uploaded"; then
		sort "$tmp/uploaded" -o "$tmp/uploaded"
		cmp -s "$tmp/new" "$tmp/uploaded" ||
			die "꾸러미 Release $tag가 이미 있고 자산이 Packages와 다르다. 확인하고 지운 뒤(gh release delete $tag --repo $repo --yes) 다시 한다"
		printf '꾸러미 Release %s는 멈춘 발행에서 올라 있어 그대로 쓴다\n' "$tag"
	else
		set -- "$out/upload/$tag"/*
		gh release create "$tag" --repo "$repo" --draft --prerelease --title "$tag" \
			--notes "buntOS apt 꾸러미($tag). apt 원천 https://github.com/$repo/releases/download/ apt/" \
			${target:+--target "$target"} "$@" >/dev/null ||
			die "꾸러미 Release $tag를 만들지 못했다(초안이 남았으면 gh release delete $tag --repo $repo --yes)"
		assets "$tag" "$tmp/uploaded" || die "올린 자산 목록을 읽지 못했다"
		sort "$tmp/uploaded" -o "$tmp/uploaded"
		if ! cmp -s "$tmp/new" "$tmp/uploaded"; then
			gh release delete "$tag" --repo "$repo" --yes >/dev/null 2>&1 || true
			die "GitHub의 자산 이름·크기가 Packages와 다르다(초안을 지움): $(diff "$tmp/new" "$tmp/uploaded" | grep '^[<>]' | tr '\n' ' ')"
		fi
	fi
	gh release edit "$tag" --repo "$repo" --draft=false >/dev/null || die "꾸러미 Release $tag를 공개하지 못했다"

	# 기기가 받는 주소에서(인증 없이) 새 .deb의 첫 바이트를 apt가 보낼 경로 그대로 받아 본다. 자산 이름은 위에서
	# 맞댔지만 GitHub가 %2b를 +로 풀어 그 자산을 내주는지는 여기서만 안다. 색인을 바꾸기 전이라 여기서 멈추면 기기는
	# 지난 색인을 그대로 본다. 공개 직후에는 늦을 수 있어 세 번까지 본다
	while read -r name _; do
		url=$download/$tag/$(apt_quote "$name")
		tries=1
		until curl -fsSL -r 0-0 -o /dev/null "$url" 2>/dev/null; do
			[ "$tries" -lt 3 ] ||
				die "기기 주소에서 $name를 받지 못했다($url). 꾸러미 Release $tag는 공개했지만 색인은 바꾸지 않아 기기는 지난 색인을 본다. 몇 분 뒤 같은 명령으로 이어 간다(그만두려면 gh release delete $tag --repo $repo --yes --cleanup-tag)"
			tries=$((tries + 1))
			sleep 5
		done
	done <"$tmp/new"
fi

# 2) 색인: InRelease를 맨 끝에. apt Release가 없으면(처음) 만든다
if [ -z "$index_release" ]; then
	gh release create apt --repo "$repo" --prerelease --title "apt 색인" \
		--notes "buntOS apt 저장소 색인. 기기 원천: URIs https://github.com/$repo/releases/download/ , Suites apt/" \
		>/dev/null || die "apt Release를 만들지 못했다"
fi
for f in Packages.xz Packages Release Release.gpg buntos-archive-keyring.pgp InRelease; do
	gh release upload apt --repo "$repo" --clobber "$index/$f" >/dev/null || die "색인 $f를 올리지 못했다"
done

# 3) 색인에서 빠진 옛 꾸러미 Release
for t in $delete; do
	gh release delete "$t" --repo "$repo" --yes --cleanup-tag >/dev/null ||
		printf '알림: 옛 꾸러미 Release %s를 지우지 못했다. 나중에 gh release delete %s --repo %s --yes --cleanup-tag\n' "$t" "$t" "$repo" >&2
done

# 4) 기기가 받는 주소로 확인(인증 없이). 캐시로 늦을 수 있어 알리기만 한다
if curl -fsSL "$download/apt/InRelease" -o "$tmp/public" 2>/dev/null && cmp -s "$tmp/public" "$index/InRelease"; then
	printf '올림. 기기 주소에서 새 InRelease가 보인다\n'
else
	printf '올림. 기기 주소에서 아직 새 InRelease가 보이지 않는다(캐시일 수 있다). 몇 분 뒤 %s/apt/InRelease를 본다\n' "$download" >&2
fi

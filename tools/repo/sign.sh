#!/bin/sh
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# tools/repo/build.py가 만든 발행 묶음의 Release에 서명한다(설치기·복구 설계안 7.1a절 (나), 2026-12-11). 서명 키가
# 있는 사람의 맥에서 돈다. 키는 저장소, CI, 빌드 VM, 태블릿 어디에도 두지 않는다(Q9).
# - InRelease(본문에 서명)와 Release.gpg(따로 둔 서명)를 둘 다 만든다. 다이제스트는 SHA-512다. Debian forky의 apt는
#   sqv로 서명을 보고 SHA-1 결합 서명을 거부하며 RSA-2048은 2030-02-01까지만 받는다
# - 서명하기 전에 색인의 꾸러미 수와 이번에 새로 넣는 꾸러미를 보인다
# - 서명한 뒤 직접 확인한다: 서명한 키가 EdDSA(Ed25519)거나 3072비트 이상 RSA인지, 다이제스트가 SHA-512인지, 서명된
#   InRelease의 본문이 Release와 바이트까지 같은지. --keyring을 주면(이미지에 넣은 공개 키) 그 키로 확인한다. 기기가
#   믿는 키와 다른 키로 서명하는 실수를 여기서 막는다
# - 공개 키를 index/buntos-archive-keyring.pgp로 내보낸다(이진 OpenPGP, export-minimal). 색인과 함께 올려 누구나
#   받을 수 있게 하지만 기기가 믿는 것은 이미지 안의 사본이다
# POSIX sh(macOS /bin/sh, dash)로 돈다. 필요한 것: gpg(GnuPG 2.2 이상), gpgv. 키 만들기는 docs/dev/apt-repo.md.
# 사용법: tools/repo/sign.sh --out <묶음> --key <키 지문> [--keyring <믿는 공개 키>]
set -eu

die() {
	printf 'tools/repo/sign.sh: %s\n' "$*" >&2
	exit 1
}

out='' key='' keyring=''
while [ $# -gt 0 ]; do
	case $1 in
	--out | --key | --keyring)
		[ $# -ge 2 ] || die "$1 뒤에 값이 없다"
		case $1 in
		--out) out=$2 ;;
		--key) key=$2 ;;
		--keyring) keyring=$2 ;;
		esac
		shift 2
		;;
	*) die "사용법: sign.sh --out <묶음> --key <키 지문> [--keyring <믿는 공개 키>]" ;;
	esac
done
[ -d "$out" ] || die "--out이 디렉터리가 아니다: '$out'"
# 짧은 키 ID는 겹칠 수 있다. 지문 전체(v4 40자, v6 64자)만 받는다
case $key in
*[!0-9A-Fa-f]* | '') die "--key는 키 지문 전체(16진수 40자나 64자)다: '$key'" ;;
esac
[ ${#key} -eq 40 ] || [ ${#key} -eq 64 ] || die "--key는 키 지문 전체(16진수 40자나 64자)다: '$key'"
for t in gpg gpgv; do
	command -v "$t" >/dev/null 2>&1 || die "$t이 없다(맥: brew install gnupg)"
done

grep -q '^repo=' "$out/.buntos-publish" 2>/dev/null ||
	die "$out/.buntos-publish가 없다. tools/repo/build.py로 만든 묶음이 아니다"
index=$out/index
[ -f "$index/Release" ] || die "$index/Release가 없다"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

# 무엇에 서명하는지 먼저 보인다(빌드 VM이 넣은 것을 사람이 확인하고, 아니면 암호 창에서 그만둔다)
tag=$(sed -n 's/^tag=//p' "$out/.buntos-publish")
printf '서명할 색인: 꾸러미 %s개\n' "$(grep -c '^Package: ' "$index/Packages" || true)"
if [ -n "$tag" ]; then
	printf '이번에 새로 넣는 꾸러미(%s):\n' "$tag"
	awk -v t="$tag/" '
		/^Package: / { p = $2 } /^Version: / { v = $2 } /^Architecture: / { a = $2 }
		/^Filename: / { if (index($2, t) == 1) print "  " p, v, a }' "$index/Packages"
fi

# 서명은 임시 디렉터리에 만들고 아래 확인을 모두 통과해야 사이트에 넣는다. 확인에 실패한 서명이 사이트에 남아
# 올라가지 않게 한다
gpg --batch --yes --local-user "$key" --digest-algo SHA512 --armor --detach-sign \
	--output "$tmp/Release.gpg" "$index/Release" || die "Release.gpg 서명 실패"
gpg --batch --yes --local-user "$key" --digest-algo SHA512 --clearsign \
	--output "$tmp/InRelease" "$index/Release" || die "InRelease 서명 실패"

# 공개 키
gpg --batch --export --export-options export-minimal "$key" >"$tmp/key.pgp" || die "공개 키를 내보내지 못했다"
[ -s "$tmp/key.pgp" ] || die "공개 키를 내보내지 못했다: $key"
trust=${keyring:-$tmp/key.pgp}
[ -f "$trust" ] || die "--keyring이 없다: $trust"
case $trust in
/*) ;;
*) trust=$(pwd)/$trust ;; # gpgv는 상대 경로를 GNUPGHOME 안에서 찾는다
esac

# 확인. 상태 줄: VALIDSIG <지문> <날짜> <시각> <만료> <판> <예약> <공개 키 알고리즘> <해시 알고리즘> ...
check_sig() {
	gpgv --status-fd 1 --keyring "$trust" "$@" >"$tmp/status" 2>"$tmp/err" ||
		die "서명이 믿는 키로 확인되지 않는다($*): $(cat "$tmp/err")"
	if grep -Eq '^\[GNUPG:\] (BADSIG|EXPSIG|EXPKEYSIG|REVKEYSIG|ERRSIG|NO_PUBKEY)' "$tmp/status"; then
		die "서명이 좋지 않다($*): $(grep -E '^\[GNUPG:\] ' "$tmp/status" | tr '\n' ' ')"
	fi
	# shellcheck disable=SC2046 # 상태 줄을 낱말로 나눈다
	set -- $(sed -n 's/^\[GNUPG:\] VALIDSIG //p' "$tmp/status" | head -n 1)
	[ $# -ge 8 ] || die "서명 상태를 읽지 못했다"
	signer=$1 pkalgo=$7 hashalgo=$8
	[ "$hashalgo" = 10 ] || die "다이제스트가 SHA-512가 아니다(알고리즘 $hashalgo)"
	case $pkalgo in
	22 | 27) ;; # EdDSA(Ed25519), v6 Ed25519
	1)
		bits=$(gpg --batch --with-colons --fixed-list-mode --list-keys "$signer" |
			awk -F: -v f="$signer" '$1 == "pub" || $1 == "sub" { len = $3 } $1 == "fpr" && $10 == f { print len; exit }')
		[ "${bits:-0}" -ge 3072 ] || die "RSA 키가 ${bits:-?}비트다. 3072비트 이상이어야 한다"
		;;
	*) die "서명 키 알고리즘($pkalgo)은 받지 않는다. Ed25519나 RSA-3072 이상을 쓴다" ;;
	esac
}
check_sig "$tmp/InRelease"
signer_inline=$signer
check_sig "$tmp/Release.gpg" "$index/Release"
[ "$signer" = "$signer_inline" ] || die "InRelease와 Release.gpg의 서명 키가 다르다"
gpgv --keyring "$trust" --output "$tmp/inline" "$tmp/InRelease" 2>/dev/null || die "InRelease 본문을 꺼내지 못했다"
cmp -s "$tmp/inline" "$index/Release" || die "InRelease의 서명된 본문이 Release와 다르다"

cp "$tmp/key.pgp" "$index/buntos-archive-keyring.pgp"
cp "$tmp/Release.gpg" "$index/Release.gpg"
cp "$tmp/InRelease" "$index/InRelease"

printf '서명함: %s (키 %s)\n' "$index" "$signer"
grep -E '^(Date|Valid-Until):' "$index/Release" | sed 's/^/  /'
printf '다음: tools/repo/publish.sh --out %s\n' "$out"

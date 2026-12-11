#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# apt 저장소 도구(tools/repo/build.py, sign.sh, publish.sh, client/)의 시험(2026-12-12). 대역 꾸러미와 임시 키(임시
# GNUPGHOME)로 진짜 apt-ftparchive·gpg·apt-get·git을 돌린다. 네트워크는 쓰지 않는다(apt는 file:, 원격은 로컬 bare 저장소).
# 1) 만들기: 목록·Release 필드, by-hash, 같은 입력이면 같은 사이트, 아키텍처 all
# 2) 서명: 부키로 서명, 믿는 키와 다른 키·RSA-2048·짧은 키 ID 거부, sign.sh·publish.sh는 dash로
# 3) apt(통합): 받기와 고정(buntos-*는 500, 그 밖은 -1), 다른 키·서명 없음·고친 목록·고친 꾸러미·지난 Valid-Until 거부,
#    낡은 InRelease를 받은 기기도 지난 판 by-hash로 갱신되고 두 판 전 것은 남기지 않음
# 4) 이어 내기: 지난 사이트 확인(다른 키, 고친 꾸러미·목록), 바뀐 것 없으면 안 냄(3), --refresh, 갈래마다 세 판, 커널 갈래와
#    메타 꾸러미, 같은 판 다른 바이트, 낮은 판, 같은 판 묶음 빠짐, dirty·shallow·에포크·이름·아키텍처 거부
# 5) 올리기: 처음(gh-pages 없음), 커밋 하나짜리 새 이력, 그 사이 다른 발행(lease), 묻기, 올리기 전 확인(고친 꾸러미,
#    목록 밖 파일, 다른 키)
# 필요한 것: python3, dpkg-deb, apt-utils(apt-ftparchive), apt-get, gpg, gpgv, git, dash. root가 아니어도 돈다.
# 사용법: tools/repo/test.sh   (KEEP=1이면 임시 디렉터리를 남긴다)
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀고, 그 안에서 읽는 값은 안 쓰는 것처럼 보인다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
for t in python3 dpkg-deb apt-ftparchive apt-get apt-cache gpg gpgv git dash xz; do
	command -v "$t" >/dev/null || { echo "$t이 없다" >&2; exit 1; }
done
work=$(mktemp -d)
export GNUPGHOME=$work/gnupg
cleanup() {
	gpgconf --kill gpg-agent >/dev/null 2>&1 || true
	if [[ -n ${KEEP:-} ]]; then echo "남김: $work" >&2; else rm -rf "$work"; fi
}
trap cleanup EXIT
mkdir -m 0700 "$GNUPGHOME"
export GIT_CONFIG_GLOBAL=$work/gitconfig GIT_CONFIG_NOSYSTEM=1
git config --global user.name test
git config --global user.email test@buntos.invalid
git config --global init.defaultBranch main

pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }
_cond() { eval "$1"; }
check() {
	local _ok=0
	_cond "$2" || _ok=1
	if [[ $_ok == 0 ]]; then ok "$1"; else bad "$1 ($2)"; fi
}
# fails <글자> <명령...>: 0이 아니고 출력에 그 글자가 있어야 한다
fails() {
	local want=$1 rc=0
	shift
	"$@" >"$work/fail.out" 2>&1 || rc=$?
	[[ $rc != 0 ]] && grep -qF -- "$want" "$work/fail.out"
}

build() { python3 "$here/build.py" "$@"; }
now=$(date +%s)

# 키: A는 기기가 믿는 키(주 키는 인증만, 서명은 부키. 맥에서 만들 꼴과 같다), B는 다른 키, R은 RSA-2048
newkey() { # newkey <이름> <알고리즘> <쓰임>
	gpg --batch --passphrase '' --quick-gen-key "buntOS test $1" "$2" "$3" never 2>/dev/null
	gpg --batch --with-colons --list-keys "buntOS test $1" | awk -F: '$1 == "fpr" { print $10; exit }'
}
A=$(newkey A ed25519 cert)
gpg --batch --passphrase '' --quick-add-key "$A" ed25519 sign never 2>/dev/null
B=$(newkey B ed25519 sign)
R=$(newkey R rsa2048 sign)
gpg --batch --export "$A" >"$work/keyA.pgp"
gpg --batch --export "$B" >"$work/keyB.pgp"

# 대역 꾸러미
debs=$work/debs
mkdir -p "$debs"
mkdeb() { # mkdeb <이름> <판> <아키텍처> <내용> [Depends]
	local d=$work/pkg/$1-$2-$3
	rm -rf "$d"
	mkdir -p "$d/DEBIAN" "$d/usr/share/buntos-test"
	printf '%s\n' "$4" >"$d/usr/share/buntos-test/$1"
	touch -d "@$((now - RANDOM))" "$d/usr/share/buntos-test/$1" # 시각은 내용 비교에 들지 않아야 한다
	{
		printf 'Package: %s\nVersion: %s\nArchitecture: %s\n' "$1" "$2" "$3"
		printf 'Maintainer: buntOS contributors <noreply@buntos.invalid>\n'
		[[ -n ${5:-} ]] && printf 'Depends: %s\n' "$5"
		printf 'Description: test\n'
	} >"$d/DEBIAN/control"
	dpkg-deb --root-owner-group -Zxz --build "$d" "$debs/$1_$2_$3.deb" >/dev/null
	echo "$debs/$1_$2_$3.deb"
}
# 넷 묶음: comps <판> <내용> → .deb 경로 넷
comps() {
	mkdeb buntos-agent "$1" arm64 "agent $2"
	mkdeb buntos-face "$1" arm64 "face $2"
	mkdeb buntos-foot "$1" arm64 "foot $2"
	mkdeb buntos-desktop "$1" arm64 "desktop $2" \
		"buntos-agent (= $1), buntos-face (= $1), buntos-foot (= $1), libc6 (>= 2.39)"
}
V1=0.1.0+r1.g000000000001 V2=0.1.0+r2.g000000000002 V3=0.1.0+r3.g000000000003
V4=0.1.0+r4.g000000000004 V5=0.1.0+r5.g000000000005
mapfile -t c1 < <(comps "$V1" one)

# apt 손님: 임시 루트에 sources(client 틀)와 고정 설정
client() { # client <디렉터리> <저장소 주소> <믿는 키>
	local c=$1
	rm -rf "$c"
	mkdir -p "$c/etc/apt/sources.list.d" "$c/etc/apt/preferences.d" "$c/etc/apt/apt.conf.d" \
		"$c/var/lib/apt/lists/partial" "$c/var/cache/apt/archives/partial" "$c/var/lib/dpkg" "$c/dl"
	: >"$c/var/lib/dpkg/status"
	sed "s|@URI@|$2|; s|/usr/share/keyrings/buntos-archive-keyring.pgp|$3|" "$here/client/buntos.sources.in" \
		>"$c/etc/apt/sources.list.d/buntos.sources"
	cp "$here/client/buntos.pref" "$c/etc/apt/preferences.d/"
	cat >"$c/apt.conf" <<-EOF
		Dir "$c/";
		Dir::State::status "$c/var/lib/dpkg/status";
		APT::Architecture "arm64";
		APT::Architectures { "arm64"; };
		Debug::NoLocking "true";
		APT::Sandbox::User "$(id -un)";
		Acquire::Languages "none";
		Acquire::http::Proxy "DIRECT";
	EOF
}
apt_in() { # apt_in <손님> <명령...>
	local c=$1
	shift
	env -u http_proxy -u https_proxy -u HTTP_PROXY -u HTTPS_PROXY APT_CONFIG="$c/apt.conf" "$@"
}
update_ok() { # 오류(E:·W:) 없이 갱신
	apt_in "$1" apt-get update >"$work/apt.out" 2>&1 && ! grep -qE '^(E|W):' "$work/apt.out"
}
update_err() { # update_err <손님> <글자>: 갱신이 그 글자로 실패
	local rc=0
	apt_in "$1" apt-get update >"$work/apt.out" 2>&1 || rc=$?
	[[ $rc != 0 ]] && grep -qF -- "$2" "$work/apt.out"
}
candidate() { apt_in "$1" apt-cache policy "$2" | awk '/Candidate:/ { print $2 }'; }
field() { sed -n "s/^$2: //p" "$1"; }
rel=apt/dists/forky/Release

echo "1) 만들기"
build --site "$work/s1" --previous - --now "$now" "${c1[@]}" 2>"$work/b.err"
check "처음 사이트를 만든다" '[[ -f $work/s1/$rel && -f $work/s1/.nojekyll ]]'
check "꾸러미 넷이 pool에" '[[ $(find "$work/s1/apt/pool" -name "*.deb" | wc -l) == 4 ]]'
pk=$work/s1/apt/dists/forky/main/binary-arm64/Packages
check "arm64 목록에 넷, amd64는 빈 목록" '[[ $(grep -c "^Package:" "$pk") == 4 && ! -s $work/s1/apt/dists/forky/main/binary-amd64/Packages ]]'
check "목록은 이름 순" '[[ $(grep "^Package:" "$pk" | sort -c && echo y) == y ]]'
check "Origin·Label·Suite·Codename" '[[ $(field "$work/s1/$rel" Origin) == buntOS && $(field "$work/s1/$rel" Label) == buntOS-TB375FC && $(field "$work/s1/$rel" Suite) == forky && $(field "$work/s1/$rel" Codename) == forky ]]'
check "Date는 --now, Valid-Until은 60일 뒤" '[[ $(date -ud "$(field "$work/s1/$rel" Date)" +%s) == "$now" && $(date -ud "$(field "$work/s1/$rel" Valid-Until)" +%s) == $((now + 60 * 86400)) ]]'
check "MD5·SHA1 없이 SHA256·SHA512" '! grep -qE "^(MD5Sum|SHA1):" "$work/s1/$rel" && grep -q "^SHA256:" "$work/s1/$rel" && grep -q "^SHA512:" "$work/s1/$rel" && ! grep -qE "^(MD5sum|SHA1):" "$pk"'
check "Acquire-By-Hash와 by-hash 파일" '[[ $(field "$work/s1/$rel" Acquire-By-Hash) == yes && -f $work/s1/apt/dists/forky/main/binary-arm64/by-hash/SHA256/$(sha256sum "$pk.xz" | cut -d" " -f1) ]]'
check "publish 정보: 처음 발행" '[[ $(cat "$work/s1/.buntos-publish") == $'"'"'previous=none\nsuite=forky'"'"' ]]'
build --site "$work/s1b" --previous - --now "$now" "${c1[3]}" "${c1[2]}" "${c1[1]}" "${c1[0]}" 2>/dev/null
check "같은 입력이면 같은 사이트(꾸러미 순서가 달라도)" 'diff -r "$work/s1" "$work/s1b" >/dev/null'
mkdir -p "$work/full"
touch "$work/full/x"
check "--site가 비어 있지 않으면 멈춘다" 'fails "비어 있지 않다" build --site "$work/full" --previous - "${c1[@]}"'
check "--site 부모가 없으면 멈춘다" 'fails "부모 디렉터리" build --site "$work/no/such" --previous - "${c1[@]}"'
all=$(mkdeb buntos-wallpapers-test 1.0 all "w")
build --site "$work/sall" --previous - --now "$now" "$all" 2>/dev/null
check "아키텍처 all은 두 목록 모두에" '[[ $(grep -c "^Package: buntos-wallpapers-test" "$work/sall/apt/dists/forky/main/binary-arm64/Packages") == 1 && $(grep -c "^Package: buntos-wallpapers-test" "$work/sall/apt/dists/forky/main/binary-amd64/Packages") == 1 ]]'

echo "2) 서명"
check "부키로 서명(dash)" 'dash "$here/sign.sh" --site "$work/s1" --key "$A" >/dev/null 2>"$work/sign.err"'
check "InRelease·Release.gpg·공개 키" '[[ -f $work/s1/apt/dists/forky/InRelease && -f $work/s1/apt/dists/forky/Release.gpg && -s $work/s1/apt/buntos-archive-keyring.pgp ]]'
check "믿는 키로 InRelease 확인" 'gpgv --keyring "$work/keyA.pgp" "$work/s1/apt/dists/forky/InRelease" 2>/dev/null'
check "SHA-512 다이제스트" 'gpgv --status-fd 1 --keyring "$work/keyA.pgp" "$work/s1/apt/dists/forky/InRelease" 2>/dev/null | awk "/VALIDSIG/ { print \$10 }" | grep -x 10 >/dev/null'
check "--keyring과 다른 키로 서명하면 멈춘다" 'fails "믿는 키로 확인되지 않는다" dash "$here/sign.sh" --site "$work/s1b" --key "$B" --keyring "$work/keyA.pgp"'
check "확인에 실패한 서명은 사이트에 남지 않는다" '[[ ! -e $work/s1b/apt/dists/forky/InRelease && ! -e $work/s1b/apt/dists/forky/Release.gpg ]]'
check "RSA-2048은 받지 않는다" 'fails "3072" dash "$here/sign.sh" --site "$work/s1b" --key "$R"'
check "짧은 키 ID는 받지 않는다" 'fails "지문 전체" dash "$here/sign.sh" --site "$work/s1b" --key "${A: -16}"'
check "build.py가 만들지 않은 사이트는 멈춘다" 'fails "suite를 읽지 못했다" dash "$here/sign.sh" --site "$work/full" --key "$A"'

echo "3) apt"
c=$work/client
client "$c" "file://$work/s1/apt" "$work/keyA.pgp"
check "apt-get update" 'update_ok "$c"'
check "후보는 저장소의 판" '[[ $(candidate "$c" buntos-desktop) == "$V1" ]]'
check "buntos-*는 우선순위 500" 'apt_in "$c" apt-cache policy buntos-agent | grep "$V1 500" >/dev/null'
check "apt-get download가 해시를 맞춰 받는다" '(cd "$c/dl" && apt_in "$c" apt-get download buntos-agent >/dev/null 2>&1) && cmp -s "$c/dl/buntos-agent_${V1}_arm64.deb" "${c1[0]}"'
client "$work/cB" "file://$work/s1/apt" "$work/keyB.pgp"
check "다른 키를 믿는 기기는 거부" 'update_err "$work/cB" "NO_PUBKEY" && [[ -z $(candidate "$work/cB" buntos-desktop) || $(candidate "$work/cB" buntos-desktop) == "(none)" ]]'
cp -a "$work/s1" "$work/sU"
rm "$work/sU/apt/dists/forky/InRelease" "$work/sU/apt/dists/forky/Release.gpg"
client "$work/cU" "file://$work/sU/apt" "$work/keyA.pgp"
check "서명 없는 저장소는 거부" 'update_err "$work/cU" "is not signed"'
cp -a "$work/s1" "$work/sT"
for f in "$work/sT/apt/dists/forky/main/binary-arm64/Packages"{,.xz} "$work/sT"/apt/dists/forky/main/binary-arm64/by-hash/*/*; do
	printf 'Package: evil\n\n' >>"$f"
done
client "$work/cT" "file://$work/sT/apt" "$work/keyA.pgp"
check "서명 뒤 고친 목록은 거부" '! update_ok "$work/cT" && grep -qE "Hash Sum mismatch|unexpected size" "$work/apt.out"'
cp -a "$work/s1" "$work/sD"
printf 'x' >>"$work/sD/apt/pool/main/buntos-agent/buntos-agent_${V1}_arm64.deb"
client "$work/cD" "file://$work/sD/apt" "$work/keyA.pgp"
update_ok "$work/cD" || true
check "서명 뒤 고친 꾸러미는 받지 않는다" '! (cd "$work/cD/dl" && apt_in "$work/cD" apt-get download buntos-agent >"$work/apt.out" 2>&1) && grep -qE "Hash Sum mismatch|unexpected size|Size mismatch" "$work/apt.out"'
build --site "$work/sE" --previous - --now "$((now - 3 * 86400))" --valid-days 1 "${c1[@]}" 2>/dev/null
dash "$here/sign.sh" --site "$work/sE" --key "$A" >/dev/null
client "$work/cE" "file://$work/sE/apt" "$work/keyA.pgp"
check "Valid-Until이 지난 Release는 거부" 'update_err "$work/cE" "expired"'
# 고정: 같은 Origin·Label의 buntos-* 아닌 꾸러미는 깔지 않는다(build.py는 이런 꾸러미를 받지 않으므로 손으로 만든다)
mp=$work/sP/apt
mkdir -p "$mp/pool/main/x" "$mp/dists/forky/main/binary-arm64"
cp "$(mkdeb libbuntos-test1 9.9 arm64 x)" "$mp/pool/main/x/"
cp "${c1[0]}" "$mp/pool/main/x/"
(cd "$mp" && apt-ftparchive --arch arm64 packages pool/main >dists/forky/main/binary-arm64/Packages)
(cd "$mp/dists/forky" && apt-ftparchive -o APT::FTPArchive::Release::Origin=buntOS -o APT::FTPArchive::Release::Label=buntOS-TB375FC \
	-o APT::FTPArchive::Release::Suite=forky -o APT::FTPArchive::Release::Codename=forky release . >"$work/Release.p" && mv "$work/Release.p" Release)
gpg --batch --yes --local-user "$A" --digest-algo SHA512 --clearsign -o "$mp/dists/forky/InRelease" "$mp/dists/forky/Release" 2>/dev/null
client "$work/cP" "file://$mp" "$work/keyA.pgp"
update_ok "$work/cP" || true
check "고정: buntos-* 아닌 꾸러미는 -1, buntos-*는 500" 'apt_in "$work/cP" apt-cache policy libbuntos-test1 | grep "9.9 -1" >/dev/null && [[ $(candidate "$work/cP" libbuntos-test1) == "(none)" ]] && [[ $(candidate "$work/cP" buntos-agent) == "$V1" ]]'

echo "4) 이어 내기"
mapfile -t c2 < <(comps "$V2" two)
cp -a "$work/s1" "$work/p1"
build --site "$work/s2" --previous "$work/p1" --keyring "$work/keyA.pgp" --now "$((now + 60))" "${c2[@]}" 2>"$work/b.err"
check "두 번째 판을 더한다" '[[ $(grep -c "^Package:" "$work/s2/apt/dists/forky/main/binary-arm64/Packages") == 8 ]]'
check "publish 정보: 지난 사이트가 git이 아니면 unknown" 'grep -qx "previous=unknown" "$work/s2/.buntos-publish"'
check "by-hash는 이번 판과 지난 판" '[[ -f $work/s2/apt/dists/forky/main/binary-arm64/by-hash/SHA256/$(sha256sum "$work/s1/apt/dists/forky/main/binary-arm64/Packages.xz" | cut -d" " -f1) && $(ls "$work/s2/apt/dists/forky/main/binary-arm64/by-hash/SHA256" | wc -l) == 4 ]]'
dash "$here/sign.sh" --site "$work/s2" --key "$A" >/dev/null
# 낡은 InRelease: CDN이 s1의 InRelease를 내 주는 동안 s2가 올라간 경우
cp -a "$work/s2" "$work/sS"
cp "$work/s1/apt/dists/forky/InRelease" "$work/sS/apt/dists/forky/InRelease"
client "$work/cS" "file://$work/sS/apt" "$work/keyA.pgp"
check "낡은 InRelease를 받아도 지난 판 by-hash로 갱신" 'update_ok "$work/cS" && [[ $(candidate "$work/cS" buntos-desktop) == "$V1" ]]'
c3=("${c2[@]/$V2/$V3}")
for i in 0 1 2; do cp "$(mkdeb "$(basename "${c2[$i]}" | cut -d_ -f1)" "$V3" arm64 "$(sed -n 1p "$work/pkg/$(basename "${c2[$i]}" | cut -d_ -f1)-$V2-arm64/usr/share/buntos-test/"*)")" /dev/null; done
mapfile -t c3 < <(comps "$V3" two)
rc=0
build --site "$work/s3" --previous "$work/s2" --keyring "$work/keyA.pgp" "${c3[@]}" 2>"$work/b.err" || rc=$?
check "내용이 같은 새 판은 내지 않는다(3)" '[[ $rc == 3 && ! -e $work/s3 ]] && grep -q "바뀐 것 없어 안 냄" "$work/b.err"'
build --site "$work/s3r" --previous "$work/s2" --keyring "$work/keyA.pgp" --refresh --now "$((now + 120))" "${c3[@]}" 2>/dev/null
check "--refresh는 날짜만 새로" '[[ $(grep -c "^Package:" "$work/s3r/apt/dists/forky/main/binary-arm64/Packages") == 8 && $(date -ud "$(field "$work/s3r/$rel" Date)" +%s) == $((now + 120)) ]] && cmp -s "$work/s3r/apt/dists/forky/main/binary-arm64/Packages" "$work/s2/apt/dists/forky/main/binary-arm64/Packages"'
check "--refresh는 처음 발행에 쓰지 않는다" 'fails "지난 사이트가 있을 때만" build --site "$work/x1" --previous - --refresh'
check "이미 낸 꾸러미만 주면 3" 'rc=0; build --site "$work/x2" --previous "$work/s2" --keyring "$work/keyA.pgp" "${c2[@]}" 2>/dev/null || rc=$?; [[ $rc == 3 ]]'
mapfile -t c3 < <(comps "$V3" three)
build --site "$work/s3" --previous "$work/s2" --keyring "$work/keyA.pgp" "${c3[@]}" 2>/dev/null
dash "$here/sign.sh" --site "$work/s3" --key "$A" >/dev/null
mapfile -t c4 < <(comps "$V4" four)
build --site "$work/s4" --previous "$work/s3" --keyring "$work/keyA.pgp" "${c4[@]}" 2>"$work/b.err"
check "갈래마다 가장 새 세 판만" '[[ $(grep -c "^Package: buntos-desktop" "$work/s4/apt/dists/forky/main/binary-arm64/Packages") == 3 && ! -e $work/s4/apt/pool/main/buntos-desktop/buntos-desktop_${V1}_arm64.deb && -e $work/s4/apt/pool/main/buntos-desktop/buntos-desktop_${V4}_arm64.deb ]] && grep -q "뺌(--keep 3): buntos-desktop $V1" "$work/b.err"'
check "by-hash는 두 판 전 것을 남기지 않는다" '[[ $(ls "$work/s4/apt/dists/forky/main/binary-arm64/by-hash/SHA256" | wc -l) == 4 && ! -e $work/s4/apt/dists/forky/main/binary-arm64/by-hash/SHA256/$(sha256sum "$work/s2/apt/dists/forky/main/binary-arm64/Packages.xz" | cut -d" " -f1) ]]'
check "--keep 1" 'build --site "$work/sk1" --previous "$work/s3" --keyring "$work/keyA.pgp" --keep 1 "${c4[@]}" 2>/dev/null && [[ $(grep -c "^Package:" "$work/sk1/apt/dists/forky/main/binary-arm64/Packages") == 4 ]]'
# 커널: 이름마다 다른 갈래(buntos-tb375fc-kernel-<n>)와 메타 꾸러미
ks=()
for n in 386 387 388 389; do
	ks+=("$(mkdeb "buntos-tb375fc-kernel-$n" "7.2.12-$n" arm64 "k$n" kmod)")
	ks+=("$(mkdeb buntos-tb375fc-kernel "7.2.12-$n" arm64 "m$n" "buntos-tb375fc-kernel-$n")")
done
build --site "$work/sK" --previous - "${ks[@]}" 2>"$work/b.err"
kp=$work/sK/apt/dists/forky/main/binary-arm64/Packages
check "커널 갈래는 가장 새 세 빌드, 메타 꾸러미는 따로 세 판" '[[ $(grep -c "^Package: buntos-tb375fc-kernel-" "$kp") == 3 && $(grep -c "^Package: buntos-tb375fc-kernel$" "$kp") == 3 ]] && ! grep -q "kernel-386" "$kp"'
check "메타가 기대는 커널을 빼면 멈춘다" 'fails "의존이 풀리지 않는다" build --site "$work/x3" --previous - --keep 1 "${ks[@]:0:6}" "$(mkdeb buntos-tb375fc-kernel 7.2.12-390 arm64 m390 "buntos-tb375fc-kernel-387")"'
check "같은 판인데 바이트가 다르면 멈춘다" 'fails "바이트가 다르다" build --site "$work/x4" --previous "$work/s3" --keyring "$work/keyA.pgp" "$(mkdeb buntos-agent "$V3" arm64 "other")"'
mkdeb buntos-agent "$V3" arm64 "three" >/dev/null # 되돌림
check "같은 꾸러미를 두 번, 바이트가 다르면 멈춘다" 'a1=$(mkdeb buntos-x 1 arm64 a); cp "$a1" "$work/a1.deb"; a2=$(mkdeb buntos-x 1 arm64 b); fails "두 번 주어졌고" build --site "$work/x5" --previous - "$work/a1.deb" "$a2"'
check "이미 낸 판보다 낮으면 멈춘다" 'fails "보다 낮다" build --site "$work/x6" --previous "$work/s3" --keyring "$work/keyA.pgp" "$(mkdeb buntos-agent 0.0.9 arm64 low)"'
mapfile -t c5 < <(comps "$V5" five)
check "같은 판 묶음이 빠지면 멈춘다" 'fails "같은 판으로 기대는 꾸러미가 빠졌다" build --site "$work/x7" --previous "$work/s3" --keyring "$work/keyA.pgp" "${c5[3]}" "${c5[0]}"'
check "dirty 판은 내지 않는다" 'fails "커밋하지 않은" build --site "$work/x8" --previous - "$(mkdeb buntos-x 1.0+r1.gabc+dirty arm64 d)"'
check "shallow 판은 내지 않는다" 'fails "얕은 클론" build --site "$work/x8" --previous - "$(mkdeb buntos-x 1.0+r0.gabc+shallow arm64 d)"'
check "에포크는 받지 않는다" 'fails "에포크" build --site "$work/x8" --previous - "$(mkdeb buntos-x 1:1.0 arm64 d)"'
check "buntos-* 아닌 이름은 받지 않는다" 'fails "buntos-*가 아니다" build --site "$work/x8" --previous - "$(mkdeb libc6 9 arm64 d)"'
check "다른 아키텍처는 받지 않는다" 'fails "이 저장소에 없다" build --site "$work/x8" --previous - "$(mkdeb buntos-x 1 i386 d)"'
# 지난 사이트 확인
check "지난 사이트를 믿는 키가 없으면 멈춘다" 'fails "공개 키가 없다" build --site "$work/x9" --previous "$work/s1" --keyring "$work/none.pgp" "${c2[@]}"'
check "지난 사이트가 다른 키로 서명됐으면 멈춘다" 'fails "gpgv 실패" build --site "$work/x9" --previous "$work/s1" --keyring "$work/keyB.pgp" "${c2[@]}"'
check "지난 사이트의 꾸러미가 바뀌었으면 멈춘다" 'fails "서명된 목록과 맞지 않는다" build --site "$work/x9" --previous "$work/sD" --keyring "$work/keyA.pgp" "${c2[@]}"'
check "지난 사이트의 목록이 바뀌었으면 멈춘다" 'fails "서명된 Release와 맞지 않는다" build --site "$work/x9" --previous "$work/sT" --keyring "$work/keyA.pgp" "${c2[@]}"'
build --site "$work/s1u" --previous - "${c1[@]}" 2>/dev/null
check "지난 사이트가 서명 전이면 멈춘다" 'fails "InRelease가 없다" build --site "$work/x9" --previous "$work/s1u" --keyring "$work/keyA.pgp" "${c2[@]}"'

echo "5) 올리기"
remote=$work/remote.git
git init -q --bare "$remote"
publish() { dash "$here/publish.sh" "$@"; }
check "터미널이 아니면 --yes가 있어야 한다" 'fails "--yes" publish --site "$work/s1" --remote "$remote" --keyring "$work/keyA.pgp" </dev/null'
check "그때는 올리지 않는다" '! git -C "$remote" rev-parse -q --verify refs/heads/gh-pages >/dev/null'
check "처음 올리기" 'publish --site "$work/s1" --remote "$remote" --keyring "$work/keyA.pgp" --yes >/dev/null'
check "gh-pages는 커밋 하나, .nojekyll 있고 .buntos-publish 없음" '[[ $(git -C "$remote" rev-list --count gh-pages) == 1 ]] && git -C "$remote" cat-file -e gh-pages:.nojekyll && ! git -C "$remote" cat-file -e gh-pages:.buntos-publish 2>/dev/null && git -C "$remote" cat-file -e gh-pages:apt/dists/forky/InRelease'
check "올린 트리는 사이트와 같다" 'git clone -q -b gh-pages "$remote" "$work/g1" && diff -r -x .git -x .buntos-publish "$work/s1" "$work/g1" >/dev/null'
# 같은 사이트를 같은 초에 다시 올리면 커밋까지 같아 아무 일도 없으므로, 내용이 다른 처음 발행 사이트로 본다
build --site "$work/s1n" --previous - "${c2[@]}" 2>/dev/null
dash "$here/sign.sh" --site "$work/s1n" --key "$A" >/dev/null
check "처음 발행인데 gh-pages가 이미 있으면 멈춘다" 'fails "올리지 못했다" publish --site "$work/s1n" --remote "$remote" --keyring "$work/keyA.pgp" --yes'
first=$(git -C "$remote" rev-parse gh-pages)
build --site "$work/n2" --previous "$work/g1" --keyring "$work/keyA.pgp" "${c2[@]}" 2>/dev/null
dash "$here/sign.sh" --site "$work/n2" --key "$A" >/dev/null
check "publish 정보: 지난 커밋" 'grep -qx "previous=$first" "$work/n2/.buntos-publish"'
build --site "$work/n2b" --previous "$work/g1" --keyring "$work/keyA.pgp" "${c3[@]}" 2>/dev/null
dash "$here/sign.sh" --site "$work/n2b" --key "$A" >/dev/null
cp -a "$work/n2" "$work/nT"
printf 'x' >>"$work/nT/apt/pool/main/buntos-agent/buntos-agent_${V2}_arm64.deb"
check "올리기 전: 고친 꾸러미" 'fails "목록과 맞지 않는다" publish --site "$work/nT" --remote "$remote" --keyring "$work/keyA.pgp" --yes'
cp -a "$work/n2" "$work/nX"
cp "${c1[0]}" "$work/nX/apt/pool/main/buntos-agent/stray.deb"
check "올리기 전: 목록 밖 파일" 'fails "목록 밖 파일" publish --site "$work/nX" --remote "$remote" --keyring "$work/keyA.pgp" --yes'
check "올리기 전: 다른 키" 'fails "믿는 키로 확인되지 않는다" publish --site "$work/n2" --remote "$remote" --keyring "$work/keyB.pgp" --yes'
check "올리기 전: 지난 사이트가 git이 아니면 멈춘다" 'fails "git 체크아웃이 아니어서" publish --site "$work/s2" --remote "$remote" --keyring "$work/keyA.pgp" --yes'
check "두 번째 올리기" 'publish --site "$work/n2" --remote "$remote" --keyring "$work/keyA.pgp" --yes >/dev/null'
check "새 이력도 커밋 하나" '[[ $(git -C "$remote" rev-list --count gh-pages) == 1 && $(git -C "$remote" rev-parse gh-pages) != "$first" ]] && git -C "$remote" cat-file -e "gh-pages:apt/pool/main/buntos-agent/buntos-agent_${V2}_arm64.deb"'
check "그 사이 다른 발행이 있었으면 멈춘다(lease)" 'fails "올리지 못했다" publish --site "$work/n2b" --remote "$remote" --keyring "$work/keyA.pgp" --yes'
check "원격 이름으로도 올린다" 'git init -q "$work/code" && git -C "$work/code" remote add pages "$remote" && build --site "$work/n3" --previous "$(git clone -q -b gh-pages "$remote" "$work/g2" && echo "$work/g2")" --keyring "$work/keyA.pgp" "${c3[@]}" 2>/dev/null && dash "$here/sign.sh" --site "$work/n3" --key "$A" >/dev/null && (cd "$work/code" && GIT_DIR=$work/code/.git dash "$here/publish.sh" --site "$work/n3" --remote "$remote" --keyring "$work/keyA.pgp" --yes >/dev/null)'

echo "6) 정적 검사"
check "sign.sh·publish.sh는 POSIX sh" 'dash -n "$here/sign.sh" && dash -n "$here/publish.sh"'
if command -v shellcheck >/dev/null; then
	check "shellcheck" 'shellcheck -s sh "$here/sign.sh" "$here/publish.sh" && shellcheck "$here/test.sh"'
fi

echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

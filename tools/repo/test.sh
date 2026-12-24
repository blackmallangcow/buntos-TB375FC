#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# apt 저장소 도구(tools/repo/build.py, sign.sh, publish.sh, client/)의 시험(2026-12-11). 대역 꾸러미, 임시 키(임시
# GNUPGHOME), 가짜 gh(GitHub Release를 로컬 디렉터리로 흉내 냄)로 진짜 apt-ftparchive·gpg·apt-get을 돌린다.
# 네트워크는 쓰지 않는다. apt와 publish.sh의 받아 보기(curl)는 가짜 Release 디렉터리를 file:로 본다(기기의
# https://github.com/<저장소>/releases/download/와 같은 꼴). curl은 부른 주소를 gh 기록에 남기는 대역을 거친다.
# 1) 만들기: 색인 필드, 새 꾸러미 Filename(<태그>/<파일>), 내용 해시 필드, 같은 입력이면 같은 묶음, 아키텍처 all
# 2) 서명: 부키로 서명, 믿는 키와 다른 키·RSA-2048·짧은 키 ID 거부, 확인에 실패한 서명은 남지 않음
# 3) 올리기와 apt(통합): 처음 발행, 받기와 고정(buntos-*는 500, 그 밖은 -1), 다른 키·서명 없음·고친 목록·고친 꾸러미·
#    지난 Valid-Until 거부, 평평한 저장소 경고 없음
# 4) 이어 내기: 지난 색인 확인(다른 키, SHA-1 서명, 고친 Packages, 이상한 Filename, 다른 저장소), 바뀐 것 없으면 안 냄(3), --refresh,
#    갈래마다 세 판과 지울 꾸러미 Release, 커널 갈래와 메타 꾸러미, 같은 판 다른 바이트, 낮은 판, 같은 판 묶음 빠짐,
#    dirty·shallow·에포크·~·이름·아키텍처 거부, 외부 크레이트 고지가 없는 자체 컴포넌트 꾸러미 거부
# 5) 올리기: 차례(초안 → 자산 맞대기 → 공개 → 색인, InRelease 맨 끝 → 옛 Release 지우기), 그 사이 다른 발행, 묻기,
#    올리기 전 확인(고친 꾸러미, 목록 밖 파일, 다른 키), GitHub가 자산 이름을 바꾸면 초안을 지우고 멈춤, 태그 커밋,
#    중간에 멈춘 발행 이어 가기(--resume), immutable releases(켜져 있거나 못 읽으면 색인 Release를 만들지 않음, 잠긴
#    색인 Release면 멈춤), 색인 전에 기기 주소에서 새 꾸러미를 apt와 같은 경로(+ → %2b)로 받아 봄(못 받으면 색인을
#    바꾸지 않고 멈추고, 같은 명령으로 이어 감)
# 6) 보드 이미지: 원천·고정 설정이 client/ 틀과 같은지, 공개 키가 이 저장소 키(지문)인지
# 필요한 것: python3, dpkg-deb, apt-utils(apt-ftparchive), apt-get, gpg, gpgv, git, curl, dash. root가 아니어도 돈다.
# 사용법: tools/repo/test.sh   (KEEP=1이면 임시 디렉터리를 남긴다)
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀고, 그 안에서 읽는 값은 안 쓰는 것처럼 보인다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
src=$(cd "$here/../.." && pwd)
for t in python3 dpkg-deb apt-ftparchive apt-get apt-cache gpg gpgv git curl dash xz; do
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
git config --global safe.directory '*'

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
sign() { dash "$here/sign.sh" "$@"; }
# 기기 주소를 따로 주지 않으면 그때의 가짜 GitHub(FAKE_GH)의 공개 디렉터리다. publish.sh는 그 주소에서 새 꾸러미와
# InRelease를 받아 본다
publish() { BUNTOS_REPO_DOWNLOAD=${BUNTOS_REPO_DOWNLOAD:-file://$FAKE_GH/download} dash "$here/publish.sh" "$@"; }
# fetched_before_index <가짜 GitHub> <태그>: 그 태그를 공개한 뒤 새 .deb 넷을 받아 보고, 그다음에 색인을 올렸는지
fetched_before_index() {
	awk -v t="$2" '
		index($0, "release edit " t " ") == 1 { e = NR }
		index($0, "curl ") == 1 && index($0, "/" t "/") && /\.deb$/ { if (!c) c = NR; n++ }
		/^release (create|upload) apt / && c && !u { u = NR }
		END { exit !(e && c && u && e < c && n == 4) }' "$1/log"
}
# 시각은 한 시간 전부터 센다. apt는 Date가 미래인 Release를 아직 유효하지 않다고 거부한다
now=$(($(date +%s) - 3600))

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
key=(--keyring "$work/keyA.pgp")

# 가짜 gh. 공개된 Release는 $FAKE_GH/download/<태그>/<자산>(apt가 file:로 보는 곳), 초안은 draft/<태그>/,
# 부른 명령은 log에 한 줄씩. FAKE_GH_RENAME_PLUS=1이면 자산 이름의 +를 .으로 바꿔(GitHub의 이름 바꾸기 흉내) 두고,
# FAKE_GH_FAIL_UPLOAD=<자산>이면 그 자산을 바꿔 올리다(옛 것을 지운 뒤) 실패한다
mkdir -p "$work/bin"
cat >"$work/bin/gh" <<'EOF'
#!/bin/bash
set -euo pipefail
root=${FAKE_GH:?}
echo "$*" >>"$root/log"
if [[ $1 == api ]]; then
	case $2 in
	*/immutable-releases) # 저장소 설정(--jq .enabled). FAKE_GH_IMMUTABLE=true|false|fail(읽지 못함)
		[[ ${FAKE_GH_IMMUTABLE:-false} != fail ]] || exit 1
		echo "${FAKE_GH_IMMUTABLE:-false}"
		;;
	*/releases/tags/*) # Release 하나(--jq .immutable). FAKE_GH_LOCKED=true면 잠긴 Release
		[[ -d $root/download/${2##*/} ]] || exit 1
		echo "${FAKE_GH_LOCKED:-false}"
		;;
	*/commits/*) grep -qx "${2##*/}" "$root/commits" 2>/dev/null ;;
	*) echo "가짜 gh: 모르는 api $2" >&2; exit 2 ;;
	esac
	exit
fi
[[ $1 == release ]] || { echo "가짜 gh: 모르는 명령 $*" >&2; exit 2; }
sub=$2 tag=$3
shift 3
repo='' draft=0 pre=0 clobber=0 json='' pattern='' dir='' target='' undraft=0 files=()
while (($#)); do
	case $1 in
	--repo) repo=$2; shift 2 ;;
	--draft) draft=1; shift ;;
	--draft=false) undraft=1; shift ;;
	--prerelease) pre=1; shift ;;
	--title | --notes | --jq) shift 2 ;;
	--target) target=$2; shift 2 ;;
	--clobber) clobber=1; shift ;;
	--json) json=$2; shift 2 ;;
	--pattern) pattern=$2; shift 2 ;;
	--dir) dir=$2; shift 2 ;;
	--yes | --cleanup-tag) shift ;;
	-*) echo "가짜 gh: 모르는 선택 $1" >&2; exit 2 ;;
	*) files+=("$1"); shift ;;
	esac
done
[[ $repo == "${FAKE_GH_REPO:?}" ]] || { echo "가짜 gh: 다른 저장소 $repo" >&2; exit 1; }
where() {
	if [[ -d $root/download/$1 ]]; then echo "$root/download/$1"
	elif [[ -d $root/draft/$1 ]]; then echo "$root/draft/$1"
	else return 1; fi
}
asset() { local n=${1##*/}; [[ -z ${FAKE_GH_RENAME_PLUS:-} ]] || n=${n//+/.}; echo "$n"; }
case $sub in
view)
	d=$(where "$tag") || { echo "release not found" >&2; exit 1; }
	if [[ -n $json ]]; then for f in "$d"/*; do [[ -e $f ]] && echo "${f##*/} $(stat -c %s "$f")"; done; fi
	;;
create)
	if where "$tag" >/dev/null; then echo "already exists" >&2; exit 1; fi
	if ((draft)); then d=$root/draft/$tag; else d=$root/download/$tag; fi
	mkdir -p "$d"
	printf 'prerelease=%s\ntarget=%s\n' "$pre" "$target" >"$root/meta-$tag"
	for f in "${files[@]}"; do cp "$f" "$d/$(asset "$f")"; done
	;;
edit)
	d=$(where "$tag") || exit 1
	if ((undraft)) && [[ $d == "$root/draft/$tag" ]]; then mv "$d" "$root/download/$tag"; fi
	;;
upload)
	d=$(where "$tag") || exit 1
	for f in "${files[@]}"; do
		n=$(asset "$f")
		if [[ -e $d/$n ]]; then ((clobber)) || { echo "asset exists" >&2; exit 1; }; rm "$d/$n"; fi
		[[ $n != "${FAKE_GH_FAIL_UPLOAD:-}" ]] || { echo "upload failed" >&2; exit 1; }
		cp "$f" "$d/$n"
	done
	;;
download)
	d=$(where "$tag") || exit 1
	[[ -f $d/$pattern ]] || exit 1
	cp "$d/$pattern" "$dir/"
	;;
delete)
	d=$(where "$tag") || exit 1
	rm -rf "$d" "$root/meta-$tag"
	;;
*) exit 2 ;;
esac
EOF
chmod 0755 "$work/bin/gh"
# 가짜 curl: 진짜 curl을 부르되, FAKE_GH가 있으면 인자를 gh 기록에 "curl …"으로 남기고(차례를 한 기록에서 본다),
# FAKE_CURL_FAIL=<글자>가 인자에 들어 있으면 받지 못한 것처럼(HTTP 404의 22) 끝난다
real_curl=$(command -v curl)
cat >"$work/bin/curl" <<EOF
#!/bin/bash
[[ -z \${FAKE_GH:-} ]] || echo "curl \$*" >>"\$FAKE_GH/log"
if [[ -n \${FAKE_CURL_FAIL:-} && "\$*" == *"\$FAKE_CURL_FAIL"* ]]; then exit 22; fi
exec "$real_curl" "\$@"
EOF
chmod 0755 "$work/bin/curl"
# 기다리지 않는 sleep(PATH 앞에 두면 publish.sh의 다시 받아 보기가 바로 끝난다)
mkdir -p "$work/nosleep"
printf '#!/bin/sh\nexit 0\n' >"$work/nosleep/sleep"
chmod 0755 "$work/nosleep/sleep"
export PATH=$work/bin:$PATH FAKE_GH_REPO=test/buntos
newgh() { # newgh <디렉터리>: 빈 가짜 GitHub
	rm -rf "$1"
	mkdir -p "$1/download" "$1/draft"
	: >"$1/log"
	: >"$1/commits"
}
export FAKE_GH=$work/gh
newgh "$FAKE_GH"

# 대역 꾸러미
debs=$work/debs
mkdir -p "$debs"
# mkdeb <이름> <판> <아키텍처> <내용> [Depends]. NO_NOTICE가 있으면 외부 크레이트 고지를 넣지 않고, NOTICE_DIR(고지를 둘
# 문서 폴더 이름, 기본은 그 꾸러미)·NOTICE_TEXT(고지 내용, 빈 글이면 빈 파일)로 고지를 바꾼다
mkdeb() {
	local d=$work/pkg/$1-$2-$3
	rm -rf "$d"
	mkdir -p "$d/DEBIAN" "$d/usr/share/buntos-test"
	printf '%s\n' "$4" >"$d/usr/share/buntos-test/$1"
	# Rust 프로그램이 든 자체 컴포넌트 꾸러미에는 tools/package/build.sh처럼 외부 크레이트 고지를 넣는다
	case $1 in
	buntos-desktop | buntos-agent | buntos-face)
		if [[ -z ${NO_NOTICE:-} ]]; then
			mkdir -p "$d/usr/share/doc/${NOTICE_DIR:-$1}"
			printf '%s' "${NOTICE_TEXT-Third-party Rust crates in $1}" >"$d/usr/share/doc/${NOTICE_DIR:-$1}/THIRD-PARTY-LICENSES"
		fi
		;;
	esac
	touch -d "@$((now - RANDOM))" "$d/usr/share/buntos-test/$1" # 시각은 내용 비교에 들지 않아야 한다
	{
		printf 'Package: %s\nVersion: %s\nArchitecture: %s\n' "$1" "$2" "$3"
		printf 'Maintainer: buntOS contributors <noreply@buntos.invalid>\n'
		[[ -n ${5:-} ]] && printf 'Depends: %s\n' "$5"
		printf 'Description: test\n'
	} >"$d/DEBIAN/control"
	# 부를 때마다 다른 디렉터리에 둔다. 같은 이름·판의 꾸러미를 다시 만들어도 앞서 만든 파일을 덮지 않는다
	local o
	o=$(mktemp -d "$debs/d.XXXXXX")
	dpkg-deb --root-owner-group -Zxz --build "$d" "$o/$1_$2_$3.deb" >/dev/null
	echo "$o/$1_$2_$3.deb"
}
# 넷 묶음: comps <판> <내용> → .deb 경로 넷(agent, face, foot, desktop)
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
client() { # client <디렉터리> <저장소 주소(…/download/)> <믿는 키>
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
update_ok() { # 오류·경고(E:·W:) 없이 갱신
	apt_in "$1" apt-get update >"$work/apt.out" 2>&1 && ! grep -qE '^(E|W):' "$work/apt.out"
}
update_err() { # update_err <손님> <글자>: 갱신이 그 글자로 실패
	local rc=0
	apt_in "$1" apt-get update >"$work/apt.out" 2>&1 || rc=$?
	[[ $rc != 0 ]] && grep -qF -- "$2" "$work/apt.out"
}
candidate() { apt_in "$1" apt-cache policy "$2" | awk '/Candidate:/ { print $2 }'; }
field() { sed -n "s/^$2: //p" "$1"; }
meta() { sed -n "s/^$2=//p" "$1/.buntos-publish"; }
tag_at() { date -u -d "@$1" +pkg-%Y%m%d-%H%M%S; }
# 가짜 GitHub의 apt 색인을 지난 색인 디렉터리로(기기가 받는 것과 같은 파일)
prev_of() { # prev_of <가짜 GitHub> <디렉터리>
	rm -rf "$2"
	mkdir -p "$2"
	cp "$1/download/apt/InRelease" "$1/download/apt/Packages" "$2/"
}

echo "1) 만들기"
build --out "$work/o1" --previous - --repo test/buntos --now "$now" "${c1[@]}" 2>"$work/b.err"
t1=$(tag_at "$now")
pk=$work/o1/index/Packages rl=$work/o1/index/Release
check "처음 묶음을 만든다" '[[ -f $pk && -f $work/o1/index/Packages.xz && -f $rl ]]'
check "새 꾸러미 넷이 upload/<태그>에" '[[ $(ls "$work/o1/upload/$t1" | wc -l) == 4 ]]'
check "Filename은 <태그>/<파일>" '[[ $(grep -c "^Filename: $t1/buntos-" "$pk") == 4 ]]'
check "내용 해시 필드" '[[ $(grep -cE "^Buntos-Content: [0-9a-f]{64}$" "$pk") == 4 ]]'
check "Packages는 이름 순" '[[ $(grep "^Package:" "$pk" | sort -c && echo y) == y ]]'
check "Origin·Label·Suite apt, Codename 없음" '[[ $(field "$rl" Origin) == buntOS && $(field "$rl" Label) == buntOS-TB375FC && $(field "$rl" Suite) == apt ]] && ! grep -q "^Codename:" "$rl"'
check "Date는 --now, Valid-Until은 60일 뒤" '[[ $(date -ud "$(field "$rl" Date)" +%s) == "$now" && $(date -ud "$(field "$rl" Valid-Until)" +%s) == $((now + 60 * 86400)) ]]'
check "MD5·SHA1·by-hash 없이 SHA256·SHA512" '! grep -qE "^(MD5Sum|SHA1|Acquire-By-Hash):" "$rl" && grep -q "^SHA256:" "$rl" && grep -q "^SHA512:" "$rl" && ! grep -qE "^(MD5sum|SHA1):" "$pk"'
check "발행 정보: 저장소·처음·태그·커밋·지울 것 없음" '[[ $(meta "$work/o1" repo) == test/buntos && $(meta "$work/o1" previous) == none && $(meta "$work/o1" tag) == "$t1" && $(meta "$work/o1" commit) == 000000000001 && -z $(meta "$work/o1" delete) ]]'
build --out "$work/o1b" --previous - --repo test/buntos --now "$now" "${c1[3]}" "${c1[2]}" "${c1[1]}" "${c1[0]}" 2>/dev/null
check "같은 입력이면 같은 묶음(꾸러미 순서가 달라도)" 'diff -r "$work/o1" "$work/o1b" >/dev/null'
mkdir -p "$work/full"
touch "$work/full/x"
check "--out이 비어 있지 않으면 멈춘다" 'fails "비어 있지 않다" build --out "$work/full" --previous - "${c1[@]}"'
check "--out 부모가 없으면 멈춘다" 'fails "부모 디렉터리" build --out "$work/no/such" --previous - "${c1[@]}"'
check "--repo 꼴" 'fails "<소유자>/<이름>" build --out "$work/x0" --previous - --repo "a/b/c" "${c1[@]}"'
all=$(mkdeb buntos-wallpapers-test 1.0 all w)
amd=$(mkdeb buntos-agent "$V1" amd64 "agent one")
build --out "$work/oall" --previous - --now "$now" "$all" "$amd" "${c1[0]}" 2>/dev/null
check "아키텍처가 여럿이어도 Packages 하나" '[[ $(grep -c "^Package:" "$work/oall/index/Packages") == 3 ]]'

# 보드 꾸러미는 buntos-desktop에 같은 판으로 기댄다. 새 판에서 그것만 빠뜨리면 깐 기기가 새 buntos-desktop을 받지 못한다
board() { mkdeb buntos-test-board "$1" arm64 "board $2" "buntos-desktop (= $1)"; }
build --out "$work/obd" --previous - --now "$now" "${c1[@]}" "$(board "$V1" one)" 2>/dev/null
sign --out "$work/obd" --key "$A" >/dev/null
mapfile -t cbd < <(comps "$V2" two)
check "기대는 꾸러미의 새 판이 빠지면 멈춘다" 'fails "빠졌다: buntos-test-board $V1(arm64)" build --out "$work/obd2" --previous "$work/obd/index" "${key[@]}" --now "$((now + 60))" "${cbd[@]}"'
check "함께 주면 만든다" 'build --out "$work/obd2" --previous "$work/obd/index" "${key[@]}" --now "$((now + 60))" "${cbd[@]}" "$(board "$V2" two)" 2>/dev/null'

echo "2) 서명"
check "부키로 서명(dash)" 'sign --out "$work/o1" --key "$A" >"$work/sign.out" 2>&1'
check "서명 전에 새로 넣는 꾸러미를 보인다" 'grep -q "이번에 새로 넣는 꾸러미($t1)" "$work/sign.out" && [[ $(grep -c "^  buntos-" "$work/sign.out") == 4 ]]'
check "InRelease·Release.gpg·공개 키" '[[ -f $work/o1/index/InRelease && -f $work/o1/index/Release.gpg && -s $work/o1/index/buntos-archive-keyring.pgp ]]'
check "믿는 키로 InRelease 확인" 'gpgv --keyring "$work/keyA.pgp" "$work/o1/index/InRelease" 2>/dev/null'
check "SHA-512 다이제스트" 'gpgv --status-fd 1 --keyring "$work/keyA.pgp" "$work/o1/index/InRelease" 2>/dev/null | awk "/VALIDSIG/ { print \$10 }" | grep -x 10 >/dev/null'
check "--keyring과 다른 키로 서명하면 멈춘다" 'fails "믿는 키로 확인되지 않는다" sign --out "$work/o1b" --key "$B" --keyring "$work/keyA.pgp"'
check "확인에 실패한 서명은 남지 않는다" '[[ ! -e $work/o1b/index/InRelease && ! -e $work/o1b/index/Release.gpg ]]'
check "RSA-2048은 받지 않는다" 'fails "3072" sign --out "$work/o1b" --key "$R"'
check "짧은 키 ID는 받지 않는다" 'fails "지문 전체" sign --out "$work/o1b" --key "${A: -16}"'
check "build.py가 만들지 않은 묶음은 멈춘다" 'fails "build.py로 만든 묶음이 아니다" sign --out "$work/full" --key "$A"'

echo "3) 올리기와 apt"
dl=file://$FAKE_GH/download/
check "터미널이 아니면 --yes가 있어야 한다" 'fails "--yes" publish --out "$work/o1" "${key[@]}" </dev/null'
check "그때는 아무것도 올리지 않는다" '[[ -z $(ls "$FAKE_GH/download") ]] && ! grep -qE "^release (create|upload|edit|delete)" "$FAKE_GH/log"'
check "immutable releases가 켜져 있으면 색인 Release를 만들지 않는다" 'FAKE_GH_IMMUTABLE=true fails "immutable releases가 켜져" publish --out "$work/o1" "${key[@]}" --yes'
check "그 설정을 못 읽어도 만들지 않는다" 'FAKE_GH_IMMUTABLE=fail fails "설정을 읽지 못했다" publish --out "$work/o1" "${key[@]}" --yes'
check "그때도 아무것도 올리지 않는다" '[[ -z $(ls "$FAKE_GH/download") && -z $(ls "$FAKE_GH/draft") ]] && ! grep -qE "^release (create|upload|edit|delete)" "$FAKE_GH/log"'
check "처음 올리기" 'BUNTOS_REPO_DOWNLOAD=${dl%/} publish --out "$work/o1" "${key[@]}" --yes >"$work/p.out" 2>&1'
check "꾸러미 Release와 apt 색인이 공개됨" '[[ $(ls "$FAKE_GH/download/$t1" | wc -l) == 4 && -f $FAKE_GH/download/apt/InRelease && -f $FAKE_GH/download/apt/buntos-archive-keyring.pgp && -z $(ls "$FAKE_GH/draft") ]]'
check "꾸러미 Release는 초안으로 만들고 사전 공개" 'grep -qx "prerelease=1" "$FAKE_GH/meta-$t1" && grep -q "^release create $t1 .*--draft" "$FAKE_GH/log"'
check "차례: 초안 → 자산 맞대기 → 공개 → 색인(InRelease 맨 끝)" 'grep -E "^release " "$FAKE_GH/log" | awk "{ print \$2, \$3 }" | tr "\n" " " | grep -q "view apt view $t1 create $t1 view $t1 edit $t1 create apt upload apt upload apt upload apt upload apt upload apt upload apt " && [[ $(grep "^release upload apt" "$FAKE_GH/log" | tail -n 1) == *"/InRelease"* ]]'
check "기기 주소에서 새 InRelease 확인" 'grep -q "새 InRelease가 보인다" "$work/p.out"'
check "색인 전에 기기 주소에서 새 꾸러미를 apt와 같은 경로(+ → %2b)로 받아 본다" '[[ $(grep -cE "^curl .* file://$FAKE_GH/download/$t1/buntos-(agent|face|foot|desktop)_${V1//+/%2b}_arm64[.]deb\$" "$FAKE_GH/log") == 4 ]] && fetched_before_index "$FAKE_GH" "$t1"'
c=$work/client
client "$c" "$dl" "$work/keyA.pgp"
check "apt-get update(평평한 저장소 경고 없음)" 'update_ok "$c"'
check "후보는 저장소의 판, 우선순위 500" '[[ $(candidate "$c" buntos-desktop) == "$V1" ]] && apt_in "$c" apt-cache policy buntos-agent | grep "$V1 500" >/dev/null'
check "apt-get download가 다른 Release의 꾸러미를 해시를 맞춰 받는다" '(cd "$c/dl" && apt_in "$c" apt-get download buntos-agent >/dev/null 2>&1) && cmp -s "$c/dl/buntos-agent_${V1}_arm64.deb" "${c1[0]}"'
client "$work/cB" "$dl" "$work/keyB.pgp"
check "다른 키를 믿는 기기는 거부" 'update_err "$work/cB" "NO_PUBKEY" && [[ $(candidate "$work/cB" buntos-desktop) == "(none)" || -z $(candidate "$work/cB" buntos-desktop) ]]'
cp -a "$FAKE_GH" "$work/ghU"
rm "$work/ghU/download/apt/InRelease" "$work/ghU/download/apt/Release.gpg"
client "$work/cU" "file://$work/ghU/download/" "$work/keyA.pgp"
check "서명 없는 색인은 거부" 'update_err "$work/cU" "is not signed"'
cp -a "$FAKE_GH" "$work/ghT"
for f in "$work/ghT/download/apt/Packages"{,.xz}; do printf 'Package: evil\n\n' >>"$f"; done
client "$work/cT" "file://$work/ghT/download/" "$work/keyA.pgp"
check "서명 뒤 고친 목록은 거부" '! update_ok "$work/cT" && grep -qE "Hash Sum mismatch|unexpected size" "$work/apt.out"'
cp -a "$FAKE_GH" "$work/ghD"
printf 'x' >>"$work/ghD/download/$t1/buntos-agent_${V1}_arm64.deb"
client "$work/cD" "file://$work/ghD/download/" "$work/keyA.pgp"
update_ok "$work/cD" || true
check "서명 뒤 고친 꾸러미는 받지 않는다" '! (cd "$work/cD/dl" && apt_in "$work/cD" apt-get download buntos-agent >"$work/apt.out" 2>&1) && grep -qE "Hash Sum mismatch|unexpected size|Size mismatch" "$work/apt.out"'
newgh "$work/ghE"
build --out "$work/oE" --previous - --repo test/buntos --now "$((now - 3 * 86400))" --valid-days 1 "${c1[@]}" 2>/dev/null
sign --out "$work/oE" --key "$A" >/dev/null
FAKE_GH=$work/ghE BUNTOS_REPO_DOWNLOAD=file://$work/ghE/download publish --out "$work/oE" "${key[@]}" --yes >/dev/null 2>&1
client "$work/cE" "file://$work/ghE/download/" "$work/keyA.pgp"
check "Valid-Until이 지난 Release는 거부" 'update_err "$work/cE" "expired"'
# 고정: 같은 Origin·Label의 buntos-* 아닌 꾸러미는 깔지 않는다(build.py는 이런 꾸러미를 받지 않으므로 손으로 만든다)
mp=$work/manual
mkdir -p "$mp/apt" "$mp/pkg-x"
cp "$(mkdeb libbuntos-test1 9.9 arm64 x)" "${c1[0]}" "$mp/pkg-x/"
(cd "$mp" && apt-ftparchive packages pkg-x >apt/Packages)
(cd "$mp/apt" && apt-ftparchive -o APT::FTPArchive::Release::Origin=buntOS -o APT::FTPArchive::Release::Label=buntOS-TB375FC \
	-o APT::FTPArchive::Release::Suite=apt release . >"$work/Release.p" && mv "$work/Release.p" Release)
gpg --batch --yes --local-user "$A" --digest-algo SHA512 --clearsign -o "$mp/apt/InRelease" "$mp/apt/Release" 2>/dev/null
client "$work/cP" "file://$mp/" "$work/keyA.pgp"
update_ok "$work/cP" || true
check "고정: buntos-* 아닌 꾸러미는 -1, buntos-*는 500" 'apt_in "$work/cP" apt-cache policy libbuntos-test1 | grep "9.9 -1" >/dev/null && [[ $(candidate "$work/cP" libbuntos-test1) == "(none)" && $(candidate "$work/cP" buntos-agent) == "$V1" ]]'

echo "4) 이어 내기"
prev_of "$FAKE_GH" "$work/p1"
mapfile -t c2 < <(comps "$V2" two)
n2=$((now + 60)) t2=$(tag_at "$((now + 60))")
build --out "$work/o2" --previous "$work/p1" --repo test/buntos "${key[@]}" --now "$n2" "${c2[@]}" 2>"$work/b.err"
check "두 번째 판을 더한다(지난 꾸러미는 지난 태그 그대로)" '[[ $(grep -c "^Package:" "$work/o2/index/Packages") == 8 && $(grep -c "^Filename: $t1/" "$work/o2/index/Packages") == 4 && $(grep -c "^Filename: $t2/" "$work/o2/index/Packages") == 4 ]]'
check "발행 정보: 지난 InRelease의 SHA-256" '[[ $(meta "$work/o2" previous) == $(sha256sum "$work/p1/InRelease" | cut -d" " -f1) && $(meta "$work/o2" tag) == "$t2" ]]'
check "지난 꾸러미의 Packages 글은 그대로" 'diff <(sed -n "/^Package: buntos-agent$/,/^$/p" "$work/p1/Packages") <(sed -n "/^Package: buntos-agent$/,/^$/p" "$work/o2/index/Packages" | sed -n "1,/^$/p") >/dev/null'
mapfile -t c3same < <(comps "$V3" one)
rc=0
build --out "$work/x1" --previous "$work/p1" "${key[@]}" --repo test/buntos "${c3same[@]}" 2>"$work/b.err" || rc=$?
check "내용이 같은 새 판은 내지 않는다(3)" '[[ $rc == 3 && ! -e $work/x1 ]] && grep -q "바뀐 것 없어 안 냄" "$work/b.err"'
build --out "$work/or" --previous "$work/p1" "${key[@]}" --repo test/buntos --refresh --now "$((now + 120))" "${c3same[@]}" 2>/dev/null
check "--refresh는 날짜만 새로(올릴 꾸러미 없음)" '[[ ! -e $work/or/upload && -z $(meta "$work/or" tag) ]] && cmp -s "$work/or/index/Packages" "$work/p1/Packages" && [[ $(date -ud "$(field "$work/or/index/Release" Date)" +%s) == $((now + 120)) ]]'
check "--refresh는 처음 발행에 쓰지 않는다" 'fails "지난 색인이 있을 때만" build --out "$work/x2" --previous - --refresh'
check "이미 낸 꾸러미만 주면 3" 'rc=0; build --out "$work/x3" --previous "$work/p1" "${key[@]}" --repo test/buntos "${c1[@]}" 2>/dev/null || rc=$?; [[ $rc == 3 ]]'
check "같은 판인데 바이트가 다르면 멈춘다" 'fails "바이트가 다르다" build --out "$work/x4" --previous "$work/p1" "${key[@]}" "$(mkdeb buntos-agent "$V1" arm64 other)"'
check "같은 꾸러미를 두 번, 바이트가 다르면 멈춘다" 'fails "두 번 주어졌고" build --out "$work/x5" --previous - "$(mkdeb buntos-x 1 arm64 a)" "$(mkdeb buntos-x 1 arm64 b)"'
check "이미 낸 판보다 낮으면 멈춘다" 'fails "보다 낮다" build --out "$work/x6" --previous "$work/p1" "${key[@]}" "$(mkdeb buntos-agent 0.0.9 arm64 low)"'
mapfile -t c5 < <(comps "$V5" five)
check "같은 판 묶음이 빠지면 멈춘다" 'fails "같은 판으로 기대는 꾸러미가 빠졌다" build --out "$work/x7" --previous "$work/p1" "${key[@]}" "${c5[3]}" "${c5[0]}"'
check "dirty 판은 내지 않는다" 'fails "커밋하지 않은" build --out "$work/x8" --previous - "$(mkdeb buntos-x 1.0+r1.gabc+dirty arm64 d)"'
check "shallow 판은 내지 않는다" 'fails "얕은 클론" build --out "$work/x8" --previous - "$(mkdeb buntos-x 1.0+r0.gabc+shallow arm64 d)"'
check "에포크는 받지 않는다" 'fails "에포크" build --out "$work/x8" --previous - "$(mkdeb buntos-x 1:1.0 arm64 d)"'
check "~가 든 판은 받지 않는다(GitHub가 자산 이름의 ~를 바꾼다)" 'fails "~를 .로" build --out "$work/x8" --previous - "$(mkdeb buntos-x 1.0~rc1 arm64 d)"'
check "외부 크레이트 고지가 없는 자체 컴포넌트 꾸러미(고지를 넣기 전 커밋)는 받지 않는다" \
	'fails "라이선스 고지" build --out "$work/x8" --previous - "$(NO_NOTICE=1 mkdeb buntos-face 1.0+r1.gabc arm64 d)"'
check "고지가 다른 꾸러미의 문서 폴더에 있거나 비었어도 받지 않는다" \
	'fails "라이선스 고지" build --out "$work/x8" --previous - "$(NOTICE_DIR=buntos-agent mkdeb buntos-face 1.0+r1.gabc arm64 d)" &&
	 fails "라이선스 고지" build --out "$work/x8" --previous - "$(NOTICE_TEXT="" mkdeb buntos-face 1.0+r1.gabc arm64 d)"'
check "buntos-* 아닌 이름은 받지 않는다" 'fails "buntos-*가 아니다" build --out "$work/x8" --previous - "$(mkdeb libc6 9 arm64 d)"'
check "다른 아키텍처는 받지 않는다" 'fails "이 저장소에 없다" build --out "$work/x8" --previous - "$(mkdeb buntos-x 1 i386 d)"'
# 커널: 이름마다 다른 갈래(buntos-tb375fc-kernel-<n>)와 메타 꾸러미
ks=()
for n in 386 387 388 389; do
	ks+=("$(mkdeb "buntos-tb375fc-kernel-$n" "7.2.12-$n" arm64 "k$n" kmod)")
	ks+=("$(mkdeb buntos-tb375fc-kernel "7.2.12-$n" arm64 "m$n" "buntos-tb375fc-kernel-$n")")
done
build --out "$work/oK" --previous - "${ks[@]}" 2>/dev/null
kp=$work/oK/index/Packages
check "커널 갈래는 가장 새 세 빌드, 메타 꾸러미는 따로 세 판" '[[ $(grep -c "^Package: buntos-tb375fc-kernel-" "$kp") == 3 && $(grep -c "^Package: buntos-tb375fc-kernel$" "$kp") == 3 ]] && ! grep -q "kernel-386" "$kp"'
check "메타가 기대는 커널이 정리로 빠지면 멈춘다" 'fails "의존이 풀리지 않는다" build --out "$work/x9" --previous - --keep 1 "${ks[@]:0:6}" "$(mkdeb buntos-tb375fc-kernel 7.2.12-390 arm64 m390 "buntos-tb375fc-kernel-387")"'
# 지난 색인 확인
check "지난 색인을 믿는 키가 없으면 멈춘다" 'fails "공개 키가 없다" build --out "$work/y1" --previous "$work/p1" --keyring "$work/none.pgp" "${c2[@]}"'
check "지난 색인이 다른 키로 서명됐으면 멈춘다" 'fails "gpgv 실패" build --out "$work/y1" --previous "$work/p1" --keyring "$work/keyB.pgp" "${c2[@]}"'
cp -a "$work/p1" "$work/pT"
sed -i "s/^Size: .*/Size: 1/" "$work/pT/Packages"
check "지난 색인의 Packages가 바뀌었으면 멈춘다" 'fails "서명된 Release와 맞지 않는다" build --out "$work/y1" --previous "$work/pT" "${key[@]}" "${c2[@]}"'
mkdir -p "$work/pN"
cp "$work/p1/Packages" "$work/pN/"
check "지난 색인에 InRelease가 없으면 멈춘다" 'fails "InRelease가 없다" build --out "$work/y1" --previous "$work/pN" "${key[@]}" "${c2[@]}"'
# 서명은 맞지만 Filename이 이상하거나 다른 저장소(Suite)인 색인
badindex() { # badindex <디렉터리> <Suite> <sed 식> [다이제스트]
	mkdir -p "$1"
	sed "$3" "$work/p1/Packages" >"$1/Packages"
	(cd "$1" && apt-ftparchive -o APT::FTPArchive::Release::Origin=buntOS -o APT::FTPArchive::Release::Label=buntOS-TB375FC \
		-o "APT::FTPArchive::Release::Suite=$2" release . >"$work/Release.b")
	gpg --batch --yes --local-user "$A" --digest-algo "${4:-SHA512}" --clearsign -o "$1/InRelease" "$work/Release.b" 2>/dev/null
}
badindex "$work/pF" apt "s|^Filename: $t1/|Filename: ../|"
check "지난 색인의 Filename이 <태그>/<파일> 꼴이 아니면 멈춘다" 'fails "꼴이 아니다" build --out "$work/y1" --previous "$work/pF" "${key[@]}" "${c2[@]}"'
badindex "$work/pS" forky ""
check "Suite가 apt가 아닌 색인(다른 저장소)이면 멈춘다" 'fails "다른 저장소다" build --out "$work/y1" --previous "$work/pS" "${key[@]}" "${c2[@]}"'
badindex "$work/pW" apt "" SHA1
check "SHA-1로 서명된 색인은 받지 않는다" 'fails "약한 해시" build --out "$work/y1" --previous "$work/pW" "${key[@]}" "${c2[@]}"'

echo "5) 올리기"
sign --out "$work/o2" --key "$A" >"$work/sign2.out" 2>&1
check "서명 요약은 이번 태그의 꾸러미만 보인다(지난 판은 빼고)" 'grep -qF "꾸러미 8개" "$work/sign2.out" && [[ $(grep -c "^  buntos-" "$work/sign2.out") == 4 && $(grep -cF " $V2 arm64" "$work/sign2.out") == 4 ]]'
# 같은 지난 색인으로 만든 다른 묶음(그 사이 o2가 먼저 올라가는 경우)
mapfile -t c3 < <(comps "$V3" three)
build --out "$work/o3x" --previous "$work/p1" "${key[@]}" --repo test/buntos --now "$((now + 90))" "${c3[@]}" 2>/dev/null
sign --out "$work/o3x" --key "$A" >/dev/null
cp -a "$work/o2" "$work/o2T"
printf 'x' >>"$work/o2T/upload/$t2/buntos-agent_${V2}_arm64.deb"
check "올리기 전: 고친 꾸러미" 'fails "Packages와 맞지 않는다" publish --out "$work/o2T" "${key[@]}" --yes'
cp -a "$work/o2" "$work/o2X"
cp "${c1[0]}" "$work/o2X/upload/$t2/stray.deb"
check "올리기 전: 목록 밖 파일" 'fails "Packages 밖 파일" publish --out "$work/o2X" "${key[@]}" --yes'
check "올리기 전: 다른 키" 'fails "믿는 키로 확인되지 않는다" publish --out "$work/o2" --keyring "$work/keyB.pgp" --yes'
sign --out "$work/o1b" --key "$A" >/dev/null
check "처음 발행 묶음인데 apt 색인이 있으면 멈춘다" 'fails "이미 올라 있다" publish --out "$work/o1b" "${key[@]}" --yes'
cp -a "$FAKE_GH" "$work/ghR"
check "GitHub가 자산 이름을 바꾸면 초안을 지우고 멈춘다" 'FAKE_GH=$work/ghR FAKE_GH_RENAME_PLUS=1 fails "자산 이름" publish --out "$work/o2" "${key[@]}" --yes && [[ ! -e $work/ghR/draft/$t2 && ! -e $work/ghR/download/$t2 ]] && cmp -s "$work/ghR/download/apt/InRelease" "$FAKE_GH/download/apt/InRelease"'
cp -a "$FAKE_GH" "$work/ghL"
: >"$work/ghL/log" # 앞서 올린 기록은 지우고 이번 것만 본다
check "apt 색인 Release가 잠겼으면 아무것도 올리기 전에 멈춘다" 'FAKE_GH=$work/ghL FAKE_GH_LOCKED=true fails "잠겨" publish --out "$work/o2" "${key[@]}" --yes && [[ ! -e $work/ghL/download/$t2 && ! -e $work/ghL/draft/$t2 ]] && ! grep -qE "^release (create|upload|edit|delete)" "$work/ghL/log"'
cp -a "$FAKE_GH" "$work/ghN"
check "기기 주소에서 새 꾸러미를 받지 못하면 세 번 보고 색인을 바꾸지 않은 채 멈춘다" 'PATH=$work/nosleep:$PATH FAKE_GH=$work/ghN FAKE_CURL_FAIL=/buntos-face_ fails "받지 못했다" publish --out "$work/o2" "${key[@]}" --yes && [[ -d $work/ghN/download/$t2 && $(grep -c "^curl .*/$t2/buntos-face_" "$work/ghN/log") == 3 ]] && cmp -s "$work/ghN/download/apt/InRelease" "$FAKE_GH/download/apt/InRelease"'
check "그 뒤 같은 명령으로 이어 간다(공개한 꾸러미 Release를 그대로 씀)" 'FAKE_GH=$work/ghN publish --out "$work/o2" "${key[@]}" --yes >"$work/p.out" 2>&1 && grep -q "그대로 쓴다" "$work/p.out" && cmp -s "$work/ghN/download/apt/InRelease" "$work/o2/index/InRelease"'
check "두 번째 올리기(색인 Release를 만든 뒤 켠 immutable releases는 괜찮다)" 'FAKE_GH_IMMUTABLE=true BUNTOS_REPO_DOWNLOAD=${dl%/} publish --out "$work/o2" "${key[@]}" --yes >/dev/null 2>&1'
check "기기가 새 판을 받는다" 'update_ok "$c" && [[ $(candidate "$c" buntos-desktop) == "$V2" ]]'
check "그 사이 다른 발행이 있었으면 멈춘다" 'fails "그 사이 다른 발행" publish --out "$work/o3x" "${key[@]}" --yes && [[ ! -e $FAKE_GH/download/$(tag_at "$((now + 90))") ]]'
# 세 판을 넘기면 가장 옛 판이 색인에서 빠지고 그 꾸러미 Release를 지운다
pub_next() { # pub_next <판> <내용> <초>: 지난 색인을 받아 만들고 서명해 올린다
	local o=$work/o-$1
	prev_of "$FAKE_GH" "$work/prev-$1"
	mapfile -t cn < <(comps "$1" "$2")
	build --out "$o" --previous "$work/prev-$1" "${key[@]}" --repo test/buntos --now "$3" "${cn[@]}" 2>"$work/b.err" &&
		sign --out "$o" --key "$A" >/dev/null && publish --out "$o" "${key[@]}" --yes >/dev/null 2>&1
}
check "세 번째 올리기" 'pub_next "$V3" three "$((now + 180))"'
check "네 번째 올리기" 'pub_next "$V4" four "$((now + 240))"'
check "갈래마다 세 판만, 첫 꾸러미 Release는 지움" '[[ $(meta "$work/o-$V4" delete) == "$t1" && ! -e $FAKE_GH/download/$t1 && $(grep -c "^Package: buntos-desktop$" "$FAKE_GH/download/apt/Packages") == 3 ]] && grep -q "^release delete $t1 .*--cleanup-tag" "$FAKE_GH/log"'
check "기기는 남은 판을 받는다" 'update_ok "$c" && [[ $(candidate "$c" buntos-desktop) == "$V4" ]] && (cd "$c/dl" && rm -f ./*.deb && apt_in "$c" apt-get download "buntos-agent=$V2" >/dev/null 2>&1)'
# 태그는 꾸러미를 만든 커밋에 단다(GitHub에 그 커밋이 있을 때)
head=$(git -C "$src" rev-parse HEAD 2>/dev/null || true)
if [[ -n $head ]]; then
	echo "$head" >>"$FAKE_GH/commits"
	check "꾸러미 Release 태그를 그 커밋에 단다" 'pub_next "0.1.0+r9.g${head:0:12}" nine "$((now + 300))" && grep -qx "target=$head" "$FAKE_GH/meta-$(tag_at "$((now + 300))")"'
fi

# 중간에 멈춘 발행: 같은 명령으로 다시 돌리면 이어 간다
V10=0.1.0+r10.g000000000010 V11=0.1.0+r11.g000000000011
prev_of "$FAKE_GH" "$work/prev-a"
mapfile -t ca < <(comps "$V10" ten)
build --out "$work/oa" --previous "$work/prev-a" "${key[@]}" --repo test/buntos --now "$((now + 360))" "${ca[@]}" 2>/dev/null
sign --out "$work/oa" --key "$A" >/dev/null
check "색인을 바꿔 올리다 멈추면" 'FAKE_GH_FAIL_UPLOAD=Release.gpg fails "Release.gpg를 올리지 못했다" publish --out "$work/oa" "${key[@]}" --yes'
check "같은 명령으로 다시 돌리면 이어 간다" 'publish --out "$work/oa" "${key[@]}" --yes >"$work/p.out" 2>&1 && grep -q "그대로 쓴다" "$work/p.out" && update_ok "$c" && [[ $(candidate "$c" buntos-desktop) == "$V10" ]]'
check "다 올린 뒤 다시 돌려도 된다" 'publish --out "$work/oa" "${key[@]}" --yes >"$work/p.out" 2>&1 && grep -q "멈춘 발행을 이어 간다" "$work/p.out" && update_ok "$c"'
prev_of "$FAKE_GH" "$work/prev-b"
mapfile -t cb < <(comps "$V11" eleven)
build --out "$work/ob" --previous "$work/prev-b" "${key[@]}" --repo test/buntos --now "$((now + 420))" "${cb[@]}" 2>/dev/null
sign --out "$work/ob" --key "$A" >/dev/null
check "InRelease를 바꿔 올리다 멈추면" 'FAKE_GH_FAIL_UPLOAD=InRelease fails "InRelease를 올리지 못했다" publish --out "$work/ob" "${key[@]}" --yes && [[ ! -e $FAKE_GH/download/apt/InRelease ]]'
check "그때는 --resume이 있어야 이어 간다" 'fails "--resume" publish --out "$work/ob" "${key[@]}" --yes && publish --out "$work/ob" "${key[@]}" --yes --resume >/dev/null 2>&1 && update_ok "$c" && [[ $(candidate "$c" buntos-desktop) == "$V11" ]]'
V12=0.1.0+r12.g000000000012
prev_of "$FAKE_GH" "$work/prev-c"
mapfile -t cc < <(comps "$V12" twelve)
build --out "$work/oc" --previous "$work/prev-c" "${key[@]}" --repo test/buntos --now "$((now + 480))" "${cc[@]}" 2>/dev/null
sign --out "$work/oc" --key "$A" >/dev/null
gh release create "$(tag_at "$((now + 480))")" --repo test/buntos --prerelease "${c1[0]}" # 같은 태그의 다른 Release
check "자산이 다른 꾸러미 Release가 이미 있으면 멈춘다" 'fails "자산이 Packages와 다르다" publish --out "$work/oc" "${key[@]}" --yes && cmp -s "$FAKE_GH/download/apt/InRelease" "$work/ob/index/InRelease"'

echo "6) 보드 이미지의 원천·고정·공개 키"
# 이미지가 기기에 넣는 셋. 원천과 고정 설정은 client/의 틀과 같아야 하고(위 시험이 그 틀로 apt를 돌렸다), 공개 키는
# 사용자의 맥에서 만든 이 저장소 키여야 한다(2026-12-11, 주 키는 인증만, 서명은 Ed25519 부키). 키를 바꾸면 여기와
# docs/dev/apt-repo.md의 지문을 함께 고친다
bsp=$src/bsp/lenovo-tb375fc/mkosi.extra
fork_uri=https://github.com/blackmallangcow/buntos-TB375FC/releases/download/
check "보드 원천은 틀에 이 포크 주소를 넣은 것" 'cmp -s <(sed "s|@URI@|$fork_uri|" "$here/client/buntos.sources.in") "$bsp/etc/apt/sources.list.d/buntos.sources"'
check "보드 고정 설정은 client/buntos.pref와 같다" 'cmp -s "$here/client/buntos.pref" "$bsp/etc/apt/preferences.d/buntos.pref"'
kr=$bsp/usr/share/keyrings/buntos-archive-keyring.pgp
# 키마다 "<종류>:<알고리즘>:<쓰임>:<지문>". 비밀 키가 섞였으면 sec·ssb로 나와 맞지 않는다
kinfo=$(gpg --show-keys --with-colons --with-subkey-fingerprints "$kr" 2>/dev/null |
	awk -F: '$1 ~ /^(pub|sub|sec|ssb)$/ { k = $1 ":" $4 ":" $12 } $1 == "fpr" { printf "%s:%s ", k, $10 }')
check "보드 공개 키는 이 저장소 키(주 키 인증만, Ed25519 서명 부키)" '[[ $kinfo == "pub:22:cSC:1B5ACCB29B0BC11D40E4F14FDBAD6F56C50B9EC7 sub:22:s:ABBA95B6F6CC9B152055785F2DD950205F5BF215 " ]]'
check "보드 공개 키는 이진 OpenPGP(apt의 Signed-By .pgp)" '[[ -s $kr && $(head -c 5 "$kr") != "-----" ]]'
check "원천이 가리키는 키 자리에 공개 키가 있다" '[[ -f $bsp$(sed -n "s/^Signed-By: //p" "$bsp/etc/apt/sources.list.d/buntos.sources") ]]'

echo "7) 정적 검사"
check "sign.sh·publish.sh는 POSIX sh" 'dash -n "$here/sign.sh" && dash -n "$here/publish.sh"'
if command -v shellcheck >/dev/null; then
	check "shellcheck" 'shellcheck -s sh "$here/sign.sh" "$here/publish.sh" && shellcheck "$here/test.sh"'
fi

echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

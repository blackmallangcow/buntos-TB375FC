#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 자체 컴포넌트를 Debian 꾸러미로 만든다(설치기·복구 설계안 7.1a절, 2026-12-11). tools/image/stage.sh가 이미지 안 경로
# 그대로 모은 트리를 files.list대로 나누고, 꾸러미마다 <꾸러미>/의 control·copyright·꾸러미 스크립트를 얹어 dpkg-deb로
# 묶는다. 이미지는 이 꾸러미를 깔고(tools/image/build.sh), 4단계 (나)의 apt 저장소도 이것을 낸다.
# - 나누기: 모은 파일은 files.list의 정확히 한 줄에 맞아야 하고, 줄마다 맞는 파일이 하나는 있어야 한다. 아니면 멈춘다
#   (빠지거나 두 꾸러미에 든 파일, 낡은 줄을 막는다). 꾸러미 자리가 -인 파일은 --image-only 트리로 옮긴다
# - 보드 꾸러미(--board bsp/<보드>): 그 보드의 이미지에 덮는 파일(mkosi.extra)을 통째로 buntos-<보드 이름>-board로 묶는다.
#   보드 이름은 board/<이름>.conf에서 읽고(커널 꾸러미와 기기가 쓰는 이름과 같다), control·copyright는 package/에 있다
# - 꾸러미 스크립트: <꾸러미>/의 preinst·postinst·postrm에서 "#@common@" 줄은 common/의 같은 이름 토막으로 바뀐다. 이미지에만
#   있던 설정 파일을 넘겨받고(<꾸러미>/takeover) 새로 생긴 유닛을 켠다. 둘 가운데 하나라도 필요한 꾸러미에 스크립트가 없으면
#   토막만으로 만들고, 스크립트에 그 줄이 없으면 멈춘다
# - 의존성: ELF마다 <의존성 트리>/<경로>.shlibs(stage.sh가 그 바이너리를 빌드한 환경에서 잰 dpkg-shlibdeps 값)를 합친다.
#   같은 꾸러미는 가장 높은 판 조건 하나로 줄인다. control의 Depends도 더하고, @VERSION@은 이번 판이다(꾸러미끼리는
#   같은 판으로 기대어 함께 올라간다)
# - 외부 크레이트 고지(바뀐 곳, 2026-12-11, 첫 apt 발행 전): ELF마다 <의존성 트리>/<경로>.licenses.json(stage.sh가
#   cargo-about으로 뽑은 외부 Rust 크레이트와 라이선스 원문)이 있어야 하고, 꾸러미마다 합쳐
#   /usr/share/doc/<꾸러미>/THIRD-PARTY-LICENSES로 넣는다(같은 원문은 한 번). 외부 크레이트가 없으면(foot) 넣지 않는다
# - 판: <작업 공간 판>+r<HEAD까지의 커밋 수>.g<커밋>. main에서 커밋 수는 줄지 않으니 apt가 늘 새 판으로 본다. 바뀐
#   파일이 있으면 +dirty, 얕은 클론(CI)이면 커밋 수를 셀 수 없어 r0에 +shallow를 붙인다. 이 둘은 저장소에 내지 않는다.
#   BUNTOS_PACKAGE_VERSION으로 바꿀 수 있다(git 정보 없는 트리)
# - 같은 입력이면 같은 .deb: 파일 시각은 SOURCE_DATE_EPOCH(없으면 HEAD의 커밋 시각), 권한은 실행 비트가 있으면 0755,
#   아니면 0644, 소유자는 root, xz는 한 스레드로 누른다. /etc 아래 파일은 설정 파일(conffiles)이다
# 사용법: tools/package/build.sh --stage <트리> --shlibs <의존성 트리> --out <디렉터리> --arch <arm64|amd64>
#                                 [--image-only <디렉터리>] [--board <bsp/보드>]
#   --out은 먼저 비운다. 만든 .deb의 경로를 한 줄씩 낸다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../.." && pwd)
stage='' shlibs='' out='' arch='' image_only='' board=''

die() {
	echo "tools/package/build.sh: $*" >&2
	exit 1
}

while [[ $# -gt 0 ]]; do
	case $1 in
	--stage | --shlibs | --out | --arch | --image-only | --board)
		[[ $# -ge 2 ]] || die "$1 뒤에 값이 없다"
		v=${1#--}
		printf -v "${v//-/_}" '%s' "$2"
		shift 2
		;;
	*) die "사용법: build.sh --stage <트리> --shlibs <의존성 트리> --out <디렉터리> --arch <arm64|amd64> [--image-only <디렉터리>] [--board <bsp/보드>]" ;;
	esac
done
[[ -d $stage ]] || die "--stage가 디렉터리가 아니다: '$stage'"
[[ -d $shlibs ]] || die "--shlibs가 디렉터리가 아니다: '$shlibs'"
[[ -n $out ]] || die "--out이 없다"
[[ $arch == arm64 || $arch == amd64 ]] || die "--arch는 arm64나 amd64다: '$arch'"
for t in dpkg-deb dpkg md5sum python3; do
	command -v "$t" >/dev/null || die "$t이 없다"
done

# 판
version=${BUNTOS_PACKAGE_VERSION:-}
if [[ -z $version ]]; then
	base=$(sed -n '/^\[workspace\.package\]/,/^\[/ s/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml")
	[[ -n $base ]] || die "Cargo.toml의 [workspace.package] version을 읽지 못했다"
	git=(git -c safe.directory='*' -C "$repo")
	sha=$("${git[@]}" rev-parse --short=12 HEAD 2>/dev/null) ||
		die "git 정보가 없다. BUNTOS_PACKAGE_VERSION과 SOURCE_DATE_EPOCH를 준다"
	suffix=
	if [[ $("${git[@]}" rev-parse --is-shallow-repository) == true ]]; then
		count=0 suffix+=+shallow
	else
		count=$("${git[@]}" rev-list --count HEAD)
	fi
	"${git[@]}" diff --quiet HEAD -- || suffix+=+dirty
	version=$base+r$count.g$sha$suffix
fi
# 판은 control과 파일 이름에 들어간다. Debian 판의 글자(에포크와 꾸러미 개정 없이)만 받는다
[[ $version =~ ^[0-9][A-Za-z0-9.+~]*$ ]] || die "판이 Debian 판 꼴이 아니다: '$version'"
if [[ -z ${SOURCE_DATE_EPOCH:-} ]]; then
	SOURCE_DATE_EPOCH=$(git -c safe.directory='*' -C "$repo" log -1 --format=%ct 2>/dev/null) ||
		die "SOURCE_DATE_EPOCH가 없고 git 정보도 없다"
fi
[[ $SOURCE_DATE_EPOCH =~ ^[0-9]+$ ]] || die "SOURCE_DATE_EPOCH가 수가 아니다: '$SOURCE_DATE_EPOCH'"
export SOURCE_DATE_EPOCH

# 나누기 표: 꾸러미 이름과 경로 글롭
rules_pkg=() rules_glob=()
while read -r pkg glob rest; do
	[[ -z $pkg || $pkg == \#* ]] && continue
	[[ -n $glob && -z $rest && $glob == /* ]] || die "files.list의 줄이 '<꾸러미> </경로>' 꼴이 아니다: $pkg $glob $rest"
	[[ $pkg == - || $pkg =~ ^buntos-[a-z0-9-]+$ ]] || die "files.list의 꾸러미 이름이 이상하다: $pkg"
	[[ $pkg == - || -f $here/$pkg/control ]] || die "$pkg의 control($here/$pkg/control)이 없다"
	rules_pkg+=("$pkg") rules_glob+=("$glob")
done <"$here/files.list"
packages=()
mapfile -t packages < <(printf '%s\n' "${rules_pkg[@]}" | grep -vx -- - | sort -u)

# 보드 꾸러미의 이름
board_pkg=''
if [[ -n $board ]]; then
	for f in package/control package/copyright mkosi.extra; do
		[[ -e $board/$f ]] || die "--board에 $f이 없다: '$board'"
	done
	confs=("$board"/board/*.conf)
	[[ ${#confs[@]} -eq 1 && -f ${confs[0]} ]] || die "$board/board에 <보드 이름>.conf가 하나 있어야 한다"
	board_pkg=buntos-$(basename "${confs[0]}" .conf)-board
	[[ $board_pkg =~ ^buntos-[a-z][a-z0-9]*-board$ ]] || die "보드 이름이 이상하다: ${confs[0]}"
	packages+=("$board_pkg")
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# 파일마다 맞는 줄을 찾아 꾸러미 트리로 옮긴다. 빈 폴더는 옮기지 않는다
declare -A used=()
n_files=0
while IFS= read -r -d '' rel; do
	path=/$rel
	hit=() hit_rule=()
	for i in "${!rules_glob[@]}"; do
		# shellcheck disable=SC2053 # 오른쪽은 글롭이다
		if [[ $path == ${rules_glob[i]} ]]; then
			hit+=("${rules_pkg[i]}") hit_rule+=("$i")
		fi
	done
	[[ ${#hit[@]} -gt 0 ]] || die "$path 이 files.list의 어느 줄에도 맞지 않는다(어느 꾸러미에 넣을지 정한다)"
	[[ ${#hit[@]} -eq 1 ]] || die "$path 이 files.list의 여러 줄에 맞는다: ${hit[*]}"
	used[${hit_rule[0]}]=1
	if [[ ${hit[0]} == - ]]; then
		[[ -n $image_only ]] || die "$path 은 이미지에만 덮는 파일인데 --image-only가 없다"
		dest=$work/image-only
	else
		dest=$work/${hit[0]}/root
	fi
	mkdir -p "$dest$(dirname "$path")"
	cp -a "$stage$path" "$dest$path"
	n_files=$((n_files + 1))
done < <(cd "$stage" && find . \( -type f -o -type l \) -printf '%P\0' | LC_ALL=C sort -z)
[[ $n_files -gt 0 ]] || die "$stage에 파일이 없다"
for i in "${!rules_glob[@]}"; do
	[[ -n ${used[$i]:-} ]] || die "files.list의 '${rules_pkg[i]} ${rules_glob[i]}'에 맞는 파일이 없다(낡은 줄이거나 stage.sh가 빠뜨렸다)"
done

if [[ -n $board_pkg ]]; then
	mkdir -p "$work/$board_pkg/root"
	cp -a "$board/mkosi.extra/." "$work/$board_pkg/root/"
	while IFS= read -r -d '' rel; do
		[[ ! -e $stage/$rel && ! -L $stage/$rel ]] || die "/$rel 이 보드 꾸러미와 공통 꾸러미에 함께 있다"
	done < <(cd "$work/$board_pkg/root" && find . \( -type f -o -type l \) -printf '%P\0')
fi

# Depends 값 여럿을 합친다. "이름 (>= 판)"과 "이름"은 이름마다 가장 높은 판 하나로 줄이고, 다른 꼴(|, =, <<)은 그대로 둔다
merge_depends() {
	local item name op ver
	declare -A best=() plain=()
	local -a other=()
	while IFS= read -r item; do
		item=$(sed 's/^ *//; s/ *$//' <<<"$item")
		[[ -n $item ]] || continue
		if [[ $item =~ ^([a-z0-9][a-z0-9+.-]*)(:[a-z0-9]+)?\ \(\>=\ ([^\)]+)\)$ ]]; then
			name=${BASH_REMATCH[1]}${BASH_REMATCH[2]} ver=${BASH_REMATCH[3]}
			if [[ -z ${best[$name]:-} ]] || dpkg --compare-versions "$ver" gt "${best[$name]}"; then
				best[$name]=$ver
			fi
		elif [[ $item =~ ^[a-z0-9][a-z0-9+.-]*(:[a-z0-9]+)?$ ]]; then
			plain[$item]=1
		else
			other+=("$item")
		fi
	done < <(tr ',' '\n')
	for name in "${!plain[@]}"; do
		[[ -n ${best[$name]:-} ]] || other+=("$name")
	done
	for name in "${!best[@]}"; do
		other+=("$name (>= ${best[$name]})")
	done
	op=$(printf '%s\n' "${other[@]}" | LC_ALL=C sort -u | paste -sd, - | sed 's/,/, /g')
	printf '%s' "$op"
}

is_elf() {
	[[ -f $1 && ! -L $1 && $(head -c 4 "$1" | od -An -tx1 | tr -d ' \n') == 7f454c46 ]]
}

# 꾸러미 스크립트를 쓴다: write_scripts <메타 폴더> <꾸러미> <꾸러미 트리(DEBIAN이 든)>. 머리말의 공통 토막을 끼운다
write_scripts() {
	local meta=$1 pkg=$2 tree=$3 sum name rest s body
	local takeover='' conffiles='' units=''
	if [[ -f $meta/takeover ]]; then
		while read -r sum name rest; do
			[[ -z $sum || $sum == \#* ]] && continue
			[[ $sum =~ ^[0-9a-f]{64}$ && $name =~ ^/etc/[A-Za-z0-9._/-]+$ && -z $rest ]] ||
				die "$pkg의 takeover 줄이 '<sha256> </etc/경로>' 꼴이 아니다: $sum $name $rest"
			[[ -f $tree$name ]] || die "$pkg의 takeover에 있는 $name 이 꾸러미에 없다"
			takeover+="$sum $name"$'\n'
			[[ " $conffiles " == *" $name "* ]] || conffiles+="${conffiles:+ }$name"
		done <"$meta/takeover"
	fi
	# 켤 수 있는 유닛([Install]이 있는 것). 이름은 usr/lib/systemd 아래 경로(system/<유닛>, user/<유닛>)
	while IFS= read -r name; do
		[[ $name =~ ^(system|user)/[A-Za-z0-9@._-]+$ ]] || die "유닛 이름이 이상하다: $name"
		units+="${units:+ }$name"
	done < <(cd "$tree" && find usr/lib/systemd/system usr/lib/systemd/user -maxdepth 1 -type f \
		-exec grep -lx '\[Install\]' {} + 2>/dev/null | sed 's|^usr/lib/systemd/||' | LC_ALL=C sort)
	for s in preinst postinst prerm postrm; do
		body=''
		if [[ -f $meta/$s ]]; then
			body=$(<"$meta/$s")
		elif [[ -n $takeover$units && -f $here/common/$s ]]; then
			body=$'#!/bin/sh\nset -e\n\n#@common@\nexit 0'
		fi
		[[ -n $body ]] || continue
		if [[ -f $here/common/$s ]]; then
			if [[ $body != *$'\n#@common@\n'* ]]; then
				[[ -z $takeover$units ]] || die "$pkg의 $s에 #@common@ 줄이 없다"
			else
				# 머리의 라이선스 줄은 빼고 끼운다
				rest=$(sed '1,/^#$/d' "$here/common/$s")
				rest=${rest//@PACKAGE@/"$pkg"} rest=${rest//@CONFFILES@/"$conffiles"} rest=${rest//@UNITS@/"$units"}
				rest=${rest//@TAKEOVER@/"${takeover%$'\n'}"}
				body=${body/'#@common@'/"$rest"}
			fi
		fi
		printf '%s\n' "$body" >"$tree/DEBIAN/$s"
		chmod 0755 "$tree/DEBIAN/$s"
		sh -n "$tree/DEBIAN/$s" || die "$pkg의 $s가 sh 문법에 맞지 않는다"
	done
}

rm -rf "$out"
mkdir -p "$out"
for pkg in "${packages[@]}"; do
	root=$work/$pkg/root
	[[ -d $root ]] || die "$pkg에 든 파일이 없다"
	meta=$here/$pkg
	[[ $pkg != "$board_pkg" ]] || meta=$board/package
	# 라이브러리 의존성
	deps=$(sed -n 's/^Depends: //p' "$meta/control" | sed "s/@VERSION@/$version/g")
	licenses=()
	while IFS= read -r -d '' f; do
		is_elf "$f" || continue
		rel=${f#"$root"}
		[[ -f $shlibs$rel.shlibs ]] || die "$rel의 의존성($shlibs$rel.shlibs)이 없다(stage.sh가 재어 둔다)"
		deps+=", $(head -n 1 "$shlibs$rel.shlibs")"
		# 바뀐 곳(2026-12-11): 외부 크레이트 고지의 재료도 ELF마다 있어야 한다
		[[ -f $shlibs$rel.licenses.json ]] ||
			die "$rel의 라이선스 고지 재료($shlibs$rel.licenses.json)가 없다(stage.sh가 만들어 둔다)"
		licenses+=("$shlibs$rel.licenses.json")
	done < <(find "$root" -type f -print0 | LC_ALL=C sort -z)
	deps=$(merge_depends <<<"$deps")

	pkgdir=$work/$pkg/deb
	mkdir -p "$pkgdir/DEBIAN"
	cp -a "$root/." "$pkgdir/"
	install -D -m 0644 "$meta/copyright" "$pkgdir/usr/share/doc/$pkg/copyright"
	# 외부 Rust 크레이트의 라이선스 고지(바뀐 곳, 2026-12-11). 담은 외부 크레이트가 없으면 licenses.py가 파일을 만들지 않는다
	if [[ ${#licenses[@]} -gt 0 ]]; then
		python3 -I "$here/licenses.py" render --package "$pkg" \
			--out "$pkgdir/usr/share/doc/$pkg/THIRD-PARTY-LICENSES" "${licenses[@]}" ||
			die "$pkg의 라이선스 고지를 쓰지 못했다"
	fi
	# 권한: 실행 비트가 있던 파일은 0755, 나머지 0644, 폴더 0755. 고리는 그대로
	find "$pkgdir" -path "$pkgdir/DEBIAN" -prune -o -type d -exec chmod 0755 {} +
	while IFS= read -r -d '' f; do
		if [[ -x $f ]]; then chmod 0755 "$f"; else chmod 0644 "$f"; fi
	done < <(find "$pkgdir" -path "$pkgdir/DEBIAN" -prune -o -type f -print0)
	chmod 0755 "$pkgdir/DEBIAN"
	write_scripts "$meta" "$pkg" "$pkgdir"
	if [[ -d $pkgdir/etc ]]; then
		(cd "$pkgdir" && find etc -type f | LC_ALL=C sort | sed 's|^|/|') >"$pkgdir/DEBIAN/conffiles"
		[[ -s $pkgdir/DEBIAN/conffiles ]] || rm -f "$pkgdir/DEBIAN/conffiles"
	fi
	(cd "$pkgdir" && find . -path ./DEBIAN -prune -o -type f -printf '%P\0' | LC_ALL=C sort -z | xargs -0 md5sum) \
		>"$pkgdir/DEBIAN/md5sums"
	# dpkg-gencontrol과 같은 셈: 파일마다 KiB 올림, 폴더와 고리는 1. du는 폴더 크기가 파일 시스템마다 달라 같은 입력에서
	# 다른 값이 나온다
	size_k=$(cd "$pkgdir" && find . -mindepth 1 -path ./DEBIAN -prune -o \( -type f -printf '%s\n' -o -printf '1024\n' \) |
		awk '{ k += int(($1 + 1023) / 1024) } END { print k + 0 }')
	{
		echo "Package: $pkg"
		echo "Source: buntos"
		echo "Version: $version"
		echo "Architecture: $arch"
		echo "Maintainer: buntOS contributors <noreply@buntos.invalid>"  # apt-guard의 buntos-runtime과 같다
		echo "Installed-Size: $size_k"
		[[ -z $deps ]] || echo "Depends: $deps"
		grep -v '^Depends: ' "$meta/control"
	} >"$pkgdir/DEBIAN/control"
	chmod 0644 "$pkgdir/DEBIAN/control" "$pkgdir/DEBIAN/md5sums"
	[[ ! -e $pkgdir/DEBIAN/conffiles ]] || chmod 0644 "$pkgdir/DEBIAN/conffiles"
	find "$pkgdir" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
	deb=$out/${pkg}_${version}_$arch.deb
	dpkg-deb --root-owner-group -Zxz --threads-max=1 --build "$pkgdir" "$deb" >/dev/null
	echo "$deb"
done

if [[ -n $image_only ]]; then
	rm -rf "$image_only"
	mkdir -p "$image_only"
	[[ ! -d $work/image-only ]] || cp -a "$work/image-only/." "$image_only/"
fi

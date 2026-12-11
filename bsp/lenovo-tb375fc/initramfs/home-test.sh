#!/bin/bash
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# buntos-home(mkosi.extra/usr/sbin/buntos-home)의 시험(2026-12-12, 설치기·복구 설계안 4.1a절). 기기 없이 돈다.
# 루프 장치에 btrfs를 만들고 루트 서브볼륨 buntos-full을 붙인다. 그 안의 /home은 보통 폴더다(지금 기기와 같은 배치).
# move·undo·finish·mount·status를 진짜 btrfs, cp, mount로 돌리고, 옮긴 내용은 도구의 목록과 따로 만든 목록(종류, 권한,
# 소유자, 크기, 나노초 수정 시각, 링크 대상, 하드 링크, 확장 속성, 내용 해시)으로 맞댄다.
# 거절해야 하는 경우는 진짜 프로세스·마운트·서브볼륨으로 만든다: 사람 사용자 UID의 프로세스(범위 끝값 포함), /home 아래를
# 연 프로세스, /home 아래의 마운트와 서브볼륨, 여유 부족, home=을 모르는 initramfs, 꺼진 서비스, 함께 도는 buntos-home.
# 복사 중 바뀜, 복사 실패, 복사본 다름, 붙이기 실패는 가짜 cp·mount로 만들고, 그때 아무것도 바뀌지 않았는지 본다.
# 루트 권한이 필요하다(루프 장치와 mount). 맥 빌드 VM에서는 sudo로 돌린다.
# 사용법: bsp/lenovo-tb375fc/initramfs/home-test.sh [도구를 돌릴 셸, 기본 dash(기기의 /bin/sh)]
# shellcheck disable=SC2016,SC2034 # check의 조건은 작은따옴표 글을 eval로 풀어, 그 안에서만 쓰는 값이 있다
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
tool=$here/../mkosi.extra/usr/sbin/buntos-home
bootconf=$here/../mkosi.extra/usr/lib/buntos/bootconf.sh
sh_under_test=${1:-dash}
[[ $(id -u) == 0 ]] || { echo "루트 권한이 필요하다(루프 장치와 mount)" >&2; exit 1; }
for t in "$sh_under_test" mkfs.btrfs btrfs losetup findmnt flock setpriv python3 cp mount; do
	command -v "$t" >/dev/null || { echo "$t이 없다" >&2; exit 1; }
done
real_cp=$(command -v cp)
real_mount=$(command -v mount)

w=$(mktemp -d)
loop='' pids=()
cleanup() {
	set +e
	for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
	wait 2>/dev/null
	# 도구가 맨 위를 붙인 자리($w/run/home.*)도 남았으면 뗀다
	awk -v w="$w" 'index($5, w "/") == 1 { print $5 }' /proc/self/mountinfo | sort -r | while read -r m; do
		umount -l "$m"
	done
	[[ -n $loop ]] && losetup -d "$loop"
	rm -rf "$w"
}
trap cleanup EXIT
cd "$w"

pass=0 fail=0
ok() { echo "  통과: $1"; pass=$((pass + 1)); }
bad() { echo "  실패: $1"; fail=$((fail + 1)); }
check() {
	local _ok=0
	eval "$2" || _ok=1
	if [[ $_ok == 0 ]]; then ok "$1"; else bad "$1 ($2)"; fi
}

r=$w/rootmnt # 기기의 /
h=$r/home    # 기기의 /home
top=$w/top   # 시험이 따로 붙인 맨 위
old=$top/buntos-full/home
choice=$w/run/boot-choice

# 가짜 도구. 값이 없으면 진짜를 부른다
mkdir -p "$w/bin" "$w/run"
cat >"$w/bin/systemctl" <<EOF
#!/bin/sh
# buntos-home은 'systemctl is-enabled --quiet buntos-home.service'만 부른다
[ "\$1 \$2 \$3" = "is-enabled --quiet buntos-home.service" ] || exit 9
[ -e "$w/enabled" ]
EOF
cat >"$w/bin/cp" <<EOF
#!/bin/sh
case \${FAKE_CP:-} in fail) echo "cp: fake failure" >&2; exit 1 ;; esac
"$real_cp" "\$@" || exit
eval "dst=\\\${\$#}"
case \${FAKE_CP:-} in
touch) touch "\$FAKE_CP_ARG" ;;
chmod) chmod 600 "\$dst/alice/.bashrc" ;;
chmodtop) chmod 700 "\$dst" ;;
esac
EOF
cat >"$w/bin/mount" <<EOF
#!/bin/sh
case "\${FAKE_MOUNT:-} \$*" in
"fail-home "*subvol=@home*) echo "mount: fake failure" >&2; exit 32 ;;
esac
exec "$real_mount" "\$@"
EOF
chmod +x "$w/bin/systemctl" "$w/bin/cp" "$w/bin/mount"
touch "$w/enabled"

hb() {
	env PATH="$w/bin:$PATH" BUNTOS_HOME_ROOT="$r" BUNTOS_HOME_RUN="$w/run" BUNTOS_HOME_BOOTCONF="$bootconf" \
		BUNTOS_HOME_UID_MIN=61000 BUNTOS_HOME_UID_MAX=61999 "$sh_under_test" "$tool" "$@"
}
# out에 출력, rc에 끝 값
run() { out=$(hb "$@" 2>&1) && rc=0 || rc=$?; }

# 도구와 따로 만든 목록. 이름은 repr로 적어 줄바꿈이 든 이름도 한 줄이다
snap() {
	python3 -I - "$1" <<'EOF'
import hashlib, os, stat, sys
root = sys.argv[1]
first = {}
lines = []
def describe(p, rel):
    st = os.lstat(p)
    kind = stat.S_IFMT(st.st_mode)
    f = [repr(rel), oct(st.st_mode), str(st.st_uid), str(st.st_gid), str(st.st_mtime_ns)]
    if not stat.S_ISDIR(st.st_mode):
        f.append(str(st.st_size))
    if stat.S_ISLNK(st.st_mode):
        f.append('-> ' + os.readlink(p))
    if stat.S_ISREG(st.st_mode):
        h = hashlib.sha256()
        with open(p, 'rb') as fh:
            for b in iter(lambda: fh.read(1 << 20), b''):
                h.update(b)
        f.append(h.hexdigest())
        if st.st_nlink > 1:
            f.append('link=' + first.setdefault((st.st_dev, st.st_ino), rel))
    if not stat.S_ISLNK(st.st_mode):
        f.append('xattr=' + ','.join(f'{k}={os.getxattr(p, k, follow_symlinks=False)!r}'
                                     for k in sorted(os.listxattr(p, follow_symlinks=False))))
    lines.append(' '.join(f))
for d, dirs, files in os.walk(root):
    dirs.sort()
    for n in sorted(dirs + files):
        p = os.path.join(d, n)
        describe(p, os.path.relpath(p, root))
print('\n'.join(lines))
EOF
}
# 모드·소유자(폴더 자체)
owner() { stat -c '%a %u %g' "$1"; }
is_subvol() { [[ -d $1 && $(stat -c %i "$1") == 256 ]]; }
mounted() { findmnt -n --mountpoint "$1" >/dev/null; }
# 맨 위가 그대로인가: @home·@home.new·목록이 없고 /home은 마운트 지점이 아니다
no_trace() {
	! is_subvol "$top/@home" && [[ ! -e $top/@home.new && ! -e $top/home-move.list ]] && ! mounted "$h"
}
# 아무것도 바뀌지 않았나: no_trace이고 옛 /home이 처음 그대로다
untouched() { no_trace && [[ $(snap "$old") == "$base" ]]; }
bg() { "$@" & pids+=($!); }
stop_bg() {
	local p
	for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done
	wait 2>/dev/null || true
	pids=()
}

echo "== 디스크와 /home 만들기 (셸 $sh_under_test)"
truncate -s 3G "$w/disk.img"
mkfs.btrfs -q -f "$w/disk.img"
loop=$(losetup -f --show "$w/disk.img")
mkdir -p "$top" "$r"
mount -o subvolid=5 "$loop" "$top"
btrfs subvolume create "$top/buntos-full" >/dev/null
mkdir -p "$top/buntos-full/home" "$top/buntos-full/etc"
chmod 755 "$top/buntos-full/home"
(
	cd "$top/buntos-full/home"
	mkdir -m 700 alice
	mkdir -m 750 bob
	echo 'export A=1' >alice/.bashrc
	mkdir -p 'alice/My Docs' alice/다운로드 alice/empty alice/.cache/x
	echo notes >'alice/My Docs/notes.txt'
	echo 받은 >alice/다운로드/받은.txt
	printf 'x' >"alice/new"$'\n'"line"
	ln -s .bashrc alice/link
	ln -s /nowhere alice/dangling
	echo same >alice/hard1
	ln alice/hard1 alice/hard2
	mkfifo alice/fifo
	truncate -s 64M alice/sparse
	head -c 8M /dev/urandom >alice/big
	mkdir alice/shared
	chmod 2775 alice/shared
	chmod 4755 alice/hard1
	python3 -I -c 'import os, sys; os.setxattr(sys.argv[1], "user.buntos", b"kept")' alice/.bashrc
	echo b >bob/file
	echo top >.top-file
	chown -R 61001:61001 alice
	chown -R 61002:61002 bob
	chown -h 61001:61001 alice/link
	touch -h -d '2025-01-02 03:04:05.123456789' alice/link alice/.bashrc 'alice/My Docs'
	touch -d '2024-05-06 07:08:09.987654321' alice/empty alice
)
mount -o rw,noatime,subvol=buntos-full "$loop" "$r"
printf 'choice=default\nroot=buntos-full\nhome=none\n' >"$choice"
base=$(snap "$old")
base_owner=$(owner "$old")
check "고정 자료: 항목 20개 넘음" '[[ $(wc -l <<<"$base") -gt 20 ]]'

echo "== 붙어 있지 않을 때의 status와 mount"
run status
check "status: @home 없음" '[[ $rc == 0 && $out == *"@home: none"* && $out == *"/home: a folder in buntos-full"* ]]'
check "status: 이번 부팅의 home=none" '[[ $out == *"this boot: home=none"* && $out == *"buntos-home.service: enabled"* ]]'
run mount
check "mount: @home이 없으면 아무것도 안 한다" '[[ $rc == 0 && -z $out ]] && ! mounted "$h"'
run
check "인자 없음: 사용법(2)" '[[ $rc == 2 && $out == *"사용법"* ]]'
run move now
check "인자 더: 사용법(2)" '[[ $rc == 2 ]]'
pub=$(mktemp -d)
cp "$tool" "$bootconf" "$pub/"
chmod 755 "$pub"
chmod 644 "$pub"/*
out=$(cd / && env BUNTOS_HOME_ROOT="$r" BUNTOS_HOME_RUN="$w/run" BUNTOS_HOME_BOOTCONF="$pub/bootconf.sh" \
	setpriv --reuid=65534 --regid=65534 --clear-groups "$sh_under_test" "$pub/buntos-home" move 2>&1) && rc=0 || rc=$?
rm -rf "$pub"
check "root가 아니면 거절" '[[ $rc == 1 && $out == *"run this as root"* ]] && untouched'

echo "== move가 거절할 때(아무것도 바꾸지 않는다)"
sed -i '/^home=/d' "$choice"
run move
check "initramfs가 home=을 모르면 거절" '[[ $rc == 1 && $out == *"does not mount @home"* ]] && untouched'
echo home=none >>"$choice"
rm "$w/enabled"
run move
check "buntos-home.service가 꺼져 있으면 거절" '[[ $rc == 1 && $out == *"is not enabled"* ]] && untouched'
run status
check "status: 서비스 꺼짐" '[[ $out == *"buntos-home.service: not enabled"* ]]'
touch "$w/enabled"

bg setpriv --reuid=61001 --regid=61001 --clear-groups sleep 300
sleep 0.2
run move
check "사람 사용자의 프로세스가 있으면 거절" '[[ $rc == 1 && $out == *"log out first"* && $out == *"uid 61001"* ]] && untouched'
stop_bg
bg setpriv --reuid=61999 --regid=61999 --clear-groups sleep 300
sleep 0.2
run move
check "UID 범위 끝값(61999)도 사람 사용자" '[[ $rc == 1 && $out == *"uid 61999"* ]] && untouched'
stop_bg
# 범위 밖 UID는 막지 않는다. 다음 검사(여유)에서 멈추게 해 옮기지는 않는다
for u in 60999 62000; do
	bg setpriv --reuid=$u --regid=$u --clear-groups sleep 300
done
sleep 0.2
out=$(BUNTOS_HOME_MIN_FREE_MB=999999999 hb move 2>&1) && rc=0 || rc=$?
check "범위 밖 UID(60999, 62000)는 막지 않는다(여유 검사까지 간다)" \
	'[[ $rc == 1 && $out == *"MiB free"* && $out != *"log out"* ]] && untouched'
check "여유가 모자라면 거절" '[[ $out == *"need 999999999 MiB"* ]]'
stop_bg
bg sh -c 'cd "$1" && exec sleep 300' sh "$h/alice/My Docs"
sleep 0.2
run move
check "/home 아래에 머문 프로세스(root라도)가 있으면 거절" '[[ $rc == 1 && $out == *"log out first"* && $out == *"cwd -> $h/alice/My Docs"* ]] && untouched'
stop_bg
bg sh -c 'exec sleep 300 9<"$1"' sh "$h/bob/file"
sleep 0.2
run move
check "/home 아래 파일을 연 프로세스가 있으면 거절" '[[ $rc == 1 && $out == *"-> $h/bob/file"* ]] && untouched'
stop_bg
base_before_extra=$base
mkdir "$h/alice/usb"
mount -t tmpfs none "$h/alice/usb"
base=$(snap "$old")
run move
check "/home 아래에 붙은 것이 있으면 거절" '[[ $rc == 1 && $out == *"unmount these first: $h/alice/usb"* ]] && untouched'
umount "$h/alice/usb"
btrfs subvolume create "$h/alice/sv" >/dev/null
base=$(snap "$old")
run move
check "/home 안에 서브볼륨이 있으면 거절" '[[ $rc == 1 && $out == *"subvolumes inside /home"* && $out == *"alice/sv"* ]] && untouched'
btrfs subvolume delete "$h/alice/sv" >/dev/null
rmdir "$h/alice/usb"
touch -d '2024-05-06 07:08:09.987654321' "$h/alice"
base=$(snap "$old")
check "고정 자료를 처음대로 되돌렸다" '[[ $base == "$base_before_extra" ]]'
bg sh -c 'exec 9>"$1" && flock 9 && exec sleep 300' sh "$w/run/home.lock"
sleep 0.2
run move
check "다른 buntos-home이 돌면 거절" '[[ $rc == 1 && $out == *"another buntos-home is running"* ]] && untouched'
stop_bg
mv "$h" "$r/home.real"
ln -s home.real "$h"
run move
check "/home이 심볼릭 링크면 거절" '[[ $rc == 1 && $out == *"no /home folder"* ]]'
rm "$h"
mv "$r/home.real" "$h"
mkdir "$top/@home.new"
run move
check "@home.new가 서브볼륨이 아닌 것으로 있으면 거절" '[[ $rc == 1 && $out == *"is in the way"* && -d $top/@home.new ]]'
rmdir "$top/@home.new"
check "거절 뒤 그대로" 'untouched'

echo "== move가 중간에 실패할 때(가짜 도구)"
export FAKE_CP=fail
run move
check "복사 실패: 아무것도 바뀌지 않는다" '[[ $rc == 1 && $out == *"the copy failed; nothing changed"* ]] && untouched'
export FAKE_CP=touch FAKE_CP_ARG=$top/buntos-full/home/alice/.bashrc
run move
check "복사 중 /home이 바뀌면 그만둔다" '[[ $rc == 1 && $out == *"/home changed during the copy"* && $out == *".bashrc"* ]] && no_trace'
touch -h -d '2025-01-02 03:04:05.123456789' "$old/alice/.bashrc"
base=$(snap "$old")
check "고정 자료를 처음대로 되돌렸다(.bashrc 시각)" '[[ $base == "$base_before_extra" ]]'
export FAKE_CP=chmod
run move
check "복사본이 /home과 다르면 그만둔다" '[[ $rc == 1 && $out == *"the copy differs from /home"* ]] && untouched'
# 목록에 없는 /home 자체의 권한도 맞댄다
export FAKE_CP=chmodtop
run move
check "복사본 맨 위 폴더의 권한이 다르면 그만둔다" '[[ $rc == 1 && $out == *"the copy differs from /home"* ]] && untouched'
unset FAKE_CP FAKE_CP_ARG
export FAKE_MOUNT=fail-home
run move
check "@home을 붙이지 못하면 모두 되돌린다" '[[ $rc == 1 && $out == *"cannot mount @home on /home; undid the move"* ]] && untouched'
unset FAKE_MOUNT

echo "== move"
# 지난번에 멈춘 자리: 서브볼륨 @home.new와 @home 없이 남은 목록
btrfs subvolume create "$top/@home.new" >/dev/null
echo stale >"$top/@home.new/junk"
echo '# root=elsewhere' >"$top/home-move.list"
run move
check "move 성공" '[[ $rc == 0 && $out == *"/home is now on @home"* && $out == *"entries checked"* ]]'
check "@home은 서브볼륨이고 @home.new는 없다" 'is_subvol "$top/@home" && [[ ! -e $top/@home.new ]]'
check "@home이 /home에 붙었다" '[[ $(findmnt -no FSROOT --mountpoint "$h") == /@home ]]'
check "루트와 같은 마운트 옵션" '[[ $(findmnt -no VFS-OPTIONS --mountpoint "$h") == "$(findmnt -no VFS-OPTIONS --mountpoint "$r")" ]]'
check "@home의 내용 = 옛 /home(따로 만든 목록, 해시·확장 속성·하드 링크 포함)" '[[ $(snap "$top/@home") == "$base" ]]'
check "남은 @home.new의 찌꺼기가 없다" '[[ ! -e $top/@home/junk ]]'
check "@home 자체의 권한·소유자 = 옛 /home" '[[ $(owner "$top/@home") == "$base_owner" ]]'
check "옛 /home은 그대로 남는다" '[[ $(snap "$old") == "$base" ]]'
check "목록 첫 줄이 지금 루트" '[[ $(head -n 1 "$top/home-move.list") == "# root=buntos-full" ]]'
check "목록의 항목 수 = 옛 /home의 항목 수" '[[ $(tail -n +2 "$top/home-move.list" | tr -cd "\0" | wc -c) == $(wc -l <<<"$base") ]]'
check "하드 링크가 이어져 있다" '[[ $(stat -c %i "$h/alice/hard1") == $(stat -c %i "$h/alice/hard2") ]]'
excl=$(btrfs filesystem du --raw -s "$top/@home/alice/big" | awk 'NR == 2 { print $2 }')
check "큰 파일은 데이터 블록을 함께 쓴다(reflink, 독점 0)" '[[ $excl == 0 ]]'
check "줄바꿈이 든 이름도 옮겼다" '[[ -f $h/alice/new$'"'"'\n'"'"'line ]]'
run status
check "status: @home에 붙음, 옮기기 끝나지 않음" '[[ $out == *"@home: yes"* && $out == *"/home: on @home"* && $out == *"move: done from buntos-full"* ]]'
run move
check "두 번째 move는 거절" '[[ $rc == 1 && $out == *"is a mount point already"* ]]'
run mount
check "mount: 이미 붙었으면 아무것도 안 한다" '[[ $rc == 0 && -z $out && $(findmnt -n --mountpoint "$h" | wc -l) == 1 ]]'
run finish
check "finish: 이번 부팅의 initramfs가 붙이지 않았으면 거절" '[[ $rc == 1 && $out == *"did not mount @home in this boot (home=none)"* ]] && [[ $(snap "$old") == "$base" ]]'

echo "== undo"
chmod 711 "$h/bob"
run undo
check "undo: 옮긴 뒤 @home이 바뀌었으면 거절" '[[ $rc == 1 && $out == *"@home changed since the move"* ]] && is_subvol "$top/@home" && mounted "$h"'
chmod 750 "$h/bob"
mode_file=$(stat -c %a "$old/bob/file")
chmod 600 "$old/bob/file"
run undo
check "undo: 옛 /home이 바뀌었으면 거절" '[[ $rc == 1 && $out == *"old /home in buntos-full changed"* ]] && is_subvol "$top/@home"'
chmod "$mode_file" "$old/bob/file"
bg setpriv --reuid=61002 --regid=61002 --clear-groups sleep 300
sleep 0.2
run undo
check "undo: 사람 사용자의 프로세스가 있으면 거절" '[[ $rc == 1 && $out == *"log out first"* ]] && is_subvol "$top/@home"'
stop_bg
run undo
check "undo 성공" '[[ $rc == 0 && $out == *"undone"* ]]'
check "undo 뒤: 처음과 같다" 'untouched'
run undo
check "다시 undo: 할 것 없음" '[[ $rc == 1 && $out == *"nothing to undo"* ]]'

echo "== 다시 move, 다시 켠 것처럼 하고 finish"
run move
check "다시 move 성공" '[[ $rc == 0 ]] && [[ $(snap "$top/@home") == "$base" ]]'
# 다시 켜기: initramfs가 @home을 붙이고 home=@home을 적는다
umount "$h"
sed -i 's/^home=.*/home=@home/' "$choice"
run finish
check "finish: /home이 @home에 붙지 않았으면 거절" '[[ $rc == 1 && $out == *"/home is not on @home"* ]]'
run mount
check "mount: @home을 붙인다(옛 initramfs 대신)" '[[ $rc == 0 && $out == *"mounted @home on /home"* && $(findmnt -no FSROOT --mountpoint "$h") == /@home ]]'
check "mount: 루트와 같은 마운트 옵션" '[[ $(findmnt -no VFS-OPTIONS --mountpoint "$h") == "$(findmnt -no VFS-OPTIONS --mountpoint "$r")" ]]'
sed -i '1s/.*/# root=roots\/other/' "$top/home-move.list"
run finish
check "finish: 다른 루트에서 옮긴 것이면 거절" '[[ $rc == 1 && $out == *"made from '"'"'roots/other'"'"'"* ]] && [[ $(snap "$old") == "$base" ]]'
sed -i '1s/.*/# root=buntos-full/' "$top/home-move.list"
echo extra >"$old/bob/written-while-unmounted"
run finish
check "finish: 옛 /home이 옮긴 뒤 바뀌었으면 지우지 않는다" '[[ $rc == 1 && $out == *"changed since the move"* && -f $old/bob/written-while-unmounted ]]'
rm "$old/bob/written-while-unmounted"
python3 -I -c 'import os, sys; s = os.lstat(sys.argv[2]); os.utime(sys.argv[1], ns=(s.st_atime_ns, s.st_mtime_ns))' "$old/bob" "$top/@home/bob"
run finish
check "finish 성공" '[[ $rc == 0 && $out == *"emptied the old /home in buntos-full"* ]]'
check "옛 /home이 비었다(폴더는 남는다)" '[[ -d $old && -z $(find "$old" -mindepth 1 | head -n 1) ]]'
check "목록을 지웠다" '[[ ! -e $top/home-move.list ]]'
check "@home은 그대로" '[[ $(snap "$top/@home") == "$base" ]] && mounted "$h"'
run status
check "status: 옮기기 끝" '[[ $out == *"/home: on @home"* && $out == *"this boot: home=@home"* && $out != *"move: done"* ]]'
run finish
check "다시 finish: 할 것 없음" '[[ $rc == 1 && $out == *"no move to finish"* ]]'
run undo
check "finish 뒤 undo: 할 것 없음" '[[ $rc == 1 && $out == *"nothing to undo"* ]]'

echo "== mount: 이 배치가 아닐 때"
umount "$h"
mount -t tmpfs none "$h"
run status
check "status: /home이 다른 것에 붙음" '[[ $out == *"/home: on something else (none)"* ]]'
run move
check "move: /home이 다른 것에 붙었으면 거절" '[[ $rc == 1 && $out == *"is a mount point already"* ]]'
umount "$h"
out=$(env PATH="$w/bin:$PATH" BUNTOS_HOME_ROOT="$top" BUNTOS_HOME_RUN="$w/run" BUNTOS_HOME_BOOTCONF="$bootconf" \
	"$sh_under_test" "$tool" mount 2>&1) && rc=0 || rc=$?
check "mount: 맨 위가 루트면(데스크톱 배치) 아무것도 안 한다" '[[ $rc == 0 && -z $out ]] && ! mounted "$top/home"'
mkdir "$w/tmpfsroot"
mount -t tmpfs none "$w/tmpfsroot"
out=$(env PATH="$w/bin:$PATH" BUNTOS_HOME_ROOT="$w/tmpfsroot" BUNTOS_HOME_RUN="$w/run" BUNTOS_HOME_BOOTCONF="$bootconf" \
	"$sh_under_test" "$tool" mount 2>&1) && rc=0 || rc=$?
check "mount: 루트가 btrfs가 아니면 아무것도 안 한다" '[[ $rc == 0 && -z $out ]]'
umount "$w/tmpfsroot"
# 자리 폴더가 아직 없어도(initramfs가 만들지 않았을 때) 만든다
out=$(env PATH="$w/bin:$PATH" BUNTOS_HOME_ROOT="$r" BUNTOS_HOME_RUN="$w/run-new/buntos" BUNTOS_HOME_BOOTCONF="$bootconf" \
	"$sh_under_test" "$tool" mount 2>&1) && rc=0 || rc=$?
check "mount: 자리 폴더가 없으면 만들고 붙인다" '[[ $rc == 0 && $(findmnt -no FSROOT --mountpoint "$h") == /@home && -e $w/run-new/buntos/home.lock ]]'
check "맨 위를 붙였던 자리가 남지 않았다" '[[ -z $(find "$w/run" "$w/run-new/buntos" -maxdepth 1 -name "home*.??????") ]]'
check "도구가 붙인 맨 위가 남지 않았다" '! grep -q -e " $w/run/" -e " $w/run-new/" /proc/self/mountinfo'

echo
echo "통과 $pass, 실패 $fail"
[[ $fail == 0 ]]

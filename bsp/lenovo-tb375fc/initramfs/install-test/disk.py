#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""설치 모드 시험의 디스크(run.py가 쓴다).

- make: 안드로이드가 쓰는 꼴의 디스크. GPT는 TB375FC와 같게 짠다. 4096바이트 섹터, 항목 82개, 뒤쪽 항목은 머리보다 7칸 앞,
  userdata 뒤에도 파티션이 있다. super에는 vendor_a가 두 구간으로 나뉘어 있다(liblp 형식)
- images: 설치할 이미지. 작은 busybox 루트를 읽기 전용 서브볼륨으로 만들어 btrfs send로 뜬다(root가 필요하다)
- check: 설치가 끝난 디스크. 파티션 표 둘, 건드리지 않아야 할 파티션, btrfs의 배치, 펌웨어를 원본과 맞댄다(root가 필요하다)
- replay: blklogwrites의 기록에서 아무 쓰기에서나 전원이 나간 디스크를 되살린다
"""

import binascii
import ctypes
import hashlib
import os
import random
import shutil
import struct
import subprocess
import sys
import tempfile
import uuid

S = 4096
MIB = (1 << 20) // S
ENTRIES = 82
FULL = {128: 31240192, 256: 62492672}


def logical(vendor):
    """vendor_a를 두 구간으로 나눠 담은 super의 조각들: (자리, 내용)"""
    cut = len(vendor) // 2 // S * S
    spans = [(0, cut, 4096), (cut, len(vendor), 200000)]
    extents = [((b - a) // 512, 0, at, 0) for a, b, at in spans] + [(8, 0, 2048, 0)]

    def part(name, first, count):
        return struct.pack("<36sIIII", name, 1, first, count, 1)

    tables = [
        part(b"system_a", 2, 1) + part(b"vendor_a", 0, 2) + part(b"vendor_b", 0, 0),
        b"".join(struct.pack("<QIQI", *e) for e in extents),
        struct.pack("<36sIQ", b"default", 0, 0) + struct.pack("<36sIQ", b"main_a", 0, 1 << 30),
        struct.pack("<QIIQ36sI", 2048, 1 << 20, 0, 1 << 30, b"super", 0),
    ]
    body = b"".join(tables)
    desc, at = b"", 0
    for t, size in zip(tables, (52, 24, 48, 64)):
        desc += struct.pack("<III", at, len(t) // size, size)
        at += len(t)

    def header(checksum):
        h = struct.pack("<IHHI32sI32s", 0x414C5030, 10, 2, 256, checksum, len(body), hashlib.sha256(body).digest())
        return h + desc + struct.pack("<I", 1).ljust(128, b"\0")

    def geometry(checksum):
        return struct.pack("<II32sIII", 0x616C4467, 52, checksum, 65536, 3, 4096)

    meta = header(hashlib.sha256(header(bytes(32))).digest()) + body
    geo = geometry(hashlib.sha256(geometry(bytes(32))).digest()).ljust(4096, b"\0")
    out = [(at * 512, vendor[a:b]) for a, b, at in spans] + [(4096, geo + geo)]
    # 슬롯 셋이 두 벌. 셋째 슬롯은 비어 있다
    return out + [(12288 + i * 65536, meta) for i in (0, 1, 3, 4)]


def make(out, sectors, nvdata, vendor):
    rnd = random.Random(1)

    def guid():
        return uuid.UUID(int=rnd.getrandbits(128)).bytes_le

    with open(vendor, "rb") as f:
        vendor = f.read()
    vendor += b"\0" * (-len(vendor) % S)
    last_usable = sectors - 1 - 8
    sizes = [("misc", 1), ("nvdata", 64), ("persist", 8)] + [(f"pad{i}", 1) for i in range(8)]
    sizes += [("boot_a", 64), ("boot_b", 64), ("metadata", 64), ("super", 1024)]
    parts, at = [], 2048
    for name, mib in sizes:
        parts.append((name, at, at + mib * MIB - 1))
        at += mib * MIB
    end = last_usable - 272 * MIB
    parts += [("userdata", at, end), ("flashinfo", end + 1, last_usable)]
    linux = uuid.UUID("0fc63daf-8483-4772-8e79-3d69d8477de4").bytes_le
    entries = b"".join(
        linux + guid() + struct.pack("<QQQ", a, b, 0) + n.encode("utf-16le").ljust(72, b"\0") for n, a, b in parts
    ).ljust(ENTRIES * 128, b"\0")
    disk_guid = guid()

    def header(my, alt, at):
        h = bytearray(
            struct.pack(
                "<8sIIIIQQQQ16sQIII",
                b"EFI PART",
                0x10000,
                92,
                0,
                0,
                my,
                alt,
                8,
                last_usable,
                disk_guid,
                at,
                ENTRIES,
                128,
                binascii.crc32(entries),
            )
        )
        h[16:20] = struct.pack("<I", binascii.crc32(bytes(h)))
        return bytes(h).ljust(S, b"\0")

    where = {n: a * S for n, a, _ in parts}
    with open(out, "wb") as f:
        f.truncate(sectors * S)

        def put(at, data):
            f.seek(at)
            f.write(data)

        put(446, struct.pack("<BBBBBBBBII", 0, 0, 2, 0, 0xEE, 255, 255, 255, 1, min(sectors - 1, 0xFFFFFFFF)))
        put(510, b"\x55\xaa")
        put(S, header(1, sectors - 1, 2) + entries)
        put((sectors - 8) * S, entries)
        put((sectors - 1) * S, header(sectors - 1, 1, sectors - 8))
        # bootloader_control: _b로 켜고, 남은 횟수는 6
        bc = bytearray(32)
        bc[0:3], bc[4:8], bc[8], bc[9] = b"_b\0", b"BCAB", 1, 2
        bc[12], bc[14] = 14 | (7 << 4) | 0x80, 15 | (6 << 4)
        bc[28:32] = struct.pack("<I", binascii.crc32(bytes(bc[:28])))
        put(where["misc"] + 0x800, bytes(bc))
        with open(nvdata, "rb") as n:
            put(where["nvdata"], n.read())
        for name in ("boot_a", "boot_b", "metadata", "userdata", "flashinfo", "persist"):
            put(where[name], rnd.randbytes(2 << 20))
        for at, data in logical(vendor):
            put(where["super"] + at, data)
        # 새 루트가 될 자리에 옛 btrfs처럼 보이는 것. 지우지 않고 표만 바꾸면 이것으로 켜려 든다
        old = (end + 1 - 80 * 1024 * MIB) // MIB * MIB * S
        put(old + 0x10040, b"_BHRfS_M")
        put(old + 0x1012B, b"stale")


def table(path):
    """앞뒤 표를 확인하고 이름마다 (처음, 끝, 항목)을 낸다"""
    with open(path, "rb") as f:
        n = os.fstat(f.fileno()).st_size // S
        found = []
        for lba in (1, n - 1):
            f.seek(lba * S)
            h = bytearray(f.read(92))
            crc = struct.unpack_from("<I", h, 16)[0]
            h[16:20] = bytes(4)
            my, alt, first, last = struct.unpack_from("<QQQQ", h, 24)
            at, count, size, sums = struct.unpack_from("<QIII", h, 72)
            f.seek(at * S)
            e = f.read(count * size)
            if h[:8] != b"EFI PART" or binascii.crc32(h) != crc or binascii.crc32(e) != sums or my != lba:
                raise ValueError(f"bad table at {lba}")
            found.append(((first, last, bytes(h[56:72]), count, e), alt))
    (a, a_alt), (b, b_alt) = found
    if a != b or a_alt != n - 1 or b_alt != 1:
        raise ValueError("the two tables differ")
    parts = {}
    for i in range(0, len(a[4]), 128):
        e = a[4][i : i + 128]
        if any(e[:16]):
            parts[e[56:].decode("utf-16le").rstrip("\0")] = (*struct.unpack_from("<QQ", e, 32), e)
    return parts


def digest(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def tree(d):
    return {
        os.path.relpath(os.path.join(w, x), d): digest(os.path.join(w, x)) for w, _, names in os.walk(d) for x in names
    }


def spans(f, start, end):
    """파일에서 내용이 있는 자리들"""
    while start < end:
        try:
            a = os.lseek(f, start, os.SEEK_DATA)
        except OSError:  # 뒤가 모두 비었다
            return
        if a >= end:
            return
        start = os.lseek(f, a, os.SEEK_HOLE)
        yield a, min(start, end)


def same(before, after, start=0, end=None):
    """두 디스크의 그 자리가 같은가. 빈 자리와 0은 같다"""
    a, b = os.open(before, os.O_RDONLY), os.open(after, os.O_RDONLY)
    try:
        end = os.fstat(a).st_size if end is None else end
        for f in (a, b):
            for x, y in spans(f, start, end):
                while x < y:
                    n = min(1 << 20, y - x)
                    if os.pread(a, n, x) != os.pread(b, n, x):
                        return False
                    x += n
        return True
    finally:
        os.close(a)
        os.close(b)


def saved_tables(path):
    """컴퓨터가 받아 두는 원래 표의 해시: 첫 파티션이 올 수 있는 자리 앞과 마지막 자리 뒤"""
    with open(path, "rb") as f:
        head = f.read(8 * S)
        f.seek(-8 * S, os.SEEK_END)
        return hashlib.sha256(head + f.read()).hexdigest()


def slot(path):
    """misc가 가리키는 다음 슬롯: 우선순위가 높고 횟수가 남은 쪽"""
    with open(path, "rb") as f:
        f.seek(table(path)["misc"][0] * S + 0x800)
        b = f.read(32)
    a, b = b[12], b[14]
    return "a" if (a & 15) > (b & 15) and a >> 4 else "b"


def run(*cmd):
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout.strip()


def firmware(manifest):
    """보드의 매니페스트가 정한 (원천 경로, 목적지)"""
    with open(manifest) as f:
        rows = [line.rstrip("\n").split("\t") for line in f if not line.startswith("#")]
    return [(r[1], r[2]) for r in rows if r[0] == "file" and r[2] != "-"]


# 끄기 전의 stty는 콘솔에 쓴 글이 다 나갈 때까지 기다린다(TCSADRAIN). 없으면 마지막 줄이 가끔 사라진다
INIT = """#!/bin/sh
[ $$ = 1 ] || exit 0
echo "ROOT subvol=$(sed -n 's/.* \\/ .*subvol=\\([^ ,]*\\).*/\\1/p' /proc/self/mountinfo) home=$(grep -c ' /home ' /proc/mounts)"
echo ROOT-END
stty -echo
poweroff -f
"""


def images(out, busybox, versions):
    """versions의 (판, 커널 판, MiB)마다 out/<판>.zst와, 맞대 볼 out/<판>/{blob,boot-release.img}"""
    pool, mnt = f"{out}/pool.btrfs", f"{out}/mnt"
    os.makedirs(mnt)
    with open(pool, "wb") as f:
        f.truncate(1 << 30)
    run("mkfs.btrfs", "-q", "-f", pool)
    run("mount", "-o", "loop", pool, mnt)
    try:
        for version, kernel, mib in versions:
            r = f"{mnt}/{version}"
            run("btrfs", "subvolume", "create", r)
            boot, mods = f"{r}/usr/lib/buntos/boot/{kernel}", f"{r}/usr/lib/modules/{kernel}"
            for d in (
                "bin",
                "sbin",
                "proc",
                "sys",
                "dev",
                "run",
                "etc",
                "root",
                "home",
                "usr/lib/firmware",
                boot,
                mods,
            ):
                os.makedirs(os.path.join(r, d))
            shutil.copy(busybox, f"{r}/bin/busybox")
            for a in ("sh", "grep", "poweroff", "sed", "stty"):
                os.symlink("busybox", f"{r}/bin/{a}")
            keep = f"{out}/{version}"
            os.makedirs(keep)
            for path, data in (
                (f"{r}/sbin/init", INIT.encode()),
                (f"{r}/usr/lib/buntos/image.info", f"version={version}\nkernel={kernel}\n".encode()),
                (f"{mods}/modules.dep", b"x\n"),
                (f"{boot}/boot-release.img", os.urandom(300000)),
                (f"{boot}/boot-dev.img", os.urandom(300000)),
                (f"{r}/usr/lib/blob", os.urandom(mib << 20)),
            ):
                with open(path, "wb") as f:
                    f.write(data)
            for path in (f"{boot}/boot-release.img", f"{r}/usr/lib/blob"):
                shutil.copy(path, keep)
            os.chmod(f"{r}/sbin/init", 0o755)
            run("btrfs", "property", "set", "-ts", r, "ro", "true")
            run("btrfs", "send", "-q", "-f", f"{out}/{version}.send", r)
            run("zstd", "-q", "-3", "--rm", "-f", f"{out}/{version}.send", "-o", f"{out}/{version}.zst")
            os.chmod(f"{out}/{version}.zst", 0o644)  # btrfs send는 root만 읽게 만든다. run.py는 root가 아닐 수 있다
    finally:
        run("umount", mnt)
    os.rmdir(mnt)
    os.remove(pool)


def check(before, after, version, src, manifest, whole):
    """잘못의 목록. src에는 원본(nvdata/, vendor/, images/)이 있다. whole이면 파티션을 새로 만들지 않고 userdata를 통째로 쓴 것"""
    bad = []

    def want(ok, why):
        if not ok:
            bad.append(why)

    old, new = table(before), table(after)
    if whole:
        want(new == old, "파티션 표가 바뀌었다")
        root = new["userdata"]
    else:
        u, v, root = old["userdata"], new["userdata"], new["buntos"]
        want(set(new) == set(old) | {"buntos"}, f"파티션 이름: {sorted(new)}")
        want(all(old[n] == new.get(n) for n in old if n != "userdata"), "다른 파티션의 항목이 바뀌었다")
        want(u[0] == v[0] and v[1] + 1 == root[0] and root[1] == u[1], "userdata와 buntos의 자리")
        want((root[1] - root[0] + 1) * S >= 80 << 30, "buntos가 80GiB보다 작다")
    at, size = root[0] * S, (root[1] - root[0] + 1) * S
    cleared = () if whole else ("userdata", "metadata")
    for n in set(old) - {"userdata", "boot_b", "misc"}:
        skip = 1 << 20 if n in cleared else 0
        want(same(before, after, old[n][0] * S + skip, (old[n][1] + 1) * S), f"{n}의 내용이 바뀌었다")
    boot = f"{src}/images/{version}/boot-release.img"
    with open(after, "rb") as f, open(boot, "rb") as b:
        for n in cleared:
            f.seek(new[n][0] * S)
            want(not any(f.read(1 << 20)), f"{n}의 앞을 비우지 않았다")
        f.seek(new["boot_b"][0] * S)
        want(f.read(os.path.getsize(boot)) == b.read(), "boot_b가 이미지의 출시용 커널이 아니다")
    want(slot(after) == "b", "다음 슬롯이 b가 아니다")

    loop = run("losetup", "-f", "--show", "-b", str(S), "-o", str(at), "--sizelimit", str(size), after)
    m = tempfile.mkdtemp()
    try:
        r = subprocess.run(["btrfs", "check", "--readonly", loop], capture_output=True, text=True)
        want(r.returncode == 0, f"btrfs check: {r.stderr[-300:]}")
        want(run("btrfs", "filesystem", "label", loop) == "buntos", "이름표가 buntos가 아니다")
        run("mount", "-o", "subvolid=5", loop, m)
        try:
            top, kept, roots = (sorted(os.listdir(d)) for d in (m, f"{m}/images", f"{m}/roots"))
            want(top == ["@home", "boot.conf", "firmware", "images", "roots"], f"맨 위: {top}")
            want(kept == [version], f"images/: {kept}")
            want(len(roots) == 1 and roots[0].startswith(f"{version}-"), f"roots/: {roots}")
            with open(f"{m}/boot.conf") as f:
                want(f"default=roots/{roots[0]}\n" in f.read(), "boot.conf의 default")
            fw = {dst: digest(f"{src}/{s}") for s, dst in firmware(manifest)}
            for d in ("firmware/files", f"roots/{roots[0]}/usr/lib/firmware"):
                want(tree(f"{m}/{d}") == fw, f"{d}가 원본과 다르다")
            want(
                digest(f"{m}/roots/{roots[0]}/usr/lib/blob") == digest(f"{src}/images/{version}/blob"),
                "루트의 내용이 다르다",
            )
        finally:
            run("umount", m)
    finally:
        run("losetup", "-d", loop)
        os.rmdir(m)
    return bad


# --- 전원 끊김 ------------------------------------------------------------------------------------------------------

FLUSH, FUA, DISCARD = 1, 2, 4


def writes(log):
    """blklogwrites 기록의 항목: (디스크의 자리, 길이, 깃발, 기록 안의 자리)"""
    out = []
    with open(log, "rb") as f:
        magic, _, n, size = struct.unpack("<QQQI", f.read(28))
        if magic != 0x6A736677736872:
            raise ValueError("not a write log")
        at = size
        for _ in range(n):
            f.seek(at)
            sector, count, flags, _ = struct.unpack("<QQQQ", f.read(32))
            at += size
            out.append((sector * size, count * size, flags, at))
            if not flags & DISCARD:
                at += count * size
    return out


def replay(base, log, cut, seed, out):
    """cut번째 쓰기를 내보낸 순간 전원이 나간 디스크. 마지막 flush까지는 모두 남고, 그 뒤의 것은 반쯤 남는다. 마지막 쓰기는
    섹터마다 남거나 사라진다"""
    libc = ctypes.CDLL(None, use_errno=True)
    libc.fallocate.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_long, ctypes.c_long]
    run("cp", "--sparse=always", base, out)
    rnd = random.Random(seed)
    es = writes(log)[:cut]
    safe = max((i for i, e in enumerate(es) if e[2] & FLUSH), default=-1)
    d = os.open(out, os.O_RDWR)
    with open(log, "rb") as f:
        for i, (off, n, flags, at) in enumerate(es):
            last = i == cut - 1
            if not n or not (i <= safe or (flags & FUA and not last) or rnd.random() < 0.5):
                continue
            if flags & DISCARD:
                libc.fallocate(d, 3, off, n)
                continue
            f.seek(at)
            data = f.read(n)
            step = S if last and i > safe else n
            for s in range(0, n, step):
                if step == n or rnd.random() < 0.5:
                    os.pwrite(d, data[s : s + step], off + s)
    os.close(d)


if __name__ == "__main__":
    # run.py가 root로 부르는 것들
    job, *args = sys.argv[1:]
    if job == "images":
        images(args[0], args[1], [(v, k, int(n)) for v, k, n in (a.split(":") for a in args[2:])])
    elif job == "check":
        problems = check(*args[:5], whole=args[5:] == ["whole"])
        print("\n".join(problems))
        sys.exit(bool(problems))
    else:
        sys.exit(f"unknown job: {job}")

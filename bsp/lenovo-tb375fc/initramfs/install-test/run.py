#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""설치 모드를 QEMU에서 처음부터 끝까지 시험한다. 태블릿은 건드리지 않는다.

이미지용 커널과 진짜 initramfs를 가상 태블릿(화면, 음량·전원 키, UFS처럼 섹터가 4096바이트인 디스크, 가짜 USB 장치 컨트롤러)에서
띄우고, 진짜 fastboot 명령으로 설치한 뒤(pc.sh) 디스크를 밖에서 들여다본다(disk.py). 빌드 VM에서 돈다.

사용법: run.py [--deb 파일 | --modules 디렉터리 --kernel 파일] [--tools 디렉터리] [--busybox 파일] [--recovery 파일]
               [--work 디렉터리] [--only 경우 이름]... [--jobs N] [--cuts N] [--keep]
  --deb       linux-image 꾸러미 (기본 ~/buntos-build/tb375fc/deb/linux-image-7*_arm64.deb)
  --modules, --kernel  꾸러미 대신 모듈을 설치한 디렉터리와 커널 Image. arm64 장비가 아닌 곳에서 다른 커널로 돌릴 때 쓴다
  --tools     arm64 fastboot·btrfs-progs·zstd가 있는 루트 (기본 /)
  --busybox, --recovery  mkinitramfs.sh에 그대로 넘긴다
  --work      작업 디렉터리 (기본 ~/buntos-build/tb375fc/install-test). 끝나면 기록(log/)만 남기고 지운다
  --only      이 경우만 돈다 (여러 번 줄 수 있다)
  --jobs      동시에 돌 경우의 수 (기본 1)
  --cuts      전원 끊김을 볼 자리의 수 (기본 12). 설치 한 번이 내는 쓰기는 300개쯤이다
  --keep      작업 디렉터리를 지우지 않는다
필요한 것: qemu-system-aarch64, busybox-static, btrfs-progs, zstd, erofs-utils, e2fsprogs, lz4, fastboot, 그리고 루프 장치를 쓰는
일(이미지 만들기와 디스크 확인)에 sudo
"""

import argparse
import concurrent.futures
import glob
import itertools
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import time
import traceback
import zlib

import disk

HERE = os.path.dirname(os.path.abspath(__file__))
BSP = os.path.dirname(os.path.dirname(HERE))
MANIFEST = f"{BSP}/firmware/manifest.tsv"
SUDO = [] if os.geteuid() == 0 else ["sudo", "-n"]
KVM = os.uname().machine == "aarch64" and os.access("/dev/kvm", os.R_OK | os.W_OK)
SIZE = "1472x920"  # 기기 화면의 반
KERNEL = "7.2.12-tb375fc-500"
# 판, 커널 판, 내용의 크기(MiB). 9.9.9는 다른 기기의 이미지다
IMAGES = [("1.0.6", KERNEL, 60), ("1.0.7", KERNEL, 3), ("9.9.9", "7.2.12-tb371fc-9", 3)]


def run(*cmd, **kw):
    r = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, **kw)
    if r.returncode:
        raise RuntimeError(f"{' '.join(map(str, cmd))}: {r.stdout[-2000:]}")
    return r.stdout


class Failed(Exception):
    pass


def want(ok, why):
    if not ok:
        raise Failed(why)


# --- 준비 -----------------------------------------------------------------------------------------------------------


def program(name):
    for d in ("usr/bin", "usr/sbin", "bin", "sbin"):
        p = os.path.join(A.tools, d, name)
        if os.access(p, os.X_OK):
            return p
    raise SystemExit(f"{name}이 없다")


def prepare():
    """커널, initramfs, 컴퓨터의 디스크, 이미지, 설치 전 디스크 둘"""
    w = A.work
    if A.modules:
        modules, kernel = A.modules, A.kernel
    else:
        deb = A.deb or next(
            iter(glob.glob(os.path.expanduser("~/buntos-build/tb375fc/deb/linux-image-7*_arm64.deb"))), ""
        )
        run("dpkg-deb", "-x", deb, f"{w}/pkg")
        modules, kernel = f"{w}/pkg", glob.glob(f"{w}/pkg/boot/vmlinuz-*")[0]
    os.symlink(os.path.abspath(kernel), f"{w}/kernel")
    with open(f"{w}/extra.list", "w") as f:
        f.write("virtio_blk\ndummy_hcd\nvirtio_gpu\nvirtio_input\n")
    cmd = [f"{BSP}/initramfs/mkinitramfs.sh", "--modules", modules, "--extra-modules", f"{w}/extra.list"]
    cmd += ["--busybox", A.busybox, "--tools", A.tools, "--out", f"{w}/plain.lz4"]
    print(run(*cmd, *(["--recovery", A.recovery] if A.recovery else [])).strip())
    # 화면을 맞댈 그림은 initramfs에 든 바로 그 프로그램으로 그린다
    with open(f"{w}/buntos-recovery", "wb") as f:
        unpacked = subprocess.Popen(["lz4", "-dc", f"{w}/plain.lz4"], stdout=subprocess.PIPE)
        subprocess.run(
            ["cpio", "-i", "--quiet", "--to-stdout", "usr/bin/buntos-recovery"], stdin=unpacked.stdout, stdout=f
        )
        unpacked.wait()
    os.chmod(f"{w}/buntos-recovery", 0o755)
    layer("initrd", {"init": f"{HERE}/pc.sh", "init.real": f"{BSP}/initramfs/init"})
    with open(f"{BSP}/board/tb375fc.conf") as f:
        conf = [x for x in f if not x.startswith(("root-", "erase-"))]
    with open(f"{w}/whole.conf", "w") as f:
        f.writelines([*conf, "root-partition=userdata\n"])
    layer("initrd-whole", {"usr/lib/buntos/board.conf": f"{w}/whole.conf"}, "initrd")

    src = f"{w}/src"
    os.makedirs(src)
    for path, _ in disk.firmware(MANIFEST):
        os.makedirs(os.path.dirname(f"{src}/{path}"), exist_ok=True)
        with open(f"{src}/{path}", "wb") as f:
            f.write(os.urandom(150000))
    run("mkfs.erofs", "-zlz4hc", f"{w}/vendor.erofs", f"{src}/vendor")
    run("mkfs.ext4", "-q", "-F", "-b", "4096", "-d", f"{src}/nvdata", f"{w}/nvdata.ext4", "64M")
    images = [":".join(map(str, i)) for i in IMAGES]
    run(*SUDO, sys.executable, f"{HERE}/disk.py", "images", f"{src}/images", A.busybox, *images)

    pc = f"{w}/pc"
    for d in ("usr/bin", "images", "tmp", "dev", "sys", "proc"):
        os.makedirs(f"{pc}/{d}")
    fastboot = program("fastboot")
    shutil.copy(fastboot, f"{pc}/usr/bin/fastboot")
    for lib in re.findall(r"(/\S+) \(0x", run(fastboot, env={"LD_TRACE_LOADED_OBJECTS": "1"})):
        os.makedirs(os.path.dirname(pc + lib), exist_ok=True)
        shutil.copy(lib, pc + lib)
    for version, _, _ in IMAGES:
        shutil.copy(f"{src}/images/{version}.zst", f"{pc}/images")
    run("mkfs.ext4", "-q", "-F", "-d", pc, f"{w}/pc.ext4", "300M")
    for gb, sectors in disk.FULL.items():
        disk.make(f"{w}/{gb}.img", sectors, f"{w}/nvdata.ext4", f"{w}/vendor.erofs")


def layer(name, files, base="plain.lz4"):
    """initramfs 위에 파일을 덧댄다. 뒤에 온 것이 이긴다"""
    d = f"{A.work}/{name}.d"
    for to, src in files.items():
        os.makedirs(os.path.dirname(f"{d}/{to}"), exist_ok=True)
        shutil.copy(src, f"{d}/{to}")
        os.chmod(f"{d}/{to}", 0o755)
    pack = subprocess.run(
        "cpio -o -H newc --quiet | lz4 -l -q",
        shell=True,
        cwd=d,
        input="\n".join(files).encode(),
        capture_output=True,
        check=True,
    )
    shutil.copy(f"{A.work}/{base}", f"{A.work}/{name}")
    with open(f"{A.work}/{name}", "ab") as f:
        f.write(pack.stdout)


# --- 가상 태블릿 ----------------------------------------------------------------------------------------------------


class Tablet:
    count = itertools.count(1)

    def __init__(self, name, disk, pc="", leave="", screen=True, whole=False, record=None):
        w = A.work
        self.id = f"{name}-{next(Tablet.count)}"
        self.log, self.sock = f"{w}/log/{self.id}.log", f"{w}/{self.id}.qmp"
        root = "userdata" if whole else "buntos"
        append = f"console=ttyAMA0 root=PARTLABEL={root} rootfstype=btrfs rw buntos.wait=8 androidboot.slot_suffix=_b"
        append += (f" pc={pc}" if pc else "") + (f" pc.leave={leave}" if leave else "")
        node = f"node-name=d0,file.driver=file,file.filename={disk},driver="
        node += f"blklogwrites,log-sector-size=4096,log.driver=file,log.filename={record}" if record else "raw"
        x, y = SIZE.split("x")
        cmd = ["qemu-system-aarch64", "-M", "virt", "-smp", "2", "-m", "1024", "-display", "none", "-monitor", "none"]
        cmd += ["-cpu", "host", "-accel", "kvm"] if KVM else ["-cpu", "cortex-a76", "-accel", "tcg,thread=multi"]
        cmd += ["-serial", f"file:{self.log}", "-no-reboot", "-qmp", f"unix:{self.sock},server=on,wait=off"]
        cmd += ["-kernel", f"{w}/kernel", "-initrd", f"{w}/initrd-whole" if whole else f"{w}/initrd", "-append", append]
        cmd += [
            "-blockdev",
            node,
            "-device",
            "virtio-blk-pci,drive=d0,logical_block_size=4096,physical_block_size=4096",
        ]
        cmd += [
            "-drive",
            f"if=none,id=d1,file={w}/pc.ext4,format=raw,readonly=on",
            "-device",
            "virtio-blk-pci,drive=d1",
        ]
        if screen:
            cmd += ["-device", f"virtio-gpu-pci,xres={x},yres={y}", "-device", "virtio-keyboard-pci"]
        self.vm = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.at, self.monitor = 0, None

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.off()

    def off(self):
        """전원을 끊는다"""
        self.vm.kill()
        self.vm.wait()

    def text(self):
        try:
            with open(self.log, errors="replace") as f:
                return f.read()
        except FileNotFoundError:
            return ""

    def see(self, *patterns, t=90):
        """앞서 본 줄 뒤에서 무늬 가운데 하나를 기다린다. 무엇을 봤는지 낸다"""
        end = time.time() + t
        while True:
            over = self.vm.poll() is not None or time.time() > end
            found = [m for p in patterns if (m := re.compile(p).search(self.text(), self.at))]
            if found:
                m = min(found, key=lambda m: m.start())
                self.at = m.end()
                return m
            want(not over, f"{self.id}: {' | '.join(patterns)}이 나오지 않았다: {self.text()[self.at :][-500:]}")
            time.sleep(0.1)

    def ends(self, t=30):
        try:
            self.vm.wait(t)
        except subprocess.TimeoutExpired:
            raise Failed(f"{self.id}: 꺼지지 않았다") from None

    def qmp(self, command, **arguments):
        if not self.monitor:
            self.monitor = socket.socket(socket.AF_UNIX)
            self.monitor.connect(self.sock)
            self.replies = self.monitor.makefile()
            self.replies.readline()
            self.qmp("qmp_capabilities")
        self.monitor.sendall(json.dumps({"execute": command, "arguments": arguments}).encode() + b"\n")
        while "event" in (r := json.loads(self.replies.readline())):
            pass
        want("error" not in r, f"QMP: {r}")

    def press(self, key, seconds=0.2):
        for down in (True, False):
            data = {"down": down, "key": {"type": "qcode", "data": key}}
            try:
                self.qmp("input-send-event", events=[{"type": "key", "data": data}])
            except (OSError, ValueError):
                # 누르자마자 다시 켜져 QEMU가 끝났으면 뗄 것이 없다
                want(not down, "키를 누르지 못했다")
                return
            if down:
                time.sleep(seconds)

    def confirm(self):
        time.sleep(0.5)
        self.press("power", 3.8)

    def shows(self, screen, t=20, **facts):
        """화면이 같은 사실로 그린 그림과 픽셀까지 같아지기를 기다린다"""
        base = f"{A.work}/log/{self.id}-{screen}"
        with open(f"{base}.facts", "w") as f:
            f.writelines(f"{k}={v}\n" for k, v in {"model": "TB375FC", "android": 1, "stage": "new", **facts}.items())
        run(
            f"{A.work}/buntos-recovery", "preview", f"install-{screen}", f"{base}.png", SIZE, "--facts", f"{base}.facts"
        )
        end = time.time() + t
        while True:
            self.qmp("screendump", filename=f"{base}.ppm")
            if (n := different(f"{base}.ppm", f"{base}.png")) == 0:
                break
            want(time.time() < end, f"화면이 {screen}과 다르다(다른 바이트 {n}개, {base}.ppm)")
            time.sleep(0.5)
        for x in ("facts", "ppm", "png"):
            os.remove(f"{base}.{x}")


def different(ppm, png):
    with open(ppm, "rb") as f:
        _, w, h, _, a = f.read().split(maxsplit=4)
    with open(png, "rb") as f:
        data = f.read()
    at, packed, line = 8, b"", 1 + int(w) * 3
    while at < len(data):
        n, kind = struct.unpack_from(">I4s", data, at)
        packed += data[at + 8 : at + 8 + n] if kind == b"IDAT" else b""
        at += 12 + n
    raw = zlib.decompress(packed)
    b = b"".join(raw[y * line + 1 : (y + 1) * line] for y in range(int(h)))
    return 0 if a == b else sum(x != y for x, y in zip(a, b, strict=True))


# --- 경우 -----------------------------------------------------------------------------------------------------------

CASES = {}


def case(f):
    CASES[f.__name__.removeprefix("case_")] = f
    return f


def fresh(name, gb=128):
    d = f"{A.work}/{name}.img"
    run("cp", "--sparse=always", f"{A.work}/{gb}.img", d)
    return d


def installed(d, version="1.0.6", gb=128, whole=False):
    """설치가 끝난 디스크가 맞고, 새 루트로 켜진다"""
    cmd = [
        *SUDO,
        sys.executable,
        f"{HERE}/disk.py",
        "check",
        f"{A.work}/{gb}.img",
        d,
        version,
        f"{A.work}/src",
        MANIFEST,
    ]
    r = subprocess.run(cmd + ["whole"] * whole, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    want(r.returncode == 0, f"디스크: {r.stdout.strip()}")
    with Tablet("boot", d, whole=whole) as t:
        m = t.see(r"ROOT subvol=(\S*) home=(\d)")
        want(m[1].startswith(f"/roots/{version}-") and m[2] == "1", m[0])
        t.see("ROOT-END")


def finish(t):
    """설치가 끝까지 간다. 확인 화면이 다시 나오면 다시 누른다"""
    while True:
        m = t.see(r"PC: state=(confirm|done|failed)[^\n]*", r"ROOT-END")
        if "failed" in m[0]:
            raise Failed(f"{t.id}: {m[0]}")
        if "confirm" not in m[0]:
            t.ends()
            return
        t.confirm()


@case
def case_install():
    """확인하고, 설치하고, 새 시스템으로 켠다"""
    d = fresh("install")
    with Tablet("install", d, "1.0.6") as t:
        want(t.see(r"PC: tables=(\w+)")[1] == disk.saved_tables(d), "컴퓨터가 받은 원래 표가 디스크의 것과 다르다")
        t.see("PC: state=confirm")
        u = disk.table(d)["userdata"]
        now = (u[1] - u[0] + 1) * disk.S
        # 새 파티션은 80GiB 이상이고 1MiB에 맞춰 시작한다
        root = u[1] + 1 - (u[1] + 1 - 80 * 1024 * disk.MIB) // disk.MIB * disk.MIB
        root *= disk.S
        size = os.path.getsize(f"{A.work}/src/images/1.0.6.zst")
        t.shows(
            "confirm",
            stage="receive",
            version="1.0.6",
            size=size,
            sha256="0" * 64,
            image="x",
            android_now=now,
            android_after=now - root,
            root=root,
        )
        # 3초를 채우지 않으면 지우지 않는다
        t.press("power", 1.5)
        time.sleep(3)
        want(disk.same(f"{A.work}/128.img", d), "확인하기 전에 디스크가 바뀌었다")
        t.confirm()
        for s in ("receiving", "installing", "done"):
            t.see(f"PC: state={s}")
        t.ends()
    installed(d)


@case
def case_android():
    """아무것도 하지 않고 안드로이드로 돌아간다. 슬롯 표시만 바뀐다"""
    d = fresh("android")
    with Tablet("android", d, "1.0.6", "idle") as t:
        t.see("PC: state=ready")
        t.see("PC: left")
        t.shows("linked")
        t.press("power")
        t.ends()
    want(disk.slot(d) == "a", "다음 슬롯이 a가 아니다")
    misc = disk.table(d)["misc"]
    want(
        disk.same(f"{A.work}/128.img", d, 0, misc[0] * disk.S)
        and disk.same(f"{A.work}/128.img", d, (misc[1] + 1) * disk.S),
        "misc 말고 다른 곳이 바뀌었다",
    )


@case
def case_cancel():
    """확인 화면을 음량 키로 거두거나 컴퓨터가 떠나면 아무것도 바뀌지 않는다"""
    d = fresh("cancel")
    with Tablet("cancel", d, "1.0.6") as t:
        t.see("PC: state=confirm")
        time.sleep(0.5)
        t.press("volumedown")
        t.see("PC: state=ready detail=cancelled")
    with Tablet("cancel", d, "1.0.6", "confirm") as t:
        t.see("PC: left")
        t.shows("linked", 30)
        t.confirm()
        # 기다리는 화면에서 전원 키는 안드로이드로 돌아가기다
        t.ends()
    want(disk.table(d) == disk.table(f"{A.work}/128.img"), "파티션 표가 바뀌었다")


def halfway(name):
    """이미지를 반쯤 받고 컴퓨터가 떠난 뒤 전원이 끊긴 디스크"""
    d = fresh(name, 256)
    with Tablet(name, d, "1.0.6", "2") as t:
        t.see("PC: state=confirm")
        t.confirm()
        t.see("PC: left")
        size = os.path.getsize(f"{A.work}/src/images/1.0.6.zst")
        t.shows("paused", stage="receive", version="1.0.6", size=size, sha256="0" * 64, image="x", offset=32 << 20)
    return d


@case
def case_resume():
    """받다가 끊기면 받은 자리부터 잇는다. 다시 묻지 않는다. 파티션 표의 앞쪽이 깨졌으면 뒤쪽으로 되살린다"""
    d = halfway("resume")
    with open(d, "r+b") as f:
        f.seek(disk.S)
        f.write(bytes(disk.S))
    with Tablet("resume", d, "1.0.6", "rest") as t:
        t.see("rewriting it from the second")
        m = t.see(r"PC: state=(\w+) detail=\S* offset=(\d+)")
        want(m.groups() == ("receiving", str(32 << 20)), m[0])
        t.see("PC: state=done")
        t.ends()
    installed(d, gb=256)


@case
def case_replace():
    """받다 만 이미지 대신 다른 판을 받는다"""
    d = halfway("replace")
    with Tablet("replace", d, "1.0.7") as t:
        want(t.see(r"PC: state=(\w+)")[1] == "receiving", "받던 자리에서 켜지지 않았다")
        t.see("PC: state=done")
        t.ends()
    installed(d, "1.0.7", 256)


@case
def case_reject():
    """받은 이미지의 해시가 틀렸거나 다른 기기의 것이면 멈춘다. 다시 시도하면 다른 이미지를 받는다"""
    d = fresh("reject")
    with Tablet("reject", d, "1.0.7!,9.9.9,1.0.7") as t:
        t.see("PC: state=confirm")
        t.confirm()
        for why in ("the received image is damaged", "this image is for another device"):
            t.see(f"PC: state=failed detail=[^\n]*{why}")
            time.sleep(1)
            t.press("power")
            t.see("PC: begin")
        t.see("PC: state=done")
        t.ends()
    installed(d, "1.0.7")


@case
def case_damaged():
    """buntOS가 있던 파티션이 망가졌으면 설치 모드가 아니라 복구로 간다"""
    d = halfway("damaged")
    with open(d, "r+b") as f:
        f.seek(disk.table(d)["buntos"][0] * disk.S)
        f.write(os.urandom(1 << 20))
    with Tablet("damaged", d) as t:
        want("menu" in t.see(r"recovery: (install mode|menu \(auto\))")[0], "설치 모드로 갔다")


@case
def case_blind():
    """화면이 없으면 디스크를 건드리지 않고 셸로 남는다"""
    d = fresh("blind")
    with Tablet("blind", d, screen=False) as t:
        t.see("recovery: the install did not run")
        t.see("staying in the initramfs")
    want(disk.same(f"{A.work}/128.img", d), "디스크가 바뀌었다")


@case
def case_whole():
    """파티션을 새로 만들지 않고 userdata를 통째로 쓰는 보드 설명(root-from이 없는 것)"""
    d = fresh("whole")
    with Tablet("whole", d, "1.0.6", whole=True) as t:
        finish(t)
    installed(d, whole=True)


@case
def case_cuts():
    """설치하는 동안의 쓰기를 적어 두고, 아무 데서나 전원이 끊긴 디스크를 되살려 끝까지 가는지 본다"""
    d, log = fresh("cuts"), f"{A.work}/cuts.log"
    open(log, "wb").close()
    with Tablet("cuts", d, "1.0.6", record=log) as t:
        finish(t)
    n, bad = len(disk.writes(log)), []
    for i in range(A.cuts):
        cut = 1 + (n - 1) * i // max(A.cuts - 1, 1)
        try:
            disk.replay(f"{A.work}/128.img", log, cut, i, d)
            with Tablet("cuts", d, "1.0.6") as t:
                finish(t)
            installed(d)
        except Failed as e:
            bad.append(f"{cut}/{n}번째 쓰기, 씨앗 {i}: {e}")
    want(not bad, "\n".join(bad))


def one(name):
    start = time.time()
    try:
        CASES[name]()
        why = None
    except Failed as e:
        why = str(e)
    except Exception:
        why = traceback.format_exc()
    took = f"{time.time() - start:.0f}초"
    head = CASES[name].__doc__.split(". ")[0]
    print(f"통과: {name} ({took}) {head}" if why is None else f"실패: {name} ({took}) {why}", flush=True)
    if not A.keep and why is None and os.path.exists(f"{A.work}/{name}.img"):
        os.remove(f"{A.work}/{name}.img")
    return why is None


def main():
    p = argparse.ArgumentParser(usage=__doc__)
    for o in ("deb", "modules", "kernel", "recovery"):
        p.add_argument(f"--{o}")
    p.add_argument("--tools", default="/")
    p.add_argument("--busybox", default="/bin/busybox")
    p.add_argument("--work", default=os.path.expanduser("~/buntos-build/tb375fc/install-test"))
    p.add_argument("--only", action="append", choices=CASES)
    p.add_argument("--jobs", type=int, default=1)
    p.add_argument("--cuts", type=int, default=12)
    p.add_argument("--keep", action="store_true")
    global A
    A = p.parse_args()
    A.work = os.path.abspath(A.work)
    run(*SUDO, "rm", "-rf", A.work)
    os.makedirs(f"{A.work}/log")
    try:
        prepare()
        with concurrent.futures.ThreadPoolExecutor(A.jobs) as pool:
            done = list(pool.map(one, A.only or CASES))
    finally:
        if not A.keep:
            for x in os.listdir(A.work):
                if x != "log":
                    run(*SUDO, "rm", "-rf", f"{A.work}/{x}")
    print(f"통과 {sum(done)}, 실패 {len(done) - sum(done)} (기록: {A.work}/log)")
    sys.exit(not all(done))


if __name__ == "__main__":
    main()

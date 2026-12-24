#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""buntOS apt 저장소의 다음 발행 묶음을 만든다(설치기·복구 설계안 7.1a절 (나), 2026-12-11).

저장소는 GitHub Release 위의 apt 평평한 저장소(flat repository)다. 기기의 원천은
`URIs: https://github.com/<저장소>/releases/download/`, `Suites: apt/`이고,
- 색인: 태그 apt인 Release 하나에 InRelease·Release·Release.gpg·Packages·Packages.xz·공개 키를 둔다
- 꾸러미: 발행마다 태그 pkg-<UTC 날짜>-<시각>인 Release 하나에 그때 새로 낸 .deb를 두고 다시 바꾸지 않는다.
  Packages의 Filename은 <태그>/<파일>이다(평평한 저장소의 Filename은 URIs 기준이다)
- Release 자산은 폴더가 없어 apt의 by-hash를 쓸 수 없다. 그래서 색인 파일을 바꿔 올리는 몇 초 동안 갱신하는 기기는
  해시 오류를 볼 수 있고 다음 갱신에서 풀린다(publish.sh가 그 창을 짧게 한다)

이 스크립트는 키를 쓰지 않으며 빌드 VM(Linux)에서 돈다. 서명은 tools/repo/sign.sh가 사람의 맥에서, 올리기는
tools/repo/publish.sh가 맥의 gh로 한다.
- 지난 색인은 믿지 않고 확인한다: InRelease 서명을 --keyring으로 보고(gpgv, SHA-256 이상), 서명된 Release의 해시로
  Packages를 확인한 것만 이어 낸다. 이어 내는 꾸러미의 내용 확인은 기기의 apt가 Packages의 SHA256으로 한다
- 새 꾸러미: 이름은 buntos-*, 판에 에포크·dirty·shallow·~가 없어야 한다(~는 GitHub가 자산 이름에서 .로 바꾼다).
  Rust 프로그램이 든 자체 컴포넌트 꾸러미(buntos-desktop·agent·face)는 외부 크레이트 라이선스 고지
  (/usr/share/doc/<꾸러미>/THIRD-PARTY-LICENSES)가 있어야 한다. 같은 이름·판·아키텍처인데 바이트가 다르면,
  또는 같은 갈래(이름 끝의 -<숫자>를 뗀 이름. 커널 꾸러미 buntos-tb375fc-kernel-<n>이 한 갈래)에서 이미 낸 판보다
  낮으면 멈춘다
- 같은 판 묶음: buntos-* 꾸러미에 (= 판)으로 기대면 그 판이 이번 것이나 지난 색인에 있어야 하고, 새 판이 나오는
  꾸러미에 (= 판)으로 기대던 꾸러미도 새 판이 함께 있어야 한다(묶음에서 하나를 빠뜨리는 실수를 막는다). 뒤엣것이
  빠지면 그 꾸러미를 깐 기기에서 apt가 새 판을 미루거나 그 꾸러미를 지운다. (= 판)으로 이어진 새 꾸러미 묶음의 내용이 갈래의 가장 새 판과 모두 같으면 그 묶음은 내지 않는다.
  내용은 판 글자와 파일 시각을 뺀 해시로 보고, 다음 발행이 꾸러미를 받지 않고 비교하도록 Packages에
  Buntos-Content 필드로 적는다. 낼 것이 없으면 3으로 끝난다(--refresh면 꾸러미는 그대로 두고 Release의 날짜만 새로
  한다. Valid-Until이 지나기 전에 다시 서명할 때)
- 갈래·아키텍처마다 가장 새 판 --keep개(기본 3)만 색인에 남긴다. 남긴 꾸러미가 하나도 없게 된 꾸러미 Release는
  publish.sh가 지운다. 남긴 꾸러미끼리 buntos-* 의존이 풀리는지 다시 본다
- Release에는 Origin·Label(기기의 고정 설정이 이 둘로 이 저장소를 가린다), Suite apt(평평한 저장소는 Suite가
  디렉터리 이름과 같아야 apt가 경고하지 않는다), Date, Valid-Until(기본 60일), SHA256·SHA512만 넣는다
- 같은 입력과 --now면 같은 묶음(바이트까지)이 나온다

사용법: tools/repo/build.py --out <새 디렉터리> --previous <디렉터리|github|-> [--repo <소유자/이름>]
                            [--keyring <공개 키>] [--keep 3] [--valid-days 60] [--refresh] [--now <유닉스 초>] [<.deb>...]
  --previous github은 --repo의 apt Release에서 InRelease·Packages를 받는다. 디렉터리는 그 둘을 둔 곳, -는 처음 발행
  만드는 것: <out>/index/{Packages,Packages.xz,Release}, <out>/upload/<태그>/*.deb, <out>/.buntos-publish
끝 코드: 0 만듦, 1 오류, 2 사용법, 3 낼 것 없음
"""

import argparse
import functools
import hashlib
import lzma
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.request

ORIGIN = "buntOS"
LABEL = "buntOS-TB375FC"
INDEX_TAG = "apt"
ARCHES = ("arm64", "amd64")
DESCRIPTION = "buntOS components for the Lenovo TB375FC"
DEFAULT_REPO = "blackmallangcow/buntos-TB375FC"
REPO_RE = re.compile(r"^[A-Za-z0-9-]+/[A-Za-z0-9._-]+$")
NAME_RE = re.compile(r"^buntos-[a-z0-9][a-z0-9.+-]*$")
# 에포크(:)는 받지 않는다. 파일 이름에 그대로 들어가고 우리 판에는 쓰지 않는다
VERSION_RE = re.compile(r"^[0-9][A-Za-z0-9.+~-]*$")
TAG_RE = re.compile(r"^pkg-[0-9]{8}-[0-9]{6}$")
FILENAME_RE = re.compile(r"^(pkg-[0-9]{8}-[0-9]{6})/([^/]+)$")
DIGEST_FIELD = "Buntos-Content"
# Rust 프로그램이 외부 크레이트를 안에 담는 자체 컴포넌트 꾸러미(tools/package). 그 라이선스 고지(tools/package/licenses.py)
# 가 없으면 내지 않는다. 고지는 2026-12-11에 넣었다. 그 전 커밋으로 만든 꾸러미를 실수로 내지 않게 막는다
NOTICE_PACKAGES = ("buntos-desktop", "buntos-agent", "buntos-face")
NOTICE_FILE = "usr/share/doc/{}/THIRD-PARTY-LICENSES"
# Release 자산은 하나가 2 GiB 미만이어야 한다(GitHub). 여유를 둔다
FILE_LIMIT = 2 * 1024**3 - 64 * 1024**2
# gpgv 상태의 해시 알고리즘 번호(RFC 9580): SHA-256, SHA-384, SHA-512. SHA-1(2)은 apt도 거부한다
STRONG_HASHES = {"8", "9", "10"}
EXIT_NOTHING = 3
REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
KEYRING_DEFAULT = os.path.join(REPO, "bsp/lenovo-tb375fc/mkosi.extra/usr/share/keyrings/buntos-archive-keyring.pgp")
DAYS = ("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
MONTHS = ("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")


class Fail(Exception):
    pass


def die(msg):
    raise Fail(msg)


def note(msg):
    print(msg, file=sys.stderr)


def run(cmd, **kw):
    r = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, **kw)
    if r.returncode != 0:
        die(f"{cmd[0]} 실패({r.returncode}): {r.stderr.decode(errors='replace').strip()}")
    return r.stdout


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def rfc2822(epoch):
    t = time.gmtime(epoch)
    return f"{DAYS[t.tm_wday]}, {t.tm_mday:02d} {MONTHS[t.tm_mon - 1]} {t.tm_year} {t.tm_hour:02d}:{t.tm_min:02d}:{t.tm_sec:02d} UTC"


def parse_stanzas(text):
    """deb822 글(Packages, control)을 [(필드 사전, 원문)] 목록으로. 이어지는 줄은 값에 붙인다."""
    out = []
    for block in re.split(r"\n\s*\n", text.strip("\n")):
        if not block.strip():
            continue
        fields, last = {}, None
        for line in block.splitlines():
            if line[:1] in (" ", "\t") and last:
                fields[last] += "\n" + line
            else:
                k, _, v = line.partition(":")
                last = k.strip()
                fields[last] = v.strip()
        out.append((fields, block.strip("\n")))
    return out


@functools.lru_cache(maxsize=None)
def version_cmp(a, b):
    """Debian 판 비교는 dpkg에 맡긴다(꾸러미가 적어 느리지 않다)."""
    if a == b:
        return 0
    lt = subprocess.run(["dpkg", "--compare-versions", a, "lt", b]).returncode == 0
    return -1 if lt else 1


def relation_ok(have, op, want):
    if op is None:
        return True
    c = version_cmp(have, want)
    return {"<<": c < 0, "<=": c <= 0, "=": c == 0, ">=": c >= 0, ">>": c > 0}[op]


REL_RE = re.compile(r"^([a-z0-9][a-z0-9.+-]*)(?::[a-z0-9-]+)?\s*(?:\(\s*(<<|<=|=|>=|>>)\s*([^\s)]+)\s*\))?$")


def relations(fields):
    """Depends·Pre-Depends를 [[(이름, 연산, 판), ...대안], ...]로."""
    groups = []
    for key in ("Pre-Depends", "Depends"):
        for part in fields.get(key, "").replace("\n", " ").split(","):
            if not part.strip():
                continue
            alts = []
            for alt in part.split("|"):
                m = REL_RE.match(alt.strip())
                if not m:
                    die(f"{fields.get('Package')}: 읽지 못하는 의존 '{alt.strip()}'")
                alts.append((m.group(1), m.group(2), m.group(3)))
            groups.append(alts)
    return groups


def family(name):
    """이름 끝의 -<숫자>를 뗀 갈래. 메타 꾸러미(숫자 없음)와 섞이지 않게 숫자가 있었는지도 넣는다."""
    m = re.match(r"^(.*)-[0-9]+$", name)
    return (m.group(1), True) if m else (name, False)


class Entry:
    """색인의 꾸러미 하나. 새 꾸러미는 path(이 컴퓨터의 .deb)가, 지난 색인의 꾸러미는 stanza(Packages 원문)가 있다."""

    def __init__(self, fields, sha256, size, path=None, stanza=None, digest=None):
        self.fields = fields
        self.name = fields["Package"]
        self.version = fields["Version"]
        self.arch = fields["Architecture"]
        self.sha256 = sha256
        self.size = size
        self.path = path
        self.stanza = stanza
        self._digest = digest
        self.filename = fields.get("Filename")

    @property
    def key(self):
        return (self.name, self.version, self.arch)

    @property
    def family(self):
        return (family(self.name), self.arch)

    @property
    def deb_name(self):
        return f"{self.name}_{self.version}_{self.arch}.deb"

    @property
    def label(self):
        return f"{self.name} {self.version}({self.arch})"

    def digest(self):
        """판 글자와 파일 시각을 뺀 내용 해시. 두 판의 내용이 같은지 볼 때 쓴다."""
        if self._digest is None and self.path:
            self._digest = content_digest(self.path, self.version)
        return self._digest


def read_deb(path):
    if not os.path.isfile(path):
        die(f"꾸러미가 없다: {path}")
    try:
        stanzas = parse_stanzas(run(["dpkg-deb", "--field", path]).decode())
    except UnicodeDecodeError:
        die(f"{path}: control이 UTF-8이 아니다")
    if len(stanzas) != 1:
        die(f"{path}: control을 읽지 못했다")
    f = stanzas[0][0]
    for k in ("Package", "Version", "Architecture"):
        if not f.get(k):
            die(f"{path}: {k}가 없다")
    return Entry(f, sha256_file(path), os.path.getsize(path), path=path)


def content_digest(path, version):
    pat = re.compile(r"\(\s*(<<|<=|=|>=|>>)\s*" + re.escape(version) + r"\s*\)")
    entries = []
    for kind, opt in (("control", "--ctrl-tarfile"), ("data", "--fsys-tarfile")):
        p = subprocess.Popen(["dpkg-deb", opt, path], stdout=subprocess.PIPE)
        with tarfile.open(fileobj=p.stdout, mode="r|") as tf:
            for m in tf:
                name = m.name[2:] if m.name.startswith("./") else m.name
                h = hashlib.sha256()
                if m.isfile():
                    f = tf.extractfile(m)
                    if kind == "control" and name == "control":
                        text = f.read().decode(errors="replace")
                        text = "".join(l for l in text.splitlines(True) if not l.startswith("Version:"))
                        h.update(pat.sub(r"(\1 @V@)", text).encode())
                    else:
                        for chunk in iter(lambda: f.read(1 << 20), b""):
                            h.update(chunk)
                entries.append((kind, name, m.type.decode(), m.mode, m.uid, m.gid, m.linkname, h.hexdigest()))
        if p.wait() != 0:
            die(f"dpkg-deb {opt} {path} 실패")
    entries.sort()
    return hashlib.sha256(repr(entries).encode()).hexdigest()


def release_entries(release_text, field):
    """Release의 SHA256·SHA512 절을 {경로: (해시, 크기)}로."""
    out, inside = {}, False
    for line in release_text.splitlines():
        if line.startswith(field + ":"):
            inside = True
            continue
        if inside and line.startswith(" "):
            h, size, path = line.split()
            out[path] = (h, int(size))
        elif inside:
            inside = False
    return out


def fetch_previous(repo, dest):
    """--repo의 apt Release에서 InRelease와 Packages를 받는다(공개 저장소라 인증 없이)."""
    os.makedirs(dest)
    base = f"https://github.com/{repo}/releases/download/{INDEX_TAG}/"
    for name in ("InRelease", "Packages"):
        try:
            with urllib.request.urlopen(base + name, timeout=60) as r, open(os.path.join(dest, name), "wb") as f:
                shutil.copyfileobj(r, f)
        except urllib.error.HTTPError as e:
            die(f"지난 색인을 받지 못했다({base}{name}: {e.code}). 처음 발행이면 --previous -")
        except OSError as e:
            die(f"지난 색인을 받지 못했다({base}{name}): {e}")
    return dest


def verify_previous(prev, keyring, work):
    """지난 색인을 확인하고 (꾸러미 목록, InRelease의 SHA-256)을 낸다."""
    inrelease = os.path.join(prev, "InRelease")
    packages = os.path.join(prev, "Packages")
    for p in (inrelease, packages):
        if not os.path.isfile(p):
            die(f"지난 색인에 {os.path.basename(p)}가 없다: {prev}")
    if not os.path.isfile(keyring):
        die(f"지난 색인의 서명을 볼 공개 키가 없다: {keyring} (--keyring)")
    signed = os.path.join(work, "previous-Release")
    status = run(["gpgv", "--status-fd", "1", "--keyring", os.path.abspath(keyring), "--output", signed, inrelease])
    status = status.decode(errors="replace").splitlines()
    bad = [l for l in status if re.match(r"\[GNUPG:\] (BADSIG|EXPSIG|EXPKEYSIG|REVKEYSIG|ERRSIG|NO_PUBKEY)", l)]
    valid = [l.split() for l in status if l.startswith("[GNUPG:] VALIDSIG ")]
    if bad or not valid:
        die(f"지난 색인의 InRelease 서명이 맞지 않는다: {' / '.join(bad) or '좋은 서명 없음'}")
    if valid[0][9] not in STRONG_HASHES:
        die(f"지난 색인의 InRelease가 약한 해시(알고리즘 {valid[0][9]})로 서명됐다")
    with open(signed, encoding="utf-8") as f:
        release = f.read()
    head = parse_stanzas(release.split("\nSHA256:")[0])[0][0]
    for k, want in (("Origin", ORIGIN), ("Label", LABEL), ("Suite", INDEX_TAG)):
        if head.get(k) != want:
            die(f"지난 색인의 Release {k}가 '{head.get(k)}'다(기대 '{want}'). 다른 저장소다")
    entries = release_entries(release, "SHA256")
    if "Packages" not in entries or sha256_file(packages) != entries["Packages"][0]:
        die("지난 색인의 Packages가 서명된 Release와 맞지 않는다")
    out = []
    with open(packages, encoding="utf-8") as f:
        for fields, stanza in parse_stanzas(f.read()):
            for k in ("Package", "Version", "Architecture", "Filename", "Size", "SHA256"):
                if not fields.get(k):
                    die(f"지난 색인의 Packages에 {k}가 없는 꾸러미가 있다: {fields.get('Package')}")
            e = Entry(fields, fields["SHA256"], int(fields["Size"]), stanza=stanza, digest=fields.get(DIGEST_FIELD))
            m = FILENAME_RE.match(e.filename)
            if not m or m.group(2) != e.deb_name:
                die(f"지난 색인의 Filename이 <태그>/<이름>_<판>_<아키텍처>.deb 꼴이 아니다: '{e.filename}'")
            out.append(e)
    with open(inrelease, "rb") as f:
        return out, hashlib.sha256(f.read()).hexdigest()


def check_new(e):
    if not NAME_RE.match(e.name):
        die(f"{e.path}: 이름이 buntos-*가 아니다: '{e.name}'")
    if not VERSION_RE.match(e.version):
        die(f"{e.path}: 판에 받지 않는 글자(에포크 따위)가 있다: '{e.version}'")
    if "dirty" in e.version or "shallow" in e.version:
        die(f"{e.path}: 커밋하지 않은 트리나 얕은 클론에서 만든 판은 내지 않는다: '{e.version}'")
    # GitHub Release는 올린 자산 이름의 ~를 .로 바꿔 둔다(+는 그대로 둔다). 그러면 Packages의 Filename과 자산 이름이
    # 달라 기기가 받지 못한다. publish.sh도 올린 뒤 이름을 맞대 보지만, 그 전에 여기서 까닭을 알려 막는다
    if "~" in e.version:
        die(f"{e.path}: 판에 ~가 있다. GitHub Release가 자산 이름의 ~를 .로 바꿔 apt가 받지 못한다: '{e.version}'")
    if e.arch not in ARCHES + ("all",):
        die(f"{e.path}: 아키텍처 '{e.arch}'는 이 저장소에 없다({' '.join(ARCHES)} all)")
    if e.size > FILE_LIMIT:
        die(f"{e.path}: {e.size} 바이트라 GitHub Release 자산 한도에 걸린다")


def check_notice(e):
    if e.name not in NOTICE_PACKAGES:
        return
    want = NOTICE_FILE.format(e.name)
    found = False
    p = subprocess.Popen(["dpkg-deb", "--fsys-tarfile", e.path], stdout=subprocess.PIPE)
    with tarfile.open(fileobj=p.stdout, mode="r|") as tf:
        for m in tf:
            name = m.name[2:] if m.name.startswith("./") else m.name
            if name == want and m.isfile() and m.size > 0:
                found = True
    if p.wait() != 0:
        die(f"dpkg-deb --fsys-tarfile {e.path} 실패")
    if not found:
        die(f"{e.path}: 외부 크레이트 라이선스 고지(/{want})가 없다. 2026-12-11 이후 커밋의 tools/package/build.sh로 다시 만든다")


def candidates(pool, name, arch):
    for d in pool:
        if d.arch != "all" and arch != "all" and d.arch != arch:
            continue
        if d.name == name:
            yield d.version
        for p in d.fields.get("Provides", "").replace("\n", " ").split(","):
            m = REL_RE.match(p.strip()) if p.strip() else None
            if m and m.group(1) == name:
                yield m.group(3) if m.group(2) == "=" else None


def unmet(pool, debs, known):
    """buntos-* 의존 가운데 pool에서 풀리지 않는 것을 [(꾸러미, 대안 목록)]으로. (= 판)은 언제나 보고, 그 밖은 이 저장소가
    아는 이름(known: 정리 전의 지난 꾸러미와 새 꾸러미)일 때만 본다. 이미지나 BSP가 까는 buntos-* 꾸러미는 이 저장소에
    없다. 정리로 빠진 이름도 known에 있어야 그 이름에 기대는 꾸러미를 잡는다."""
    names = {d.name for d in known}
    out = []
    for d in debs:
        for alts in relations(d.fields):
            if not all(n.startswith("buntos-") for n, _, _ in alts):
                continue
            if not any(op == "=" or n in names for n, op, _ in alts):
                continue
            ok = False
            for n, op, want in alts:
                for v in candidates(pool, n, d.arch):
                    if (op is None) or (v is not None and relation_ok(v, op, want)):
                        ok = True
            if not ok:
                out.append((d, alts))
    return out


def left_behind(prev, new):
    """새 판이 나오는 꾸러미에 (= 판)으로 기대는데 제 새 판은 없는 지난 꾸러미. 갈래마다 가장 새 판만 본다."""
    fresh = {d.family for d in new}
    names = {(d.name, d.arch) for d in new}
    fams = {}
    for d in prev:
        fams.setdefault(d.family, []).append(d)
    tops = [newest(debs) for fam, debs in sorted(fams.items()) if fam not in fresh]
    return [
        d
        for d in tops
        if any(op == "=" and (n, d.arch) in names for alts in relations(d.fields) for n, op, _ in alts)
    ]


def describe(problems):
    return "\n  ".join(
        f"{d.label} → " + " | ".join(f"{n} ({op} {w})" if op else n for n, op, w in alts) for d, alts in problems
    )


def groups_by_exact(new):
    """(= 판)으로 이어진 새 꾸러미 묶음."""
    parent = {d.key: d.key for d in new}

    def find(k):
        while parent[k] != k:
            parent[k] = parent[parent[k]]
            k = parent[k]
        return k

    by_name_ver = {}
    for d in new:
        by_name_ver.setdefault((d.name, d.version), []).append(d)
    for d in new:
        for alts in relations(d.fields):
            for n, op, want in alts:
                if op == "=":
                    for e in by_name_ver.get((n, want), []):
                        parent[find(d.key)] = find(e.key)
    out = {}
    for d in new:
        out.setdefault(find(d.key), []).append(d)
    return list(out.values())


def newest(debs):
    return max(debs, key=functools.cmp_to_key(lambda a, b: version_cmp(a.version, b.version)))


def entry_order(a, b):
    if a.name != b.name:
        return -1 if a.name < b.name else 1
    if a.version != b.version:
        return version_cmp(a.version, b.version)
    return (a.arch > b.arch) - (a.arch < b.arch)


def new_stanzas(upload, tag, publish):
    """새 꾸러미의 Packages 글. Filename이 <태그>/<파일>이 되게 upload에서 돌리고, 내용 해시 필드를 더한다."""
    out = run(
        ["apt-ftparchive", "-o", "APT::FTPArchive::MD5=false", "-o", "APT::FTPArchive::SHA1=false", "packages", tag],
        cwd=upload,
    ).decode()
    by_file = {e.filename: e for e in publish}
    stanzas = {}
    for fields, stanza in parse_stanzas(out):
        e = by_file.get(fields.get("Filename"))
        if e is None or fields.get("SHA256") != e.sha256:
            die(f"apt-ftparchive가 낸 꾸러미가 기대와 다르다: {fields.get('Filename')}")
        stanzas[e.key] = f"{stanza}\n{DIGEST_FIELD}: {e.digest()}"
    if len(stanzas) != len(publish):
        die(f"apt-ftparchive가 꾸러미를 {len(stanzas)}개 냈다(기대 {len(publish)})")
    return stanzas


def make_release(index, now, valid_days):
    opts = {
        "Origin": ORIGIN,
        "Label": LABEL,
        "Suite": INDEX_TAG,
        "Architectures": " ".join(ARCHES),
        "Description": DESCRIPTION,
        "Date": rfc2822(now),
    }
    cmd = ["apt-ftparchive", "-o", "APT::FTPArchive::MD5=false", "-o", "APT::FTPArchive::SHA1=false"]
    for k, v in opts.items():
        cmd += ["-o", f"APT::FTPArchive::Release::{k}={v}"]
    text = run(cmd + ["release", "."], cwd=index).decode()
    # apt-ftparchive의 ValidTime은 --now가 아니라 지금 시각에서 센다. 같은 입력이면 같은 Release가 나오게 직접 넣는다
    lines = text.splitlines(True)
    at = next(i for i, l in enumerate(lines) if l.startswith("Date:"))
    lines.insert(at + 1, f"Valid-Until: {rfc2822(now + valid_days * 86400)}\n")
    return "".join(lines)


def source_commit(publish):
    """새 꾸러미 판의 g<커밋 12자>. 모두 같을 때만 낸다(publish.sh가 꾸러미 Release의 태그를 그 커밋에 단다)."""
    shas = set()
    for e in publish:
        m = re.search(r"\.g([0-9a-f]{12})(?:$|[+~-])", e.version)
        if m:
            shas.add(m.group(1))
    return shas.pop() if len(shas) == 1 else ""


def main(argv):
    ap = argparse.ArgumentParser(prog="tools/repo/build.py", description="buntOS apt 저장소의 다음 발행 묶음을 만든다")
    ap.add_argument("--out", required=True)
    ap.add_argument("--previous", required=True)
    ap.add_argument("--repo", default=DEFAULT_REPO)
    ap.add_argument("--keyring", default=KEYRING_DEFAULT)
    ap.add_argument("--keep", type=int, default=3)
    ap.add_argument("--valid-days", type=int, default=60)
    ap.add_argument("--refresh", action="store_true")
    ap.add_argument("--now", type=int)
    ap.add_argument("debs", nargs="*")
    a = ap.parse_args(argv)
    if a.keep < 1:
        die("--keep은 1 이상이다")
    if not 1 <= a.valid_days <= 365:
        die("--valid-days는 1~365다")
    if not REPO_RE.match(a.repo):
        die(f"--repo는 <소유자>/<이름>이다: '{a.repo}'")
    for t in ("dpkg-deb", "dpkg", "apt-ftparchive", "gpgv"):
        if not shutil.which(t):
            die(f"{t}이 없다(apt-utils, dpkg, gpgv)")
    out = os.path.abspath(a.out)
    if not os.path.isdir(os.path.dirname(out)):
        die(f"--out의 부모 디렉터리가 없다: {os.path.dirname(out)}")
    if os.path.lexists(out) and (not os.path.isdir(out) or os.listdir(out)):
        die(f"--out이 이미 있고 비어 있지 않다: {out}")
    now = a.now if a.now is not None else int(time.time())

    work = tempfile.mkdtemp(prefix="buntos-repo-")
    try:
        return build(a, out, now, work)
    finally:
        shutil.rmtree(work, ignore_errors=True)


def build(a, out, now, work):
    if a.previous == "-":
        prev, previous = [], "none"
        if a.refresh:
            die("--refresh는 지난 색인이 있을 때만 쓴다")
    else:
        src = fetch_previous(a.repo, os.path.join(work, "previous")) if a.previous == "github" else a.previous
        prev, previous = verify_previous(src, a.keyring, work)

    tag = time.strftime("pkg-%Y%m%d-%H%M%S", time.gmtime(now))
    if any(e.filename.startswith(tag + "/") for e in prev):
        die(f"꾸러미 Release 태그 {tag}가 지난 색인에 이미 있다(--now)")
    prev_by_key = {e.key: e for e in prev}
    new, seen = [], {}
    for path in a.debs:
        e = read_deb(path)
        check_new(e)
        check_notice(e)
        if e.key in seen:
            if seen[e.key].sha256 != e.sha256:
                die(f"{e.label}가 두 번 주어졌고 바이트가 다르다")
            continue
        seen[e.key] = e
        old = prev_by_key.get(e.key)
        if old is not None:
            if old.sha256 != e.sha256:
                die(f"{e.label}는 이미 냈고 바이트가 다르다. 판을 올려 다시 만든다")
            note(f"이미 냄: {e.label}")
            continue
        e.filename = f"{tag}/{e.deb_name}"
        new.append(e)

    # 같은 판 묶음이 다 있는지(일부만 주는 실수)
    missing = [(d, alts) for d, alts in unmet(prev + new, new, prev + new) if any(op == "=" for _, op, _ in alts)]
    if missing:
        die("같은 판으로 기대는 꾸러미가 빠졌다:\n  " + describe(missing))

    # 이미 낸 판보다 낮은 판은 apt가 고르지 않는다. 옛 커밋에서 만든 꾸러미를 잘못 낸 것이다
    for d in new:
        same = [p for p in prev if p.family == d.family]
        if same and version_cmp(d.version, newest(same).version) <= 0:
            top = newest(same)
            die(f"{d.label}가 이미 낸 {top.name} {top.version}보다 낮다")

    left = left_behind(prev, new)
    if left:
        die("새 판에 같은 판으로 기댈 꾸러미가 빠졌다: " + ", ".join(d.label for d in left))

    # 내용이 갈래의 가장 새 판과 모두 같은 묶음은 내지 않는다
    publish = []
    for group in groups_by_exact(new):
        same = True
        for d in group:
            fam = [p for p in prev if p.family == d.family]
            if not fam or newest(fam).digest() != d.digest():
                same = False
                break
        if same:
            note("바뀐 것 없어 안 냄: " + ", ".join(d.label for d in group))
        else:
            publish += group
    if not publish and not a.refresh:
        note("낼 새 꾸러미가 없다(--refresh로 날짜만 새로 할 수 있다)")
        return EXIT_NOTHING

    # 갈래·아키텍처마다 가장 새 판 --keep개
    pool, dropped, fams = [], [], {}
    for d in prev + publish:
        fams.setdefault(d.family, []).append(d)
    for fam, debs in sorted(fams.items()):
        debs.sort(key=functools.cmp_to_key(lambda x, y: version_cmp(y.version, x.version)))
        pool += debs[: a.keep]
        dropped += debs[a.keep:]
    broken = unmet(pool, pool, prev + publish)
    if broken:
        die("남길 꾸러미의 의존이 풀리지 않는다:\n  " + describe(broken))
    kept_tags = {e.filename.split("/")[0] for e in pool}
    delete = sorted({e.filename.split("/")[0] for e in prev} - kept_tags)
    for t in delete:
        if not TAG_RE.match(t):
            die(f"지울 꾸러미 Release 태그가 이상하다: {t}")

    tmp = tempfile.mkdtemp(prefix=".buntos-out-", dir=os.path.dirname(out))
    try:
        new_kept = [e for e in publish if e in pool]
        stanzas = {}
        if new_kept:
            up = os.path.join(tmp, "upload")
            os.makedirs(os.path.join(up, tag))
            for e in new_kept:
                dst = os.path.join(up, e.filename)
                shutil.copyfile(e.path, dst)
                os.chmod(dst, 0o644)
                if sha256_file(dst) != e.sha256:
                    die(f"베낀 {e.filename}의 해시가 다르다")
            stanzas.update(new_stanzas(up, tag, new_kept))
        for e in pool:
            if e.stanza is not None:
                stanzas[e.key] = e.stanza
        text = "".join(stanzas[e.key] + "\n\n" for e in sorted(pool, key=functools.cmp_to_key(entry_order)))
        index = os.path.join(tmp, "index")
        os.makedirs(index)
        with open(os.path.join(index, "Packages"), "w", encoding="utf-8") as f:
            f.write(text)
        with open(os.path.join(index, "Packages.xz"), "wb") as f:
            f.write(lzma.compress(text.encode(), format=lzma.FORMAT_XZ, check=lzma.CHECK_CRC64, preset=6))
        release = make_release(index, now, a.valid_days)
        with open(os.path.join(index, "Release"), "w", encoding="utf-8") as f:
            f.write(release)
        # publish.sh가 읽는다: 어디에 올리고(repo), 그 사이 다른 발행이 없었는지(previous = 받은 InRelease의
        # SHA-256), 어느 꾸러미 Release를 만들고(tag, commit) 지우는지(delete)
        with open(os.path.join(tmp, ".buntos-publish"), "w", encoding="utf-8") as f:
            f.write(f"repo={a.repo}\nprevious={previous}\ntag={tag if new_kept else ''}\n")
            f.write(f"commit={source_commit(new_kept)}\ndelete={' '.join(delete)}\n")
        for root, dirs, _ in os.walk(tmp):
            for name in dirs:
                os.chmod(os.path.join(root, name), 0o755)
        os.chmod(tmp, 0o755)
        if os.path.isdir(out):
            os.rmdir(out)
        os.rename(tmp, out)
    except BaseException:
        shutil.rmtree(tmp, ignore_errors=True)
        raise

    for d in sorted(publish, key=lambda x: x.key):
        note(f"더함: {d.label}" + ("" if d in pool else " (--keep에 밀려 바로 빠짐)"))
    for d in sorted(dropped, key=lambda x: x.key):
        if d not in publish:
            note(f"색인에서 뺌(--keep {a.keep}): {d.label}")
    for t in delete:
        note(f"지울 꾸러미 Release: {t}")
    note(f"묶음: {out} (색인 꾸러미 {len(pool)}개, 새 꾸러미 {len(new_kept)}개, 서명 전. 다음은 tools/repo/sign.sh)")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Fail as e:
        print(f"tools/repo/build.py: {e}", file=sys.stderr)
        sys.exit(1)

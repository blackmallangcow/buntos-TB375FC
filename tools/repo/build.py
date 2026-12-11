#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""buntOS apt 저장소 사이트를 만든다(설치기·복구 설계안 7.1a절 (나), 2026-12-12).

지난 발행 사이트와 새 꾸러미로 서명 전 사이트(apt/pool, apt/dists)를 새로 만든다. 서명은 tools/repo/sign.sh가 사람의
맥에서, 올리기는 tools/repo/publish.sh가 한다. 이 스크립트는 키를 쓰지 않으며 빌드 VM(Linux)에서 돈다.

- 지난 사이트는 믿지 않고 확인한다: InRelease 서명을 --keyring으로 보고(gpgv, SHA-256 이상), 서명된 Release의 해시로
  Packages를, Packages의 해시로 pool의 .deb를 확인한 것만 이어 낸다. 확인하지 못한 파일을 다시 서명하면 바꿔치기를
  우리 키로 보증하게 되기 때문이다
- 새 꾸러미: 이름은 buntos-*, 판에 에포크·dirty·shallow가 없어야 한다. 같은 이름·판·아키텍처인데 바이트가 다르면,
  또는 같은 갈래(이름 끝의 -<숫자>를 뗀 이름. 커널 꾸러미 buntos-tb375fc-kernel-<n>이 한 갈래)에서 이미 낸 판보다
  낮으면 멈춘다
- 같은 판 묶음: buntos-* 꾸러미에 (= 판)으로 기대면 그 판이 이번 것이나 지난 사이트에 있어야 한다(넷 중 하나만 내는
  실수를 막는다). (= 판)으로 이어진 새 꾸러미 묶음의 내용이 갈래의 가장 새 판과 모두 같으면 그 묶음은 내지 않는다
  (파일 시각과 판 글자만 다른 새 판을 쌓지 않는다). 낼 것이 없으면 사이트를 만들지 않고 3으로 끝난다(--refresh면
  꾸러미는 그대로 두고 Release의 날짜만 새로 한다. Valid-Until이 지나기 전에 다시 서명할 때)
- 갈래·아키텍처마다 가장 새 판 --keep개(기본 3)만 남긴다. 남긴 꾸러미끼리 buntos-* 의존이 풀리는지 다시 본다
- 목록: apt-ftparchive(apt-utils)로 아키텍처마다 Packages를 만들고 꾸러미 순서를 정렬한다. Release에는 Origin·Label
  (기기의 고정 설정이 이 둘로 이 저장소를 가린다), Date, Valid-Until(기본 60일), SHA256·SHA512만 넣는다
- by-hash: apt가 받는 목록 파일을 해시 이름으로도 둔다. 이번 판과 지난 판의 것만 남긴다. GitHub Pages는 파일을
  10분까지 캐시하므로 낡은 InRelease를 받은 기기도 지난 판의 목록을 해시로 받을 수 있게 한다
- 같은 입력과 --now면 같은 사이트(바이트까지)가 나온다
- 크기: GitHub는 파일 하나 100 MiB, Pages 사이트 1 GB가 한도라 95 MiB, 950 MiB를 넘으면 멈춘다

사용법: tools/repo/build.py --site <새 디렉터리> --previous <지난 사이트|-> [--keyring <공개 키>] [--keep 3]
                            [--valid-days 60] [--suite forky] [--refresh] [--now <유닉스 초>] [<.deb>...]
  --previous -는 처음 발행. 지난 사이트가 git 체크아웃이면 그 커밋을 <site>/.buntos-publish에 적어 publish.sh가 그
  사이에 다른 발행이 없었는지 본다(--force-with-lease)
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

ORIGIN = "buntOS"
LABEL = "buntOS-TB375FC"
COMPONENT = "main"
ARCHES = ("arm64", "amd64")
DESCRIPTION = "buntOS components for the Lenovo TB375FC"
NAME_RE = re.compile(r"^buntos-[a-z0-9][a-z0-9.+-]*$")
# 에포크(:)는 받지 않는다. 파일 이름에 그대로 들어가고 우리 판에는 쓰지 않는다
VERSION_RE = re.compile(r"^[0-9][A-Za-z0-9.+~-]*$")
SUITE_RE = re.compile(r"^[a-z][a-z0-9-]*$")
FILE_LIMIT = 95 * 1024 * 1024
SITE_LIMIT = 950 * 1024 * 1024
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
    """deb822 글(Packages, control)을 {필드: 값} 목록으로. 이어지는 줄은 값에 붙인다."""
    out, cur, last = [], {}, None
    for line in text.splitlines():
        if not line.strip():
            if cur:
                out.append(cur)
            cur, last = {}, None
        elif line[0] in " \t" and last:
            cur[last] += "\n" + line
        else:
            k, _, v = line.partition(":")
            last = k.strip()
            cur[last] = v.strip()
    if cur:
        out.append(cur)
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


class Deb:
    def __init__(self, path, fields):
        self.path = path
        self.fields = fields
        self.name = fields["Package"]
        self.version = fields["Version"]
        self.arch = fields["Architecture"]
        self.sha256 = sha256_file(path)
        self.size = os.path.getsize(path)
        self._digest = None

    @property
    def key(self):
        return (self.name, self.version, self.arch)

    @property
    def family(self):
        return (family(self.name), self.arch)

    @property
    def pool_path(self):
        return f"pool/{COMPONENT}/{self.name}/{self.name}_{self.version}_{self.arch}.deb"

    def digest(self):
        """판 글자와 파일 시각을 뺀 내용 해시. 두 판의 내용이 같은지 볼 때 쓴다."""
        if self._digest is None:
            self._digest = content_digest(self.path, self.version)
        return self._digest


def read_deb(path):
    if not os.path.isfile(path):
        die(f"꾸러미가 없다: {path}")
    stanzas = parse_stanzas(run(["dpkg-deb", "--field", path]).decode())
    if len(stanzas) != 1:
        die(f"{path}: control을 읽지 못했다")
    f = stanzas[0]
    for k in ("Package", "Version", "Architecture"):
        if not f.get(k):
            die(f"{path}: {k}가 없다")
    return Deb(path, f)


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
                        text = f.read().decode()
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


def verify_previous(prev, keyring, suite, work):
    """지난 사이트를 확인하고 (꾸러미 목록, 남길 by-hash 파일 {상대 경로: 원본}, 커밋)을 낸다."""
    apt = os.path.join(prev, "apt")
    dists = os.path.join(apt, "dists", suite)
    inrelease = os.path.join(dists, "InRelease")
    if not os.path.isfile(inrelease):
        die(f"지난 사이트에 {os.path.relpath(inrelease, prev)}가 없다: {prev}")
    if not os.path.isfile(keyring):
        die(f"지난 사이트의 서명을 볼 공개 키가 없다: {keyring} (--keyring)")
    signed = os.path.join(work, "previous-Release")
    status = run(["gpgv", "--status-fd", "1", "--keyring", os.path.abspath(keyring), "--output", signed, inrelease])
    status = status.decode(errors="replace").splitlines()
    bad = [l for l in status if re.match(r"\[GNUPG:\] (BADSIG|EXPSIG|EXPKEYSIG|REVKEYSIG|ERRSIG|NO_PUBKEY)", l)]
    valid = [l.split() for l in status if l.startswith("[GNUPG:] VALIDSIG ")]
    if bad or not valid:
        die(f"지난 사이트의 InRelease 서명이 맞지 않는다: {' / '.join(bad) or '좋은 서명 없음'}")
    if valid[0][9] not in STRONG_HASHES:
        die(f"지난 사이트의 InRelease가 약한 해시(알고리즘 {valid[0][9]})로 서명됐다")
    with open(signed, encoding="utf-8") as f:
        release = f.read()
    head = parse_stanzas(release.split("\nSHA256:")[0])[0]
    for k, want in (("Origin", ORIGIN), ("Label", LABEL), ("Suite", suite)):
        if head.get(k) != want:
            die(f"지난 사이트의 Release {k}가 '{head.get(k)}'다(기대 '{want}'). 다른 저장소다")
    entries = release_entries(release, "SHA256")
    keep_hash = {}
    for field, algo in (("SHA256", "SHA256"), ("SHA512", "SHA512")):
        for rel, (h, _) in release_entries(release, field).items():
            src = os.path.join(dists, os.path.dirname(rel), "by-hash", algo, h)
            if os.path.isfile(src):
                keep_hash[os.path.join(os.path.dirname(rel), "by-hash", algo, h)] = (src, algo, h)
    debs = []
    for arch in ARCHES:
        rel = f"{COMPONENT}/binary-{arch}/Packages"
        if rel not in entries:
            continue
        path = os.path.join(dists, rel)
        if not os.path.isfile(path) or sha256_file(path) != entries[rel][0]:
            die(f"지난 사이트의 {rel}이 서명된 Release와 맞지 않는다")
        with open(path, encoding="utf-8") as f:
            for st in parse_stanzas(f.read()):
                fn = st.get("Filename", "")
                if not fn.startswith(f"pool/{COMPONENT}/") or ".." in fn.split("/"):
                    die(f"지난 사이트의 Packages에 이상한 Filename: '{fn}'")
                deb_path = os.path.join(apt, fn)
                if not os.path.isfile(deb_path) or sha256_file(deb_path) != st.get("SHA256"):
                    die(f"지난 사이트의 {fn}이 서명된 목록과 맞지 않는다")
                if any(d.pool_path == fn for d in debs):
                    continue  # Architecture: all은 두 목록에 다 있다
                d = read_deb(deb_path)
                if d.pool_path != fn:
                    die(f"지난 사이트의 {fn} 안의 이름·판이 파일 이름과 다르다")
                debs.append(d)
    # 서명된 목록이 가리키는 by-hash 파일도 내용이 이름과 같아야 남긴다
    for rel, (src, algo, h) in list(keep_hash.items()):
        hh = hashlib.new(algo.lower())
        with open(src, "rb") as f:
            hh.update(f.read())
        if hh.hexdigest() != h:
            die(f"지난 사이트의 by-hash 파일이 이름과 맞지 않는다: {rel}")
    commit = "unknown"
    if os.path.isdir(os.path.join(prev, ".git")):
        commit = run(["git", "-c", "safe.directory=*", "-C", prev, "rev-parse", "HEAD"]).decode().strip()
    return debs, keep_hash, commit


def check_new(deb):
    if not NAME_RE.match(deb.name):
        die(f"{deb.path}: 이름이 buntos-*가 아니다: '{deb.name}'")
    if not VERSION_RE.match(deb.version):
        die(f"{deb.path}: 판에 받지 않는 글자(에포크 따위)가 있다: '{deb.version}'")
    if "dirty" in deb.version or "shallow" in deb.version:
        die(f"{deb.path}: 커밋하지 않은 트리나 얕은 클론에서 만든 판은 내지 않는다: '{deb.version}'")
    if deb.arch not in ARCHES + ("all",):
        die(f"{deb.path}: 아키텍처 '{deb.arch}'는 이 저장소에 없다({' '.join(ARCHES)} all)")
    if deb.size > FILE_LIMIT:
        die(f"{deb.path}: {deb.size} 바이트라 GitHub 파일 한도에 걸린다")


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


def describe(problems):
    return "\n  ".join(
        f"{d.name} {d.version}({d.arch}) → " + " | ".join(f"{n} ({op} {w})" if op else n for n, op, w in alts)
        for d, alts in problems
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


def make_packages(apt_dir, arch, expect):
    out = run(
        ["apt-ftparchive", "-o", "APT::FTPArchive::MD5=false", "-o", "APT::FTPArchive::SHA1=false",
         "--arch", arch, "packages", f"pool/{COMPONENT}"],
        cwd=apt_dir,
    ).decode()
    blocks = [b.strip("\n") for b in out.split("\n\n") if b.strip()]
    if len(blocks) != expect:
        die(f"apt-ftparchive가 {arch} 꾸러미를 {len(blocks)}개 냈다(기대 {expect})")

    def order(a, b):
        fa, fb = parse_stanzas(a)[0], parse_stanzas(b)[0]
        if fa["Package"] != fb["Package"]:
            return -1 if fa["Package"] < fb["Package"] else 1
        if fa["Version"] != fb["Version"]:
            return version_cmp(fa["Version"], fb["Version"])
        return (fa["Architecture"] > fb["Architecture"]) - (fa["Architecture"] < fb["Architecture"])

    blocks.sort(key=functools.cmp_to_key(order))
    return "".join(b + "\n\n" for b in blocks)


def make_release(dists, suite, now, valid_days):
    opts = {
        "Origin": ORIGIN,
        "Label": LABEL,
        "Suite": suite,
        "Codename": suite,
        "Architectures": " ".join(ARCHES),
        "Components": COMPONENT,
        "Description": DESCRIPTION,
        "Date": rfc2822(now),
        "Acquire-By-Hash": "yes",
    }
    cmd = ["apt-ftparchive", "-o", "APT::FTPArchive::MD5=false", "-o", "APT::FTPArchive::SHA1=false",
           "-o", "APT::FTPArchive::DoByHash=true"]
    for k, v in opts.items():
        cmd += ["-o", f"APT::FTPArchive::Release::{k}={v}"]
    text = run(cmd + ["release", "."], cwd=dists).decode()
    # apt-ftparchive의 ValidTime은 --now가 아니라 지금 시각에서 센다. 같은 입력이면 같은 Release가 나오게 직접 넣는다
    lines = text.splitlines(True)
    at = next(i for i, l in enumerate(lines) if l.startswith("Date:"))
    lines.insert(at + 1, f"Valid-Until: {rfc2822(now + valid_days * 86400)}\n")
    return "".join(lines)


def main(argv):
    ap = argparse.ArgumentParser(prog="tools/repo/build.py", description="buntOS apt 저장소 사이트(서명 전)를 만든다")
    ap.add_argument("--site", required=True)
    ap.add_argument("--previous", required=True)
    ap.add_argument("--keyring", default=KEYRING_DEFAULT)
    ap.add_argument("--keep", type=int, default=3)
    ap.add_argument("--valid-days", type=int, default=60)
    ap.add_argument("--suite", default="forky")
    ap.add_argument("--refresh", action="store_true")
    ap.add_argument("--now", type=int)
    ap.add_argument("debs", nargs="*")
    a = ap.parse_args(argv)
    if a.keep < 1:
        die("--keep은 1 이상이다")
    if not 1 <= a.valid_days <= 365:
        die("--valid-days는 1~365다")
    if not SUITE_RE.match(a.suite):
        die(f"--suite 꼴이 아니다: '{a.suite}'")
    for t in ("dpkg-deb", "dpkg", "apt-ftparchive", "gpgv"):
        if not shutil.which(t):
            die(f"{t}이 없다(apt-utils, dpkg, gpgv)")
    site = os.path.abspath(a.site)
    if not os.path.isdir(os.path.dirname(site)):
        die(f"--site의 부모 디렉터리가 없다: {os.path.dirname(site)}")
    if os.path.lexists(site) and (not os.path.isdir(site) or os.listdir(site)):
        die(f"--site가 이미 있고 비어 있지 않다: {site}")
    now = a.now if a.now is not None else int(time.time())

    work = tempfile.mkdtemp(prefix="buntos-repo-")
    try:
        return build(a, site, now, work)
    finally:
        shutil.rmtree(work, ignore_errors=True)


def build(a, site, now, work):
    if a.previous == "-":
        prev_debs, keep_hash, commit = [], {}, "none"
        if a.refresh:
            die("--refresh는 지난 사이트가 있을 때만 쓴다")
    else:
        prev_debs, keep_hash, commit = verify_previous(a.previous, a.keyring, a.suite, work)

    prev_by_key = {d.key: d for d in prev_debs}
    new, seen = [], {}
    for path in a.debs:
        d = read_deb(path)
        check_new(d)
        if d.key in seen:
            if seen[d.key].sha256 != d.sha256:
                die(f"{d.name} {d.version}({d.arch})가 두 번 주어졌고 바이트가 다르다")
            continue
        seen[d.key] = d
        old = prev_by_key.get(d.key)
        if old is not None:
            if old.sha256 != d.sha256:
                die(f"{d.name} {d.version}({d.arch})는 이미 냈고 바이트가 다르다. 판을 올려 다시 만든다")
            note(f"이미 냄: {d.name} {d.version}({d.arch})")
            continue
        new.append(d)

    # 같은 판 묶음이 다 있는지(넷 중 일부만 주는 실수)
    missing = [(d, alts) for d, alts in unmet(prev_debs + new, new, prev_debs + new) if any(op == "=" for _, op, _ in alts)]
    if missing:
        die("같은 판으로 기대는 꾸러미가 빠졌다:\n  " + describe(missing))

    # 이미 낸 판보다 낮은 판은 apt가 고르지 않는다. 옛 커밋에서 만든 꾸러미를 잘못 낸 것이다
    for d in new:
        same = [p for p in prev_debs if p.family == d.family]
        if same and version_cmp(d.version, newest(same).version) <= 0:
            top = newest(same)
            die(f"{d.name} {d.version}({d.arch})가 이미 낸 {top.name} {top.version}보다 낮다")

    # 내용이 갈래의 가장 새 판과 모두 같은 묶음은 내지 않는다
    publish = []
    for group in groups_by_exact(new):
        same = True
        for d in group:
            fam = [p for p in prev_debs if p.family == d.family]
            if not fam or newest(fam).digest() != d.digest():
                same = False
                break
        names = ", ".join(f"{d.name} {d.version}({d.arch})" for d in group)
        if same:
            note(f"바뀐 것 없어 안 냄: {names}")
        else:
            publish += group
    if not publish and not a.refresh:
        note("낼 새 꾸러미가 없다(--refresh로 날짜만 새로 할 수 있다)")
        return EXIT_NOTHING

    # 갈래·아키텍처마다 가장 새 판 --keep개
    pool, dropped = [], []
    fams = {}
    for d in prev_debs + publish:
        fams.setdefault(d.family, []).append(d)
    for fam, debs in sorted(fams.items()):
        debs.sort(key=functools.cmp_to_key(lambda x, y: version_cmp(y.version, x.version)))
        pool += debs[: a.keep]
        dropped += debs[a.keep:]
    broken = unmet(pool, pool, prev_debs + publish)
    if broken:
        die("남길 꾸러미의 의존이 풀리지 않는다:\n  " + describe(broken))
    total = sum(d.size for d in pool)
    if total > SITE_LIMIT:
        die(f"꾸러미가 모두 {total} 바이트라 Pages 사이트 한도에 걸린다(--keep을 줄인다)")

    tmp = tempfile.mkdtemp(prefix=".buntos-site-", dir=os.path.dirname(site))
    try:
        apt_dir = os.path.join(tmp, "apt")
        for d in sorted(pool, key=lambda x: x.pool_path):
            dst = os.path.join(apt_dir, d.pool_path)
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            shutil.copyfile(d.path, dst)
            os.chmod(dst, 0o644)
            if sha256_file(dst) != d.sha256:
                die(f"베낀 {d.pool_path}의 해시가 다르다")
        dists = os.path.join(apt_dir, "dists", a.suite)
        for arch in ARCHES:
            bdir = os.path.join(dists, COMPONENT, f"binary-{arch}")
            os.makedirs(bdir)
            count = sum(1 for d in pool if d.arch in (arch, "all"))
            text = make_packages(apt_dir, arch, count) if count else ""
            with open(os.path.join(bdir, "Packages"), "w", encoding="utf-8") as f:
                f.write(text)
            with open(os.path.join(bdir, "Packages.xz"), "wb") as f:
                f.write(lzma.compress(text.encode(), format=lzma.FORMAT_XZ, check=lzma.CHECK_CRC64, preset=6))
        # 지난 판의 by-hash를 먼저 두고, 이번 판의 것은 apt-ftparchive가 더한다
        for rel, (src, _, _) in keep_hash.items():
            dst = os.path.join(dists, rel)
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            shutil.copyfile(src, dst)
        release = make_release(dists, a.suite, now, a.valid_days)
        with open(os.path.join(dists, "Release"), "w", encoding="utf-8") as f:
            f.write(release)
        with open(os.path.join(tmp, ".nojekyll"), "w") as f:
            pass
        # publish.sh가 읽는다. 사이트에는 올리지 않는다
        with open(os.path.join(tmp, ".buntos-publish"), "w", encoding="utf-8") as f:
            f.write(f"previous={commit}\nsuite={a.suite}\n")
        for root, dirs, files in os.walk(tmp):
            for name in dirs:
                os.chmod(os.path.join(root, name), 0o755)
        os.chmod(tmp, 0o755)
        if os.path.isdir(site):
            os.rmdir(site)
        os.rename(tmp, site)
    except BaseException:
        shutil.rmtree(tmp, ignore_errors=True)
        raise

    for d in sorted(publish, key=lambda x: x.key):
        note(f"더함: {d.name} {d.version}({d.arch})")
    for d in sorted(dropped, key=lambda x: x.key):
        note(f"뺌(--keep {a.keep}): {d.name} {d.version}({d.arch})")
    note(f"사이트: {site} (꾸러미 {len(pool)}개, {total} 바이트, 서명 전. 다음은 tools/repo/sign.sh)")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Fail as e:
        print(f"tools/repo/build.py: {e}", file=sys.stderr)
        sys.exit(1)

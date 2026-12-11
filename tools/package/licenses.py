#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""꾸러미에 넣는 외부 Rust 크레이트의 라이선스 고지(설치기·복구 설계안 7.1a절, 2026-12-11, 첫 apt 발행 전).

Rust 바이너리는 외부 크레이트를 안에 담는다. MIT·Apache-2.0 같은 허용형 라이선스도 바이너리를 내줄 때 저작권 표시와
라이선스 원문을 함께 내라고 한다. 그래서 Rust 바이너리가 든 꾸러미에 /usr/share/doc/<꾸러미>/THIRD-PARTY-LICENSES를
넣는다.

collect (tools/image/stage.sh, 바이너리를 빌드한 컴퓨터에서)
    cargo 산출물마다 그것을 만든 작업 공간 크레이트를 cargo metadata로 찾고, 크레이트마다 한 번 cargo-about
    (github.com/EmbarkStudios/cargo-about, MIT OR Apache-2.0)으로 그 크레이트가 담는 외부 크레이트와 라이선스 원문을
    뽑아, 산출물마다 <의존성 트리>/<이미지 안 경로>.licenses.json에 둔다. 크레이트 소스는 cargo fetch --locked로 먼저
    받고 cargo-about은 --frozen으로 돌린다. 원문은 받은 크레이트 소스에서만 읽으니(크레이트의 git 저장소를 뒤지지 않는다)
    같은 Cargo.lock이면 같은 고지가 나온다. 라이선스를 정하지 못하거나 about.toml의 accepted 밖이면 멈춘다(--fail).
    원문은 크레이트가 낸 파일 그대로라, 크레이트가 저작권 줄 없는 원문만 담았거나 원문 파일이 없으면(그때 cargo-about은
    SPDX 표준 원문을 쓴다) 고지에도 저작권 줄이 없다(2026-12-11 bunt-comp: 크레이트 154개 중 각각 53개, 9개)
render (tools/package/build.sh)
    한 꾸러미에 든 ELF들의 .licenses.json을 합쳐 고지를 쓴다. 같은 원문은 한 번만 적고, 그 원문을 쓰는 크레이트를 앞에
    적는다. 외부 크레이트가 하나도 없으면 파일을 만들지 않는다

.licenses.json: {"licenses": [{"id": <SPDX>, "name": <이름>, "text": <원문>, "crates": ["<이름> <판>", ...]}, ...]}.
라이선스와 크레이트는 정렬해 둔다. 외부 크레이트를 담지 않는 ELF(foot, 얼굴 엔진)는 {"licenses": []}이다.
"""
import argparse
import json
import os
import subprocess
import sys
import textwrap

WIDTH = 79


def die(msg):
    print(f"tools/package/licenses.py: {msg}", file=sys.stderr)
    sys.exit(1)


def run(cmd, env, cwd):
    """명령의 표준 출력. 실패하면 명령과 표준 오류의 끝을 알리고 멈춘다."""
    r = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env, cwd=cwd)
    if r.returncode != 0:
        tail = "\n".join(r.stderr.strip().splitlines()[-15:])
        die(f"{' '.join(cmd)} 실패(끝 코드 {r.returncode}):\n{tail}")
    return r.stdout


def artifact_names(target):
    """cargo 대상 하나가 target/<프로필>에 남기는 산출물 이름. bin은 이름 그대로, cdylib은 lib<이름>.so(-는 _로)."""
    names = []
    for kind in target["kind"]:
        if kind == "bin":
            names.append(target["name"])
        elif kind == "cdylib":
            names.append("lib" + target["name"].replace("-", "_") + ".so")
    return names


def pack(merged):
    """{(id, 이름, 원문): {크레이트}} → .licenses.json 꼴(정렬)."""
    return {
        "licenses": [
            {"id": i, "name": n, "text": t, "crates": sorted(c)} for (i, n, t), c in sorted(merged.items())
        ]
    }


def normalize(about, crate):
    """cargo-about JSON에서 고지에 쓰는 것만 남긴다: 원문마다 그것을 쓰는 외부 크레이트."""
    merged = {}
    try:
        for lic in about["licenses"]:
            names = merged.setdefault((lic["id"], lic["name"], lic["text"]), set())
            for used in lic["used_by"]:
                names.add(f'{used["crate"]["name"]} {used["crate"]["version"]}')
    except (KeyError, TypeError) as e:
        die(f"{crate}: cargo-about 출력의 꼴이 다르다({e!r})")
    return pack(merged)


def write_json(path, obj):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(obj, f, ensure_ascii=False, sort_keys=True)
        f.write("\n")


def collect(a):
    pairs = a.pairs
    if not pairs or len(pairs) % 2:
        die("<산출물> <이미지 안 경로> 짝이 필요하다")
    manifest = os.path.join(a.repo, "Cargo.toml")
    # cargo-about도 안에서 cargo를 부른다. 같은 cargo를 쓰게 한다. 모두 작업 공간에서 돌려야 rustup이 부른 쪽의 폴더와
    # 상관없이 rust-toolchain.toml의 툴체인을 고른다(빌드와 같은 툴체인)
    env = dict(os.environ, CARGO=a.cargo)
    meta = json.loads(
        run(
            [a.cargo, "metadata", "--no-deps", "--format-version", "1", "--locked", "--manifest-path", manifest],
            env,
            a.repo,
        )
    )
    makers = {}
    for pkg in meta["packages"]:
        for target in pkg["targets"]:
            for name in artifact_names(target):
                makers.setdefault(name, set()).add(pkg["manifest_path"])
    run([a.cargo, "fetch", "--locked", "--manifest-path", manifest], env, a.repo)
    done = {}
    for artifact, path in zip(pairs[0::2], pairs[1::2]):
        if not path.startswith("/") or ".." in path.split("/"):
            die(f"이미지 안 경로가 이상하다: {path}")
        found = sorted(makers.get(artifact, ()))
        if len(found) != 1:
            die(f"{artifact}을 만드는 작업 공간 크레이트를 하나로 정하지 못했다: {found or '없음'}")
        crate = found[0]
        if crate not in done:
            out = run(
                [a.cargo_about, "generate", "--format", "json", "--frozen", "--fail", "-c", a.config, "-m", crate],
                env,
                a.repo,
            )
            try:
                about = json.loads(out)
            except ValueError as e:
                die(f"{crate}: cargo-about 출력이 JSON이 아니다({e})")
            done[crate] = normalize(about, crate)
        write_json(a.out.rstrip("/") + path + ".licenses.json", done[crate])


def load(path):
    """.licenses.json → [((id, 이름, 원문), [크레이트])]. 꼴이 다르면 멈춘다."""
    try:
        with open(path, encoding="utf-8") as f:
            licenses = json.load(f)["licenses"]
        if not isinstance(licenses, list):
            raise ValueError("licenses가 목록이 아니다")
        out = []
        for lic in licenses:
            key = (lic["id"], lic["name"], lic["text"])
            crates = lic["crates"]
            if not all(isinstance(v, str) and v.strip() for v in key):
                raise ValueError(f"빈 값이나 글이 아닌 값: {key[:2]}")
            if not isinstance(crates, list) or not crates or not all(isinstance(c, str) and c.strip() for c in crates):
                raise ValueError(f"{key[0]}의 크레이트 목록이 비었거나 꼴이 다르다")
            out.append((key, crates))
        return out
    except (OSError, ValueError, KeyError, TypeError) as e:
        die(f"{path}를 읽지 못했다: {e}")


def render(a):
    merged = {}
    for path in a.files:
        for key, crates in load(path):
            merged.setdefault(key, set()).update(crates)
    if not merged:
        return
    title = f"Third-party Rust crates in {a.package}"
    lines = [
        title,
        "=" * len(title),
        "",
        textwrap.fill(
            "The programs in this package include the Rust crates listed below. Each license text is given once, "
            "after the crates it covers. Collected from the crate sources with cargo-about.",
            WIDTH,
        ),
        "",
    ]
    rule = "-" * WIDTH
    for (spdx, name, text), crates in sorted(merged.items()):
        used = textwrap.fill(
            "Used by: " + ", ".join(sorted(crates)),
            WIDTH,
            subsequent_indent="  ",
            break_long_words=False,
            break_on_hyphens=False,
        )
        lines += [rule, f"{name} ({spdx})", used, rule, "", text.strip("\n"), ""]
    os.makedirs(os.path.dirname(a.out), exist_ok=True)
    with open(a.out, "w", encoding="utf-8") as f:
        f.write("\n".join(lines))


def main():
    p = argparse.ArgumentParser(description="꾸러미에 넣는 외부 Rust 크레이트의 라이선스 고지")
    sub = p.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("collect", help="cargo 산출물마다 .licenses.json을 만든다(stage.sh)")
    c.add_argument("--repo", required=True, help="작업 공간(Cargo.toml이 있는 곳)")
    c.add_argument("--cargo", required=True, help="cargo metadata·fetch에 쓸 cargo")
    c.add_argument("--cargo-about", required=True)
    c.add_argument("--config", required=True, help="about.toml")
    c.add_argument("--out", required=True, help="<의존성 트리>. <이미지 안 경로>.licenses.json을 둔다")
    c.add_argument("pairs", nargs="*", metavar="<산출물> <이미지 안 경로>")
    r = sub.add_parser("render", help="꾸러미 하나의 .licenses.json들을 합쳐 고지를 쓴다(build.sh)")
    r.add_argument("--package", required=True)
    r.add_argument("--out", required=True)
    r.add_argument("files", nargs="+")
    a = p.parse_args()
    if a.cmd == "collect":
        collect(a)
    else:
        render(a)


if __name__ == "__main__":
    main()

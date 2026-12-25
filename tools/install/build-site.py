#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""설치 페이지를 한 폴더로 모은다. 그 폴더를 HTTPS로 내면 된다(localhost도 된다).

  tools/install/build-site.py --version 1.0.6 --boot boot-release.img --image root-<이름>.btrfs.zst \\
      --image-url https://github.com/.../root-<이름>.btrfs.zst --out site

- web/의 페이지와 부트 이미지를 넣고, 페이지와 `buntos-flash install`이 읽는 release.json을 적는다. 모델, 순정 이미지의 해시,
  파티션 크기는 buntos-flash의 표와 보드 설명에서 온다
- 루트 이미지는 넣지 않는다. GitHub Release의 파일은 다른 출처의 페이지가 읽지 못하므로(CORS 머리가 없다) 사용자가 내려받아
  고른다. 여기서는 크기와 해시, 내려받을 주소만 적는다
- 이미지의 이름은 tools/image/factory-image.sh가 btrfs 흐름에 적은 서브볼륨 이름이다. 태블릿이 그 이름으로 받는다

zstd 명령이 있어야 한다. 부트 이미지는 커널 꾸러미의 boot-release.img다.
"""

from __future__ import annotations

import argparse
import importlib.machinery
import importlib.util
import json
import re
import shutil
import struct
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
WEB = HERE / "web"
GUIDE = "https://github.com/blackmallangcow/buntos-TB375FC/blob/main/README.ko.md#설치"

# btrfs send 흐름의 머리: 이름(13바이트)과 판(4바이트), 그다음 명령마다 길이(4), 종류(2), CRC(4)
STREAM_MAGIC = b"btrfs-stream\0"
COMMAND_SUBVOL = 1
ATTRIBUTE_PATH = 15
# 태블릿이 받아들이는 이름(recovery/src/link.rs의 Request::parse)
IMAGE_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._+-]{0,39}")


def load_flash():
    """옆의 buntos-flash(확장자가 없다)를 모듈로 읽는다"""
    loader = importlib.machinery.SourceFileLoader("buntos_flash", str(HERE / "buntos-flash"))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader("buntos_flash", loader))
    # dataclass가 문자열 주석을 풀 때 sys.modules에서 모듈을 찾는다
    sys.modules["buntos_flash"] = module
    # 확장자가 없는 파일이라 옆에 캐시를 남기지 않게 한다
    keep, sys.dont_write_bytecode = sys.dont_write_bytecode, True
    try:
        loader.exec_module(module)
    finally:
        sys.dont_write_bytecode = keep
    return module


def image_name(path: Path) -> str:
    """zstd로 줄인 btrfs send 흐름이 만드는 서브볼륨의 이름"""
    with subprocess.Popen(["zstd", "-dcq", str(path)], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as p:
        head = p.stdout.read(4096)
        p.kill()
    at = len(STREAM_MAGIC) + 4
    if not head.startswith(STREAM_MAGIC) or len(head) < at + 14:
        raise ValueError(f"{path}: zstd로 줄인 btrfs send 흐름이 아니다")
    command, _, attribute, length = struct.unpack_from("<HIHH", head, at + 4)
    if command != COMMAND_SUBVOL or attribute != ATTRIBUTE_PATH:
        raise ValueError(f"{path}: 서브볼륨 전체를 담은 흐름이 아니다")
    name = head[at + 14 : at + 14 + length].decode("utf-8", "replace")
    if not IMAGE_NAME.fullmatch(name):
        raise ValueError(f"{path}: 태블릿이 받지 않는 이름이다: {name}")
    return name


def release(bf, args: argparse.Namespace) -> dict:
    board = bf.read_board(args.board)
    boot = bf.read_boot_image(args.boot)
    report = bf.Report()
    bf.check_boot_image(boot, board, report)
    if report.failed:
        raise ValueError(f"{args.boot}: 이 보드의 부트 이미지가 아니다")
    models = {p: m for p, m in bf.PRODUCTS.items() if m.board == board.name}
    stock = {}
    for file, images in bf.STOCK.items():
        partition = f"{Path(file).stem}_{board.slot}"
        if partition not in board.partitions:
            raise ValueError(f"{file}: 보드 설명의 flash-partitions에 {partition}이 없다")
        stock[partition] = {
            "file": file,
            "images": [{"size": i.size, "sha256": i.sha256, "release": i.release.replace("ZUI ", "")} for i in images],
        }
    boot_sha = bf.sha256_file(args.boot)
    return {
        "version": args.version,
        "board": board.name,
        "device": ", ".join(f"{m.title} ({m.name})" for m in models.values() if m.tried),
        "guide": GUIDE,
        "products": {p: {"model": m.name, "tried": m.tried} for p, m in models.items()},
        "slot": board.slot,
        "android_slot": board.android_slot,
        "partitions": board.partitions,
        "root_gib": board.root_gib,
        "boot": {
            "partition": board.kernel_partition,
            # 새 판을 낸 뒤 브라우저가 옛 파일을 되쓰지 않게 이름에 해시를 넣는다
            "file": f"boot-{boot_sha[:12]}.img",
            "size": args.boot.stat().st_size,
            "sha256": boot_sha,
        },
        "stock": stock,
        "image": {
            "name": image_name(args.image),
            "file": args.image.name,
            "url": args.image_url,
            "size": args.image.stat().st_size,
            "sha256": bf.sha256_file(args.image),
        },
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--version", required=True, help="사람에게 보이는 판(예: 1.0.6)")
    parser.add_argument("--board", default="tb375fc")
    parser.add_argument("--boot", required=True, type=Path)
    parser.add_argument("--image", required=True, type=Path)
    parser.add_argument("--image-url", required=True)
    parser.add_argument("--out", required=True, type=Path, help="새로 만들 폴더")
    args = parser.parse_args()
    try:
        if args.out.exists():
            raise ValueError(f"{args.out}: 이미 있다")
        data = release(load_flash(), args)
        args.out.mkdir(parents=True)
        shutil.copytree(WEB, args.out, dirs_exist_ok=True)
        shutil.copyfile(args.boot, args.out / data["boot"]["file"])
        shutil.copytree(
            REPO / "LICENSES",
            args.out / "LICENSES",
            ignore=lambda _, names: {n for n in names if n not in ("GPL-3.0-or-later.txt", "OFL-1.1.txt")},
        )
        (args.out / "release.json").write_text(json.dumps(data, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    except (ValueError, OSError) as e:
        print(f"build-site: {e}", file=sys.stderr)
        return 1
    print(f"{args.out}: buntOS {data['version']}, 이미지 {data['image']['name']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

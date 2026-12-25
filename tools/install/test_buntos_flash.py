# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""buntos-flash 시험. 기기 없이 가짜 fastboot(fake_fastboot.py)로 돈다.

  python3 -m unittest discover -s tools/install -v

단위 시험은 모듈의 함수를 바로 부르고, 통합 시험(Cli*)은 명령을 따로 된 프로세스로 돌려 인자 해석, 가짜 fastboot와의
주고받기, 종료 코드, 기기 상태가 바뀌는 차례(슬롯을 바꾸고 다시 켜기)를 함께 본다.
"""

from __future__ import annotations

import hashlib
import importlib.machinery
import importlib.util
import io
import json
import os
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
TOOL = HERE / "buntos-flash"
FAKE = HERE / "fake_fastboot.py"
MiB = 1 << 20


def load_tool():
    loader = importlib.machinery.SourceFileLoader("buntos_flash", str(TOOL))
    spec = importlib.util.spec_from_loader("buntos_flash", loader)
    module = importlib.util.module_from_spec(spec)
    # dataclass가 문자열 주석을 풀 때 sys.modules에서 모듈을 찾는다
    sys.modules["buntos_flash"] = module
    loader.exec_module(module)
    return module


bf = load_tool()
BOARD = bf.read_board("tb375fc")


def lk_vars(**changes: str) -> dict[str, str]:
    """사용자 기기(TB375FC, 언락, _b로 도는 중)의 getvar 값. 값은 docs/hw/lenovo-tb375fc.md의 실측"""
    values = {
        "product": "P98300DA2",
        "version-bootloader": "P98300DA2_8fd2b0938_202501171227",
        "is-userspace": "no",
        "unlocked": "yes",
        "secure": "no",
        "current-slot": "b",
        "max-download-size": "0x8000000",
        "slot-successful:a": "no",
        "slot-unbootable:a": "no",
        "slot-retry-count:a": "0",
        "slot-successful:b": "yes",
        "slot-unbootable:b": "no",
        "slot-retry-count:b": "7",
        # 바뀐 곳(2026-12-10): LK는 partition-size를 0x 없이 16진으로 낸다(기기 실측). 0x를 붙여 둔 가짜 값 때문에
        # 10진으로 잘못 읽는 것을 시험이 잡지 못했다
        "partition-size:boot_b": "4000000",
        "partition-size:vendor_boot_b": "4000000",
        "partition-size:dtbo_b": "800000",
    }
    values.update(changes)
    return values


def boot_image(path: Path, version: int = 4, kernel: int = 4096, size: int | None = None) -> Path:
    head = bytearray(4096)
    head[:8] = b"ANDROID!"
    struct.pack_into("<I", head, 8, kernel)
    struct.pack_into("<I", head, 40, version)
    path.write_bytes(bytes(head))
    if size is not None:
        with path.open("r+b") as file:
            file.truncate(size)
    return path


class FakeDevice:
    """가짜 fastboot의 상태 파일"""

    def __init__(self, root: Path, devices: list[str] | None = None, **var_changes: str):
        self.state = root / "state.json"
        self.write({"devices": ["0123ABCD"] if devices is None else devices, "vars": lk_vars(**var_changes), "log": []})
        self.exe = root / "fastboot"
        self.exe.write_text(f"#!/bin/sh\nexec '{sys.executable}' '{FAKE}' \"$@\"\n")
        self.exe.chmod(0o755)

    def read(self) -> dict:
        return json.loads(self.state.read_text())

    def write(self, state: dict) -> None:
        self.state.write_text(json.dumps(state))

    def update(self, **changes) -> None:
        state = self.read()
        state.update(changes)
        self.write(state)

    def commands(self) -> list[str]:
        """기기 상태를 바꾸는 명령만(getvar, devices 빼고)"""
        out = []
        for args in self.read()["log"]:
            if args[:1] == ["-s"]:
                args = args[2:]
            if args and args[0] not in ("getvar", "devices"):
                out.append(" ".join(args[:2]) if args[0] == "flash" else args[0])
        return out


class Base(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        os.environ["FAKE_FASTBOOT_STATE"] = str(self.root / "state.json")
        bf.LANG = "ko"

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def device(self, devices: list[str] | None = None, **changes: str) -> FakeDevice:
        return FakeDevice(self.root, devices, **changes)

    def levels(self, report) -> list[str]:
        return [finding.level for finding in report.findings]

    def fails(self, report) -> list[str]:
        return [finding.text for finding in report.findings if finding.level == "fail"]


class Language(unittest.TestCase):
    def test_korean_environment_gets_korean(self) -> None:
        self.assertEqual(bf.pick_language({"LANG": "ko_KR.UTF-8"}), "ko")
        self.assertEqual(bf.pick_language({"LC_ALL": "ko_KR.UTF-8", "LANG": "en_US.UTF-8"}), "ko")

    def test_other_environments_get_english(self) -> None:
        self.assertEqual(bf.pick_language({"LANG": "en_US.UTF-8"}), "en")
        self.assertEqual(bf.pick_language({}), "en")
        # 비어 있는 LC_ALL은 없는 것으로 친다
        self.assertEqual(bf.pick_language({"LC_ALL": "", "LANG": "ko_KR.UTF-8"}), "ko")

    def test_every_message_has_both_languages_and_the_same_fields(self) -> None:
        import string

        for key, (ko, en) in bf.MESSAGES.items():
            fields_ko = {name for _, name, _, _ in string.Formatter().parse(ko) if name}
            fields_en = {name for _, name, _, _ in string.Formatter().parse(en) if name}
            self.assertEqual(fields_ko, fields_en, key)


class Numbers(unittest.TestCase):
    def test_getvar_numbers(self) -> None:
        self.assertEqual(bf.parse_hex("0x8000000"), 128 * MiB)
        self.assertEqual(bf.parse_hex("0x0000000004000000"), 64 * MiB)
        self.assertIsNone(bf.parse_hex(""))
        self.assertIsNone(bf.parse_hex(None))
        self.assertIsNone(bf.parse_hex("0xzz"))

    def test_sizes_without_0x_are_hex(self) -> None:
        # LK의 partition-size 꼴(기기 실측 2026-12-10)
        self.assertEqual(bf.parse_hex("4000000"), 64 * MiB)
        self.assertEqual(bf.parse_hex("800000"), 8 * MiB)
        self.assertEqual(bf.parse_hex(" 0X800000 "), 8 * MiB)
        self.assertEqual(bf.parse_hex("70d700000"), 0x70D700000)

    def test_sizes_that_are_not_hex(self) -> None:
        for value in ("0x", "-1", "0x-1", "4 000 000", "1e3x", "0x8000000\n0x1"):
            with self.subTest(value=value):
                self.assertIsNone(bf.parse_hex(value))


class WriteSafety(Base):
    def test_only_the_b_boot_partitions_can_be_written(self) -> None:
        device = self.device()
        fb = bf.Fastboot(str(device.exe))
        image = boot_image(self.root / "boot.img")
        never = [
            "preloader", "preloader_a", "preloader_b", "lk_a", "lk_b", "nvram", "nvdata", "nvcfg", "protect1",
            "protect2", "persist", "proinfo", "seccfg", "boot_a", "vendor_boot_a", "dtbo_a", "init_boot_a",
            "init_boot_b", "vbmeta_b", "super", "userdata", "misc", "buntos", "pgpt", "sgpt", "boot", "",
        ]  # fmt: skip
        for part in never:
            with self.assertRaises(bf.RefusedWrite, msg=part):
                fb.flash(BOARD, part, image)
        # 거부한 것은 fastboot를 부르지도 않았다
        self.assertEqual(device.commands(), [])

    def test_the_allow_list_is_exactly_the_three(self) -> None:
        self.assertEqual(set(BOARD.partitions), {"boot_b", "vendor_boot_b", "dtbo_b"})


class BoardFile(Base):
    """보드 설명(bsp/README.md)"""

    GOOD = {
        "kernel-partition": "boot_a",
        "kernel-header": "2",
        "android-partition": "boot_b",
        "flash-partitions": "boot_a:32 dtbo_a:8",
    }

    def setUp(self) -> None:
        super().setUp()
        self.saved = bf.HERE
        bf.HERE = self.root / "tools" / "install"
        (bf.HERE / "boards").mkdir(parents=True)

    def tearDown(self) -> None:
        bf.HERE = self.saved
        super().tearDown()

    def write(self, name: str = "tb375fc", folder: str = "tools/install/boards", **changes: str) -> None:
        values = {**self.GOOD, **{key.replace("_", "-"): value for key, value in changes.items()}}
        path = self.root / folder / f"{name}.conf"
        path.parent.mkdir(parents=True, exist_ok=True)
        lines = ["# kernel-partition=lk_a", "", *(f"{key}={value}" for key, value in values.items())]
        path.write_text("\n".join(lines) + "\n")

    def test_tb375fc(self) -> None:
        self.assertEqual((BOARD.kernel_partition, BOARD.slot, BOARD.kernel_header), ("boot_b", "b", 4))
        self.assertEqual((BOARD.android_partition, BOARD.android_slot), ("boot_a", "a"))
        # 2026-11-02 실측(docs/hw/lenovo-tb375fc.md)
        self.assertEqual(BOARD.partitions, {"boot_b": 64 * MiB, "vendor_boot_b": 64 * MiB, "dtbo_b": 8 * MiB})
        self.assertEqual(BOARD.needed_download, 64 * MiB)

    def test_every_model_has_a_board(self) -> None:
        bf.HERE = self.saved
        for product, model in bf.PRODUCTS.items():
            self.assertEqual(bf.read_board(model.board).name, model.board, product)

    def test_beside_the_tool_before_the_repository(self) -> None:
        self.write(folder="bsp/some-board/board", kernel_header="1")
        self.assertEqual(bf.read_board("tb375fc").kernel_header, 1)
        self.write(kernel_header="2")
        self.assertEqual(bf.read_board("tb375fc").kernel_header, 2)

    def test_bad_values_are_refused(self) -> None:
        bad = {
            "kernel_partition": ("", "boot", "boot_c", "vendor_boot_a"),
            "kernel_header": ("", "v4", "5", "-1"),
            # 안드로이드가 없거나 buntOS와 같은 슬롯이다
            "android_partition": ("", "boot", "boot_a"),
            "flash_partitions": (
                "", "dtbo_a:8", "boot_a", "boot_a:", "boot_a:0", "boot_a:x", "boot_a:32 boot_b:32", "boot_a:32 lk_a:8",
                "boot_a:32 nvram:64", "boot_a:32 super:9216", "boot_a:32 preloader_a:4", "boot_a:32 boot:32",
            ),
        }  # fmt: skip
        self.write()
        bf.read_board("tb375fc")
        for key, values in bad.items():
            for value in values:
                with self.subTest(key=key, value=value):
                    self.write(**{key: value})
                    with self.assertRaises(ValueError):
                        bf.read_board("tb375fc")

    def test_a_missing_board_stops_the_check(self) -> None:
        device = self.device()
        report = bf.Report()
        self.assertIsNone(bf.check_device(bf.Fastboot(str(device.exe)), report))
        self.assertEqual(self.fails(report), [bf.msg("board_missing", name="tb375fc")])

    def test_buntos_on_the_other_slot(self) -> None:
        # 안드로이드가 _b에, buntOS가 _a에 있는 보드
        self.write()
        sizes = {"partition-size:boot_a": "2000000", "partition-size:dtbo_a": "800000"}
        device = self.device(**{"slot-retry-count:a": "0", **sizes})
        image = boot_image(self.root / "boot.img", version=2)
        base = ["--fastboot", str(device.exe)]
        parser = bf.build_parser()
        with redirect():
            self.assertEqual(bf.cmd_repair(parser.parse_args([*base, "repair", "--image", str(image), "--yes"])), 0)
        self.assertEqual(device.commands(), ["flash boot_a", "--set-active=a", "reboot"])
        report = bf.Report()
        device = self.device(**{"slot-retry-count:a": "0", "unlocked": "no", **sizes})
        bf.check_device(bf.Fastboot(str(device.exe)), report)
        self.assertIn(bf.msg("worn_out", slot="a", part="boot_a"), [finding.text for finding in report.findings])
        # 잠긴 기기에서도 여는 길은 안드로이드 쪽(_b)이다
        with redirect():
            self.assertEqual(bf.cmd_switch(parser.parse_args([*base, "switch", "a"])), 1)
            self.assertEqual(device.commands(), [])
            self.assertEqual(bf.cmd_switch(parser.parse_args([*base, "switch", "b"])), 0)
        self.assertEqual(device.commands(), ["--set-active=b", "reboot"])


class Getvar(Base):
    def test_values_unknown_and_empty(self) -> None:
        self.device(**{"partition-size:buntos": ""})
        fb = bf.Fastboot(str(self.root / "fastboot"))
        self.assertEqual(fb.getvar("product"), "P98300DA2")
        self.assertEqual(fb.getvar("partition-size:boot_b"), "4000000")
        self.assertEqual(fb.getvar("partition-size:buntos"), "")
        self.assertIsNone(fb.getvar("serialno"))

    def test_never_asks_for_everything(self) -> None:
        # getvar all은 일련번호 같은 기기 식별 값을 낸다
        device = self.device()
        bf.read_device(bf.Fastboot(str(device.exe)))
        asked = [args[1] for args in device.read()["log"] if args[:1] == ["getvar"]]
        self.assertNotIn("all", asked)
        self.assertFalse([name for name in asked if "serial" in name.lower() or "sn" in name.lower().split("_")])

    def test_missing_fastboot_is_reported(self) -> None:
        report = bf.Report()
        self.assertIsNone(bf.check_device(bf.Fastboot(str(self.root / "nope")), report))
        self.assertEqual(self.fails(report), [bf.msg("no_fastboot")])


class DeviceCheck(Base):
    def check(self, devices: list[str] | None = None, serial: str | None = None, adb: bool = False, **changes):
        device = self.device(devices, **changes)
        report = bf.Report()
        found = bf.check_device(bf.Fastboot(str(device.exe), serial), report, adb=lambda: adb)
        return found, report

    def test_the_users_device_passes(self) -> None:
        found, report = self.check()
        self.assertIsNotNone(found)
        self.assertEqual(report.failed, 0, self.fails(report))
        self.assertNotIn("warn", self.levels(report))

    def test_locked(self) -> None:
        _, report = self.check(unlocked="no")
        self.assertEqual(self.fails(report), [bf.msg("locked")])

    def test_fastbootd_is_not_the_bootloader(self) -> None:
        _, report = self.check(**{"is-userspace": "yes"})
        self.assertEqual(self.fails(report), [bf.msg("fastbootd")])

    def test_unknown_product(self) -> None:
        _, report = self.check(product="K6895V1")
        self.assertEqual(len(self.fails(report)), 1)
        self.assertIn("K6895V1", self.fails(report)[0])

    def test_tb373fu_is_a_warning_not_a_stop(self) -> None:
        _, report = self.check(product="P98300DA1")
        self.assertEqual(report.failed, 0)
        self.assertIn("warn", self.levels(report))
        self.assertTrue(any("TB373FU" in finding.text for finding in report.findings))

    def test_unknown_layout(self) -> None:
        _, report = self.check(**{"partition-size:boot_b": "2000000"})
        self.assertEqual(len(self.fails(report)), 1)
        self.assertIn("boot_b", self.fails(report)[0])

    def test_unreadable_size(self) -> None:
        device = self.device()
        state = device.read()
        del state["vars"]["partition-size:dtbo_b"]
        device.write(state)
        report = bf.Report()
        bf.check_device(bf.Fastboot(str(device.exe)), report)
        self.assertEqual(self.fails(report), [bf.msg("size_none", part="dtbo_b")])

    def test_download_limit_boundary(self) -> None:
        _, report = self.check(**{"max-download-size": hex(64 * MiB)})
        self.assertEqual(report.failed, 0)
        _, report = self.check(**{"max-download-size": hex(64 * MiB - 1)})
        self.assertEqual(len(self.fails(report)), 1)

    def test_no_device(self) -> None:
        _, report = self.check(devices=[])
        self.assertEqual(self.fails(report), [bf.msg("no_device")])
        _, report = self.check(devices=[], adb=True)
        self.assertIn(bf.msg("adb_device"), [finding.text for finding in report.findings])

    def test_two_devices_need_a_serial(self) -> None:
        found, report = self.check(devices=["AAA", "BBB"])
        self.assertIsNone(found)
        self.assertEqual(len(self.fails(report)), 1)
        found, report = self.check(devices=["AAA", "BBB"], serial="BBB")
        self.assertIsNotNone(found)
        self.assertEqual(report.failed, 0)
        found, report = self.check(devices=["AAA"], serial="BBB")
        self.assertEqual(self.fails(report), [bf.msg("serial_missing")])

    def test_worn_out_b_points_at_repair(self) -> None:
        worn_out = bf.msg("worn_out", slot="b", part="boot_b")
        _, report = self.check(**{"current-slot": "a", "slot-retry-count:b": "0"})
        self.assertIn(worn_out, [finding.text for finding in report.findings])
        _, report = self.check()
        self.assertNotIn(worn_out, [finding.text for finding in report.findings])


class Stock(Base):
    def setUp(self) -> None:
        super().setUp()
        self.saved = bf.STOCK
        self.folder = self.root / "image"
        self.folder.mkdir()
        (self.folder / "vendor_boot.img").write_bytes(b"v" * 1000)
        (self.folder / "dtbo.img").write_bytes(b"d" * 300)
        sha = lambda data: hashlib.sha256(data).hexdigest()
        bf.STOCK = {
            "vendor_boot.img": (
                bf.StockImage(1000, sha(b"v" * 1000), "ZUI 1"),
                bf.StockImage(1000, sha(b"w" * 1000), "ZUI 2"),
            ),
            "dtbo.img": (bf.StockImage(300, sha(b"d" * 300), "ZUI 1"), bf.StockImage(300, sha(b"e" * 300), "ZUI 2")),
        }

    def tearDown(self) -> None:
        bf.STOCK = self.saved
        super().tearDown()

    def run_check(self) -> bf.Report:
        report = bf.Report()
        bf.check_stock(self.folder, report)
        return report

    def test_known_pair(self) -> None:
        report = self.run_check()
        self.assertEqual(self.levels(report), ["ok", "ok"])

    def test_missing_file(self) -> None:
        (self.folder / "dtbo.img").unlink()
        self.assertEqual(self.run_check().failed, 1)

    def test_unknown_release(self) -> None:
        (self.folder / "dtbo.img").write_bytes(b"x" * 300)
        report = self.run_check()
        self.assertEqual(report.failed, 1)
        self.assertIn(hashlib.sha256(b"x" * 300).hexdigest(), self.fails(report)[0])

    def test_one_byte_more_is_unknown(self) -> None:
        (self.folder / "vendor_boot.img").write_bytes(b"v" * 1001)
        self.assertEqual(self.run_check().failed, 1)

    def test_mixed_releases(self) -> None:
        (self.folder / "dtbo.img").write_bytes(b"e" * 300)
        report = self.run_check()
        self.assertEqual(self.fails(report), [bf.msg("stock_mixed", a="ZUI 1", b="ZUI 2")])

    def test_real_table_is_well_formed(self) -> None:
        for name, images in self.saved.items():
            for image in images:
                self.assertRegex(image.sha256, r"^[0-9a-f]{64}$", name)
                self.assertGreater(image.size, 0)
        self.assertEqual(self.saved["vendor_boot.img"][0].size, BOARD.partitions["vendor_boot_b"])
        self.assertLessEqual(self.saved["dtbo.img"][0].size, BOARD.partitions["dtbo_b"])


class Backup(Base):
    def setUp(self) -> None:
        super().setUp()
        self.folder = self.root / "backup"
        self.folder.mkdir()
        self.names = {
            "nvram": "nvram.bin",
            "nvdata": "ROM_nvdata.img",
            "nvcfg": "nvcfg.img",
            "protect1": "protect1.bin",
            "protect2": "protect2.bin",
            "persist": "persist.img",
        }
        for part, name in self.names.items():
            (self.folder / name).write_bytes(part.encode() * 10)

    def run_check(self) -> bf.Report:
        report = bf.Report()
        bf.check_backup(self.folder, report)
        return report

    def write_sums(self, broken: str | None = None) -> None:
        lines = []
        for name in self.names.values():
            sha = hashlib.sha256((self.folder / name).read_bytes()).hexdigest()
            if name == broken:
                sha = "0" * 64
            lines.append(f"{sha} *{name}")
        (self.folder / "SHA256SUMS").write_text("\n".join(lines) + "\n")

    def test_all_present_without_sums_warns_and_prints_hashes(self) -> None:
        report = self.run_check()
        self.assertEqual(report.failed, 0)
        self.assertEqual(self.levels(report).count("ok"), 6)
        self.assertIn("warn", self.levels(report))
        self.assertEqual(self.levels(report).count("info"), 6)

    def test_sums_match(self) -> None:
        self.write_sums()
        report = self.run_check()
        self.assertEqual(self.levels(report), ["ok"] * 6)

    def test_sum_mismatch(self) -> None:
        self.write_sums(broken="nvcfg.img")
        report = self.run_check()
        self.assertEqual(len(self.fails(report)), 1)
        self.assertIn("nvcfg.img", self.fails(report)[0])

    def test_missing_part(self) -> None:
        (self.folder / "persist.img").unlink()
        self.assertEqual(self.fails(self.run_check()), [bf.msg("backup_missing", part="persist")])

    def test_protect1_and_protect2_are_told_apart(self) -> None:
        (self.folder / "protect2.bin").unlink()
        self.assertEqual(self.fails(self.run_check()), [bf.msg("backup_missing", part="protect2")])

    def test_two_candidates(self) -> None:
        (self.folder / "nvram_old.bin").write_bytes(b"old")
        self.assertEqual(len(self.fails(self.run_check())), 1)

    def test_empty_file(self) -> None:
        (self.folder / "nvram.bin").write_bytes(b"")
        self.assertEqual(self.fails(self.run_check()), [bf.msg("backup_empty", path="nvram.bin")])

    def test_names_inside_words_do_not_count(self) -> None:
        # "persistent"는 persist가 아니다
        (self.folder / "persist.img").rename(self.folder / "persistent.img")
        self.assertEqual(self.fails(self.run_check()), [bf.msg("backup_missing", part="persist")])

    def test_missing_folder(self) -> None:
        report = bf.Report()
        bf.check_backup(self.root / "nope", report)
        self.assertEqual(report.failed, 1)


class BootImageCheck(Base):
    def test_our_image(self) -> None:
        image = bf.read_boot_image(boot_image(self.root / "boot.img"))
        report = bf.Report()
        bf.check_boot_image(image, BOARD, report)
        self.assertEqual(report.failed, 0)

    def test_not_a_boot_image(self) -> None:
        path = self.root / "vendor_boot.img"
        path.write_bytes(b"VNDRBOOT" + bytes(100))
        with self.assertRaises(ValueError):
            bf.read_boot_image(path)
        with self.assertRaises(ValueError):
            bf.read_boot_image(self.root / "nope.img")
        short = self.root / "short.img"
        short.write_bytes(b"ANDROID!")
        with self.assertRaises(ValueError):
            bf.read_boot_image(short)

    def test_old_header_and_init_boot(self) -> None:
        report = bf.Report()
        bf.check_boot_image(bf.read_boot_image(boot_image(self.root / "a.img", version=2)), BOARD, report)
        bf.check_boot_image(bf.read_boot_image(boot_image(self.root / "b.img", kernel=0)), BOARD, report)
        self.assertEqual(report.failed, 2)

    def test_partition_size_boundary(self) -> None:
        report = bf.Report()
        bf.check_boot_image(bf.read_boot_image(boot_image(self.root / "a.img", size=64 * MiB)), BOARD, report)
        self.assertEqual(report.failed, 0)
        bf.check_boot_image(bf.read_boot_image(boot_image(self.root / "b.img", size=64 * MiB + 1)), BOARD, report)
        self.assertEqual(report.failed, 1)


class Cli(Base):
    """명령을 따로 된 프로세스로 돌린다"""

    def cli(self, *args: str, lang: str = "ko_KR.UTF-8", stdin: str | None = None) -> subprocess.CompletedProcess:
        env = dict(os.environ, LANG=lang, LC_ALL="", LC_MESSAGES="", PATH="/usr/bin:/bin")
        env.pop("FASTBOOT", None)
        return subprocess.run(
            [sys.executable, str(TOOL), "--fastboot", str(self.root / "fastboot"), *args],
            capture_output=True,
            input=stdin,
            text=True,
            env=env,
            timeout=60,
            check=False,
        )

    def test_check_ready(self) -> None:
        self.device()
        result = self.cli("check")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn(bf.MESSAGES["summary_ok"][0], result.stdout)

    def test_check_in_english(self) -> None:
        self.device(unlocked="no")
        result = self.cli("check", lang="en_US.UTF-8")
        self.assertEqual(result.returncode, 1)
        self.assertIn("the bootloader is locked", result.stdout)
        self.assertIn("1 problem(s)", result.stdout)

    def test_check_files_without_a_device(self) -> None:
        self.device(devices=[])
        backup = self.root / "backup"
        backup.mkdir()
        result = self.cli("check", "--backup", str(backup), "--stock", str(self.root / "image"))
        self.assertEqual(result.returncode, 1)
        # 기기가 없다는 것, 백업 여섯, 순정 둘
        self.assertEqual(result.stdout.count("[멈춤]"), 1 + 6 + 2)

    def test_check_without_fastboot(self) -> None:
        result = self.cli("check")
        self.assertEqual(result.returncode, 1)
        self.assertIn(bf.MESSAGES["no_fastboot"][0], result.stdout)

    def test_check_writes_nothing(self) -> None:
        device = self.device()
        self.cli("check")
        self.assertEqual(device.commands(), [])

    def test_switch_to_android_then_reboot(self) -> None:
        device = self.device()
        result = self.cli("switch", "a")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(device.commands(), ["--set-active=a", "reboot"])
        self.assertEqual(device.read()["vars"]["current-slot"], "a")

    def test_switch_to_android_works_locked(self) -> None:
        device = self.device(unlocked="no")
        self.assertEqual(self.cli("switch", "a").returncode, 0)
        self.assertEqual(device.commands(), ["--set-active=a", "reboot"])

    def test_switch_to_buntos_needs_unlock(self) -> None:
        device = self.device(unlocked="no", **{"current-slot": "a"})
        result = self.cli("switch", "b")
        self.assertEqual(result.returncode, 1)
        self.assertEqual(device.commands(), [])

    def test_switch_without_reboot(self) -> None:
        device = self.device(**{"current-slot": "a"})
        self.assertEqual(self.cli("switch", "b", "--no-reboot").returncode, 0)
        self.assertEqual(device.commands(), ["--set-active=b"])
        # LK처럼 다시 켜기 전에는 지금 슬롯이 그대로다
        self.assertEqual(device.read()["vars"]["current-slot"], "a")

    def test_switch_unknown_device_writes_nothing(self) -> None:
        device = self.device(product="K6895V1")
        self.assertEqual(self.cli("switch", "a").returncode, 1)
        self.assertEqual(device.commands(), [])

    def test_repair(self) -> None:
        device = self.device(**{"current-slot": "a", "slot-retry-count:b": "0", "slot-unbootable:b": "yes"})
        image = boot_image(self.root / "boot.img")
        result = self.cli("repair", "--image", str(image), "--yes")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(device.commands(), ["flash boot_b", "--set-active=b", "reboot"])
        state = device.read()
        self.assertEqual(state["written"], {"boot_b": 4096})
        self.assertEqual(state["vars"]["current-slot"], "b")
        self.assertEqual(state["vars"]["slot-unbootable:b"], "no")

    def test_repair_asks_and_no_means_nothing(self) -> None:
        device = self.device()
        image = boot_image(self.root / "boot.img")
        # 표준 입력이 터미널이 아니면 묻지 않고 그만둔다
        result = self.cli("repair", "--image", str(image), stdin="y\n")
        self.assertEqual(result.returncode, 1)
        self.assertIn(bf.MESSAGES["need_yes"][0], result.stderr)
        self.assertEqual(device.commands(), [])

    def test_repair_answers(self) -> None:
        device = self.device()
        image = boot_image(self.root / "boot.img")
        args = bf.build_parser().parse_args(
            ["--fastboot", str(device.exe), "repair", "--image", str(image), "--no-reboot"]
        )
        answers = iter(["n", "y"])
        saved_confirm = bf.confirm
        try:
            bf.confirm = lambda question, assume_yes: saved_confirm(
                question, assume_yes, ask=lambda _: next(answers), interactive=True
            )
            with redirect():
                self.assertEqual(bf.cmd_repair(args), 1)
            self.assertEqual(device.commands(), [])
            with redirect():
                self.assertEqual(bf.cmd_repair(args), 0)
            self.assertEqual(device.commands(), ["flash boot_b", "--set-active=b"])
        finally:
            bf.confirm = saved_confirm

    def test_repair_refuses_a_bad_image_before_touching_the_device(self) -> None:
        device = self.device()
        bad = self.root / "vendor_boot.img"
        bad.write_bytes(b"VNDRBOOT" + bytes(100))
        result = self.cli("repair", "--image", str(bad), "--yes")
        self.assertEqual(result.returncode, 1)
        self.assertEqual(device.read()["log"], [])

    def test_repair_refuses_a_too_big_image(self) -> None:
        device = self.device()
        image = boot_image(self.root / "boot.img", size=64 * MiB + 1)
        self.assertEqual(self.cli("repair", "--image", str(image), "--yes").returncode, 1)
        self.assertEqual(device.commands(), [])

    def test_repair_on_a_locked_device(self) -> None:
        device = self.device(unlocked="no")
        image = boot_image(self.root / "boot.img")
        self.assertEqual(self.cli("repair", "--image", str(image), "--yes").returncode, 1)
        self.assertEqual(device.commands(), [])

    def test_repair_stops_when_writing_fails(self) -> None:
        device = self.device()
        device.update(fail_flash=True)
        image = boot_image(self.root / "boot.img")
        result = self.cli("repair", "--image", str(image), "--yes")
        self.assertEqual(result.returncode, 1)
        self.assertIn("write error", result.stderr)
        # 쓰지 못했으면 슬롯을 바꾸지 않는다
        self.assertEqual(device.commands(), ["flash boot_b"])

    def test_two_devices_with_serial(self) -> None:
        device = self.device(devices=["AAA", "BBB"])
        self.assertEqual(self.cli("switch", "a").returncode, 1)
        self.assertEqual(device.commands(), [])
        self.assertEqual(self.cli("--serial", "BBB", "switch", "a").returncode, 0)
        self.assertEqual(device.commands(), ["--set-active=a", "reboot"])
        self.assertTrue(all(args[:2] == ["-s", "BBB"] for args in device.read()["log"] if args[:1] != ["devices"]))

    def test_usage_errors(self) -> None:
        self.assertEqual(self.cli("switch", "c").returncode, 2)
        self.assertEqual(self.cli("repair").returncode, 2)
        self.assertEqual(self.cli().returncode, 2)


READY = {"state": "ready"}
GO = {"state": "receiving"}


class CliInstall(Base):
    """install: 부트로더에 굽고, 다시 켜진 태블릿의 설치 모드에 이미지를 보낸다"""

    TABLE = "table" * 100

    def setUp(self) -> None:
        super().setUp()
        self.site, self.stock = self.root / "site", self.root / "image"
        self.site.mkdir()
        self.stock.mkdir()
        # 순정 표(STOCK)의 해시는 진짜 파일의 것이라, 시험은 도구와 표를 옮긴 사본으로 돈다
        self.image = self.root / "root.btrfs.zst"
        self.image.write_bytes(os.urandom(40 * MiB + 5))
        boot = boot_image(self.site / "boot.img", size=5 * MiB)
        text = TOOL.read_text()
        for name, known in bf.STOCK.items():
            (self.stock / name).write_bytes(name.encode() * 1000)
            text = text.replace(known[0].sha256, bf.sha256_file(self.stock / name))
        text = text.replace('64 * MiB, "', '15000, "').replace("194480, ", "8000, ")
        self.tool = self.root / "tool" / "buntos-flash"
        (self.tool.parent / "boards").mkdir(parents=True)
        self.tool.write_text(text)
        conf = bf.find_board_file("tb375fc")
        (self.tool.parent / "boards" / conf.name).write_bytes(conf.read_bytes())
        release = {
            "version": "1.0.6",
            "board": "tb375fc",
            "boot": {"file": "boot.img", "sha256": bf.sha256_file(boot)},
            "image": {
                "name": "20261225-abc",
                "size": self.image.stat().st_size,
                "sha256": bf.sha256_file(self.image),
            },
        }
        (self.site / "release.json").write_text(json.dumps(release))

    def tablet(self, *script: dict | None, state: str = "starting", **changes: str) -> FakeDevice:
        good = {"slot-retry-count:a": "6", "hwboardid": "MT8792_8+128_27", "partition-size:userdata": "1b0d7f8000"}
        fake = self.device(**{**good, **changes})
        fake.update(
            installer={
                "state": state,
                "board": "tb375fc",
                "offset": 0,
                "table": self.TABLE,
                "image": str(self.root / "received"),
                "script": list(script),
            }
        )
        return fake

    def install(self, *more: str, stock: bool = True) -> subprocess.CompletedProcess:
        env = dict(os.environ, LANG="ko_KR.UTF-8", LC_ALL="", LC_MESSAGES="", PATH="/usr/bin:/bin")
        args = ["--fastboot", str(self.root / "fastboot"), "install", "--site", str(self.site)]
        args += ["--image", str(self.image), *(["--stock", str(self.stock)] if stock else []), "--yes", *more]
        return subprocess.run(
            [sys.executable, str(self.tool), *args],
            capture_output=True,
            text=True,
            env=env,
            cwd=self.root,
            stdin=subprocess.DEVNULL,
            timeout=60,
            check=False,
        )

    def received(self) -> bool:
        return (self.root / "received").read_bytes() == self.image.read_bytes()

    def test_from_the_bootloader_to_the_end(self) -> None:
        fake = self.tablet(None, READY, None, {"state": "preparing"}, GO)
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(
            fake.commands()[:5], ["flash vendor_boot_b", "flash dtbo_b", "flash boot_b", "--set-active=b", "reboot"]
        )
        self.assertTrue(self.received())
        self.assertEqual((self.root / "buntos-tb375fc-table.bin").read_text(), self.TABLE)
        for text in ("전원 키를 3초", "저장 공간을 나누는 중", "보냈다: 100%", "케이블을 빼도 된다"):
            self.assertIn(text, result.stdout)

    def test_already_in_install_mode_and_a_dropped_piece(self) -> None:
        fake = self.tablet(state="receiving")
        state = fake.read()
        sha = bf.sha256_file(self.image)
        state["installer"].update(
            request={"name": "x", "size": str(self.image.stat().st_size), "sha256": sha}, offset=16 * MiB, drop=True
        )
        (self.root / "received").write_bytes(self.image.read_bytes()[: 16 * MiB])
        fake.write({**state, "installing": True, "devices": ["buntos-install"]})
        result = self.install(stock=False)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue(self.received())
        self.assertEqual(fake.commands().count("flash image@16777216"), 2)
        self.assertNotIn("reboot", fake.commands())

    def test_another_image_starts_over(self) -> None:
        fake = self.tablet(state="receiving")
        state = fake.read()
        state["installer"].update(request={"name": "x", "size": "9", "sha256": "f" * 64}, offset=5)
        fake.write({**state, "installing": True, "devices": ["buntos-install"]})
        self.assertEqual(self.install(stock=False).returncode, 0)
        self.assertTrue(self.received())

    def test_cancelled_on_the_tablet(self) -> None:
        self.tablet(READY, {"state": "ready", "detail": "cancelled"})
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn(bf.msg("install_cancelled"), result.stdout)
        self.assertFalse((self.root / "received").exists())

    def test_a_retry_on_the_tablet_continues(self) -> None:
        self.tablet(
            READY, {"state": "failed", "detail": "no vendor_a"}, {"state": "starting"}, READY, GO
        )
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("no vendor_a", result.stderr)
        self.assertTrue(self.received())

    def test_an_older_table_is_not_overwritten(self) -> None:
        (self.root / "buntos-tb375fc-table.bin").write_text("other tablet")
        self.tablet(READY, GO)
        self.assertEqual(self.install().returncode, 0)
        self.assertEqual((self.root / "buntos-tb375fc-table.bin").read_text(), "other tablet")
        self.assertEqual((self.root / "buntos-tb375fc-table-2.bin").read_text(), self.TABLE)

    def test_stops_before_writing(self) -> None:
        for why, changes in {
            "install_slot": {"slot-retry-count:a": "0"},
            "install_already": {"partition-size:userdata": "70d700000"},
            "install_untried": {"product": "P98300DA1"},
            "locked": {"unlocked": "no"},
        }.items():
            with self.subTest(why):
                fake = self.tablet(**changes)
                result = self.install()
                self.assertEqual(result.returncode, 1)
                self.assertIn(bf.MESSAGES[why][0].split("{")[0] or "안드로이드가 있는 자리가 달라", result.stdout)
                self.assertEqual(fake.commands(), [])
        fake = self.tablet()
        self.assertEqual(self.install(stock=False).returncode, 1)
        for path in (self.image, self.site / "boot.img", self.stock / "dtbo.img"):
            with self.subTest(path.name):
                saved = path.read_bytes()
                path.write_bytes(saved[:-1] + b"?")
                self.assertEqual(self.install().returncode, 1)
                path.write_bytes(saved)
        (self.site / "release.json").write_text("{}")
        self.assertIn("release.json", self.install().stdout)
        self.assertEqual(fake.commands(), [])

    def test_the_wrong_board_is_not_asked(self) -> None:
        fake = self.tablet(READY)
        state = fake.read()
        state["installer"]["board"] = "tb371fc"
        fake.write(state)
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn("tb371fc", result.stderr)
        self.assertNotIn("oem", fake.commands())


class Site(Base):
    """build-site.py"""

    def build(self, name: str = "20261225-abc", command: int = 1, boot: dict | None = None):
        boot_image(self.root / "boot.img", **(boot or {}))
        path = name.encode()
        stream = b"btrfs-stream\0" + struct.pack("<IIHIHH", 1, 4 + len(path), command, 0, 15, len(path)) + path
        packed = subprocess.run(["zstd", "-qc"], input=stream + os.urandom(MiB), capture_output=True, check=True)
        (self.root / "root.zst").write_bytes(packed.stdout)
        args = ["--version", "1.0.6", "--boot", str(self.root / "boot.img"), "--image", str(self.root / "root.zst")]
        args += ["--image-url", "https://example.org/root.zst", "--out", str(self.root / "site")]
        return subprocess.run(
            [sys.executable, str(HERE / "build-site.py"), *args], capture_output=True, text=True, check=False
        )

    def test_a_site(self) -> None:
        result = self.build()
        self.assertEqual(result.returncode, 0, result.stderr)
        site = self.root / "site"
        data = json.loads((site / "release.json").read_text())
        self.assertEqual(data["image"]["name"], "20261225-abc")
        self.assertEqual(data["partitions"], BOARD.partitions)
        self.assertEqual((data["slot"], data["android_slot"], data["root_gib"]), ("b", "a", 80))
        self.assertEqual({p: m["tried"] for p, m in data["products"].items()}, {"P98300DA2": True, "P98300DA1": False})
        self.assertEqual(set(data["stock"]), {"vendor_boot_b", "dtbo_b"})
        self.assertEqual(bf.sha256_file(site / data["boot"]["file"]), data["boot"]["sha256"])
        release = bf.read_release(site)
        self.assertEqual((release.board, release.image_size), ("tb375fc", (self.root / "root.zst").stat().st_size))
        for name in ("index.html", "page.js", "fonts/BuntInstallSans-Bold.woff2", "LICENSES/OFL-1.1.txt"):
            self.assertTrue((site / name).is_file(), name)
        # 이미 있는 폴더는 건드리지 않는다
        self.assertEqual(self.build().returncode, 1)

    def test_images_the_tablet_would_refuse(self) -> None:
        for changes in ({"name": "a/b"}, {"name": "x" * 41}, {"command": 2}, {"boot": {"version": 2}}):
            with self.subTest(changes):
                self.assertEqual(self.build(**changes).returncode, 1)
                self.assertFalse((self.root / "site").exists())


class redirect:
    """cmd_*의 출력을 삼킨다"""

    def __enter__(self):
        self.saved = sys.stdout, sys.stderr
        sys.stdout = sys.stderr = io.StringIO()

    def __exit__(self, *exc):
        sys.stdout, sys.stderr = self.saved


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""시험용 가짜 fastboot. TB375FC의 LK fastboot가 답하는 꼴을 흉내 낸다(test_buntos_flash.py).

상태는 FAKE_FASTBOOT_STATE가 가리키는 JSON 파일에 있고, 부를 때마다 받은 인자를 그 파일의 log에 더한다.
  devices            기기 목록(일련번호 \\t fastboot)
  getvar <이름>       vars에 있으면 "<이름>: <값>"을 표준 에러에, 없으면 FAILED와 종료 코드 1
  flash <파티션> <파일> fail_flash가 참이면 실패, 아니면 Sending·Writing ... OKAY
  --set-active=<s>   다음 부팅의 슬롯을 적어 둔다. LK처럼 같은 세션의 current-slot은 바뀌지 않는다
  reboot             적어 둔 슬롯을 current-slot으로 하고 그 슬롯의 재시도를 6으로 한다(실측, 2026-11-03)

상태에 installer가 있으면, 다시 켠 뒤에는 태블릿의 설치 모드(recovery/src/fastboot.rs, link.rs)로 답한다. installer.script는
getvar state를 물을 때마다 하나씩 넘어가는 태블릿의 일이고, 값이 없으면 지금 상태에 머문다.
"""

import hashlib
import json
import os
import sys


def installer(t: dict, args: list[str]) -> int:
    """설치 모드의 답. t는 state["installer"]"""

    def fail(why: str) -> int:
        print(f"FAILED (remote: '{why}')", file=sys.stderr)
        return 1

    command = args[0]
    if command == "getvar":
        if args[1] == "state" and t["script"]:
            step = t["script"].pop(0)
            if step:
                t.update(step)
        request = t.get("request")
        values = {
            "product": "buntos-install",
            "state": t["state"],
            "board": "" if t["state"] == "starting" else t["board"],
            "detail": t.get("detail", ""),
            "image-offset": str(t["offset"]),
            "image-sha256": request and request["sha256"],
        }
        if values.get(args[1]) is None:
            return fail("unknown variable")
        print(f"{args[1]}: {values[args[1]]}", file=sys.stderr)
    elif args == ["oem", "tables"]:
        t["staged"] = True
    elif command == "get_staged":
        if not t.pop("staged", None):
            return fail("nothing to upload")
        with open(args[1], "wb") as file:
            file.write(t["table"].encode())
    elif args[:2] == ["oem", "begin"]:
        if t["state"] == "ready":
            if args[5] != hashlib.sha256(t["table"].encode()).hexdigest():
                return fail("save the partition tables first")
            t["state"] = "confirm"
        elif t["state"] == "receiving":
            t["offset"] = 0
        else:
            return fail(f"not now: {t['state']}")
        t["request"] = dict(zip(("name", "size", "sha256"), args[2:5]))
    elif args == ["oem", "cancel"]:
        if t["state"] != "confirm":
            return fail("nothing to cancel")
        t.update(state="ready", detail="cancelled")
    elif command == "flash" and args[1].startswith("image@"):
        if t["state"] != "receiving" or int(args[1][6:]) != t["offset"]:
            return fail(f"expected offset {t['offset']}")
        if t.pop("drop", None):
            return fail("Status read failed (No such device)")
        with open(args[2], "rb") as file, open(t["image"], "r+b" if t["offset"] else "wb") as image:
            image.seek(t["offset"])
            t["offset"] += image.write(file.read())
        if t["offset"] == int(t["request"]["size"]):
            t["state"] = "installing"
        print(f"Writing '{args[1]}'    OKAY [  0.500s]", file=sys.stderr)
    else:
        return fail("unknown command")
    return 0


def main() -> int:
    path = os.environ["FAKE_FASTBOOT_STATE"]
    with open(path, encoding="utf-8") as file:
        state = json.load(file)
    args = sys.argv[1:]
    state.setdefault("log", []).append(args)
    rc = 0
    if args[:1] == ["-s"]:
        serial, args = args[1], args[2:]
        if serial not in state["devices"]:
            # 진짜 fastboot는 그 기기를 끝없이 기다린다
            print(f"< waiting for {serial} >", file=sys.stderr)
            rc = 1
            args = []
    command = args[:1]
    there = state.get("installer") if state.get("installing") else None
    if rc == 0 and there and command != ["devices"]:
        rc = installer(there, args)
    elif command == ["devices"]:
        for serial in state["devices"]:
            print(f"{serial}\tfastboot")
    elif command == ["getvar"]:
        name = args[1]
        if name in state["vars"]:
            print(f"{name}: {state['vars'][name]}", file=sys.stderr)
            print("Finished. Total time: 0.001s", file=sys.stderr)
        else:
            print(f"getvar:{name} FAILED (remote: 'GetVar Variable Not found')", file=sys.stderr)
            print("fastboot: error: Command failed", file=sys.stderr)
            rc = 1
    elif command == ["flash"]:
        part, image = args[1], args[2]
        size = os.path.getsize(image)
        print(f"Sending '{part}' ({size // 1024} KB)    OKAY [  1.000s]", file=sys.stderr)
        if state.get("fail_flash"):
            print(f"Writing '{part}'    FAILED (remote: 'write error')", file=sys.stderr)
            rc = 1
        else:
            print(f"Writing '{part}'    OKAY [  0.500s]", file=sys.stderr)
            state.setdefault("written", {})[part] = size
    elif command and command[0].startswith("--set-active="):
        slot = command[0].split("=", 1)[1]
        state["next_slot"] = slot
        print(f"Setting current slot to '{slot}'    OKAY [  0.010s]", file=sys.stderr)
    elif command == ["reboot"]:
        slot = state.pop("next_slot", None)
        if slot:
            state["vars"]["current-slot"] = slot
            state["vars"][f"slot-retry-count:{slot}"] = "6"
            state["vars"][f"slot-unbootable:{slot}"] = "no"
        state["rebooted"] = state.get("rebooted", 0) + 1
        if state.get("installer") and slot == "b":
            state.update(installing=True, devices=["buntos-install"])
        print("Rebooting    OKAY [  0.001s]", file=sys.stderr)
    elif rc == 0:
        print(f"fastboot: usage: unknown command {' '.join(args)}", file=sys.stderr)
        rc = 1
    with open(path, "w", encoding="utf-8") as file:
        json.dump(state, file)
    return rc


if __name__ == "__main__":
    sys.exit(main())

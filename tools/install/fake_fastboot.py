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
"""

import json
import os
import sys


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
    if command == ["devices"]:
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
        print("Rebooting    OKAY [  0.001s]", file=sys.stderr)
    elif rc == 0:
        print(f"fastboot: usage: unknown command {' '.join(args)}", file=sys.stderr)
        rc = 1
    with open(path, "w", encoding="utf-8") as file:
        json.dump(state, file)
    return rc


if __name__ == "__main__":
    sys.exit(main())

// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// 화면을 멈추지 않고 해시를 셈하고, 시간을 잰다. 다른 탭에 가려진 페이지의 타이머는 브라우저가 1분에 한 번까지 늦추는데,
// 태블릿은 몇 초만 조용해도 컴퓨터가 떠난 것으로 본다. 워커의 타이머는 늦추지 않는다.

import { sha256 } from './sha256.js';

addEventListener('message', async ({ data: { id, blob, ms } }) => {
  if (ms !== undefined) {
    setTimeout(() => postMessage({ id, value: null }), ms);
    return;
  }
  try {
    postMessage({ id, value: await sha256(blob, read => postMessage({ id, read })) });
  } catch (e) {
    postMessage({ id, error: e.message });
  }
});

// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// 설치의 차례를 가짜 태블릿과 처음부터 끝까지 돌린다. 꾸러미를 깔지 않는다.
//   node --test tools/install/web-test/*.test.mjs

import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { afterEach, test } from 'node:test';

import { CONFIRM, CONNECT, DONE, FILES, FLASH, Flow, SEND } from '../web/flow.js';
import { Sha256, sha256 } from '../web/sha256.js';
import * as T from '../web/text.js';
import { BOOT, DTBO, IMAGE, MiB, RELEASE, VENDOR, digest, known } from './fixture.mjs';
import { Bootloader, Installer } from './tablet.mjs';

const file = (name, data) => new File([data], name);
const STOCK = [file('vendor_boot.img', VENDOR), file('dtbo.img', DTBO), file('boot.img', DTBO)];

// 시험이 끝나면 태블릿에 상태를 묻던 고리를 세운다
let pages = [];
afterEach(() => {
  for (const page of pages) page.over = true;
  pages = [];
});

/** Flow 하나와 지금까지의 화면 */
function open(options = {}) {
  const page = { views: [], saved: [] };
  pages.push(page);
  page.flow = new Flow({
    release: RELEASE,
    boot: async () => new Blob([BOOT]),
    save: data => page.saved.push(Buffer.from(data)),
    sleep: () => new Promise(resolve => setTimeout(() => page.over || resolve(), 1)),
    show: view => {
      page.views.push(view);
      page.view = view;
    },
    ...options,
  });
  return page;
}

/** 화면이 그렇게 될 때까지 */
async function until(page, step, kind, more = () => true) {
  const end = Date.now() + 3000;
  while (!(page.view.step === step && page.view.kind === kind && !page.view.busy && more(page.view))) {
    if (Date.now() > end) assert.fail(`waited for ${step} ${kind}, have ${JSON.stringify(page.view)}`);
    await new Promise(resolve => setTimeout(resolve, 1));
  }
  return page.view;
}

async function toFiles(page, lk) {
  await page.flow.connect(lk.plug());
  assert.equal(page.view.kind, 'files');
}

async function choose(page) {
  await page.flow.chooseImage(file('root.btrfs.zst', IMAGE));
  await page.flow.chooseStock(STOCK);
  assert.ok(page.view.ready);
}

/** 설치 모드가 확인을 기다리는 데까지 */
async function toConfirm(page, inst) {
  const lk = new Bootloader();
  await toFiles(page, lk);
  await choose(page);
  await page.flow.start();
  await until(page, CONFIRM, 'reconnect');
  inst.become('ready');
  page.flow.connect(inst.plug());
  await until(page, CONFIRM, 'confirm');
  return lk;
}

const finish = async (page, inst) => {
  await until(page, DONE, 'done');
  assert.ok(inst.received.equals(IMAGE));
  inst.unplug();
  page.flow.unplugged(inst.port);
  await new Promise(resolve => setTimeout(resolve, 20));
  assert.equal(page.view.kind, 'done', '다 보낸 뒤에 선을 빼도 화면은 그대로다');
};

test('sha256은 나눠 넣어도 같다', async () => {
  for (const cuts of [[0], [1, 55, 56, 63, 64, 65, 1000], [64, 64, 128]]) {
    const h = new Sha256();
    let at = 0;
    for (const n of cuts) h.update(VENDOR.subarray(at, (at += n)));
    h.update(VENDOR.subarray(at));
    assert.equal(h.hex(), digest(VENDOR));
  }
  assert.equal(await sha256(new Blob([])), digest(''));
});

test('처음부터 끝까지', async () => {
  const page = open();
  const inst = new Installer();
  const lk = await toConfirm(page, inst);
  assert.deepEqual(lk.log.filter(c => !c.startsWith('download')),
    ['flash:vendor_boot_b', 'flash:dtbo_b', 'flash:boot_b', 'set_active:b', 'reboot']);
  assert.ok(lk.flashed.boot_b.equals(BOOT) && lk.flashed.vendor_boot_b.equals(VENDOR) && lk.flashed.dtbo_b.equals(DTBO));
  assert.equal(page.saved.length, 1);
  assert.ok(page.saved[0].equals(inst.tables));
  assert.deepEqual(inst.request, { name: '20261225-e2a9764', size: IMAGE.length, hash: digest(IMAGE) });
  inst.become('preparing');
  await until(page, SEND, 'bar', v => v.preparing);
  assert.equal(inst.received.length, 0);
  inst.become('receiving');
  await finish(page, inst);
  const parts = page.views.filter(v => v.step === SEND && v.bytes !== undefined).map(v => v.part);
  assert.deepEqual(parts, [...parts].sort((a, b) => a - b), '막대가 뒤로 가지 않는다');
  assert.equal(page.view.tablet, '128GB');
});

test('설치할 수 없는 태블릿에는 아무것도 하지 않는다', async () => {
  for (const [why, vars] of Object.entries({
    fastbootd: { 'is-userspace': 'yes' },
    unknown: { product: 'other' },
    untried: { product: 'P98300DA1' },
    locked: { unlocked: 'no' },
    already: { 'partition-size:userdata': '70d700000' },
    slot: { 'slot-retry-count:a': '0' },
    layout: { 'partition-size:dtbo_b': '1000000' },
  })) {
    const page = open();
    const lk = new Bootloader(vars);
    await page.flow.connect(lk.plug());
    assert.equal(page.view.kind, 'blocked', why);
    assert.equal(page.view.why, why);
    const [title, say] = T.BLOCKED[why];
    assert.ok(title && say(page.view) && !/undefined|null|NaN/.test(say(page.view)), say(page.view));
    await page.flow.start();
    assert.deepEqual(lk.log, []);
    // 고친 뒤 다시 연결하면 이어진다
    await page.flow.connect(new Bootloader().plug());
    assert.equal(page.view.kind, 'files');
  }
});

test('안드로이드가 a에 온전히 있으면 재시도 수와 상관없다', async () => {
  const page = open();
  await page.flow.connect(new Bootloader({ 'slot-successful:a': 'yes', 'slot-retry-count:a': '0' }).plug());
  assert.equal(page.view.kind, 'files');
});

test('모르는 저장 공간이면 이미 나눴는지 따지지 않는다', async () => {
  const page = open();
  await page.flow.connect(new Bootloader({ hwboardid: undefined }).plug());
  assert.equal(page.view.kind, 'files');
  assert.equal(page.view.tablet, 'unlocked');
});

test('나눠 둔 태블릿은 굽지 않고 buntOS로 다시 켠다', async () => {
  const page = open();
  const lk = new Bootloader({ 'partition-size:userdata': '70d700000' });
  await page.flow.connect(lk.plug());
  await page.flow.resume();
  assert.deepEqual(lk.log, ['set_active:b', 'reboot']);
  assert.equal(page.view.kind, 'reconnect');
});

test('파일이 틀리면 까닭을 말하고 시작하지 않는다', async () => {
  const page = open();
  const lk = new Bootloader();
  await toFiles(page, lk);
  await page.flow.chooseImage(file('x', IMAGE.subarray(1)));
  assert.deepEqual([page.view.image.state, page.view.image.why], ['bad', 'size']);
  const flipped = Buffer.from(IMAGE);
  flipped[IMAGE.length - 1] ^= 1;
  await page.flow.chooseImage(file('x', flipped));
  assert.equal(page.view.image.why, 'hash');
  await page.flow.chooseStock([STOCK[0]]);
  assert.deepEqual([page.view.stock.why, page.view.stock.name], ['missing', 'dtbo.img']);
  await page.flow.chooseStock([file('vendor_boot.img', BOOT), STOCK[1]]);
  assert.deepEqual([page.view.stock.why, page.view.stock.name], ['other', 'vendor_boot.img']);
  assert.ok(!page.view.ready);
  await page.flow.start();
  assert.deepEqual(lk.log, []);
  await choose(page);
});

test('판이 섞인 순정 파일은 받지 않는다', async () => {
  const other = randomBytes(5000);
  const stock = structuredClone(RELEASE.stock);
  stock.dtbo_b.images.push(known(other, '17'));
  const page = open({ release: { ...RELEASE, stock } });
  await toFiles(page, new Bootloader());
  await page.flow.chooseStock([STOCK[0], file('dtbo.img', other)]);
  assert.equal(page.view.stock.why, 'mixed');
});

test('파일을 새로 고르면 앞의 확인은 버린다', async () => {
  const page = open();
  await toFiles(page, new Bootloader());
  const first = page.flow.chooseImage(file('x', IMAGE));
  await page.flow.chooseImage(file('y', IMAGE.subarray(1)));
  await first;
  assert.equal(page.view.image.state, 'bad');
});

test('굽다가 선이 빠지면 남은 것부터 굽는다', async () => {
  const page = open();
  const lk = new Bootloader();
  await toFiles(page, lk);
  await choose(page);
  // vendor_boot과 dtbo를 굽고 boot 가운데서 끊긴다
  lk.cutAfter = VENDOR.length + DTBO.length + MiB;
  await page.flow.start();
  assert.deepEqual([page.view.step, page.view.kind], [FLASH, 'replug']);
  assert.ok(page.flow.waiting);
  assert.deepEqual(Object.keys(lk.flashed), ['vendor_boot_b', 'dtbo_b']);
  assert.equal(lk.active, undefined);
  lk.log = [];
  await page.flow.connect(lk.plug());
  assert.equal(page.view.kind, 'reconnect');
  assert.deepEqual(lk.log.filter(c => c.startsWith('flash')), ['flash:boot_b']);
  assert.equal(lk.active, 'b');
});

test('부트로더가 쓰기를 거절하면 까닭을 보이고 다시 연결하면 이어진다', async () => {
  const page = open();
  const lk = new Bootloader();
  await toFiles(page, lk);
  await choose(page);
  lk.refuse = 'write protected';
  await page.flow.start();
  assert.deepEqual([page.view.step, page.view.error, page.view.detail], [FLASH, 'refused', 'write protected']);
  assert.equal(lk.active, undefined);
  lk.refuse = null;
  await page.flow.connect(lk.plug());
  assert.equal(page.view.kind, 'reconnect');
});

test('부트 이미지를 받지 못하면 굽지 않는다', async t => {
  t.mock.method(console, 'error', () => {});
  const page = open({ boot: async () => { throw new Error('boot.img: 404'); } });
  const lk = new Bootloader();
  await toFiles(page, lk);
  await choose(page);
  await page.flow.start();
  assert.deepEqual([page.view.step, page.view.error], [CONNECT, 'other']);
  assert.deepEqual(lk.log, []);
});

test('장치를 열지 못하면 그렇게 말한다', async () => {
  const page = open();
  const lk = new Bootloader();
  lk.busy = true;
  await page.flow.connect(lk.plug());
  assert.deepEqual([page.view.kind, page.view.error], ['connect', 'busy']);
  lk.busy = false;
  await toFiles(page, lk);
});

test('파일을 고르다 선이 빠지면 처음으로 가고, 고른 파일은 남는다', async () => {
  const page = open();
  const lk = new Bootloader();
  await toFiles(page, lk);
  await choose(page);
  lk.unplug();
  page.flow.unplugged(lk.port);
  assert.equal(page.view.kind, 'connect');
  assert.ok(page.flow.waiting);
  await page.flow.connect(lk.plug());
  assert.ok(page.view.ready);
});

test('컴퓨터에서 취소하고 다시 시작한다', async () => {
  const page = open();
  const inst = new Installer();
  await toConfirm(page, inst);
  page.flow.cancel();
  assert.equal((await until(page, CONFIRM, 'again')).why, 'cancelled');
  await page.flow.start();
  await until(page, CONFIRM, 'confirm');
  inst.become('receiving');
  await finish(page, inst);
});

test('태블릿이 확인을 거두면 알리고, 누르기 전에는 다시 청하지 않는다', async () => {
  const page = open();
  const inst = new Installer();
  await toConfirm(page, inst);
  inst.become('ready', 'computer left');
  assert.equal((await until(page, CONFIRM, 'again')).why, 'computer left');
  await new Promise(resolve => setTimeout(resolve, 30));
  assert.equal(inst.state, 'ready');
});

test('확인을 기다리다 선이 빠지면, 다시 연결했을 때 바뀐 것이 없다고 알린다', async () => {
  const page = open();
  const inst = new Installer();
  await toConfirm(page, inst);
  inst.unplug();
  await until(page, CONFIRM, 'reconnect');
  inst.become('ready', 'computer left');
  page.flow.connect(inst.plug());
  assert.equal((await until(page, CONFIRM, 'again')).why, 'computer left');
});

test('다른 태블릿을 이어 설치할 때 앞 태블릿의 상태가 남지 않는다', async () => {
  const page = open();
  const first = new Installer();
  await toConfirm(page, first);
  first.become('receiving');
  await finish(page, first);
  const lk = new Bootloader();
  await page.flow.connect(lk.plug());
  const view = await until(page, FILES, 'files');
  assert.ok(view.stock && view.ready && !view.resume);
  await page.flow.start();
  const second = new Installer();
  second.become('ready');
  await until(page, CONFIRM, 'reconnect');
  page.flow.connect(second.plug());
  await until(page, CONFIRM, 'confirm');
  second.become('receiving');
  await finish(page, second);
});

test('취소를 누른 때 태블릿이 이미 넘어갔으면 그대로 간다', async () => {
  const page = open();
  const inst = new Installer();
  await toConfirm(page, inst);
  inst.onvar = name => {
    if (name === 'detail' && inst.state === 'confirm') inst.become('receiving');
  };
  page.flow.cancel();
  await finish(page, inst);
});

test('보내다 끊기면 받은 곳부터 잇는다', async () => {
  const page = open();
  const inst = new Installer();
  await toConfirm(page, inst);
  inst.cutAfter = 20 * MiB;
  inst.become('receiving');
  await until(page, SEND, 'replug');
  assert.equal(inst.received.length, 16 * MiB);
  assert.ok(page.flow.waiting);
  page.flow.connect(inst.plug());
  await finish(page, inst);
});

test('조각을 다 받고 답하기 전에 끊겨도 맞는 자리에서 잇는다', async () => {
  const page = open();
  const inst = new Installer();
  await toConfirm(page, inst);
  inst.cutOn = 'flash:image@16777216';
  inst.become('receiving');
  await until(page, SEND, 'replug');
  page.flow.connect(inst.plug());
  await finish(page, inst);
});

test('페이지를 다시 열면 이미지만 골라 잇는다', async () => {
  const before = open();
  const inst = new Installer();
  await toConfirm(before, inst);
  inst.cutAfter = 20 * MiB;
  inst.become('receiving');
  await until(before, SEND, 'replug');

  const page = open();
  page.flow.connect(inst.plug());
  const view = await until(page, FILES, 'files');
  assert.ok(view.resume);
  assert.equal(view.stock, null);
  await page.flow.chooseImage(file('x', IMAGE));
  await finish(page, inst);
});

test('보내는 중에 선은 그대로 두고 페이지만 다시 열어도 이어진다', async () => {
  const before = open();
  const inst = new Installer();
  await toConfirm(before, inst);
  inst.stuckAfter = 20 * MiB;
  inst.become('receiving');
  await until(before, SEND, 'bar', () => inst.stuck);
  before.over = true;

  const page = open();
  page.flow.connect(inst.plug(true));
  assert.ok((await until(page, FILES, 'files')).resume);
  await page.flow.chooseImage(file('x', IMAGE));
  await finish(page, inst);
});

test('설치 모드에 바로 연결하면 이미지를 고르고 시작을 누른다', async () => {
  const page = open();
  const inst = new Installer();
  page.flow.connect(inst.plug());
  await until(page, CONFIRM, 'wait');
  inst.become('ready');
  const view = await until(page, FILES, 'files');
  assert.ok(!view.resume && !view.ready);
  await page.flow.chooseImage(file('x', IMAGE));
  await until(page, FILES, 'files', v => v.ready);
  await new Promise(resolve => setTimeout(resolve, 30));
  assert.equal(inst.state, 'ready', '누르기 전에는 청하지 않는다');
  await page.flow.start();
  await until(page, CONFIRM, 'confirm');
  inst.become('receiving');
  await finish(page, inst);
});

test('다른 이미지를 받다 만 태블릿은 처음부터 받는다', async () => {
  const page = open();
  const inst = new Installer();
  inst.become('receiving');
  inst.request = { name: 'old', size: 9 * MiB, hash: 'f'.repeat(64) };
  inst.received = Buffer.alloc(5 * MiB);
  page.flow.connect(inst.plug());
  await until(page, FILES, 'files');
  await page.flow.chooseImage(file('x', IMAGE));
  await finish(page, inst);
});

test('태블릿이 실패를 알리면 까닭을 보이고, 태블릿에서 다시 하면 이어진다', async () => {
  const page = open();
  const inst = new Installer();
  await toConfirm(page, inst);
  inst.broken = 'write image: No space left on device';
  inst.become('receiving');
  assert.equal((await until(page, SEND, 'failed')).detail, 'write image: No space left on device');
  inst.broken = null;
  inst.become('receiving');
  await finish(page, inst);
});

test('나누기 전에 실패한 것을 태블릿에서 다시 하면 다시 청한다', async () => {
  const page = open();
  const inst = new Installer();
  await toConfirm(page, inst);
  inst.become('failed', 'no vendor_a');
  await until(page, SEND, 'failed');
  inst.become('starting');
  await until(page, CONFIRM, 'wait');
  inst.become('ready');
  await until(page, CONFIRM, 'confirm');
  inst.become('receiving');
  await finish(page, inst);
});

test('다른 보드의 설치 모드에는 청하지 않는다', async () => {
  const page = open();
  const inst = new Installer();
  inst.board = 'tb371fc';
  inst.become('ready');
  await page.flow.connect(inst.plug());
  assert.deepEqual([page.view.kind, page.view.why], ['blocked', 'board']);
  assert.deepEqual(inst.log, []);
});

test('앞 연결이 남긴 답은 건너뛴다', async () => {
  const page = open();
  const inst = new Installer();
  inst.become('ready');
  const port = inst.plug();
  const { open: really } = port;
  port.open = async function () {
    await really.call(this);
    this.open = really;
    this.say('OKAYready');
  };
  page.flow.connect(port);
  await until(page, FILES, 'files');
});

test('화면에 나올 수 있는 글이 다 있다', () => {
  for (const [title, say] of [...Object.values(T.BLOCKED), ...Object.values(T.ERRORS)]) assert.ok(title && say);
  assert.equal(T.timeLeft(null), '');
  assert.equal(T.timeLeft(59), '1분 안에 끝남');
  assert.equal(T.timeLeft(61), '약 2분 남음');
  assert.equal(T.bytes(1_070_000_000), '1.07 GB');
  assert.equal(T.bytes(640_400_000), '640 MB');
});

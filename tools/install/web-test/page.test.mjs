// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// 설치 페이지를 진짜 브라우저(Chromium)에서 연다. navigator.usb만 가짜 태블릿에 이은 것으로 바꾼다. Playwright가 없으면
// 건너뛴다.
//   SHOTS=<디렉터리> node --test tools/install/web-test/page.test.mjs    화면 그림을 남긴다

import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { extname, join } from 'node:path';
import { after, afterEach, before, test } from 'node:test';

import { BOOT, DTBO, IMAGE, MiB, RELEASE, VENDOR } from './fixture.mjs';
import { connectUsb } from './relay.mjs';
import { Bootloader, Installer } from './tablet.mjs';

let chromium;
try {
  ({ chromium } = createRequire(import.meta.url)('playwright'));
} catch {
  // 아래 시험이 건너뛴다
}
const skip = chromium ? false : 'playwright가 없다';
const WEB = join(import.meta.dirname, '../web');
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2', '.json': 'application/json' };

let server, url, browser, files;
const missing = [];

before(async () => {
  if (skip) return;
  server = createServer((q, r) => {
    const path = new URL(q.url, 'http://x').pathname;
    const name = path === '/' ? 'index.html' : path.slice(1);
    try {
      const data = name === 'release.json' ? JSON.stringify(RELEASE) : name === 'boot.img' ? BOOT : readFileSync(join(WEB, name));
      r.writeHead(200, { 'content-type': TYPES[extname(name)] ?? 'application/octet-stream' }).end(data);
    } catch {
      missing.push(name);
      r.writeHead(404).end();
    }
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  url = `http://127.0.0.1:${server.address().port}/`;
  browser = await chromium.launch();
  files = mkdtempSync(join(tmpdir(), 'buntos-page-'));
  writeFileSync(join(files, 'root.zst'), IMAGE);
});

after(async () => {
  await browser?.close();
  server?.close();
});

let contexts = [];
afterEach(async () => {
  for (const c of contexts) await c.close();
  contexts = [];
});

async function open({ usb = true, width = 1040 } = {}) {
  const context = await browser.newContext({ viewport: { width, height: 760 }, deviceScaleFactor: 2, locale: 'ko-KR' });
  contexts.push(context);
  const page = await context.newPage();
  page.problems = [];
  page.on('pageerror', e => page.problems.push(String(e)));
  page.on('console', m => m.type() === 'error' && page.problems.push(m.text()));
  await connectUsb(page, usb);
  page.shot = async name => {
    if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, `${name}-${width}.png`), fullPage: true });
  };
  await page.goto(url);
  return page;
}

const press = (page, name) => page.getByRole('button', { name, exact: true }).click();
const sees = (page, text) =>
  page.getByText(text).first().waitFor({ timeout: 8000 }).catch(async () => {
    assert.fail(`"${text}" 대신: ${await page.locator('#page').innerText()} ${page.problems.join(' ')}`);
  });

/** 태블릿이 자료를 더 가져가지 않을 때까지 */
async function stuck(face) {
  while (!face.stuck) await new Promise(resolve => setTimeout(resolve, 10));
}

async function chooseImage(page) {
  const chooser = page.waitForEvent('filechooser');
  await press(page, '파일 선택');
  await (await chooser).setFiles(join(files, 'root.zst'));
}

/** 폴더 고르기 창은 자동으로 누르지 못한다. 같은 꼴의 핸들을 주는 출처 전용 파일 시스템으로 대신한다 */
async function chooseStock(page, names = ['vendor_boot.img', 'dtbo.img']) {
  await page.evaluate(async ([names, ...data]) => {
    const top = await navigator.storage.getDirectory();
    await top.removeEntry('pack', { recursive: true }).catch(() => {});
    const pack = await top.getDirectoryHandle('pack', { create: true });
    const image = await pack.getDirectoryHandle('image', { create: true });
    for (const [i, name] of names.entries()) {
      const w = await (await image.getFileHandle(name, { create: true })).createWritable();
      await w.write(Uint8Array.from(atob(data[i]), c => c.charCodeAt(0)));
      await w.close();
    }
    window.showDirectoryPicker = async () => pack;
  }, [names, VENDOR.toString('base64'), DTBO.toString('base64')]);
  await press(page, '폴더 선택');
}

for (const width of [1040, 390]) {
  test(`처음부터 끝까지, 폭 ${width}`, { skip }, async () => {
    const page = await open({ width });
    const lk = new Bootloader();
    const inst = new Installer();
    await sees(page, '안드로이드의 앱, 파일, 계정이 지워집니다.');
    assert.equal(await page.locator('#device').textContent(), '1.0.6 · Xiaoxin Pad Pro 12.7 (TB375FC)');
    await page.shot('1-connect');
    // 고르는 창을 그냥 닫으면 그대로다
    await press(page, '태블릿 연결');
    await page.plug(lk);
    await press(page, '태블릿 연결');
    await sees(page, '언락됨 · 128GB');
    assert.ok(await page.getByRole('button', { name: '설치 시작' }).isDisabled());
    await chooseStock(page);
    await sees(page, '확인함');
    await page.shot('3-files');
    await chooseImage(page);
    await page.getByRole('button', { name: '설치 시작' }).and(page.locator(':enabled')).waitFor();
    assert.equal(await page.getByText('확인함', { exact: true }).count(), 2);

    lk.stuckAfter = VENDOR.length + DTBO.length + 1.2 * MiB;
    await press(page, '설치 시작');
    const bar = page.getByRole('progressbar');
    await stuck(lk);
    await page.waitForFunction(() => document.querySelector('[role=progressbar]').ariaValueNow > 50);
    assert.equal(await bar.locator('div').evaluate(e => e.style.width), await bar.locator('div').evaluate(e => `${e.dataset.part}%`));
    await page.shot('4-flash');
    // 선이 빠졌다가 다시 꽂히면 누르지 않아도 이어진다
    lk.unplug();
    await sees(page, '연결이 끊겼습니다.');
    await page.shot('4-replug');
    await page.plug(lk, true);
    await sees(page, '화면이 나오면 한 번 더 연결하십시오.');
    assert.ok(lk.flashed.boot_b.equals(BOOT));
    await page.shot('5-reconnect');

    inst.become('ready');
    await page.plug(inst);
    const saved = page.waitForEvent('download');
    await press(page, '태블릿 연결');
    await sees(page, '태블릿 화면에서 지울 내용을 확인하고');
    const table = await saved;
    assert.equal(table.suggestedFilename(), 'buntos-tb375fc-table.bin');
    assert.ok(readFileSync(await table.path()).equals(inst.tables));
    await page.shot('6-confirm');

    await press(page, '취소');
    await sees(page, '설치를 취소했습니다.');
    await page.shot('6-again');
    let again = 0;
    page.on('download', () => again++);
    await press(page, '설치 시작');
    await sees(page, '태블릿 화면에서 지울 내용을 확인하고');
    inst.become('preparing');
    await sees(page, '저장 공간을 나누는 중');
    inst.stuckAfter = 24 * MiB;
    inst.become('receiving');
    await stuck(inst);
    await page.shot('7-send');
    inst.unplug();
    await sees(page, '연결이 끊겼습니다.');
    await page.plug(inst, true);
    await sees(page, '케이블을 빼도 됩니다');
    assert.ok(inst.received.equals(IMAGE));
    assert.equal(again, 0, '같은 표를 또 내려받지 않는다');
    await page.shot('8-done');
    const third = page.waitForEvent('download');
    await press(page, '다시 내려받기');
    assert.ok(readFileSync(await (await third).path()).equals(inst.tables));
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, '옆으로 넘치지 않는다');
    assert.deepEqual(page.problems, []);
    assert.deepEqual(missing, []);
  });
}

test('설치할 수 없는 태블릿', { skip }, async () => {
  const page = await open();
  for (const [name, vars, text, buttons] of [
    ['locked', { unlocked: 'no' }, '이 태블릿은 잠겨 있습니다', ['다시 연결']],
    ['already', { 'partition-size:userdata': '70d700000' }, 'buntOS 자리가 이미 있습니다', ['buntOS로 다시 켜기', '다시 연결']],
    ['slot', { 'slot-retry-count:a': '0' }, '안드로이드가 옮겨져 있지 않습니다', ['다시 연결']],
    ['untried', { product: 'P98300DA1' }, '이 모델(TB373FU)은 하드웨어가 같지만', ['다시 연결']],
  ]) {
    await page.plug(new Bootloader(vars));
    await page.getByRole('button', { name: /연결$/ }).click();
    await sees(page, text);
    assert.deepEqual(await page.getByRole('button').allTextContents(), buttons);
    await page.shot(`2-${name}`);
  }
  assert.deepEqual(page.problems, []);
});

test('틀린 파일', { skip }, async () => {
  const page = await open();
  await page.plug(new Bootloader());
  await press(page, '태블릿 연결');
  await chooseStock(page, ['vendor_boot.img']);
  await sees(page, '이 폴더에 dtbo.img가 없습니다.');
  const chooser = page.waitForEvent('filechooser');
  await press(page, '파일 선택');
  await (await chooser).setFiles({ name: 'a.zst', mimeType: 'application/zstd', buffer: Buffer.from('x') });
  await sees(page, 'buntOS 1.0.6 이미지가 아니거나 다 받지 못한 파일입니다.');
  await page.shot('3-wrong');
  // 폴더 고르기 창이 없는 브라우저
  await page.evaluate(() => delete window.showDirectoryPicker && (window.showDirectoryPicker = undefined));
  const folder = page.waitForEvent('filechooser');
  await press(page, '폴더 선택');
  await (await folder).setFiles(files);
  await sees(page, '이 폴더에 vendor_boot.img가 없습니다.');
});

test('열지 못한 태블릿과 거절', { skip }, async () => {
  const page = await open();
  const lk = new Bootloader();
  lk.busy = true;
  await page.plug(lk);
  await press(page, '태블릿 연결');
  await sees(page, '태블릿을 열지 못했습니다');
  await page.shot('1-busy');
});

test('보내는 동안에는 닫기 전에 묻는다', { skip }, async () => {
  const page = await open();
  const inst = new Installer();
  inst.become('receiving');
  inst.request = { name: RELEASE.image.name, size: IMAGE.length, hash: RELEASE.image.sha256 };
  await page.plug(inst);
  await press(page, '태블릿 연결');
  await sees(page, '이 태블릿은 설치하던 중입니다.');
  await page.shot('3-resume');
  inst.stuckAfter = 5 * MiB;
  await chooseImage(page);
  await page.getByRole('progressbar').waitFor();
  const asked = page.waitForEvent('dialog');
  page.close({ runBeforeUnload: true });
  const dialog = await asked;
  assert.equal(dialog.type(), 'beforeunload');
  await dialog.dismiss();
});

test('WebUSB가 없는 브라우저', { skip }, async () => {
  const page = await open({ usb: false });
  await sees(page, 'Chrome이나 Edge에서 여십시오');
  await page.shot('9-browser');
  assert.deepEqual(page.problems, []);
});

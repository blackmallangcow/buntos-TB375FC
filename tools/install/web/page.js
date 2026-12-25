// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// 설치 페이지의 화면. 무엇을 할지는 flow.js가 정하고, 여기는 view를 그리고 누른 것을 전한다.

import * as T from './text.js';
import { FILTERS } from './fastboot.js';
import { DONE, FLASH, Flow, SEND } from './flow.js';

const SVG = 'http://www.w3.org/2000/svg';
const root = document.getElementById('page');

// --- 그리기 ---

/** 요소 하나. on으로 시작하는 속성은 처리기다 */
function h(tag, props = {}, ...children) {
  const el = tag === 'svg' || tag === 'path' ? document.createElementNS(SVG, tag) : document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (name.startsWith('on')) el[name] = value;
    else if (value === true) el.setAttribute(name, '');
    else if (value !== false && value !== null) el.setAttribute(name, value);
  }
  el.append(...children.flat(Infinity).filter(c => c !== null && c !== ''));
  return el;
}

/** old를 now처럼 고친다. 통째로 갈아 끼우면 진행이 바뀔 때마다 초점과 읽기 프로그램의 자리를 잃는다 */
function patch(old, now) {
  for (const { name } of [...old.attributes]) if (!now.hasAttribute(name)) old.removeAttribute(name);
  for (const { name, value } of now.attributes) if (old.getAttribute(name) !== value) old.setAttribute(name, value);
  old.onclick = now.onclick;
  const have = [...old.childNodes];
  const want = [...now.childNodes];
  want.forEach((w, i) => {
    const o = have[i];
    if (!o) old.append(w);
    else if (o.nodeName !== w.nodeName) o.replaceWith(w);
    else if (w.nodeType === Node.TEXT_NODE) {
      if (o.data !== w.data) o.data = w.data;
    } else patch(o, w);
  });
  for (const o of have.slice(want.length)) o.remove();
}

/** 글 가운데 [키]를 키 모양으로 */
const keys = text => text.split(/\[(.+?)\]/).map((s, i) => (i % 2 ? h('kbd', {}, s) : s));
const p = (text, cls = null) => h('p', { class: cls }, keys(text));
const row = (...items) => h('div', { class: 'row' }, items);
const button = (text, onclick, main = false, disabled = false) =>
  h('button', { type: 'button', class: main && 'main', disabled, onclick }, text);
const link = (text, href, cls = null) => h('a', { href, class: cls, target: '_blank', rel: 'noreferrer' }, text);
const tick = size =>
  h('svg', { class: 'tick', width: size, height: size, viewBox: '0 0 24 24', 'aria-hidden': 'true' },
    h('path', { d: 'M5 12.5l4.5 4.5L19 7.5' }));

function note(title, text, detail = null) {
  return h('div', { class: 'note', role: 'alert' }, h('strong', {}, title), text, detail && h('div', { class: 'detail' }, detail));
}

function bar(part, left, right, label) {
  const n = Math.floor(part * 100);
  return h('div', { class: 'bar' },
    h('div', { class: 'track', role: 'progressbar', 'aria-label': label, 'aria-valuemin': 0, 'aria-valuemax': 100, 'aria-valuenow': n, 'aria-valuetext': T.percentDone(n) },
      fill(part)),
    h('p', {}, h('span', {}, left), h('span', {}, right)));
}

function fill(part) {
  const el = h('div');
  // 콘텐츠 보안 정책이 style 속성을 막으므로 속성이 아니라 width로 준다
  el.dataset.part = (part * 100).toFixed(1);
  return el;
}

function copy(text, label) {
  return button(label, async ({ currentTarget: b }) => {
    await navigator.clipboard.writeText(text);
    b.textContent = T.COPIED;
  });
}

function show(content) {
  const now = h('div', {}, content);
  patch(root, h('div', { id: 'page' }, ...now.childNodes));
  for (const el of root.querySelectorAll('[data-part]')) el.style.width = `${el.dataset.part}%`;
}

// --- 단계 ---

function errorNote({ error, detail }) {
  if (!error) return null;
  const linux = error === 'busy' && /Linux/.test(navigator.platform);
  const [title, text] = T.ERRORS[linux ? 'busyLinux' : error];
  const said = error === 'refused' || error === 'other' ? detail : null;
  return [
    note(title, text, said),
    linux ? [h('code', {}, T.UDEV), row(copy(T.UDEV, T.COPY_COMMAND))] : null,
  ];
}

function body(view) {
  const { release } = flow;
  const connect = (text, main = true) => button(view.busy ? T.CONNECTING : text, ask, main, Boolean(view.busy));
  const error = errorNote(view);
  switch (view.kind) {
    case 'connect':
      return [error, p(T.CONNECT), row(connect(T.CONNECT_BUTTON)),
        h('p', { class: 'small' }, `${T.NEEDS_UNLOCK} `, link(T.GUIDE, release.guide))];
    case 'blocked': {
      const [title, text] = T.BLOCKED[view.why];
      return [note(title, text(view)), row(
        view.why === 'locked' || view.why === 'slot' ? link(view.why === 'locked' ? T.UNLOCK_GUIDE : T.GUIDE, release.guide, 'button main') : null,
        view.why === 'already' ? button(T.RESUME_BUTTON, () => flow.resume(), true) : null,
        connect(T.AGAIN_BUTTON, !['locked', 'slot', 'already'].includes(view.why)))];
    }
    case 'files':
      return [
        view.resume ? p(T.RESUMING) : null,
        imageRow(view.image), view.stock ? stockRow(view.stock) : null,
        // 받다 만 이미지는 고르는 대로 이어지므로 누를 것이 없다
        view.resume ? null : row(button(T.START, () => flow.start(), true, !view.ready))];
    case 'replug':
      return [error ?? p(view.step === FLASH ? T.FLASH_REPLUG : T.SEND_REPLUG), row(connect(T.AGAIN_BUTTON))];
    case 'reconnect':
      return [error, p(T.RECONNECT), row(connect(T.CONNECT_BUTTON))];
    case 'wait':
      return [p(T.WAITING)];
    case 'again':
      return [p(view.why === 'cancelled' ? T.CANCELLED : view.why === 'computer left' ? T.LEFT : view.why || T.CANCELLED),
        row(button(T.START, () => flow.start(), true))];
    case 'confirm':
      return [p(T.CONFIRM), row(button(T.CANCEL, () => flow.cancel()))];
    case 'failed':
      return [note(...T.FAILED, view.detail)];
    case 'bar':
      if (view.step === FLASH) {
        return [bar(view.part, T.FLASHING, T.timeLeft(view.left), T.FLASHING), p(T.FLASH_SLOW, 'small')];
      }
      return [
        view.preparing
          ? bar(0, T.PREPARING, '', T.PREPARING)
          : bar(view.part, T.sending(T.bytes(view.bytes), T.bytes(release.image.size)), T.timeLeft(view.left), T.STEPS[SEND]),
        p(T.SEND_NOTE, 'small')];
  }
  throw new Error(`no such view: ${view.kind}`);
}

function fileRow(title, help, bad, right) {
  return h('div', { class: 'file' },
    h('div', {}, h('strong', {}, title), bad ? h('span', { class: 'bad', role: 'alert' }, bad) : help),
    h('div', { class: 'row' }, right));
}

const okay = () => h('span', { class: 'okay' }, tick(18), T.CHECKED);

function imageRow({ state, part, why }) {
  const { version, image } = flow.release;
  return fileRow(T.imageTitle(version), T.imageHelp(T.bytes(image.size)), why && T.IMAGE_BAD[why](version),
    state === 'ok' ? okay() : state === 'checking' ? h('span', { class: 'small' }, T.checking(Math.floor(part * 100)))
      : [link(T.DOWNLOAD, image.url, 'button'), button(T.CHOOSE, pickImage)]);
}

function stockRow({ state, why, name }) {
  const release = Object.values(flow.release.stock)[0].images[0].release;
  return fileRow(T.STOCK_TITLE, T.stockHelp(release), why && T.STOCK_BAD[why]({ name }, release),
    state === 'ok' ? okay() : state === 'checking' ? h('span', { class: 'small' }, T.checking(null))
      : button(T.CHOOSE_FOLDER, pickStock));
}

function steps(view) {
  const results = [view.tablet ? T.unlocked(view.tablet) : '', view.files && view.tablet ? T.filesChecked(view.files) : ''];
  return h('div', { class: 'card' }, T.STEPS.map((name, i) => {
    const past = i < view.step;
    const now = i === view.step;
    return h('section', { class: past ? 'past' : now ? 'now' : null, 'aria-current': now && 'step' },
      h('h2', { tabindex: now && '-1' },
        h('span', { class: 'mark' }, past ? tick(14) : String(i + 1)),
        h('span', { class: 'name' }, name),
        past && results[i] ? h('span', { class: 'result' }, results[i]) : null),
      now ? h('div', { class: 'body' }, body(view)) : null);
  }));
}

function done() {
  return [
    h('div', { class: 'card alone' }, h('span', { class: 'big mark' }, tick(24)), h('h2', { tabindex: '-1' }, T.DONE_TITLE), p(T.DONE)),
    table && h('div', { class: 'card table' },
      h('div', {}, h('h2', {}, T.TABLE_TITLE), p(T.tableHelp(tableName()), 'small')),
      button(T.TABLE_AGAIN, () => download(table))),
  ];
}

let place = '';
/** 닫으면 처음부터 다시 해야 하거나 태블릿이 기다리게 되는 때 */
let sending = false;

function render(view) {
  sending = view.kind === 'bar';
  awake(sending);
  show(view.step === DONE ? done()
    : [view.step === 0 && view.kind === 'connect' ? h('div', { class: 'note' }, T.ERASES) : null, steps(view)]);
  // 화면이 바뀌면 읽기 프로그램이 새 제목부터 읽는다
  const now = `${view.step} ${view.kind}`;
  if (place && place !== now) root.querySelector('h2[tabindex]')?.focus();
  place = now;
}

// --- 파일 ---

/** 파일 고르기 창. 그만두면 아무 일도 없다 */
function pick(props) {
  return new Promise(resolve => {
    const input = Object.assign(document.createElement('input'), { type: 'file' }, props);
    input.addEventListener('change', () => resolve([...input.files]));
    input.click();
  });
}

async function pickImage() {
  const [file] = await pick({});
  if (file) await flow.chooseImage(file);
}

/** 폴더 안의 순정 이미지. 묶음의 맨 위를 골라도 찾도록 몇 겹을 내려간다 */
async function find(folder, names, depth = 3) {
  const found = [];
  for await (const entry of folder.values()) {
    if (entry.kind === 'file' && names.includes(entry.name)) found.push(await entry.getFile());
    else if (entry.kind === 'directory' && depth) found.push(...await find(entry, names, depth - 1));
  }
  return found;
}

async function pickStock() {
  const names = Object.values(flow.release.stock).map(s => s.file);
  let files;
  if (window.showDirectoryPicker) {
    try {
      files = await find(await window.showDirectoryPicker({ id: 'stock' }), names);
    } catch (e) {
      if (e.name === 'AbortError') return;
      files = [];
    }
  } else {
    files = await pick({ webkitdirectory: true });
  }
  await flow.chooseStock(files);
}

const TABLE_KEY = 'buntos-partition-table';
let table = null;
const tableName = () => `buntos-${flow.release.board}-table.bin`;

function download(text) {
  const data = Uint8Array.from(atob(text), c => c.charCodeAt(0));
  const url = URL.createObjectURL(new Blob([data]));
  h('a', { href: url, download: tableName() }).click();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

/** 원래 파티션 표. 다시 청할 때마다 같은 파일을 또 내려받지 않는다 */
function saveTable(data) {
  const text = btoa(String.fromCharCode(...data));
  if (text === table) return;
  table = text;
  try {
    localStorage.setItem(TABLE_KEY, text);
  } catch {
    // 저장 공간을 막은 브라우저. 내려받은 파일이 있다
  }
  download(text);
}

// --- 일꾼, 화면 켜 두기 ---

const worker = new Worker('worker.js', { type: 'module' });
const waiting = new Map();
let last = 0;

worker.addEventListener('message', ({ data: { id, value, read, error } }) => {
  const w = waiting.get(id);
  if (read !== undefined) return w.read?.(read);
  waiting.delete(id);
  if (error) w.reject(new Error(error));
  else w.resolve(value);
});

const work = (job, read) =>
  new Promise((resolve, reject) => {
    waiting.set(++last, { resolve, reject, read });
    worker.postMessage({ id: last, ...job });
  });

let lock = null;
/** 보내는 동안 컴퓨터가 잠들지 않게 한다. 가려진 동안에는 브라우저가 풀므로 다시 보일 때 또 청한다 */
async function awake(on) {
  if (on && !lock && document.visibilityState === 'visible') {
    lock = navigator.wakeLock?.request('screen').catch(() => null) ?? null;
    const held = await lock;
    held?.addEventListener('release', () => (lock = null));
    if (!held) lock = null;
  } else if (!on && lock) {
    const held = await lock;
    lock = null;
    held?.release();
  }
}

// --- 시작 ---

let flow;

async function ask() {
  let device;
  try {
    device = await navigator.usb.requestDevice({ filters: FILTERS });
  } catch (e) {
    // 고르지 않고 닫았다
    if (e.name === 'NotFoundError') return;
    throw e;
  }
  await flow.connect(device);
}

async function get(file) {
  const r = await fetch(file, { cache: 'no-cache' });
  if (!r.ok) throw new Error(`${file}: ${r.status}`);
  return r;
}

async function start() {
  if (!navigator.usb) {
    show(h('div', { class: 'card alone' }, h('h2', {}, T.BROWSER_TITLE), p(T.BROWSER), row(copy(location.href, T.COPY))));
    return;
  }
  let release;
  try {
    release = await (await get('release.json')).json();
  } catch (e) {
    show(h('div', { class: 'card alone' }, h('h2', {}, T.LOAD_FAILED[0]), p(T.LOAD_FAILED[1]), p(e.message, 'detail')));
    return;
  }
  document.getElementById('device').textContent = `${release.version} · ${release.device}`;
  try {
    table = localStorage.getItem(TABLE_KEY);
  } catch {
    // 저장 공간을 막은 브라우저
  }
  flow = new Flow({
    release,
    boot: async () => {
      const blob = await (await get(release.boot.file)).blob();
      if (blob.size !== release.boot.size || (await work({ blob })) !== release.boot.sha256) {
        throw new Error(`${release.boot.file}: wrong size or sha256`);
      }
      return blob;
    },
    hash: (blob, read) => work({ blob }, read),
    save: saveTable,
    sleep: ms => work({ ms }),
    // Flow는 만들 때 첫 화면을 넘기는데 그때는 flow가 아직 없다
    show: view => queueMicrotask(() => render(view)),
  });
  navigator.usb.addEventListener('connect', ({ device }) => {
    if (flow.waiting) flow.connect(device);
  });
  navigator.usb.addEventListener('disconnect', ({ device }) => flow.unplugged(device));
  document.addEventListener('visibilitychange', () => awake(sending));
  addEventListener('beforeunload', e => {
    if (sending) e.preventDefault();
  });
}

start();

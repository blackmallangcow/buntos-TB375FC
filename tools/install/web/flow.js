// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// 설치의 차례. 화면(page.js)과 USB(fastboot.js) 사이에서 태블릿의 상태를 보고 다음 할 일을 정한다. 화면에는 view 하나만
// 넘기고 DOM은 모른다. 그래서 시험(web-test/)은 이것을 Node에서 가짜 태블릿과 함께 돌린다.
//
// 태블릿은 두 얼굴로 나타난다.
// - 부트로더(LK): 값을 읽고, 설치 프로그램이 든 부트 이미지를 굽고, 그 슬롯으로 다시 켠다
// - 설치 모드: getvar:state가 이끄는 대로 따라간다. 어디까지 됐는지는 태블릿이 알고 있으므로
//   선을 빼거나 페이지를 다시 열어도 state를 보고 이어 간다

import { Busy, Fastboot, Gone, Refused, Silent } from './fastboot.js';
import { checkImage, checkStock, judgeTablet, readTablet } from './check.js';
import { sha256 } from './sha256.js';

/** 화면의 단계 */
export const CONNECT = 0;
export const FILES = 1;
export const FLASH = 2;
export const CONFIRM = 3;
export const SEND = 4;
export const DONE = 5;

// 이미지를 나눠 보내는 크기. 끊기면 이만큼까지 다시 보낸다
const PIECE = 16 << 20;
// 태블릿은 10초 동안 말을 못 들으면 컴퓨터가 떠난 것으로 본다(recovery/src/install.rs의 GONE)
const POLL = 400;

/** 남은 시간의 어림. 처음 몇 초의 속도는 믿지 않는다 */
class Meter {
  #start = null;
  #from = 0;

  constructor(now) {
    this.now = now;
  }

  left(done, total) {
    const t = this.now();
    if (this.#start === null) {
      this.#start = t;
      this.#from = done;
    }
    const spent = t - this.#start;
    if (spent < 3000 || done === this.#from) return null;
    return ((total - done) * spent) / (done - this.#from) / 1000;
  }
}

export class Flow {
  #fb = null;
  /** 부르는 쪽이 바뀌면 앞의 고리가 그만둔다 */
  #turn = 0;
  #busy = false;
  #tablet = '';
  #serial = null;
  #image = { state: 'none' };
  #stock = { state: 'none' };
  /** 이번에 구운 파티션. 굽다가 끊기면 남은 것만 굽는다 */
  #flashed = new Set();
  #flashing = false;
  /** 사용자가 설치를 청했고 아직 태블릿에 전하지 않았다 */
  #wanted = false;
  /** 태블릿에 한 번 청해 보았다. 다시 ready가 되면 거둔 것이다 */
  #asked = false;
  #cancel = false;
  /** 연결이 끊긴 자리의 화면 */
  #at = null;
  #last = '';

  /**
   * @param {object} o
   * @param {object} o.release release.json
   * @param {() => Promise<Blob>} o.boot 부트 이미지를 받는다
   * @param {(blob: Blob, read?: (n: number) => void) => Promise<string>} o.hash
   * @param {(data: Uint8Array) => void} o.save 원래 파티션 표를 컴퓨터에 남긴다
   * @param {(ms: number) => Promise<void>} o.sleep
   * @param {(view: object) => void} o.show
   */
  constructor({ release, boot, hash = sha256, save, sleep, now = Date.now, show }) {
    Object.assign(this, { release, boot, hash, save, sleep, now, show });
    this.#show({ step: CONNECT, kind: 'connect' });
  }

  #show(view) {
    const files = [this.#image, this.#stock].filter(f => f.state === 'ok').length;
    const full = { ...view, tablet: this.#tablet, files };
    const text = JSON.stringify(full);
    if (text === this.#last) return;
    this.#last = text;
    this.show(full);
  }

  // --- 화면에서 오는 것 ---

  /** 사용자가 고른 장치나, 다시 꽂힌 장치 */
  async connect(device) {
    if (this.#busy) return;
    this.#busy = true;
    const turn = ++this.#turn;
    await this.#fb?.close();
    this.#fb = null;
    this.#show({ ...(this.#at ?? { step: CONNECT, kind: 'connect' }), busy: true });
    try {
      const fb = await Fastboot.open(device);
      this.#fb = fb;
      if (fb.installer) {
        this.#busy = false;
        await this.#installer(fb, turn);
      } else {
        await this.#bootloader(fb);
      }
    } catch (e) {
      if (turn === this.#turn) await this.#trouble(e);
    } finally {
      if (turn === this.#turn) this.#busy = false;
    }
  }

  /** 장치가 빠졌다(navigator.usb의 disconnect). 전송 중이면 그 전송이 먼저 실패해 trouble로 간다 */
  unplugged(device) {
    if (this.#fb?.device !== device || this.#busy || this.#installing) return;
    this.#fb = null;
    this.#lost();
  }

  /** 다시 꽂힌 장치를 기다리는 중인가. 이때는 허락받은 장치가 나타나면 묻지 않고 잇는다 */
  get waiting() {
    return this.#at !== null && !this.#fb && !this.#busy;
  }

  async chooseImage(file) {
    const mine = { state: 'checking', part: 0 };
    this.#image = mine;
    this.#files();
    const why = await checkImage(file, this.release.image, this.hash, n => {
      mine.part = n / file.size;
      if (this.#image === mine) this.#files();
    }).catch(() => 'read');
    if (this.#image !== mine) return;
    this.#image = why ? { state: 'bad', why } : { state: 'ok', file };
    this.#files();
  }

  async chooseStock(files) {
    const mine = { state: 'checking' };
    this.#stock = mine;
    this.#files();
    const r = await checkStock(files, this.release, this.hash).catch(() => ({ why: 'read' }));
    if (this.#stock !== mine) return;
    this.#stock = r.why ? { state: 'bad', ...r } : { state: 'ok', files: r.files };
    this.#files();
  }

  /** "설치 시작" */
  async start() {
    if (this.#image.state !== 'ok') return;
    this.#wanted = true;
    if (this.#installing || !this.#fb || this.#stock.state !== 'ok' || this.#busy) return;
    await this.#guard(this.#fb, fb => this.#flash(fb));
  }

  /** 태블릿의 확인을 기다리다 그만둔다 */
  cancel() {
    this.#cancel = true;
  }

  /** 이미 나눠 둔 태블릿을 설치 모드(또는 쓰던 buntOS)로 다시 켠다 */
  async resume() {
    if (!this.#fb || this.#busy) return;
    await this.#guard(this.#fb, fb => this.#restart(fb));
  }

  // --- 끊김과 오류 ---

  async #guard(fb, work) {
    const turn = this.#turn;
    this.#busy = true;
    try {
      await work(fb);
    } catch (e) {
      if (turn === this.#turn) await this.#trouble(e);
    } finally {
      if (turn === this.#turn) this.#busy = false;
    }
  }

  async #trouble(e) {
    await this.#fb?.close();
    this.#fb = null;
    this.#installing = false;
    if (e instanceof Gone) return this.#lost();
    const error = e instanceof Busy ? 'busy' : e instanceof Silent ? 'silent' : e instanceof Refused ? 'refused' : 'other';
    if (error === 'other') console.error(e);
    this.#show({ ...(this.#at ?? { step: CONNECT, kind: 'connect' }), error, detail: e.message });
  }

  #lost() {
    // 다 보낸 뒤에는 선을 빼는 것이 정상이다
    if (this.#at?.step === DONE) return;
    this.#show(this.#at ?? { step: CONNECT, kind: 'connect' });
  }

  // --- 부트로더 ---

  async #bootloader(fb) {
    this.#needStock = true;
    this.#installing = this.#choosing = this.#resuming = false;
    const facts = await readTablet(fb, this.release);
    const verdict = judgeTablet(facts, this.release);
    if (verdict) {
      if (verdict.why !== 'already') {
        await fb.close();
        this.#fb = null;
      }
      this.#at = null;
      return this.#show({ step: CONNECT, kind: 'blocked', ...verdict });
    }
    this.#tablet = facts.storage ? `${facts.storage}GB` : 'unlocked';
    const serial = fb.device.serialNumber ?? '';
    if (serial !== this.#serial) {
      this.#flashed.clear();
      this.#flashing = false;
    }
    this.#serial = serial;
    if (this.#flashing) return this.#flash(fb);
    this.#at = { step: CONNECT, kind: 'connect' };
    this.#files();
  }

  #needStock = true;

  /** 파일 고르기 화면. 태블릿이 이 단계에 있을 때만 그린다 */
  #files() {
    const view = {
      step: FILES,
      kind: 'files',
      image: { state: this.#image.state, part: this.#image.part, why: this.#image.why },
      stock: this.#needStock ? { state: this.#stock.state, why: this.#stock.why, name: this.#stock.name } : null,
      ready: this.#image.state === 'ok' && (!this.#needStock || this.#stock.state === 'ok'),
      resume: this.#resuming,
    };
    if (this.#fb && !this.#flashing && (!this.#installing || this.#choosing)) this.#show(view);
  }

  async #flash(fb) {
    const { release } = this;
    const boot = await this.boot();
    this.#flashing = true;
    this.#at = { step: FLASH, kind: 'replug' };
    this.#show({ step: FLASH, kind: 'bar', part: 0, left: null });
    // 켤 때 읽는 차례와 상관없이 커널을 맨 뒤에 둔다. 앞에서 끊기면 다음 슬롯도 그대로라 안드로이드가 켜진다
    const plan = [...Object.entries(this.#stock.files), [release.boot.partition, boot]];
    for (const [part, blob] of plan) {
      if (!(blob.size <= release.partitions[part])) throw new Error(`${part}: refusing to write ${blob.size} bytes`);
    }
    const total = plan.reduce((n, [, blob]) => n + blob.size, 0);
    const meter = new Meter(this.now);
    let before = 0;
    for (const [part, blob] of plan) {
      if (!this.#flashed.has(part)) {
        await fb.write(part, blob, n => {
          const done = before + n;
          this.#show({ step: FLASH, kind: 'bar', part: done / total, left: meter.left(done, total) });
        });
        this.#flashed.add(part);
      }
      before += blob.size;
    }
    await this.#restart(fb);
  }

  async #restart(fb) {
    await fb.command(`set_active:${this.release.slot}`);
    try {
      await fb.command('reboot');
    } catch (e) {
      // 답하기 전에 꺼질 수 있다
      if (!(e instanceof Gone || e instanceof Silent)) throw e;
    }
    await fb.close();
    this.#fb = null;
    this.#flashed.clear();
    this.#flashing = false;
    this.#at = { step: CONFIRM, kind: 'reconnect' };
    this.#show(this.#at);
  }

  // --- 설치 모드 ---

  #installing = false;
  /** 설치 모드인데 이미지를 고르거나 "설치 시작"을 누르기를 기다린다 */
  #choosing = false;
  #resuming = false;

  async #installer(fb, turn) {
    const { release } = this;
    this.#installing = true;
    this.#needStock = false;
    this.#flashing = false;
    this.#asked = this.#cancel = false;
    await fb.sync();
    const meter = new Meter(this.now);
    let known = false;
    while (turn === this.#turn) {
      const state = await fb.getvar('state');
      // 태블릿은 저장 공간을 살펴보고 나서야 자기가 어느 보드인지 안다
      if (!known && state !== 'starting') {
        if ((await fb.getvar('board')) !== release.board) {
          await fb.close();
          this.#fb = null;
          this.#installing = false;
          this.#at = null;
          return this.#show({ step: CONNECT, kind: 'blocked', why: 'board' });
        }
        known = true;
      }
      const detail = await fb.getvar('detail');
      const chosen = this.#image.state === 'ok';
      // 이미지가 있고 청할 참이거나, 앞의 청이 어떻게 끝났는지 알릴 것이 있으면 고르기 화면을 건너뛴다
      const past = this.#wanted || this.#asked || detail;
      this.#choosing = (state === 'receiving' && !chosen) || (state === 'ready' && !(chosen && past));
      this.#resuming = state === 'receiving';
      if (state !== 'confirm') this.#cancel = false;
      if (this.#choosing) {
        this.#at = { step: CONFIRM, kind: 'reconnect' };
        this.#files();
      } else if (state === 'starting') {
        this.#at = { step: CONFIRM, kind: 'reconnect' };
        this.#show({ step: CONFIRM, kind: 'wait' });
      } else if (state === 'ready') {
        this.#at = { step: CONFIRM, kind: 'reconnect' };
        if (this.#wanted) await this.#begin(fb);
        else this.#show({ step: CONFIRM, kind: 'again', why: detail });
      } else if (state === 'confirm') {
        if (this.#cancel) await this.#withdraw(fb);
        this.#show({ step: CONFIRM, kind: 'confirm' });
      } else if (state === 'preparing') {
        this.#at = { step: SEND, kind: 'replug' };
        this.#show({ step: SEND, kind: 'bar', part: 0, left: null, preparing: true });
      } else if (state === 'receiving') {
        this.#at = { step: SEND, kind: 'replug' };
        await this.#send(fb, meter);
        continue;
      } else if (state === 'installing' || state === 'done') {
        this.#at = { step: DONE, kind: 'done' };
        this.#show(this.#at);
      } else if (state === 'failed') {
        this.#at = { step: SEND, kind: 'replug' };
        this.#show({ step: SEND, kind: 'failed', detail });
        // 태블릿에서 다시 시도를 고르면 여기서 또 누르지 않아도 다시 청한다. 지우는 확인은 태블릿이 받는다
        this.#wanted = chosen;
      } else {
        throw new Silent(`unknown state: ${state}`);
      }
      await this.sleep(POLL);
    }
  }

  async #begin(fb) {
    const { name, size, sha256: hash } = this.release.image;
    await fb.command('oem tables');
    const tables = await fb.upload();
    this.save(tables);
    await fb.command(`oem begin ${name} ${size} ${hash} ${await sha256(new Blob([tables]))}`);
    this.#wanted = false;
    this.#asked = true;
  }

  async #withdraw(fb) {
    this.#cancel = false;
    try {
      await fb.command('oem cancel');
    } catch (e) {
      // 그 사이 태블릿에서 확인했거나 거뒀다. 다음 state가 말해 준다
      if (!(e instanceof Refused)) throw e;
    }
  }

  async #send(fb, meter) {
    const { name, size, sha256: hash } = this.release.image;
    if ((await fb.getvar('image-sha256')) !== hash) {
      // 이 태블릿은 다른 이미지를 받다 말았다. 표는 이미 바꿨으므로 태블릿이 표의 해시를 보지 않는다
      await fb.command(`oem begin ${name} ${size} ${hash} ${'0'.repeat(64)}`);
      return;
    }
    const at = Number(await fb.getvar('image-offset'));
    const bar = n => this.#show({ step: SEND, kind: 'bar', part: n / size, bytes: n, left: meter.left(n, size) });
    bar(at);
    if (at >= size) return this.sleep(POLL);
    try {
      await fb.write(`image@${at}`, this.#image.file.slice(at, at + PIECE), n => bar(at + n));
    } catch (e) {
      // 디스크에 쓰지 못했으면 태블릿이 failed로 간다
      if (!(e instanceof Refused)) throw e;
      await this.sleep(POLL);
    }
  }
}

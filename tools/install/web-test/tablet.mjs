// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// WebUSB 장치 흉내. 부트로더(LK)와 설치 모드 두 얼굴이 있고, 켜고 끄고 선을 빼는 것은 시험이 한다.
// LK의 답은 docs/hw/lenovo-tb375fc.md의 실측, 설치 모드의 답은 recovery/src/fastboot.rs와 link.rs를 따른다.

import { createHash } from 'node:crypto';

const sha256 = data => createHash('sha256').update(data).digest('hex');
const text = bytes => new TextDecoder().decode(bytes);
const gone = () => new DOMException('The device was disconnected.', 'NetworkError');

/** 한 번 꽂힌 장치. 다시 꽂으면 새 Port다 */
class Port {
  opened = false;
  configuration = null;
  #replies = [];
  #readers = [];

  constructor(face, serialNumber) {
    this.face = face;
    this.serialNumber = serialNumber;
    this.gone = false;
  }

  async open() {
    if (this.face.busy) throw new DOMException('Access denied.', 'SecurityError');
    if (this.gone) throw gone();
    this.opened = true;
  }

  async close() {
    this.opened = false;
    this.#fail();
  }

  async selectConfiguration() {
    const end = direction => ({ type: 'bulk', direction, endpointNumber: 1 });
    this.configuration = {
      interfaces: [{
        interfaceNumber: 0,
        alternates: [{ interfaceClass: 0xff, interfaceSubclass: 0x42, interfaceProtocol: 3, endpoints: [end('in'), end('out')] }],
      }],
    };
  }

  async claimInterface() {}

  #fail() {
    for (const r of this.#readers.splice(0)) r.reject(gone());
  }

  unplug() {
    this.gone = true;
    this.#fail();
  }

  say(data) {
    // Buffer의 slice는 베끼지 않으므로 Uint8Array로 바꿔 둔다
    const bytes = typeof data === 'string' ? new TextEncoder().encode(data) : new Uint8Array(data);
    const reader = this.#readers.shift();
    if (reader) reader.resolve(bytes);
    else this.#replies.push(bytes);
  }

  async transferOut(_, data) {
    await null;
    if (this.gone || !this.opened) throw gone();
    const bytes = ArrayBuffer.isView(data) ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : new Uint8Array(data);
    this.face.hear(bytes.slice(), this);
    if (this.gone) throw gone();
    if (this.face.stuck) await new Promise((resolve, reject) => this.#readers.push({ resolve, reject }));
    return { status: 'ok', bytesWritten: bytes.length };
  }

  async transferIn(_, length) {
    await null;
    if (this.gone || !this.opened) throw gone();
    const bytes = this.#replies.shift() ?? await new Promise((resolve, reject) => this.#readers.push({ resolve, reject }));
    if (bytes.length > length) this.#replies.unshift(bytes.subarray(length));
    return { status: 'ok', data: new DataView(bytes.slice(0, length).buffer) };
  }
}

/** 두 얼굴이 함께 쓰는 것: 말 하나를 받아 답하고, download 뒤에는 자료를 모은다 */
class Face {
  busy = false;
  log = [];
  port = null;
  /** 자료를 이만큼 받으면 선이 빠진다 */
  cutAfter = null;
  /** 자료를 이만큼 받으면 더 가져가지 않는다 */
  stuckAfter = null;
  stuck = false;
  /** 이 말을 들으면 선이 빠진다 */
  cutOn = null;
  #want = 0;
  #parts = [];
  #got = 0;
  staged = null;

  constructor(serial) {
    this.serial = serial;
  }

  /** 꽂는다. still이면 선은 그대로이고 컴퓨터 쪽만 새로 연다(페이지를 다시 연 때) */
  plug(still = false) {
    this.port?.unplug();
    if (!still) this.#want = this.#got = 0;
    this.stuck = false;
    this.port = new Port(this, this.serial);
    return this.port;
  }

  unplug() {
    this.port.unplug();
  }

  hear(bytes, port) {
    if (this.#want && this.takesOver && text(bytes.subarray(0, 7)) === 'getvar:') {
      this.#want = 0;
      return port.say('FAILdownload interrupted');
    }
    if (this.#want) {
      this.#parts.push(bytes);
      this.#got += bytes.length;
      if (this.cutAfter !== null && (this.cutAfter -= bytes.length) <= 0) {
        this.cutAfter = null;
        return port.unplug();
      }
      if (this.stuckAfter !== null && (this.stuckAfter -= bytes.length) <= 0) {
        this.stuckAfter = null;
        this.stuck = true;
        return;
      }
      if (this.#got < this.#want) return;
      this.staged = Buffer.concat(this.#parts);
      this.#want = 0;
      return port.say('OKAY');
    }
    const command = text(bytes);
    if (!command.startsWith('getvar:')) this.log.push(command);
    if (this.cutOn && command.startsWith(this.cutOn)) {
      this.cutOn = null;
      return port.unplug();
    }
    if (command.startsWith('download:')) {
      const size = parseInt(command.slice(9), 16);
      const no = this.refuses(size);
      if (no) return port.say(`FAIL${no}`);
      this.#want = size;
      this.#got = 0;
      this.#parts = [];
      return port.say(`DATA${command.slice(9)}`);
    }
    this.command(command, port);
  }
}

export class Bootloader extends Face {
  constructor(vars = {}) {
    super('LK-1');
    this.flashed = {};
    this.vars = {
      product: 'P98300DA2',
      'is-userspace': 'no',
      unlocked: 'yes',
      hwboardid: 'MT8792_8+128_27',
      'slot-successful:a': 'no',
      'slot-unbootable:a': 'no',
      'slot-retry-count:a': '6',
      'max-download-size': '0x8000000',
      'partition-size:userdata': '1b0d7f8000',
      'partition-size:boot_b': '4000000',
      'partition-size:vendor_boot_b': '4000000',
      'partition-size:dtbo_b': '800000',
      ...vars,
    };
  }

  refuses(size) {
    return size > 0x8000000 ? 'too large' : null;
  }

  command(command, port) {
    const [word, arg] = command.split(/:(.*)/s);
    if (word === 'getvar') return port.say(this.vars[arg] === undefined ? 'FAILunknown variable' : `OKAY${this.vars[arg]}`);
    if (word === 'flash') {
      if (this.refuse) return port.say(`FAIL${this.refuse}`);
      this.flashed[arg] = this.staged;
      port.say('INFOwriting');
      return port.say('OKAY');
    }
    if (word === 'set_active') {
      this.active = arg;
      return port.say('OKAY');
    }
    if (command === 'reboot') {
      port.say('OKAY');
      this.rebooted = true;
      return setTimeout(() => port.unplug());
    }
    port.say('FAILunknown command');
  }
}

export class Installer extends Face {
  /** 자료를 받는 중에 새 페이지가 말을 걸면 받던 것을 버린다. LK는 그대로 자료로 삼는다 */
  takesOver = true;
  state = 'starting';
  detail = '';
  board = 'tb375fc';
  tables = Buffer.alloc(46080, 7);
  received = Buffer.alloc(0);
  request = null;
  #saved = null;
  #upload = null;

  constructor() {
    super('buntos-install');
  }

  refuses(size) {
    if (!(size >= 1 && size <= 64 << 20)) return 'bad download size';
    return this.state === 'receiving' ? null : `not receiving: ${this.state}`;
  }

  /** 태블릿 화면에서 하는 일 */
  become(state, detail = '') {
    Object.assign(this, { state, detail });
  }

  command(command, port) {
    if (command.startsWith('getvar:')) {
      const name = command.slice(7);
      if (name.startsWith('echo:')) return port.say(`OKAY${name.slice(5)}`);
      const r = this.request;
      const v = {
        product: 'buntos-install', board: this.state === 'starting' ? '' : this.board, state: this.state, detail: this.detail,
        'image-version': r?.name, 'image-size': r?.size, 'image-sha256': r?.hash, 'image-offset': this.received.length,
      }[name];
      this.onvar?.(name);
      return port.say(v === undefined ? 'FAILunknown variable' : `OKAY${v}`);
    }
    const [word, ...args] = command.split(/[ @:]/);
    if (command === 'oem tables') {
      this.#upload = this.tables;
      this.#saved = sha256(this.tables);
      return port.say('OKAY');
    }
    if (command === 'upload') {
      if (!this.#upload) return port.say('FAILnothing to upload');
      port.say(`DATA${this.#upload.length.toString(16).padStart(8, '0')}`);
      // USB는 큰 자료를 나눠 줄 수 있다
      port.say(this.#upload.subarray(0, 16384));
      port.say(this.#upload.subarray(16384));
      return port.say('OKAY');
    }
    if (word === 'oem' && args[0] === 'begin') {
      const [, name, size, hash, tables] = args;
      const next = { name, size: Number(size), hash };
      if (this.state === 'ready') {
        if (tables !== this.#saved) return port.say('FAILsave the partition tables first');
        this.become('confirm');
      } else if (this.state === 'receiving') {
        if (this.request.hash === hash) return port.say('OKAY');
        this.received = Buffer.alloc(0);
      } else return port.say(`FAILnot now: ${this.state}`);
      this.request = next;
      return port.say('OKAY');
    }
    if (command === 'oem cancel') {
      if (this.state !== 'confirm') return port.say('FAILnothing to cancel');
      this.become('ready', 'cancelled');
      return port.say('OKAY');
    }
    if (word === 'flash' && args[0] === 'image') {
      if (!this.staged) return port.say('FAILno data was downloaded');
      if (Number(args[1]) !== this.received.length) return port.say(`FAILexpected offset ${this.received.length}`);
      if (this.broken) {
        this.become('failed', this.broken);
        return port.say(`FAIL${this.broken}`);
      }
      this.received = Buffer.concat([this.received, this.staged]);
      this.staged = null;
      if (this.received.length === this.request.size) {
        this.become(sha256(this.received) === this.request.hash ? 'installing' : 'failed', '');
      }
      return port.say('OKAY');
    }
    port.say('FAILunknown command');
  }
}

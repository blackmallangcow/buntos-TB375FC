// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// WebUSB로 fastboot 규약을 말한다. 부트로더(LK)와 태블릿의 설치 모드(recovery/src/fastboot.rs)가 상대다.
//
// 흔히 쓰는 fastboot.js(android-fastboot 1.1.3)를 쓰지 않는 까닭: 명령을 64자까지만 보내고 답을 64바이트까지만 읽는데, 설치
// 모드의 `oem begin`에는 해시가 둘 들어간다. 우리가 쓰지 않는 zip과 sparse 처리도 딸려 온다.

export const FILTERS = [{ classCode: 0xff, subclassCode: 0x42, protocolCode: 0x03 }];

/** 선이 빠졌거나 태블릿이 꺼졌다 */
export class Gone extends Error {}
/** 태블릿이 거절했다(FAIL). message는 태블릿이 준 까닭이다 */
export class Refused extends Error {}
/** 연결은 됐는데 답이 없다. 앞 연결이 자료를 보내다 끊기면 부트로더가 이 상태로 남는다 */
export class Silent extends Error {}
/** 장치를 열지 못했다. 다른 프로그램이나 다른 탭이 쥐고 있거나, 운영체제가 막았다 */
export class Busy extends Error {}

// 답 한 줄의 한도(256바이트)보다 크고 USB 패킷 크기(1024까지)의 배수인 값. 짧은 패킷이 오면 거기서 끝난다
const REPLY_BUFFER = 4096;
// 한 번에 넘기는 크기. 부트로더가 초당 0.3MB쯤 받으므로 이보다 크면 진행이 뚝뚝 끊겨 보인다
const CHUNK = 256 * 1024;
const REPLY_TIMEOUT = 10_000;
// 파티션이나 이미지 조각 하나를 저장 장치에 쓰는 시간
const WRITE_TIMEOUT = 180_000;

const encoder = new TextEncoder();
const decoder = new TextDecoder();

export class Fastboot {
  #device;
  #in;
  #out;
  #number;

  static async open(device) {
    const fb = new Fastboot();
    fb.#device = device;
    try {
      await device.open();
      if (device.configuration === null) await device.selectConfiguration(1);
      const [found] = device.configuration.interfaces.flatMap(i =>
        i.alternates
          .filter(a => a.interfaceClass === 0xff && a.interfaceSubclass === 0x42 && a.interfaceProtocol === 0x03)
          .map(a => ({ number: i.interfaceNumber, endpoints: a.endpoints })));
      if (!found) throw new Busy('no fastboot interface');
      const end = way => found.endpoints.find(e => e.type === 'bulk' && e.direction === way).endpointNumber;
      fb.#number = found.number;
      fb.#in = end('in');
      fb.#out = end('out');
      await device.claimInterface(found.number);
    } catch (e) {
      await fb.close();
      throw e instanceof Busy ? e : new Busy(e.message, { cause: e });
    }
    return fb;
  }

  get device() {
    return this.#device;
  }

  async close() {
    // 이미 빠진 장치를 닫는 오류는 볼 것이 없다
    await this.#device.close().catch(() => {});
  }

  /** WebUSB에는 시간 제한이 없다. 장치를 닫으면 기다리던 전송이 끝난다 */
  async #limited(transfer, ms) {
    let timer;
    const late = new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Silent('no reply')), ms);
    });
    try {
      const r = await Promise.race([transfer, late]);
      if (r.status !== 'ok') throw new Gone(`transfer: ${r.status}`);
      return r;
    } catch (e) {
      transfer.catch(() => {});
      await this.close();
      throw e instanceof Silent || e instanceof Gone ? e : new Gone(e.message, { cause: e });
    } finally {
      clearTimeout(timer);
    }
  }

  /** 답 한 줄: INFO는 지나치고 OKAY나 DATA에서 멈춘다 */
  async #reply(ms) {
    for (;;) {
      const { data } = await this.#limited(this.#device.transferIn(this.#in, REPLY_BUFFER), ms);
      if (!data?.byteLength) continue;
      const line = decoder.decode(data);
      const word = line.slice(0, 4);
      const text = line.slice(4).replace(/\0+$/, '');
      if (word === 'OKAY' || word === 'DATA') return { word, text };
      if (word === 'FAIL') throw new Refused(text);
      if (word !== 'INFO' && word !== 'TEXT') throw new Silent(`unexpected reply: ${word}`);
    }
  }

  async command(text, ms = REPLY_TIMEOUT) {
    await this.#limited(this.#device.transferOut(this.#out, encoder.encode(text)), ms);
    const { word, text: value } = await this.#reply(ms);
    if (word !== 'OKAY') throw new Silent('unexpected data');
    return value;
  }

  /** 값 하나. 모르는 이름이면 null */
  async getvar(name) {
    try {
      return (await this.command(`getvar:${name}`)).trim();
    } catch (e) {
      if (e instanceof Refused) return null;
      throw e;
    }
  }

  /** 태블릿의 설치 모드인가(recovery/src/ffs.rs가 적는 일련 문자열). 말을 맞추기 전에는 답을 믿을 수 없어 여기서 본다 */
  get installer() {
    return this.#device.serialNumber === 'buntos-install';
  }

  /** 앞 연결이 읽지 않고 떠난 답을 버리고 말을 맞춘다. 설치 모드만 안다 */
  async sync() {
    for (let tries = 0; tries < 5; tries++) {
      const mark = crypto.randomUUID();
      await this.#limited(this.#device.transferOut(this.#out, encoder.encode(`getvar:echo:${mark}`)), REPLY_TIMEOUT);
      for (;;) {
        const { data } = await this.#limited(this.#device.transferIn(this.#in, REPLY_BUFFER), REPLY_TIMEOUT);
        const line = decoder.decode(data);
        if (line === `OKAY${mark}`) return;
        // 앞 연결이 자료를 보내다 떠났으면 첫 말에는 답 대신 FAIL이 온다. 다시 묻는다
        if (line.startsWith('FAIL')) break;
      }
    }
    throw new Silent('cannot get in step');
  }

  async #data(command) {
    await this.#limited(this.#device.transferOut(this.#out, encoder.encode(command)), REPLY_TIMEOUT);
    const { word, text } = await this.#reply(REPLY_TIMEOUT);
    if (word !== 'DATA') throw new Silent('expected data');
    return parseInt(text, 16);
  }

  /** blob을 파티션(또는 설치 모드의 image@자리)에 쓴다. sent에는 지금까지 보낸 크기를 준다 */
  async write(target, blob, sent = () => {}) {
    const size = await this.#data(`download:${blob.size.toString(16).padStart(8, '0')}`);
    if (size !== blob.size) throw new Silent(`asked for ${size} of ${blob.size} bytes`);
    for (let at = 0; at < size; at += CHUNK) {
      const piece = await blob.slice(at, at + CHUNK).arrayBuffer();
      await this.#limited(this.#device.transferOut(this.#out, piece), WRITE_TIMEOUT);
      sent(Math.min(at + CHUNK, size));
    }
    await this.#reply(WRITE_TIMEOUT);
    await this.command(`flash:${target}`, WRITE_TIMEOUT);
  }

  /** 태블릿이 준비해 둔 것을 받는다 */
  async upload() {
    const size = await this.#data('upload');
    const all = new Uint8Array(size);
    for (let at = 0; at < size;) {
      const { data } = await this.#limited(this.#device.transferIn(this.#in, size - at), REPLY_TIMEOUT);
      all.set(new Uint8Array(data.buffer, data.byteOffset, data.byteLength), at);
      at += data.byteLength;
    }
    await this.#reply(REPLY_TIMEOUT);
    return all;
  }
}

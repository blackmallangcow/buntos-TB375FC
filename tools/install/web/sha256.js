// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// 나눠 넣는 SHA-256(FIPS 180-4). 브라우저의 crypto.subtle.digest는 자료를 한 번에 메모리에 올려야 해서 1GB짜리 이미지에
// 쓰지 못한다.

const primes = n => {
  const found = [];
  for (let i = 2; found.length < n; i++) if (found.every(p => i % p)) found.push(i);
  return found;
};
const fraction = x => ((x - Math.floor(x)) * 2 ** 32) | 0;
const K = Int32Array.from(primes(64), p => fraction(Math.cbrt(p)));
const W = new Int32Array(64);
const START = primes(8).map(p => fraction(Math.sqrt(p)));

export class Sha256 {
  #h = Int32Array.from(START);
  #rest = new Uint8Array(64);
  #kept = 0;
  #length = 0;

  /** @param {Uint8Array} data */
  update(data) {
    this.#length += data.length;
    let at = 0;
    if (this.#kept) {
      at = Math.min(64 - this.#kept, data.length);
      this.#rest.set(data.subarray(0, at), this.#kept);
      this.#kept += at;
      if (this.#kept < 64) return this;
      blocks(this.#h, this.#rest, 0, 64);
      this.#kept = 0;
    }
    const end = at + ((data.length - at) & ~63);
    blocks(this.#h, data, at, end);
    this.#rest.set(data.subarray(end));
    this.#kept = data.length - end;
    return this;
  }

  hex() {
    const bits = this.#length * 8;
    const tail = new Uint8Array(this.#kept < 56 ? 64 : 128);
    tail.set(this.#rest.subarray(0, this.#kept));
    tail[this.#kept] = 0x80;
    const view = new DataView(tail.buffer);
    view.setUint32(tail.length - 8, Math.floor(bits / 2 ** 32));
    view.setUint32(tail.length - 4, bits >>> 0);
    blocks(this.#h, tail, 0, tail.length);
    return Array.from(this.#h, x => (x >>> 0).toString(16).padStart(8, '0')).join('');
  }
}

/** d의 at부터 end까지(64의 배수)를 h에 섞는다 */
function blocks(h, d, at, end) {
  const w = W;
  const k = K;
  for (; at < end; at += 64) {
    for (let i = 0, p = at; i < 16; i++, p += 4) {
      w[i] = (d[p] << 24) | (d[p + 1] << 16) | (d[p + 2] << 8) | d[p + 3];
    }
    for (let i = 16; i < 64; i++) {
      const x = w[i - 15] | 0;
      const y = w[i - 2] | 0;
      const s0 = ((x >>> 7) | (x << 25)) ^ ((x >>> 18) | (x << 14)) ^ (x >>> 3);
      const s1 = ((y >>> 17) | (y << 15)) ^ ((y >>> 19) | (y << 13)) ^ (y >>> 10);
      w[i] = (((w[i - 16] + s0) | 0) + ((w[i - 7] + s1) | 0)) | 0;
    }
    let a = h[0] | 0;
    let b = h[1] | 0;
    let c = h[2] | 0;
    let dd = h[3] | 0;
    let e = h[4] | 0;
    let f = h[5] | 0;
    let g = h[6] | 0;
    let hh = h[7] | 0;
    for (let i = 0; i < 64; i++) {
      const s1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7));
      const t1 = (((((hh + s1) | 0) + (g ^ (e & (f ^ g)))) | 0) + ((k[i] + w[i]) | 0)) | 0;
      const s0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
      const t2 = (s0 + ((a & b) | (c & (a | b)))) | 0;
      hh = g;
      g = f;
      f = e;
      e = (dd + t1) | 0;
      dd = c;
      c = b;
      b = a;
      a = (t1 + t2) | 0;
    }
    h[0] += a;
    h[1] += b;
    h[2] += c;
    h[3] += dd;
    h[4] += e;
    h[5] += f;
    h[6] += g;
    h[7] += hh;
  }
}

/** Blob 전체의 해시. read에는 지금까지 읽은 크기를 준다 */
export async function sha256(blob, read = () => {}) {
  const PIECE = 4 << 20;
  const hash = new Sha256();
  for (let at = 0; at < blob.size; at += PIECE) {
    hash.update(new Uint8Array(await blob.slice(at, at + PIECE).arrayBuffer()));
    read(Math.min(at + PIECE, blob.size));
  }
  return hash.hex();
}

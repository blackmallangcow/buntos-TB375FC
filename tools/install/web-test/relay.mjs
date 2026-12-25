// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// 브라우저의 navigator.usb를 Node의 태블릿(tablet.mjs)에 잇는다. Playwright의 page를 받는다.

/** navigator.usb를 Node의 가짜 태블릿에 잇는다. 브라우저 안에서 돈다 */
function relay() {
  const bytes = text => Uint8Array.from(atob(text), c => c.charCodeAt(0));
  const text = data => {
    let s = '';
    for (let i = 0; i < data.length; i += 32768) s += String.fromCharCode(...data.subarray(i, i + 32768));
    return btoa(s);
  };
  const call = async (id, name, ...args) => {
    const r = await window.__usb(id, name, ...args);
    if (r?.error) throw new DOMException(r.error, r.name);
    return r;
  };
  const devices = new Map();
  const device = ({ id, serialNumber }) => {
    if (!devices.has(id)) {
      devices.set(id, {
        serialNumber,
        configuration: null,
        open: () => call(id, 'open'),
        close: () => call(id, 'close'),
        claimInterface: n => call(id, 'claimInterface', n),
        async selectConfiguration() {
          this.configuration = await call(id, 'configuration');
        },
        transferOut: async (end, data) => call(id, 'transferOut', end, text(new Uint8Array(data.buffer ?? data))),
        async transferIn(end, length) {
          const r = await call(id, 'transferIn', end, length);
          return { status: r.status, data: new DataView(bytes(r.data).buffer) };
        },
      });
    }
    return devices.get(id);
  };
  const usb = new EventTarget();
  usb.requestDevice = async ({ filters }) => {
    if (filters[0].classCode !== 0xff) throw new TypeError('filters');
    const found = await window.__usb(null, 'request');
    if (!found) throw new DOMException('No device selected.', 'NotFoundError');
    return device(found);
  };
  window.__event = (type, found) => usb.dispatchEvent(Object.assign(new Event(type), { device: device(found) }));
  Object.defineProperty(navigator, 'usb', { value: usb });
}

/** usb가 거짓이면 WebUSB가 없는 브라우저로 만든다 */
export async function connectUsb(page, usb = true) {
  const ports = [];
  let now = null;
  await page.exposeFunction('__usb', async (id, name, ...args) => {
    if (id === null) return now;
    const port = ports[id];
    try {
      if (name === 'configuration') {
        await port.selectConfiguration();
        return port.configuration;
      }
      if (name === 'transferOut') return await port.transferOut(args[0], Buffer.from(args[1], 'base64'));
      if (name === 'transferIn') {
        const { status, data } = await port.transferIn(...args);
        return { status, data: Buffer.from(data.buffer).toString('base64') };
      }
      return await port[name](...args) ?? null;
    } catch (e) {
      return { error: e.message, name: e.name };
    }
  });
  if (usb) await page.addInitScript(relay);
  else await page.addInitScript(() => delete Navigator.prototype.usb);
  /** 태블릿을 꽂는다. known이면 앞서 허락한 장치라 브라우저가 알린다 */
  page.plug = async (face, known = false) => {
    ports.push(face.plug());
    now = { id: ports.length - 1, serialNumber: face.serial };
    if (known) await page.evaluate(d => window.__event('connect', d), now);
  };
}

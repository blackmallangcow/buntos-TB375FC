// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// 시험에 쓰는 이미지와 순정 파일, 그것에 맞는 release.json

import { createHash, randomBytes } from 'node:crypto';

export const MiB = 1 << 20;
export const digest = data => createHash('sha256').update(data).digest('hex');
export const known = (data, release = '16.0.20.091') => ({ size: data.length, sha256: digest(data), release });

export const IMAGE = randomBytes(40 * MiB + 12345);
export const BOOT = randomBytes(3 * MiB);
export const VENDOR = randomBytes(MiB);
export const DTBO = randomBytes(100_000);

export const RELEASE = {
  version: '1.0.6',
  board: 'tb375fc',
  device: 'Xiaoxin Pad Pro 12.7 (TB375FC)',
  guide: 'https://example.org/guide',
  products: { P98300DA2: { model: 'TB375FC', tried: true }, P98300DA1: { model: 'TB373FU', tried: false } },
  slot: 'b',
  android_slot: 'a',
  partitions: { boot_b: 64 * MiB, vendor_boot_b: 64 * MiB, dtbo_b: 8 * MiB },
  root_gib: 80,
  boot: { partition: 'boot_b', file: 'boot.img', size: BOOT.length, sha256: digest(BOOT) },
  stock: {
    vendor_boot_b: { file: 'vendor_boot.img', images: [known(VENDOR)] },
    dtbo_b: { file: 'dtbo.img', images: [known(DTBO)] },
  },
  image: { name: '20261225-e2a9764', url: 'https://example.org/root.zst', size: IMAGE.length, sha256: digest(IMAGE) },
};

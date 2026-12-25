// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// 부트로더에서 읽은 값과 사용자가 고른 파일이 설치해도 되는 것인지 본다. 기준은 모두 release.json에서 온다
// (tools/install/build-site.py가 보드 설명과 buntos-flash의 표에서 만든다).

const GIB = 1 << 30;
// 저장 장치에서 userdata가 아닌 파티션의 크기(GiB). TB375FC 128GB의 실측: 전체 119.2, 나누기 전 userdata 108.2
const OTHER_GIB = 11;

/** LK는 크기를 0x 없이도 준다 */
const hex = v => (/^(0x)?[0-9a-f]+$/i.test(v ?? '') ? parseInt(v, 16) : null);

/** 판정에 쓰는 값만 하나씩 묻는다. getvar:all은 일련번호 같은 식별 값도 내므로 쓰지 않는다 */
export async function readTablet(fb, release) {
  const facts = { sizes: {} };
  for (const [key, name] of [
    ['product', 'product'],
    ['userspace', 'is-userspace'],
    ['unlocked', 'unlocked'],
    ['hardware', 'hwboardid'],
    ['successful', `slot-successful:${release.android_slot}`],
    ['unbootable', `slot-unbootable:${release.android_slot}`],
    ['retry', `slot-retry-count:${release.android_slot}`],
  ]) facts[key] = await fb.getvar(name);
  facts.download = hex(await fb.getvar('max-download-size'));
  facts.userdata = hex(await fb.getvar('partition-size:userdata'));
  for (const part of Object.keys(release.partitions)) {
    facts.sizes[part] = hex(await fb.getvar(`partition-size:${part}`));
  }
  // 예: MT8792_8+128_27 (메모리 8GB, 저장 공간 128GB)
  facts.storage = Number(facts.hardware?.match(/_\d+\+(\d+)_/)?.[1]) || null;
  return facts;
}

/** 설치할 수 없으면 까닭을, 있으면 null을 준다 */
export function judgeTablet(facts, release) {
  if (facts.userspace === 'yes') return { why: 'fastbootd' };
  const model = release.products[facts.product];
  if (!model) {
    const known = Object.values(release.products).filter(m => m.tried).map(m => m.model).join(', ');
    return { why: 'unknown', product: facts.product, known };
  }
  if (!model.tried) return { why: 'untried', model: model.model };
  if (facts.unlocked !== 'yes') return { why: 'locked' };
  if (facts.storage && facts.userdata && release.root_gib) {
    // LK는 새로 만든 파티션의 크기를 답하지 않는다. userdata가 줄어 있는지로 안다
    const whole = (facts.storage * 1e9) / GIB - OTHER_GIB;
    if (facts.userdata / GIB < whole - release.root_gib / 2) return { why: 'already' };
  }
  // 안드로이드가 켜질 수 있는 슬롯에 남아 있지 않으면, buntOS 자리에 있는 안드로이드를 덮어쓰게 된다
  const android = facts.unbootable !== 'yes' && (facts.successful === 'yes' || Number(facts.retry) > 0);
  if (!android) return { why: 'slot', slot: release.android_slot };
  for (const [part, size] of Object.entries(release.partitions)) {
    if (facts.sizes[part] !== size) return { why: 'layout', part, size: facts.sizes[part] };
  }
  if (!(facts.download >= Math.max(...Object.values(release.partitions)))) {
    return { why: 'layout', part: 'max-download-size', size: facts.download };
  }
  return null;
}

/** 폴더에서 고른 파일들 가운데 순정 이미지를 찾는다. { files: {파티션: File} } 또는 { why, name } */
export async function checkStock(files, release, hash) {
  const found = {};
  const releases = [];
  for (const [part, { file: name, images }] of Object.entries(release.stock)) {
    const same = files.filter(f => f.name === name);
    if (!same.length) return { why: 'missing', name };
    for (const f of same) {
      if (!images.some(i => i.size === f.size)) continue;
      const sha256 = await hash(f);
      const image = images.find(i => i.size === f.size && i.sha256 === sha256);
      if (!image) continue;
      found[part] = f;
      releases.push(image.release);
      break;
    }
    if (!found[part]) return { why: 'other', name };
  }
  if (new Set(releases).size > 1) return { why: 'mixed' };
  return { files: found };
}

/** 이미지가 이 판의 것인지. 맞으면 null */
export async function checkImage(file, want, hash, read) {
  if (file.size !== want.size) return 'size';
  return (await hash(file, read)) === want.sha256 ? null : 'hash';
}

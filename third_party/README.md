<!-- SPDX-FileCopyrightText: 2026 buntOS contributors -->
<!-- SPDX-License-Identifier: CC-BY-SA-4.0 -->

# 고쳐 쓰는 외부 크레이트

업스트림에 아직 고침이 없는 외부 크레이트를 고쳐 쓴다. 작업 공간의 `Cargo.toml`이 `[patch.crates-io]`로 이 사본을 쓰게 한다. 업스트림이 고치면 사본과 패치 항목을 지운다.

## smithay 0.7.0

- 사본: `smithay/`는 crates.io의 smithay 0.7.0 그대로다(업스트림 커밋 a166cf4c94b5, `smithay/.cargo_vcs_info.json`). 레지스트리 표시 파일 `.cargo-ok`는 뺐고, 저장소의 무시 규칙에 걸리는 `Cargo.toml.orig`(`*.orig`)와 `Cargo.lock`(smithay의 `.gitignore`)은 커밋되지 않는다. 둘 다 빌드에 쓰이지 않는다. 라이선스는 MIT(`smithay/LICENSE.txt`)다.
- 고침: `smithay-layer-ceil.patch`와 `smithay-drm-damage-transform.patch` 둘이다. 고칠 때는 사본에 바로 고치고 패치를 다시 만든다(레지스트리의 원본과 `diff -u`). 업스트림에서 가져온 고침은 업스트림 커밋의 패치 그대로 둔다.
- 까닭: layer-shell 표면을 놓는 `LayerMap`은 출력의 논리 크기를 반올림하고, 창을 놓는 `Space::output_geometry`는 올림한다. 물리 너비를 배율로 나눈 값이 정수가 아니면 layer 표면이 마지막 물리 픽셀 한 줄을 덮지 못한다. 업스트림 이슈 [Smithay/smithay#1650](https://github.com/Smithay/smithay/issues/1650)(2025-01-27, 고침 없음)과 같다.
  - 2026-11-30 TB375FC(2944×1840, 225%): 2944 ÷ 2.25 = 1308.4다. 배경화면과 메뉴 막대가 논리 1308(물리 2943)로 놓여, 오른쪽 끝 한 줄에 컴포지터의 그라데이션(위쪽이 파랑)이 보였다. 최대화한 창은 1309로 놓여 덮었다. 시험 VM(2944×1840, 225%, 그림 배경화면)에서 같게 재현했다.
- 고친 뒤: `LayerMap`도 올림해 1309로 놓는다. 출력 밖으로 넘치는 1.25 물리 픽셀(1309 × 2.25 = 2945.25)은 잘려 보이지 않는다.
- 업그레이드: smithay를 올릴 때 업스트림이 #1650을 고쳤으면 이 사본과 패치 항목을 지운다. 아니면 새 판에 패치를 다시 얹는다.

### 돌린 화면의 FB_DAMAGE_CLIPS (`smithay-drm-damage-transform.patch`)

- 업스트림 커밋 [298ebc9](https://github.com/Smithay/smithay/commit/298ebc9aafd3894e1ff819af224da4902d5a6e0c)(2026-06-01, [Smithay/smithay#1651](https://github.com/Smithay/smithay/issues/1651)의 고침)을 0.7.0에 그대로 얹었다. 0.7.0 뒤에 들어가 아직 crates.io 판에 없다.
- 까닭: `DrmCompositor`가 평면의 `FB_DAMAGE_CLIPS`에 렌더 손상을 출력 회전 그대로 넘겼다. 이 속성은 프레임버퍼 좌표여야 한다. 손상 영역만 다시 읽는 드라이버에서는 돌린 화면의 일부만 바뀐다.
  - 2026-12-09 TB375FC: DisplayLink 독(EVDI)의 세로 모니터를 270°로 돌리자 화면의 아래 일부만 새로 그려지고 나머지는 돌리기 전 화면이 남았다. 프레임버퍼는 다 돌아가 있었다(직접 읽어 확인). EVDI와 DisplayLinkManager는 손상 영역만 USB로 보낸다.
- 업그레이드: smithay를 0.7.0보다 새 판으로 올리면 이 고침이 들어 있으므로 패치 항목을 지운다.

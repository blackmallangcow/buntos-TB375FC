#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 복구 화면의 부분 글꼴을 Pretendard에서 만든다. 사람이 글을 바꿀 때 한 번 돌리고 결과를 저장소에 넣는다.
# 사용법: python3 -I recovery/fonts/mkfont.py <Pretendard-*.otf가 있는 디렉터리>
#   필요: fontTools (pip install fonttools, Debian python3-fonttools). Pretendard 1.3.9의 정적 OTF
#   (Regular, Medium, SemiBold, Bold). 이미지의 fonts-pretendard와 같은 판이다.
#
# 담는 글자: ASCII 인쇄 문자 전부(날짜, 번호, 서브볼륨 이름, 기기가 낸 까닭이 ASCII다)와 src/text.rs의 문자열 상수에
# 나오는 글자. 글꼴은 initramfs에 들어가므로 작게 둔다(전체는 굵기 하나에 1.5MB).
#
# 이름을 바꾸는 까닭: Pretendard는 SIL OFL 1.1이고 "Pretendard"(와 Adobe의 "Source")가 예약 글꼴 이름이다. 글자를 덜어
# 낸 것은 OFL의 "Modified Version"이라 예약 이름을 쓸 수 없다(OFL 3항). 그래서 가족 이름을 "Bunt Recovery Sans"로
# 바꾸고, 저작권 줄(이름 0번)과 라이선스 줄(13, 14번)은 그대로 둔다. 라이선스 전문은 저장소의 LICENSES/OFL-1.1.txt.
import re
import sys
from pathlib import Path

from fontTools import cffLib, subset
from fontTools.ttLib import TTFont

HERE = Path(__file__).resolve().parent
TEXT = HERE.parent / 'src' / 'text.rs'
FAMILY = 'Bunt Recovery Sans'
PS_FAMILY = 'BuntRecoverySans'
WEIGHTS = ['Regular', 'Medium', 'SemiBold', 'Bold']
# 원본에서 그대로 두는 이름: 저작권, 제작사, 디자이너, 설명, 주소, 라이선스. 상표 줄(7)은 예약 이름을 담아 뺀다
KEEP_NAMES = {0, 8, 9, 11, 12, 13, 14}


def text_chars():
    """src/text.rs의 문자열 상수에 나오는 글자. 주석의 글자는 넣지 않는다"""
    src = TEXT.read_text(encoding='utf-8')
    chars = set()
    for lit in re.findall(r'"((?:[^"\\]|\\.)*)"', src):
        chars.update(lit)
    return chars


def rename(font, weight):
    name = font['name']
    old = {(r.platformID, r.platEncID, r.langID, r.nameID): r.toUnicode() for r in name.names}
    version = old.get((3, 1, 0x409, 5), 'Version 1.309')
    number = re.search(r'\d+\.\d+', version).group(0)
    name.names = []
    for (plat, enc, lang, nid), value in old.items():
        if nid in KEEP_NAMES:
            name.setName(value, nid, plat, enc, lang)
    ps = f'{PS_FAMILY}-{weight}'
    # Windows 영어 이름만 둔다. 1·2번은 RIBBI 규칙 대신 16·17번과 같은 값을 쓴다(화면 프로그램만 읽는다)
    for nid, value in {
        1: FAMILY, 2: weight, 3: f'{number};buntOS;{ps}', 4: f'{FAMILY} {weight}', 5: version, 6: ps,
        16: FAMILY, 17: weight,
    }.items():
        name.setName(value, nid, 3, 1, 0x409)
    cff = font['CFF '].cff
    cff.fontNames = [ps]
    top = cff.topDictIndex[0]
    top.FullName = f'{FAMILY} {weight}'
    top.FamilyName = FAMILY
    # CID 글꼴이라 글꼴 사전(FDArray)마다 이름이 하나씩 더 있다
    for fd in getattr(top, 'FDArray', []):
        if hasattr(fd, 'FontName'):
            fd.FontName = ps
    # Notice에는 상표 문장이 있어 저작권 줄로 바꾼다
    top.Notice = old.get((3, 1, 0x409, 0), '')
    # 문자열 표에 옛 이름이 남지 않게 새로 만든다. 저장할 때 쓰는 문자열만 다시 들어간다
    cff.strings = cffLib.IndexedStrings()
    top.strings = cff.strings


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__ or '사용법: mkfont.py <Pretendard 디렉터리>')
    src = Path(sys.argv[1])
    chars = {chr(c) for c in range(0x20, 0x7F)} | text_chars()
    for weight in WEIGHTS:
        font = TTFont(src / f'Pretendard-{weight}.otf')
        # 바뀐 곳(2026-12-12): 저장할 때 head의 고친 시각을 지금으로 바꾸지 않고 원본 것을 둔다. 같은 글과 같은 원본이면
        # 바이트까지 같은 글꼴이 나와, 글을 고친 커밋에서 글꼴이 바뀐 까닭이 글자뿐인지 볼 수 있다
        font.recalcTimestamp = False
        opts = subset.Options()
        # 화면 프로그램(fontdue)은 모양 다듬기와 GPOS 커닝을 하지 않는다. 배치 표를 다 뺀다
        opts.layout_features = []
        opts.drop_tables += ['GSUB', 'GPOS', 'GDEF', 'meta', 'DSIG']
        opts.name_IDs = ['*']
        opts.name_languages = ['*']
        opts.notdef_outline = True
        opts.desubroutinize = False
        sub = subset.Subsetter(opts)
        sub.populate(unicodes=sorted(ord(c) for c in chars))
        sub.subset(font)
        rename(font, weight)
        out = HERE / f'{PS_FAMILY}-{weight}.otf'
        font.save(out)
        missing = sorted(c for c in chars if ord(c) not in font.getBestCmap())
        print(f'{out.name}: {out.stat().st_size} bytes, {len(chars)} characters'
              + (f', missing {"".join(missing)!r}' if missing else ''))


if __name__ == '__main__':
    main()

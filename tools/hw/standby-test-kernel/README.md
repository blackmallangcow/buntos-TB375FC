<!-- SPDX-FileCopyrightText: 2026 buntOS contributors -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 대기전력 시험 커널 (#56)

시험에만 쓰는 패치 둘이다. `kernel/tb375fc/patches/series`에 넣지 않는다. 기기 판 위에 얹어 따로 빌드하고, 재고 나면 이전 커널로 되돌린다.

- `9001`: `/sys/module/mtk_pm_domains/parameters/test_sleep_off`를 `Y`로 두면, 다음 잠자기부터 패치 0188이 늘 켜 둔 도메인(mm-infra, dis0·dis1·ovl0·ovl1)을 genpd가 잠든 동안 끌 수 있다. 그동안 HW voter 도메인의 켜기·끄기 결과와 voter 레지스터를 커널 기록에 `test #56`으로 남긴다. 0188에 적힌 대로 깬 뒤 화면이 회색으로 남고 곧 다시 켜질 수 있다. 측정이 끝나면 다시 켠다.
- `9002`: 클럭 debugfs의 `clk_prepare_enable`에 쓸 수 있게 한다. 쓰는 드라이버가 없는데 켜져 있는 PLL(`clk_ignore_unused`가 남긴 것)을 `1`, `0` 차례로 써서 끈다.

`tools/hw/standby-measure`의 `plls-off`와 `display-off`가 이 둘을 쓴다. `display-off`는 맨 끝 구간이어야 한다.

```
standby-measure --setups base,display-off:60
```

2026-12-15 3차 측정에서 `plls-off`는 PLL을 끄지 못했다(쓴 뒤에도 clk_summary가 켜짐). `display-off`는 20분 잔 뒤 깨다가 SSPM이 다시 켰다. 그래서 도구 v4는 그 구간 동안 콘솔을 잠들지 않게 해 커널 기록이 pstore에 남게 하고, 다음 부팅 첫머리에 게이지를 읽는다.

빌드는 커널 README의 차례와 같다. 다만 패치가 바뀌었으므로 `build.sh kernel`이 아니라 `build.sh all`이다. 기기 판 커밋에 두 패치를 series 끝에 붙인 로컬 커밋을 만들어 빌드하고, 그 커밋은 올리지 않는다.

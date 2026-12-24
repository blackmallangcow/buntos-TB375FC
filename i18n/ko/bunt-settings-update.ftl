# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

## 소프트웨어 업데이트 페이지 (settings/src/pages/update.rs)

page-update = 소프트웨어 업데이트
page-update-keywords = 업데이트 업그레이드 새 버전 보안 패치 커널 되돌리기 복원 update upgrade security patch kernel rollback restore

# 맨 위 카드: 지금 상태
update-checking = 업데이트를 확인하는 중…
update-available = 업데이트가 있습니다
update-needs-restart = 설치한 뒤 다시 시작해야 합니다
update-now = 지금 업데이트
update-none = 최신 상태입니다
# 앱과 시스템 부품의 업데이트는 남아 있을 때
update-none-buntos = buntOS는 최신 상태입니다
update-last-check = 마지막 확인: { $when }
update-check = 지금 확인
update-check-again = 다시 확인
update-check-failed = 업데이트를 확인하지 못했습니다
update-install-failed = 업데이트를 설치하지 못했습니다
update-kernel-failed = 커널을 설치하지 못했습니다
update-parts-failed = 앱과 시스템 부품을 업데이트하지 못했습니다
update-retry = 다시 시도
update-broken = 아직 업데이트할 수 없습니다
update-broken-description = 저장소의 패키지가 서로 맞지 않아, 지금 업데이트하면 buntOS가 지워집니다. 며칠 뒤에 다시 확인하십시오.

# 도는 중
update-preparing = 설치를 준비하는 중…
update-waiting = 다른 설치가 끝나기를 기다리는 중…
update-authorizing = 관리자 인증을 기다리는 중…
update-downloading = 내려받는 중…
update-installing = 설치하는 중…
update-kernel-downloading = 커널을 내려받는 중…
update-kernel-installing = 커널을 설치하는 중…
update-parts-downloading = 앱과 시스템 부품을 내려받는 중…
update-parts-installing = 앱과 시스템 부품을 설치하는 중…
update-progress-size = { $size } 중 { $percent }%
update-progress-percent = { $percent }%
update-keep-power = 끝날 때까지 전원을 끄지 마십시오.

# 바뀌는 것
# 이 기기의 파일을 담은 꾸러미만 빠져 있을 때
update-buntos-device = 이 기기용 시스템 파일
update-parts-title = 앱과 시스템 부품
update-parts-now = 업데이트
update-parts-broken = 저장소의 패키지가 아직 서로 맞지 않습니다. 며칠 뒤에 다시 확인하십시오.
update-parts-count = { $count }개
update-parts-security = { $count }개 · 보안 고침 { $security }개 포함
update-details = 자세히…
update-details-security = 보안
update-details-removals = 지워질 것
update-kernel-row = 커널 (하드웨어 드라이버)
update-kernel-change = #{ $from } → #{ $to }

# 커널이 들어 있거나 지울 것이 있을 때만 묻는다
update-kernel-title = 커널도 함께 바뀝니다
update-kernel-only-title = 커널이 바뀝니다
# $key는 기기가 알려 준, 복구 화면을 여는 키다
update-kernel-description =
    다시 시작했는데 켜지지 않으면, 전원을 끈 뒤 { $key ->
        [volume-up] 음량 위
       *[volume-down] 음량 아래
    } 키를 누른 채 켜고 “이전 커널로 켜기”를 고르십시오.
update-without-kernel = 커널 빼고 업데이트
update-removals = 업데이트하면 { $count }개가 지워집니다
update-confirm = 업데이트

# 되돌리기
update-rollback-title = 이전 상태로 되돌리기
update-rollback-description = 내 파일은 그대로 두고 앱과 시스템만 되돌립니다.
update-rollback-description-home = 앱과 시스템, 내 파일을 모두 되돌립니다.
update-rollback = 되돌리기…
update-rollback-question = 언제로 되돌리겠습니까?
# 시점의 설명은 "buntOS, 커널 #395, 그 밖의 10개 업데이트 전"처럼 만든다. $list는 update-change-*를
# update-clause-separator로, 업데이트한 것의 이름은 update-list-separator로, 설치·제거한 것의 이름은 update-and로 잇는다
update-point-before = { $list } 전
update-point-no-kernel = 이때의 커널이 남아 있지 않아 되돌릴 수 없습니다.
update-change-updated = { $names } 업데이트
update-change-installed = { $names } 설치
update-change-removed = { $names } 제거
update-kernel = 커널 #{ $build }
update-parts = 앱과 시스템 부품 { $count }개
update-others = 그 밖의 { $count }개
update-apps = 앱 { $count }개
update-list-separator = { ", " }
update-clause-separator = { ", " }
update-and = ·
update-kernel-only = 커널만
update-rollback-note = 그 뒤에 설치한 앱과 바꾼 시스템 설정은 사라집니다. 내 파일과 계정은 그대로입니다.
update-rollback-note-home = 그 뒤에 설치한 앱과 바꾼 시스템 설정은 사라지고, 내 파일과 계정도 그때로 돌아갑니다.
update-rollback-note-kernel = 앱과 시스템 설정은 그대로입니다.
update-recovery-note =
    설정을 열 수 없을 때는 { $key ->
        [volume-up] 음량 위
       *[volume-down] 음량 아래
    } 키를 누른 채 켜면 복구 화면에서도 되돌릴 수 있습니다.
update-rollback-confirm = 되돌리기

# 다시 시작
update-restart-updates = 다시 시작하면 끝납니다
update-restart-kernel = 다시 시작하면 커널이 바뀝니다
update-restart-rollback = 다시 시작하면 되돌리기가 끝납니다
update-restart-rollback-note = 그 전에 설치하는 앱과 바꾸는 시스템 설정은 사라집니다.
update-restart = 다시 시작…
update-restart-title = 지금 다시 시작하겠습니까?
update-restart-confirm = 다시 시작

# 자동 확인
update-automatic = 자동으로 업데이트 확인
update-automatic-description = 하루에 한 번 확인하고, 새 업데이트가 있으면 알림을 보냅니다.

# 시각. 날짜와 시각의 꼴은 glib(strftime)의 것이다
update-when = { $day } { $time }
update-today = 오늘
update-yesterday = 어제
update-day-format = %-m월 %-d일
update-day-year-format = %Y년 %-m월 %-d일
update-time-format-12h = %p %-I:%M
update-time-format-24h = %H:%M

# 실패한 까닭
update-failure-network = 인터넷 연결을 확인하십시오.
update-failure-lock = 다른 프로그램이 패키지를 설치하고 있습니다. 끝난 뒤 다시 시도하십시오.
update-failure-space = 저장 공간이 모자랍니다.
update-failure-free-space = 저장 공간이 { $size } 더 있어야 합니다.
update-failure-battery = 배터리가 { $percent }%보다 적습니다. 충전기를 연결한 뒤 다시 시도하십시오.
update-failure-mismatch = 저장소의 패키지가 아직 서로 맞지 않습니다. 나중에 다시 확인하십시오.
update-failure-corrupt = 내려받은 패키지가 손상되었습니다. 다시 시도하십시오.
update-failure-service = 업데이트 서비스(PackageKit)를 찾지 못했습니다.
update-failure-not-authorized = 관리자만 할 수 있습니다.
update-failure-pending = 이미 되돌렸습니다. 다시 시작한 뒤 하십시오.
update-failure-kernel-gone = 이전 커널이 그 사이에 바뀌었습니다. 다시 확인하십시오.
update-failure-details = 오류: { $error }
update-rollback-error = 되돌리지 못했습니다. { $reason }
update-previous-kernel-error = 커널을 바꾸지 못했습니다. { $reason }
update-restart-error = 다시 시작하지 못했습니다: { $error }

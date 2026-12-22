# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

## 소프트웨어 업데이트 페이지 (settings/src/pages/update.rs)

page-update = 소프트웨어 업데이트
page-update-keywords = 업데이트 업그레이드 새 버전 보안 패치 커널 되돌리기 복원 update upgrade security patch kernel rollback restore

# 맨 위: 지금 상태
update-checking = 업데이트를 확인하는 중…
update-available = 업데이트가 있습니다
update-none = 최신 상태입니다
update-last-check = 마지막 확인: { $when }
update-check = 지금 확인
update-check-failed = 업데이트를 확인하지 못했습니다
update-install-failed = 업데이트를 설치하지 못했습니다
update-kernel-install-failed = 커널을 설치하지 못했습니다
update-retry = 다시 시도

# 도는 중
update-preparing = 설치를 준비하는 중…
update-waiting = 다른 설치가 끝나기를 기다리는 중…
update-authorizing = 관리자 인증을 기다리는 중…
update-downloading = 내려받는 중…
update-installing = 설치하는 중…
update-progress-size = { $size } 중 { $percent }%
update-progress-percent = { $percent }%
update-keep-power = 끝날 때까지 전원을 끄지 마십시오.

# 업데이트 묶음
update-group = 업데이트
update-buntos-description = 셸, 시스템 설정, AI 에이전트 · 버전 { $version }
update-packages = 패키지 { $count }개
update-packages-security = 보안 업데이트 { $count }개 포함
update-size = { $size } 내려받기
update-details = 자세히…
update-now = 지금 업데이트
update-broken = 저장소의 패키지가 아직 서로 맞지 않아, 지금 업데이트하면 buntOS가 지워집니다. 며칠 뒤에 다시 확인하십시오.
update-details-title = 업데이트할 패키지
update-details-security = 보안
update-details-removals = 지워질 패키지
update-removals-title = 업데이트하면 패키지 { $count }개가 지워집니다
update-removals-confirm = 업데이트

# 커널 묶음
update-kernel-group = 커널
update-kernel = 커널 #{ $build }
update-kernel-current = 지금 커널: #{ $build }
update-kernel-install = 설치…
update-kernel-title = 새 커널 #{ $build } 설치
update-kernel-description = 새 커널로 켜지지 않으면 전원을 끈 뒤 음량 아래 키를 누른 채 켜고 "이전 커널로 켜기"를 고르십시오.
update-kernel-confirm = 설치

# 되돌리기 묶음
update-rollback-group = 되돌리기
update-point = { $when } 상태
update-point-changes = 이 뒤에 바뀐 것: { $list }
update-point-no-kernel = 이때의 커널이 남아 있지 않아 되돌릴 수 없습니다.
update-rollback = 되돌리기…
update-change-buntos = buntOS 업데이트
update-change-kernel = 커널 #{ $build }
update-change-upgraded = 패키지 { $count }개 업데이트
update-change-installed-names = { $names } 설치
update-change-installed-count = 패키지 { $count }개 설치
update-change-removed-names = { $names } 제거
update-change-removed-count = 패키지 { $count }개 제거
update-list-separator = { ", " }
update-previous-kernel = 이전 커널 #{ $build }
update-previous-kernel-use = 이 커널로 바꾸기…
update-recovery-note = 설정을 열 수 없으면 음량 아래 키를 누른 채 켭니다. 복구 화면에서도 되돌릴 수 있습니다.
update-rollback-title = { $when } 상태로 되돌리겠습니까?
update-rollback-home-apart = 그 뒤에 설치하거나 업데이트한 앱과 패키지, 바꾼 시스템 설정이 사라집니다. 내 파일과 계정은 그대로입니다.
update-rollback-home-inside = 그 뒤에 설치하거나 업데이트한 앱과 패키지, 바꾼 시스템 설정이 사라집니다. 내 파일과 계정도 그때로 돌아갑니다.
update-rollback-kernel = 커널도 이전 커널(#{ $build })로 바뀝니다.
update-rollback-confirm = 되돌리기
update-previous-kernel-title = 이전 커널(#{ $build })로 바꾸겠습니까?
update-previous-kernel-keeps = 지금 커널(#{ $build })은 이전 커널로 남습니다.
update-previous-kernel-confirm = 바꾸기

# 다시 시작
update-restart-updates = 다시 시작하면 업데이트가 끝납니다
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

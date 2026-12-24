# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

## 软件更新页面（settings/src/pages/update.rs）

page-update = 软件更新
page-update-keywords = 更新 升级 新版本 安全补丁 内核 恢复 还原 update upgrade security patch kernel rollback restore

# 顶部卡片：当前状态
update-checking = 正在检查更新…
update-available = 有可用更新
update-needs-restart = 安装后需要重新启动
update-now = 立即更新
update-none = 已是最新版本
# 앱과 시스템 부품의 업데이트는 남아 있을 때
update-none-buntos = buntOS 已是最新版本
update-last-check = 上次检查：{ $when }
update-check = 立即检查
update-check-again = 重新检查
update-check-failed = 无法检查更新
update-install-failed = 无法安装更新
update-kernel-failed = 无法安装内核
update-parts-failed = 无法更新应用和系统组件
update-retry = 重试
update-broken = 暂时无法更新
update-broken-description = 软件源中的软件包互不匹配，现在更新会移除 buntOS。请过几天再检查。

# 进行中
update-preparing = 正在准备安装…
update-waiting = 正在等待其他安装完成…
update-authorizing = 正在等待管理员认证…
update-downloading = 正在下载…
update-installing = 正在安装…
update-kernel-downloading = 正在下载内核…
update-kernel-installing = 正在安装内核…
update-parts-downloading = 正在下载应用和系统组件…
update-parts-installing = 正在安装应用和系统组件…
update-progress-size = { $size } 的 { $percent }%
update-progress-percent = { $percent }%
update-keep-power = 完成之前请勿关闭电源。

# 卡片下部：会改变的内容
# 기기 파일의 꾸러미가 아직 없어 buntOS의 새 판과 따로 깔 때
update-buntos-device = 此设备的系统文件
update-parts-title = 应用和系统组件
update-parts-now = 更新
update-parts-broken = 软件源中的软件包尚未互相匹配。请过几天再检查。
update-parts-count = { $count } 个
update-parts-security = { $count } 个 · 包括 { $security } 个安全修复
update-details = 详细信息…
update-details-security = 安全
update-details-removals = 将被移除
update-kernel-row = 内核（硬件驱动程序）
update-kernel-change = #{ $from } → #{ $to }

# 仅在包含内核或有内容会被移除时询问
update-kernel-title = 内核也会一起更换
update-kernel-only-title = 内核将会更换
# $key 是设备提供的、用于打开恢复画面的按键
update-kernel-description =
    如果重新启动后无法开机，请关闭电源，按住{ $key ->
        [volume-up] 音量加
       *[volume-down] 音量减
    }键开机，然后选择“이전 커널로 켜기”（使用以前的内核启动）。
update-without-kernel = 不更新内核
update-removals = 更新会移除 { $count } 个
update-confirm = 更新

# 恢复
update-rollback-title = 恢复到以前的状态
update-rollback-description = 只恢复应用和系统，你的文件保持不变。
update-rollback-description-home = 恢复应用、系统和你的文件。
update-rollback = 恢复…
update-rollback-question = 要恢复到什么时候？
# 说明的形式是“更新 buntOS、内核 #395、其他 10 个之前”。$list 用 update-clause-separator 连接 update-change-*，
# 更新的名称用 update-list-separator 连接，安装和移除的名称用 update-and 连接
update-point-before = { $list }之前
update-point-no-kernel = 当时的内核已不存在，无法恢复到此状态。
update-change-updated = 更新 { $names }
update-change-installed = 安装 { $names }
update-change-removed = 移除 { $names }
update-kernel = 内核 #{ $build }
update-parts = { $count } 个应用和系统组件
update-others = 其他 { $count } 个
update-apps = { $count } 个应用
update-list-separator = 、
update-clause-separator = ，
update-and = 、
update-kernel-only = 仅内核
update-rollback-note = 此后安装的应用和更改的系统设置将会丢失。你的文件和账户保持不变。
update-rollback-note-home = 此后安装的应用和更改的系统设置将会丢失，你的文件和账户也会恢复到当时的状态。
update-rollback-note-kernel = 应用和系统设置保持不变。
update-recovery-note =
    如果无法打开“系统设置”，请按住{ $key ->
        [volume-up] 音量加
       *[volume-down] 音量减
    }键开机，在恢复画面中也可以恢复。
update-rollback-confirm = 恢复

# 重新启动
update-restart-updates = 重新启动后即可完成
update-restart-kernel = 重新启动后将更换内核
update-restart-rollback = 重新启动后即可完成恢复
update-restart-rollback-note = 在此之前安装的应用和更改的系统设置将会丢失。
update-restart = 重新启动…
update-restart-title = 要现在重新启动吗？
update-restart-confirm = 重新启动

# 自动检查
update-automatic = 自动检查更新
update-automatic-description = 每天检查一次，有新的更新时发送通知。

# 时间。日期和时间的格式是 glib（strftime）的格式
update-when = { $day } { $time }
update-today = 今天
update-yesterday = 昨天
update-day-format = %-m月%-d日
update-day-year-format = %Y年%-m月%-d日
update-time-format-12h = %p%-I:%M
update-time-format-24h = %H:%M

# 失败原因
update-failure-network = 请检查互联网连接。
update-failure-lock = 另一个程序正在安装软件包。请在它完成后重试。
update-failure-space = 储存空间不足。
update-failure-free-space = 还需要 { $size } 的储存空间。
update-failure-battery = 电池电量低于 { $percent }%。请连接充电器后重试。
update-failure-mismatch = 软件源中的软件包尚未互相匹配。请稍后再检查。
update-failure-corrupt = 下载的软件包已损坏。请重试。
update-failure-service = 找不到更新服务（PackageKit）。
update-failure-not-authorized = 只有管理员可以执行此操作。
update-failure-pending = 系统已经恢复。请先重新启动。
update-failure-kernel-gone = 以前的内核在此期间已改变。请重新检查。
update-failure-details = 错误：{ $error }
update-rollback-error = 无法恢复。{ $reason }
update-previous-kernel-error = 无法更换内核。{ $reason }
update-restart-error = 无法重新启动：{ $error }

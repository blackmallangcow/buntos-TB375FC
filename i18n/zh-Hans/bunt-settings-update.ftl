# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

## 软件更新页面（settings/src/pages/update.rs）

page-update = 软件更新
page-update-keywords = 更新 升级 新版本 安全补丁 内核 恢复 还原 update upgrade security patch kernel rollback restore

# 顶部：当前状态
update-checking = 正在检查更新…
update-available = 有可用更新
update-none = 已是最新版本
update-last-check = 上次检查：{ $when }
update-check = 立即检查
update-check-failed = 无法检查更新
update-install-failed = 无法安装更新
update-kernel-install-failed = 无法安装内核
update-retry = 重试

# 进行中
update-preparing = 正在准备安装…
update-waiting = 正在等待其他安装完成…
update-authorizing = 正在等待管理员认证…
update-downloading = 正在下载…
update-installing = 正在安装…
update-progress-size = { $size } 的 { $percent }%
update-progress-percent = { $percent }%
update-keep-power = 完成之前请勿关闭电源。

# 更新
update-group = 更新
update-buntos-description = 桌面、系统设置、AI 智能体 · 版本 { $version }
update-packages = { $count } 个软件包
update-packages-security = 包括 { $count } 个安全更新
update-size = 需下载 { $size }
update-details = 详细信息…
update-now = 立即更新
update-broken = 软件源中的软件包尚未互相匹配，现在更新会移除 buntOS。请过几天再检查。
update-details-title = 要更新的软件包
update-details-security = 安全
update-details-removals = 将被移除的软件包
update-removals-title = 更新会移除 { $count } 个软件包
update-removals-confirm = 更新

# 内核
update-kernel-group = 内核
update-kernel = 内核 #{ $build }
update-kernel-current = 当前内核：#{ $build }
update-kernel-install = 安装…
update-kernel-title = 安装新内核 #{ $build }
update-kernel-description = 如果新内核无法启动，请关闭电源，按住音量减键开机，然后选择“이전 커널로 켜기”（使用以前的内核启动）。
update-kernel-confirm = 安装

# 恢复
update-rollback-group = 恢复
update-point = { $when } 的状态
update-point-changes = 此后的更改：{ $list }
update-point-no-kernel = 当时的内核已不存在，无法恢复到此状态。
update-rollback = 恢复…
update-change-buntos = 更新了 buntOS
update-change-kernel = 内核 #{ $build }
update-change-upgraded = 更新了 { $count } 个软件包
update-change-installed-names = 安装了 { $names }
update-change-installed-count = 安装了 { $count } 个软件包
update-change-removed-names = 移除了 { $names }
update-change-removed-count = 移除了 { $count } 个软件包
update-list-separator = 、
update-previous-kernel = 以前的内核 #{ $build }
update-previous-kernel-use = 使用此内核…
update-recovery-note = 如果无法打开“系统设置”，请按住音量减键开机。在恢复画面中也可以恢复。
update-rollback-title = 要恢复到{ $when }的状态吗？
update-rollback-home-apart = 此后安装或更新的应用和软件包以及更改的系统设置将会丢失。你的文件和账户保持不变。
update-rollback-home-inside = 此后安装或更新的应用和软件包以及更改的系统设置将会丢失。你的文件和账户也会恢复到当时的状态。
update-rollback-kernel = 内核也会更换为以前的内核（#{ $build }）。
update-rollback-confirm = 恢复
update-previous-kernel-title = 要更换为以前的内核（#{ $build }）吗？
update-previous-kernel-keeps = 当前内核（#{ $build }）会作为以前的内核保留。
update-previous-kernel-confirm = 更换

# 重新启动
update-restart-updates = 重新启动后即可完成更新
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

# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

menubar-logo = buntOS
# GLib DateTime 格式字符串。12 小时制或 24 小时制在“系统设置”中选择
# %a 在 zh_CN 区域中是“二”这样的一个字，所以前面加“周”
menubar-clock-format-12h = %-m月%-d日 周%a  %p%-I:%M
menubar-clock-format-24h = %-m月%-d日 周%a  %H:%M
menu-about = 关于本系统
menu-settings = 系统设置…
menu-restart = 重新启动…
menu-power-off = 关机…
restart-confirm = 要现在重新启动吗？
power-off-confirm = 要现在关机吗？
dialog-cancel = 取消
# 长按电源键时的菜单以 power-off-confirm 作为标题（macOS 的电源键窗口）
dialog-restart = 重新启动
dialog-power-off = 关机

# 菜单栏中显示的最前面 App 的菜单。$app 是 App 名称
app-menu-about = 关于 { $app }
app-menu-preferences = 设置…
app-menu-quit = 退出 { $app }
app-menu-file = 文件
app-menu-new-window = 新建窗口
app-menu-close = 关闭
app-menu-window = 窗口
app-menu-zoom = 缩放
app-menu-fullscreen-enter = 进入全屏幕
app-menu-fullscreen-leave = 退出全屏幕
app-menu-help = 帮助
app-menu-help-app = { $app } 帮助

network-wired = 已连接到有线网络
network-wireless = 已连接到 Wi-Fi“{ $ssid }”
network-other = 已连接到网络
network-limited = 已连接，但无法访问互联网
network-connecting = 正在连接…
network-disconnected = 未连接到网络

notifications-title = 通知中心
notifications-clear = 全部清除
notifications-empty = 没有新通知
notifications-expand = 显示更多
notifications-collapse = 显示更少
notifications-now = 现在
notifications-minutes-ago = { $minutes } 分钟前
notifications-hours-ago = { $hours } 小时前
# 超过一天的通知的日期。GLib DateTime 格式字符串
notifications-date-format = %-m月%-d日

dock-terminal = 终端
dock-apps = App
# 程序坞 App 图标的快捷菜单（macOS 26 的程序坞菜单）
dock-menu-options = 选项
dock-menu-keep = 在程序坞中保留
dock-menu-remove = 从程序坞中移除
dock-menu-open = 打开
dock-menu-quit = 退出
# 将保留的 App 拖出程序坞时显示在上方。松开即可移除
dock-remove = 移除
launcher-search = 搜索应用程序
launcher-empty = 没有匹配的 App
launcher-category-utilities = 实用工具
launcher-category-developer = 开发者工具
launcher-category-productivity = 效率
launcher-category-creativity = 创意
launcher-category-internet = 互联网
launcher-category-entertainment = 娱乐
launcher-category-games = 游戏
launcher-category-education = 教育与参考
launcher-category-other = 其他
launcher-apps = App
launcher-clipboard = 剪贴板
clipboard-title = 剪贴板历史记录
clipboard-search = 搜索剪贴板历史记录
clipboard-empty = 你拷贝的项目会显示在这里
clipboard-no-match = 没有匹配的项目
clipboard-more = 更多
clipboard-clear = 清除历史记录
clipboard-copy = 拷贝
clipboard-image = 图像
clipboard-item = 剪贴板项目 { $position }
clipboard-allow-title = 要允许剪贴板历史记录吗？
clipboard-allow-description = 你可以在这里再次选择拷贝过的项目。剪贴板中可能出现敏感信息。历史记录只保存在这台设备的内存中，退出登录后即会消失。
clipboard-allow = 允许
clipboard-unavailable = 剪贴板历史记录不可用
clipboard-time-now = 刚刚
clipboard-time-minutes = { $count } 分钟前
clipboard-time-hours = { $count } 小时前
clipboard-time-days = { $count } 天前

## 菜单栏附加项（Wi-Fi、电池、声音、蓝牙、输入法）

network-title = 网络
network-settings = 网络设置…
wifi-title = Wi-Fi
wifi-known = 已知网络
wifi-other = 其他网络
wifi-none = 未找到网络
wifi-settings = Wi-Fi 设置…
power-title = 电源
power-battery = 电池
power-battery-percent = 电池 { $percent }%
power-battery-percent-charging = 电池 { $percent }%，正在充电
power-battery-percent-connected = 电池 { $percent }%，已接通电源
power-adapter = 正在使用电源适配器
power-source-adapter = 电源：电源适配器
power-source-battery = 电源：电池
power-fully-charged = 已充满
power-charging = 正在充电
power-charging-time = 正在充电，还需 { $time } 充满
power-charging-long = 正在充电，还需 10 小时以上充满
power-not-charging = 电池未在充电
power-remaining = 剩余 { $time }
power-duration = { $hours ->
    [0] { $minutes } 分钟
   *[other] { $minutes ->
        [0] { $hours } 小时
       *[other] { $hours } 小时 { $minutes } 分钟
    }
}
# 电量不足通知（20%、10%、5%）
power-low-title = 电池电量不足
power-low-body = 电池电量剩余 { $percent }%。请连接充电器。
power-low-critical-body = 电池电量剩余 { $percent }%。电量降到 2% 时平板电脑会关机。请立即存储你的工作并连接充电器。
power-mode = 电源模式
power-mode-low = 低电量模式
power-mode-automatic = 自动
power-mode-high = 高性能
power-settings = 电池设置…
sound-title = 声音
sound-output = 输出
sound-volume = 音量
sound-mute = 静音
bluetooth-title = 蓝牙
bluetooth-devices = 设备
bluetooth-no-devices = 没有已配对的设备
bluetooth-connected = 已连接
bluetooth-settings = 蓝牙设置…
input-source-title = 输入法
input-source-abc = ABC
input-source-hangul = 韩语两套式
input-source-shortcut = 使用 Ctrl+空格或韩/英键切换
input-source-settings = 键盘设置…

## 控制中心

cc-title = 控制中心
cc-on = 打开
cc-off = 关闭
cc-wired = 以太网
cc-unavailable = 不可用
cc-focus = 勿扰模式
cc-dark-mode = 深色模式
cc-low-power = 低电量模式
cc-stay-awake = 保持唤醒
cc-stay-awake-on = 打开 · 不会自行关闭屏幕或睡眠。电源按钮只会关闭屏幕；工作会继续进行
cc-stay-awake-off = 关闭 · 关闭屏幕和睡眠按照“电池”设置
cc-display = 显示器
cc-brightness = 亮度
cc-edit = 菜单栏设置…

## 管理员认证（polkit 代理）。标题是请求的 App 名称，或 auth-title
auth-title = 需要认证
auth-hint = 输入你的密码以允许此操作。
auth-hint-admin = 输入管理员的名称和密码以允许此操作。
auth-user-name = 用户名
auth-password = 密码
auth-cancel = 取消
auth-confirm = 好
# 各操作的说明（auth-action-<将 . 换成 - 的 polkit 操作 ID>），代替 polkit 的消息使用。
# $app 是请求的 App 名称（未知时为 auth-someone），$program 是 pkexec 要运行的程序
auth-someone = 某个程序
auth-action-org-buntos-agent-access-change = { $app } 想要更改哪些 AI 可以控制这台电脑。
auth-action-org-freedesktop-timedate1-set-timezone = { $app } 想要更改时区。
auth-action-org-freedesktop-timedate1-set-time = { $app } 想要更改系统时间。
auth-action-org-freedesktop-timedate1-set-ntp = { $app } 想要更改是否自动设置日期与时间。
auth-action-org-freedesktop-timedate1-set-local-rtc = { $app } 想要更改硬件时钟的时区。
auth-action-org-freedesktop-hostname1-set-static-hostname = { $app } 想要更改电脑名称。
auth-action-org-freedesktop-hostname1-set-hostname = { $app } 想要更改电脑名称。
auth-action-org-freedesktop-hostname1-set-machine-info = { $app } 想要更改电脑信息。
auth-action-org-freedesktop-policykit-exec = { $app } 想要以管理员身份运行 { $program }。

## AI 访问请求（agent_access.rs）。未获允许的 AI 尝试控制这台电脑时询问，与 macOS 的辅助功能访问提示相同。
## $name 是 AI 程序的名称
agent-access-title = “{ $name }”想要控制这台电脑。
agent-access-message = 如果允许，此 AI 可以读取 App 显示的内容、按下按钮和输入文本。你可以在“系统设置”>“AI 智能体”中允许它。
agent-access-deny = 拒绝
agent-access-open = 打开系统设置

## 菜单栏中的 AI 指示器和 AI 控制窗口（agent_control.rs）。指示器只在 AI 正在控制或用户暂停了它时显示；点按会打开
## 只有用户可以操作的窗口。与 macOS 菜单栏中的使用中指示器相同
# 指示器的工具提示和无障碍名称
agent-indicator-active = AI 控制进行中
agent-indicator-paused = AI 控制已暂停
agent-control-title = AI 控制
# 标题行右侧的当前状态
agent-control-state-active = 进行中
agent-control-state-paused = 已暂停
agent-control-state-idle = 空闲
# $client：AI 客户端的名称
agent-control-active = “{ $client }”正在控制这台电脑。
agent-control-active-unknown = 有 AI 正在控制这台电脑。
agent-control-paused = AI 控制已暂停。在你继续之前，AI 不能按下按钮或输入文本。
agent-control-idle = 目前没有 AI 在控制这台电脑。
# App 部分的标题：控制中，以及暂停或空闲时
agent-control-target = 当前 App
agent-control-last-target = 上一个 App
agent-control-unknown-app = 未知 App
agent-control-pause = 暂停 AI 控制
agent-control-resume = 继续 AI 控制
agent-control-settings = AI 智能体设置…

# 截屏工具栏（⇧⌘5）和截屏后的预览（macOS“截屏”）
screenshot-close = 关闭
screenshot-mode-screen = 捕捉整个屏幕
screenshot-mode-window = 捕捉所选窗口
screenshot-mode-area = 捕捉所选部分
screenshot-mode-record-screen = 录制整个屏幕
screenshot-mode-record-area = 录制所选部分
screenshot-options = 选项
screenshot-capture = 捕捉
screenshot-record = 录制
screenshot-save-to = 存储到
screenshot-location-desktop = 桌面
screenshot-location-documents = 文稿
screenshot-location-pictures = 图片
screenshot-location-clipboard = 剪贴板
screenshot-timer = 定时器
screenshot-timer-none = 无
screenshot-timer-5 = 5 秒
screenshot-timer-10 = 10 秒
screenshot-show-thumbnail = 显示浮动缩略图
screenshot-preview = 截屏预览
recording-preview = 录屏预览
# 录制屏幕时菜单栏中的按钮
recording-stop = 停止录制

## 标志菜单中的会话项目（与 macOS 的苹果菜单相同）
menu-force-quit = 强制退出…
menu-sleep = 睡眠
menu-lock-screen = 锁定屏幕
# $name：用户的全名（或账户名称）
menu-log-out = 退出登录“{ $name }”…
## 退出登录确认（⇧⌘Q）。不做选择时会自行退出登录
logout-title = 确定要退出所有应用程序并立即退出登录吗？
# $seconds：自动退出登录前剩余的秒数
logout-countdown = 如果你不进行任何操作，系统将在 { $seconds } 秒后自动退出登录。
logout-confirm = 退出登录
## “强制退出应用程序”窗口（⌥⌘⎋）
force-quit-title = 强制退出应用程序
force-quit-message = 如果某个 App 长时间没有响应，请选择它的名称，然后点按“强制退出”。
force-quit-hint = 按下 ⌥⌘⎋ 可以打开此窗口。
force-quit-button = 强制退出
force-quit-close = 关闭
force-quit-not-responding = （未响应）
force-quit-empty = 没有正在运行的 App。
force-quit-unavailable = 无法从合成器获取 App 列表。
# $app：App 名称
force-quit-confirm-title = 要强制退出“{ $app }”吗？
force-quit-confirm-message = 你将丢失所有未存储的更改。
# $error：原因
force-quit-failed = 无法强制退出该 App：{ $error }

## Wi-Fi 密码对话框（secret_agent.rs，NetworkManager 密钥代理），与 macOS 的 Wi-Fi 密码对话框相同。
## $name 是网络名称（Wi-Fi 为 SSID，否则为连接名称），$security 是 wpa2、wpa3、wep 或 leap
secret-wifi-title = Wi-Fi 网络“{ $name }”需要 { $security ->
        [wpa3] WPA3
        [wep] WEP
        [leap] LEAP
       *[wpa2] WPA2
    } 密码。
secret-wifi-enterprise-title = Wi-Fi 网络“{ $name }”需要 WPA2 企业级凭证。
secret-wired-title = 网络“{ $name }”需要密码。
secret-private-key-title = 网络“{ $name }”需要你的证书私钥的密码。
# 密码错误后 NetworkManager 再次询问时（REQUEST_NEW）
secret-retry = 密码不正确。
secret-user-name = 用户名
secret-password = 密码
secret-private-key-password = 私钥密码
secret-show-password = 显示密码
secret-cancel = 取消
secret-join = 加入
# 管理员认证消息（auth-action-…）。NetworkManager 将 Wi-Fi 密码存储到系统连接时询问
auth-action-org-freedesktop-NetworkManager-settings-modify-system = { $app } 想要更改所有用户的网络设置。
# 管理员窗口的说明（auth-action-…）。软件包管理器和 App Store 通过 PackageKit 询问
auth-action-org-freedesktop-packagekit-package-install = { $app } 想要安装新软件。
auth-action-org-freedesktop-packagekit-package-install-untrusted = { $app } 想要安装未签名的新软件。
auth-action-org-freedesktop-packagekit-package-reinstall = { $app } 想要重新安装软件。
auth-action-org-freedesktop-packagekit-package-downgrade = { $app } 想要将软件改为较早的版本。
auth-action-org-freedesktop-packagekit-package-remove = { $app } 想要移除软件。
auth-action-org-freedesktop-packagekit-system-update = { $app } 想要更新软件。
auth-action-org-freedesktop-packagekit-system-sources-configure = { $app } 想要更改软件源设置。
auth-action-org-freedesktop-Flatpak-configure-remote = { $app } 想要更改软件源设置。
auth-action-org-freedesktop-Flatpak-app-install = { $app } 想要安装新 App。
auth-action-org-freedesktop-Flatpak-runtime-install = { $app } 想要安装 App 所需的运行时。
auth-action-org-freedesktop-Flatpak-app-uninstall = { $app } 想要移除 App。
auth-action-org-freedesktop-Flatpak-runtime-uninstall = { $app } 想要移除运行时。

## 蓝牙配对对话框（pairing_agent.rs，BlueZ 配对代理），与 macOS 的配对请求相同。$name 是设备名称
pairing-title = 蓝牙配对请求
pairing-confirm = 请确认“{ $name }”显示相同的代码。
pairing-display = 在“{ $name }”上键入以下代码，然后按下 Return 或 Enter 键。
pairing-pin = 输入“{ $name }”的 PIN 码。PIN 码可在设备说明书中找到（常见的是 0000 或 1234）。
pairing-passkey = 输入“{ $name }”上显示的 6 位代码。
pairing-authorize = “{ $name }”想要与这台电脑配对。
pairing-pin-placeholder = PIN 码
pairing-passkey-placeholder = 代码
pairing-cancel = 取消
pairing-connect = 连接
pairing-deny = 拒绝
pairing-allow = 允许
# 未受信任的设备想要使用服务时。$service 是服务名称（下面的 pairing-service-…，或 UUID）
pairing-service-title = 蓝牙连接请求
pairing-service = “{ $name }”想要使用这台电脑的{ $service }服务。
pairing-service-audio = 音频
pairing-service-handsfree = 免提
pairing-service-input = 键盘和鼠标
pairing-service-files = 文件传输
pairing-service-network = 网络
pairing-service-serial = 串行端口
# 菜单栏蓝牙菜单中的附近设备（菜单打开期间搜索；点按即可配对）
bluetooth-nearby = 附近的设备

## 声音菜单和通知（“系统设置”中的“声音”和“通知”页面）
sound-settings = 声音设置…
# “显示预览”为“永不”时，代替通知卡片的标题显示（与 macOS 相同）
notifications-preview-hidden = 通知

# 桌面项目（macOS 访达的桌面用语）
desktop-title = 桌面
desktop-open = 打开
desktop-rename = 重新命名
desktop-move-to-trash = 移到废纸篓
desktop-new-folder = 新建文件夹
desktop-clean-up-by = 整理方式
desktop-sort-name = 名称
desktop-change-wallpaper = 更改墙纸…
desktop-untitled-folder = 未命名文件夹

## 面部识别（face.rs、polkit_agent.rs、ADR-016）：菜单栏中的相机指示器及其菜单、其他程序（sudo）检查面孔时显示的
## 面板，以及认证对话框中的面孔检查
face-camera-in-use = 相机正在使用
face-camera-title = 相机
face-camera-section = 使用中
face-camera-app = 面部识别
face-purpose-unlock = 正在检查以解锁
face-purpose-sudo = 正在为终端中的 sudo 检查
face-purpose-admin = 正在为管理员认证检查
face-purpose-enroll = 正在注册面孔
face-purpose-test = 正在测试面部识别
face-purpose-other = 正在使用相机
face-camera-note = 相机打开期间，菜单栏中会显示绿色指示器。它不能被隐藏。
face-settings = 面部识别设置…
face-hud-scanning = 面部识别
face-hud-match = 已识别
face-hud-no-match = 未识别
face-hud-dark = 太暗
auth-face-scanning = 正在检查你的面孔…
auth-face-match = 已验证
auth-face-no-match = 未能识别你的面孔。请输入密码。

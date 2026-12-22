# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

app-title = 登录

# 登录窗口
login-password-placeholder = 输入密码
login-submit = 登录
login-no-accounts = 没有可以登录的账户。
login-password-for = { $name } 的密码
login-wrong-password = 密码不正确。
login-failed = 无法登录：{ $error }
# 时钟（GLib 日期格式）。大时钟不显示上午/下午
clock-date-format = %-m月%-d日 %A
clock-time-format-12h = %-I:%M
clock-time-format-24h = %H:%M
power-restart = 重新启动
power-off = 关机

# 首次开机时创建账户
setup-title = 创建电脑账户
setup-description =
    设置登录这台电脑和更改其设置时使用的名称和密码。
    此账户将成为这台电脑的管理员。
setup-full-name = 昵称
setup-account-name = 账户名称
setup-account-name-hint = 这将成为个人文件夹的名称，以后不能更改。
setup-password = 密码
setup-required = 必填
setup-password-hint = 至少 { $min } 个字符。用于登录窗口和管理员认证（sudo 等）。
setup-verify = 验证
setup-verify-placeholder = 再次输入密码
setup-continue = 继续
setup-creating = 正在创建账户…
setup-signing-in = 正在登录…
setup-preview = 预览模式不会创建账户。
setup-error-full-name = 请输入昵称。不能使用冒号（:）和逗号（,）。
setup-error-account-name = 账户名称必须以小写英文字母开头，只能包含小写英文字母、数字、- 和 _（最多 32 个字符）。
setup-error-account-taken = 此名称已被使用。请输入其他账户名称。
setup-error-password-short = 密码至少需要 { $min } 个字符。
setup-error-password-invalid = 密码不能包含换行，也不能过长。
setup-error-password-mismatch = 两次输入的密码不一致。请重新输入。
setup-error-failed = 无法创建账户：{ $error }

# 首次开机账户之前的步骤 (greeter/src/first_run.rs)
setup-back = 返回
setup-later = 以后
# 卡片下方圆点的无障碍名称
setup-step = 第 { $step } 步，共 { $total } 步
setup-language-title = 语言与地区
setup-language-display = 显示语言
setup-timezone = 时区
setup-input-sources = 输入法
setup-input-abc = ABC
setup-input-hangul = 韩语两套式
setup-input-pinyin = 拼音
setup-language-error = 无法更改语言：{ $error }
setup-timezone-error = 无法更改时区：{ $error }
setup-wifi-title = 选择 Wi-Fi 网络
setup-wifi-searching = 正在查找网络…
setup-wifi-password = 密码
setup-wifi-join = 加入
setup-wifi-joining = 正在加入…
setup-wifi-connected = 已连接
# 锁形符号的无障碍名称
setup-wifi-secured = 需要密码
setup-wifi-wrong-password = 无法加入“{ $name }”。请检查密码。
setup-wifi-error = 无法加入：{ $error }
setup-wifi-enterprise = 尚不支持企业级（802.1X）网络。

# 锁定屏幕 (bunt-lock)。时钟、密码栏和密码错误提示与上面的登录窗口共用
# 多次输错后需要等待时。$count：剩余的秒数或分钟数
lock-retry-seconds = 请在 { $count } 秒后重试。
lock-retry-minutes = 请在 { $count } 分钟后重试。
# 无法检查密码时（PAM 配置错误等）。$error：原因
lock-failed = 无法检查密码：{ $error }
# 面部识别 (greeter/src/lock/face.rs)。显示在密码栏下方的符号旁边
lock-face-scanning = 正在识别面孔…
lock-face-match = 正在解锁
lock-face-no-match = 无法识别面孔。请输入密码，或点按符号重试。
lock-face-dark = 面孔太暗。请输入密码，或点按符号重试。
# 面部识别服务要求输入密码时
lock-face-password-boot = 开机或重新启动后需要输入密码。
lock-face-password-timeout = 已有 48 小时未使用密码，需要输入密码。
lock-face-password-failures = 面部识别失败次数过多，需要输入密码。
# 符号按钮和右上角相机指示的无障碍名称
lock-face-retry = 再次尝试面部识别
lock-face-camera = 相机正在使用

# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

## “键盘快捷键”面板（settings/src/pages/keyboard/shortcuts.rs）。参照 macOS 26 的“键盘快捷键”面板

# “键盘”页面上的快捷键组
keyboard-shortcuts-button = 键盘快捷键…
# “切换输入法”行的值。$shortcut：在合成器中设置的快捷键（例如 ⌃空格）
keyboard-switch-keys-with = { $shortcut }、韩文键
keyboard-switch-keys-hangul = 韩文键

# 面板
shortcuts-title = 键盘快捷键
shortcuts-restore = 恢复默认
shortcuts-none = 无
# 快捷键栏等待按键时显示
shortcuts-recording = 键入快捷键
# $name：使用这些按键的另一个快捷键
shortcuts-in-use = “{ $name }”已在使用此快捷键。
shortcuts-needs-modifier = 请与 ⌃、⌥ 或 ⌘ 一起按下此键。功能键（F1 等）可以单独使用。
shortcuts-no-shift = 文本编辑快捷键不能使用 ⇧。加上 ⇧ 会扩展所选内容。
# 只按下并松开了修饰键（只有输入法接受这种方式）
shortcuts-needs-key = 不能只用修饰键作为此快捷键。请再按一个键。
shortcuts-error = 无法更改快捷键：{ $error }
shortcuts-unavailable-title = 键盘快捷键不可用
shortcuts-unavailable-description = 合成器（bunt-comp）未提供键盘快捷键 API。
# 快捷键符号中的按键名称
shortcuts-key-space = 空格
shortcuts-key-hangul = 韩文
# 类别列表下方：每个符号对应 PC 键盘上的哪个键
shortcuts-legend-control = Ctrl 键
shortcuts-legend-option = Alt 键
shortcuts-legend-shift = Shift 键
shortcuts-legend-command = Super（Windows）键

# 类别（合成器的类别 ID）
shortcut-category-launcher = App 与程序坞
shortcut-category-windows = App 与窗口
shortcut-category-input = 输入法
shortcut-category-screenshots = 截屏
shortcut-category-text = 文本编辑
shortcut-category-app = App 快捷键
# 列表下方的说明
shortcuts-note-input = 也可以单独使用修饰键，例如 ⌃⇧（按下后松开）或 ⇧空格。韩文（한/영）键也可以切换输入法，且不能更改。打开“大写锁定键切换”时，短按会切换输入法，长按会打开大写锁定。
shortcuts-note-text = 在文本栏中键入时可用。加上 ⇧ 会扩展所选内容。
shortcuts-note-app = 作为 Ctrl 快捷键发送给最前面的 App。终端会收到自己的拷贝、粘贴等快捷键（Ctrl+Shift+C…）。

# 快捷键。消息 ID 是合成器的快捷键 ID，并将 . 换成 -（app.copy → shortcut-app-copy）
shortcut-launcher-show = 显示 App
shortcut-launcher-dock-autohide = 打开/关闭程序坞隐藏
shortcut-windows-next-app = 切换到下一个 App
shortcut-windows-previous-app = 切换到上一个 App
shortcut-windows-next-window = 将焦点移到下一个窗口
shortcut-windows-previous-window = 将焦点移到上一个窗口
shortcut-windows-quit-app = 退出 App
shortcut-windows-minimize = 最小化窗口
shortcut-windows-hide-app = 隐藏 App
shortcut-windows-hide-others = 隐藏其他
shortcut-windows-fullscreen = 切换全屏幕
shortcut-windows-close = 关闭窗口
shortcut-windows-terminal = 打开终端
shortcut-input-switch-source = 切换输入法
shortcut-input-caps-lock = 使用大写锁定键切换输入法
shortcut-screenshot-screen = 将屏幕图片存储为文件
shortcut-screenshot-screen-clipboard = 将屏幕图片拷贝到剪贴板
shortcut-screenshot-area = 将所选区域的图片存储为文件
shortcut-screenshot-area-clipboard = 将所选区域的图片拷贝到剪贴板
shortcut-screenshot-toolbar = 截屏和录制选项
shortcut-text-line-start = 移到行首
shortcut-text-line-end = 移到行尾
shortcut-text-document-start = 移到文稿开头
shortcut-text-document-end = 移到文稿结尾
shortcut-text-word-left = 移到上一个单词
shortcut-text-word-right = 移到下一个单词
shortcut-text-paragraph-up = 移到上一段
shortcut-text-paragraph-down = 移到下一段
shortcut-text-delete-word = 删除左侧的单词
shortcut-text-delete-word-forward = 删除右侧的单词
shortcut-text-delete-line = 删除到行首
shortcut-app-cut = 剪切
shortcut-app-copy = 拷贝
shortcut-app-paste = 粘贴
shortcut-app-undo = 撤销
shortcut-app-redo = 重做
shortcut-app-select-all = 全选
shortcut-app-find = 查找
shortcut-app-find-next = 查找下一个
shortcut-app-find-previous = 查找上一个
shortcut-app-new = 新建
shortcut-app-new-tab = 新建标签页
shortcut-app-open = 打开
shortcut-app-save = 存储
shortcut-app-save-as = 存储为
shortcut-app-print = 打印
shortcut-app-close = 关闭标签页或窗口
shortcut-app-settings = App 设置
shortcut-app-back = 后退
shortcut-app-forward = 前进
shortcut-app-reload = 重新载入
shortcut-app-zoom-in = 放大
shortcut-app-zoom-out = 缩小
shortcut-app-zoom-reset = 实际大小
shortcut-app-other-command-keys = 将其他 ⌘ 快捷键作为 Ctrl 快捷键发送给 App
# 锁定屏幕、退出登录和强制退出（macOS 中苹果菜单的快捷键）
shortcut-category-session = 锁定屏幕与退出登录
shortcut-windows-force-quit = 强制退出应用程序
shortcut-session-lock-screen = 锁定屏幕
shortcut-session-log-out = 退出登录
shortcut-session-log-out-now = 退出登录且不确认
# AI 控制（合成器的 agent.pause；与菜单栏 AI 控制面板的用词相同）
shortcut-category-agent = AI 智能体
shortcut-agent-pause = 暂停或继续 AI 控制

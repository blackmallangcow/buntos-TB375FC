# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

## “AI 智能体”页面（settings/src/pages/agent.rs）。列表与 macOS“隐私与安全性”中的 App 列表相同

agent-description = 选择 AI 是否可以读取和控制这台电脑上的 App。每次更改都需要输入管理员密码。
agent-clients-title = 可以控制这台电脑的 AI
agent-clients-description = 拥有此权限的 AI 可以读取 App 显示的内容、点按按钮、输入文本，以及以其他方式控制这台电脑。
agent-apps-title = AI 不能访问的 App
agent-apps-description = 即使上方已允许，AI 也不能读取或控制此处列出的 App。
agent-empty = 无项目
agent-limit-note = 这些设置适用于通过 buntOS 智能体（bunt agent）的访问。以同一用户身份运行的程序仍可直接连接到辅助功能总线。
# [+] 和 [−] 按钮的名称（按钮只显示图标；用于工具提示和无障碍功能）
agent-add-client = 添加 AI
agent-remove-client = 移除 AI
# AI 行工具提示的第二行。第一行是含有 * 的程序路径
agent-client-any-version = 更新使 * 处的版本或构建哈希改变时，仍保持允许。
agent-add-app = 添加 App
agent-remove-app = 移除 App
agent-cancel = 取消
agent-add = 添加
agent-client-sheet-title = 添加可以控制这台电脑的 AI
agent-client-sheet-description = 这些 AI 程序最近请求了访问权限。要添加其他程序，请选择“其他程序…”。
agent-client-sheet-empty = 没有 AI 请求访问权限。
agent-other-program = 其他程序…
agent-program-dialog-title = 选择 AI 程序
agent-app-sheet-title = 添加 AI 不能访问的 App
agent-app-sheet-description = AI 将无法读取或控制你选择的 App。
agent-app-search = 搜索
agent-app-sheet-empty = 没有更多可添加的 App。
agent-not-authorized = 认证失败，未做任何更改。
agent-change-failed = 无法进行更改：{ $error }
agent-program-shell = 不能添加 Shell 和 Shell 脚本。
agent-program-interpreter = 尚不支持此解释器的脚本。
agent-program-failed = 无法读取该程序：{ $error }

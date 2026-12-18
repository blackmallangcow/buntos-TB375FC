# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

## 声音页面（settings/src/pages/sound.rs），仿照 macOS 26 的“系统设置”>“声音”

page-sound = 声音
page-sound-keywords = 声音 音量 提示音 声音效果 音效 输出 输入 扬声器 耳机 麦克风 平衡 静音 设备 sound volume alert effects output input speaker headphones microphone balance mute
sound-description = 选择提示音、输出和输入设备，以及它们的音量。
sound-effects = 声音效果
sound-alert = 提示音
sound-alert-volume = 提示音音量
# 提示音名称（每个声音名称一条）。与 macOS 一样，按声音听起来的感觉命名，而不是按用途命名。
# 这些是 buntOS 声音主题中的声音（tools/sounds/generate.py）
sound-alert-message-new-instant = 钟鸣
sound-alert-message = 水滴
sound-alert-bell = 铃声
sound-alert-complete = 上扬
sound-alert-dialog-information = 闪烁
sound-alert-dialog-warning = 咚
sound-alert-window-attention = 叮
# 提示音设为空值时（gsettings）
sound-alert-none = 无
sound-output-input = 输出与输入
sound-output = 输出
sound-input = 输入
sound-no-output = 未找到音频输出设备
sound-no-input = 未找到音频输入设备
# 设备列表中的设备类型
sound-kind-built-in = 内建
sound-kind-hdmi = HDMI
sound-kind-usb = USB
sound-kind-bluetooth = 蓝牙
sound-output-volume = 输出音量
sound-mute = 静音
sound-balance = 平衡
sound-balance-left = 左
sound-balance-right = 右
sound-input-volume = 输入音量
sound-input-level = 输入电平
sound-input-description = 仅当此页面显示输入时，输入电平才会打开麦克风。

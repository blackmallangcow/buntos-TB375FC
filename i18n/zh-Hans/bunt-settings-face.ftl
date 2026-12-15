# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# 用户与群组中的面部识别（settings/src/pages/face.rs，DESIGN-SPEC 第 17 章）
face-heading = 面部识别
face-count-base = 主要外貌
face-count = 主要外貌和 { $count } 个替用外貌
face-footnote = 绝不会保存面部照片。只有从你的面孔提取的特征会保存在此设备上受保护的位置。开机或重新启动后、48 小时未使用密码时，以及尝试失败五次后，需要输入密码。普通相机可能会被照片骗过，因此面部识别不如密码安全。
face-not-enrolled = 尚未设置面孔
face-not-enrolled-description = 设置面孔后，看着相机即可解锁屏幕。
face-enroll = 设置面孔…
# 首次开机的面部识别卡片（first_run_face.rs）中不设置即结束
face-first-run-later = 以后设置
face-base = 主要外貌
face-extra = 替用外貌 { $index }
face-date = { $month }月{ $day }日
face-remove-appearance = 移除{ $name }
face-add = 添加替用外貌
face-add-remaining = 还可添加 { $count } 个
face-add-full = 最多可以有 3 个替用外貌
face-use-for = 将面部识别用于：
face-use-unlock = 解锁屏幕
face-use-sudo = 终端中的 sudo
face-use-sudo-description = 使用 sudo 时看着相机即可，无需输入密码
face-use-admin = 管理员认证
face-use-admin-description = 系统设置中的管理操作和应用安装。打开后，所有管理员操作都可以用面孔批准
face-test-row = 测试面部识别
face-test-row-description = 用已录入的面孔试一次并查看结果
face-test-button = 测试…
face-data-row = 面部数据
face-data-row-description = 移除主要外貌和替用外貌
face-delete-all = 全部移除…

# 不可用时与测试后端
face-unavailable-title = 面部识别不可用
face-unavailable-service = 无法连接到面部服务。
face-unavailable-camera = 此设备上未找到可用于面部识别的相机。
face-unavailable-engine = 未安装面部识别引擎。
face-unavailable-engine-error = 面部识别引擎无法检查相机。请稍后再试。
face-unavailable-other = 面部服务表示目前无法使用。
face-fake-title = 测试用面部识别
face-fake-description = 这是虚拟机的测试后端。它不会打开相机，而是返回预设的结果。
face-error = 无法更改面部识别设置：{ $error }

# 表单共用文字
face-cancel = 取消
face-continue = 继续
face-start = 开始
face-done = 完成
face-password = 密码
face-password-needed = 输入你的登录密码以继续。
face-password-wrong = 密码不正确。
face-error-busy = 相机正被其他程序使用。请稍后再试。
face-camera-on = 相机已打开 · 不会保存画面

# 移除
face-delete-title = 要移除所有面部数据吗？
face-delete-all-description = 将移除主要外貌和 { $count } 个替用外貌。
face-delete-base-description = 将移除主要外貌。
face-delete-one-title = 要移除此外貌吗？
face-delete-one-description = 将移除“{ $name }”的面部数据。
face-delete-confirm = 移除
face-deleted = 已移除面部数据

# 设置
face-enroll-title = 设置面部识别
face-enroll-alt-title = 添加替用外貌（{ $slot }/3）
face-enroll-intro = 设置你的面孔，以便看着相机即可解锁屏幕。
face-enroll-alt-intro = 添加替用外貌后，即使你的样子变化很大（例如戴眼镜、戴帽子或化妆），也能被识别。最多可以有 3 个替用外貌。
face-enroll-step1 = 将面孔放入圆圈内并直视前方
face-enroll-step2 = 缓慢转动头部以填满圆圈
face-enroll-step3 = 再转一圈即可完成
face-enroll-privacy = 设置期间相机会打开。绝不会保存面部照片。
face-ring = 头部转动进度
face-hint-start = 将面孔放入圆圈内
face-hint-ok = 很好。请保持不动
face-hint-ok-sub = 面孔已在圆圈内
face-hint-no-face = 未找到面孔
face-hint-no-face-sub = 在相机前将面孔放入圆圈内
face-hint-closer = 请靠近一点
face-hint-closer-sub = 让面孔填满圆圈
face-hint-farther = 请后退一点
face-hint-farther-sub = 让整个面孔保持在圆圈内
face-hint-dark = 面孔太暗
face-hint-dark-sub = 请移到更明亮的地方或打开灯
face-hint-multiple = 画面中只能有一个人
face-hint-multiple-sub = 不要让其他人进入相机视野
face-front = 直视前方
face-front-sub = 直接看着相机
face-turn = 缓慢转动头部以填满圆圈
face-turn-again = 再缓慢转动一次头部
face-turn-now = 现在{ $direction } · 跟随绿点
face-direction-left = 向左
face-direction-up = 向上
face-direction-right = 向右
face-direction-down = 向下
face-first-done = 第一次扫描已完成
face-first-done-sub = 现在再缓慢转动一次头部
face-enroll-done-title = 面部识别已设置
face-enroll-done = 要解锁屏幕，看着相机即可。如果你的样子有时变化很大，可以在“用户与群组”中添加最多 3 个替用外貌。
face-enroll-alt-done-title = 已添加替用外貌
face-enroll-alt-done = 现在也可以用此外貌解锁。可在“用户与群组”中移除替用外貌。
face-enroll-failed-title = 无法设置面孔
face-enroll-failed = 请在明亮的地方看着相机再试一次。

# 测试
face-test-title = 测试面部识别
face-test-look = 看着相机
face-test-comparing = 正在与已录入的外貌比对
face-test-match = 已识别
face-test-match-base = 与主要外貌匹配 · { $seconds } 秒
face-test-match-extra = 与替用外貌 { $index } 匹配 · { $seconds } 秒
face-test-no-match = 未识别
face-test-no-match-detail = 请在明亮的地方再试一次，或在“用户与群组”中添加替用外貌
face-test-dark = 面孔太暗
face-test-retry = 再次测试

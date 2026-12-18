# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

## 软件包管理器 (bunt-packages)
app-name = 软件包管理器

## 格式与安装位置
kind-deb = Debian 软件包
kind-appimage = AppImage
kind-flatpak = Flatpak 应用
kind-flatpak-repo = Flatpak 软件源
location-system = 整个系统（需要管理员密码）
location-user = 此用户的“应用程序”文件夹（~/Applications）
location-flatpak = Flatpak（每个应用都在沙盒中运行）
location-repo = 软件源列表

## 安装窗口：左侧的步骤与 macOS 安装器相同
installer-step-introduction = 介绍
installer-step-install = 安装
installer-step-summary = 摘要
installer-title-reading = 正在读取安装文件
installer-title-install = 安装“{ $name }”
installer-title-installed = 已安装“{ $name }”
installer-title-cannot = 无法安装
installer-title-installing = 正在安装
installer-title-removing = 正在卸载
installer-title-summary = 摘要
installer-version = 版本 { $version }
installer-version-newer = 版本 { $version }（比此文件新）
installer-fact-size = 安装大小
installer-fact-maintainer = 开发者
installer-fact-homepage = 网站
installer-fact-source = 来源
installer-fact-file = 文件
installer-fact-location = 位置
installer-fact-installed = 已安装的版本
installer-fact-also-install = 同时安装
installer-fact-also-update = 同时更新
installer-fact-also-remove = 同时卸载
installer-count-names = { $count } 个：{ $names }
installer-trust-deb = 此文件并非来自 buntOS 软件源。请仅安装来自可信来源的文件。安装期间，软件包的脚本会以管理员权限运行。
installer-trust-appimage = 请仅安装来自可信来源的文件。此应用不在沙盒中运行，拥有此用户的权限。
installer-trust-flatpak = 请仅安装来自可信来源的文件。此应用在沙盒中运行。
installer-trust-repo = 此软件源中的应用将出现在“软件”中。请仅添加可信的软件源。
installer-cancel = 取消
installer-install = 安装
installer-reinstall = 重新安装
installer-update = 更新
installer-downgrade = 使用此版本
installer-add-repo = 添加软件源
installer-remove = 卸载…
installer-close = 关闭
installer-open = 打开
installer-status-reading = 正在读取安装文件…
installer-status-refresh = 正在下载软件包列表…
installer-status-refresh-percent = 正在下载软件包列表… { $percent }%
installer-status-dependencies = 正在检查所需的软件包…
installer-status-preparing = 正在准备安装…
installer-status-auth = 正在等待管理员认证…
installer-status-lock = 正在等待另一项安装完成…
installer-status-download = 正在下载所需的软件包…
installer-status-check = 正在检查软件包…
installer-status-installing = 正在安装…
installer-status-removing = 正在卸载…
installer-status-cleanup = 正在清理…
installer-success = 安装成功。
installer-success-details = 软件已安装。
installer-repo-added = 已添加软件源。
installer-repo-added-details = 可以在“软件”中找到此软件源中的应用。
installer-repo-exists = 此软件源已添加。
installer-removed = 已卸载。
installer-failed = 安装失败。
installer-failed-details = 错误：{ $error }
installer-move-to-trash = 将安装文件移到废纸篓
installer-moved-to-trash = 已移到废纸篓
installer-not-authorized = 管理员认证未完成，因此未安装任何内容。点按按钮重试。
installer-not-local = 只能安装这台电脑上的文件。请下载该文件后再次打开。
installer-appimage-format = 此 AppImage 使用 buntOS 无法解包的格式（类型 1 或 DwarFS）。请向开发者寻找更新的版本，或 .deb、Flatpak 版本。
installer-rpm = RPM 软件包是 Fedora 系列的格式，无法在 buntOS 上安装。请向开发者寻找 .deb、Flatpak 或 AppImage 版本。
installer-snap = Snap 软件包无法在 buntOS 上安装。请向开发者寻找 .deb、Flatpak 或 AppImage 版本。
installer-unknown = 这不是软件包管理器能识别的安装文件。它可以打开 .deb、AppImage、.flatpak、.flatpakref 和 .flatpakrepo 文件。
installer-read-failed = 无法读取安装文件，文件可能已损坏。（{ $error }）
installer-wrong-arch = 此文件适用于 { $arch }，而这台电脑是 { $host }。请向开发者获取 { $host } 版本的文件。

## 失败原因
failure-network = 无法下载所需的软件包。请检查互联网连接。
failure-dependencies = 找不到此软件包所需的其他软件包，或它们互不兼容，因此无法安装。
failure-lock = 另一个程序正在安装软件包。请在它完成后重试。
failure-space = 磁盘空间不足。
failure-conflict = 与已安装的软件包冲突。
failure-architecture = 此软件包不适用于这台电脑的架构。
failure-corrupt = 软件包文件已损坏。请重新下载。
failure-system-package = 此软件包是系统必需的，无法卸载。
failure-service = 找不到软件包服务（PackageKit）。

## 卸载
remove-question = 要卸载“{ $name }”吗？
remove-details-deb = 这会卸载此应用以及为它安装的软件包。你的文稿和设置会保留。
remove-details-flatpak = 这会卸载此应用以及不再被使用的运行时。应用的数据（~/.var/app）会保留。
remove-details-appimage = 这会将此应用从“应用程序”文件夹中移除。你的文稿和设置会保留。
remove-also = 同时卸载：{ $names }
remove-blocked = 无法卸载，因为这会同时卸载系统必需的软件包：{ $names }
remove-cancel = 取消
remove-confirm = 卸载

## 列表窗口
manager-open-file = 打开安装文件…
manager-store = 软件
manager-search = 搜索
manager-file-filter = 安装文件
manager-footnote = 这里只列出你安装的应用和软件包。buntOS 自带的应用无法卸载。
manager-empty-title = 未安装任何应用
manager-empty-details = 连按下载的安装文件（.deb、AppImage、Flatpak），或将其拖到此窗口中即可安装。
manager-no-match = 没有匹配的应用
manager-row-open = 打开
manager-row-remove = 卸载…
manager-row-removing = 正在卸载…
manager-removed = 已卸载“{ $name }”。

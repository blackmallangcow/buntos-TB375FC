# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# fcitx5의 부품 buntosk (buntosk.cpp). ime/build.sh가 이미지와 같은 Debian의 컨테이너에서 빌드한다. 프로토콜은 컴포지터의
# XML에서 만들므로 저장소 안의 자리를 지켜야 한다
project('buntosk', 'cpp', 'c',
  default_options: ['cpp_std=c++20', 'warning_level=3', 'werror=true'])

scanner = find_program('wayland-scanner')
protocol = files('../comp/protocols/bunt-ime-v1.xml')
header = custom_target('bunt-ime-v1-client-protocol.h', input: protocol,
  output: 'bunt-ime-v1-client-protocol.h', command: [scanner, 'client-header', '@INPUT@', '@OUTPUT@'])
code = custom_target('bunt-ime-v1-protocol.c', input: protocol,
  output: 'bunt-ime-v1-protocol.c', command: [scanner, 'private-code', '@INPUT@', '@OUTPUT@'])

# fcitx5는 lib<이름>.so를 연다(buntosk.conf의 Library). 안 풀린 이름은 여기서 잡는다
shared_module('buntosk', 'buntosk.cpp', header, code,
  name_prefix: 'lib',
  link_args: ['-Wl,--no-undefined'],
  dependencies: [
    dependency('Fcitx5Core', include_type: 'system'),
    # wayland 부품의 헤더 (fcitx5-modules-dev)
    dependency('Fcitx5Module', include_type: 'system'),
    dependency('wayland-client'),
  ])

// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 시스템 설정의 "연결된 마우스"에 보일 포인터 장치 목록.
//!
//! 커널은 USB 장치 하나를 HID 묶음마다 입력 노드로 나눠 올리고, libinput은 노드마다 장치를 하나씩 만든다.
//! 마우스 동글 하나가 마우스 노드 둘과 미디어 키 노드(Consumer Control)로, 키보드 하나가 마우스 기능 노드와
//! 미디어 키 노드로 나뉘는 식이다. 미디어 키 노드는 가로 스크롤 축(AC Pan)이 있어 libinput이 포인터로 본다.
//! 노드마다 한 줄씩 올리면 마우스 하나가 여러 줄이 된다(TB375FC에서 포인터 둘이 여섯 줄, 2026-12-09).
//!
//! - 왼쪽 단추가 없는 노드는 뺀다. 마우스, 트랙패드, 트랙포인트는 모두 왼쪽 단추를 알린다.
//! - 같은 장치 묶음(libinput device group)이고 제조사·제품 번호가 같은 노드는 한 줄로 합친다. libinput은
//!   한 USB 장치의 인터페이스들을 한 묶음으로 둔다. 수신기 하나에 짝지은 장치들(Logitech Unifying 등)은
//!   제품 번호가 달라 따로 남는다.
//!
//! 목록만 줄인다. 마우스 설정(속도, 스크롤 방향 등)은 udev.rs가 모든 노드에 그대로 쓴다. 미디어 키 노드의
//! 가로 스크롤과 두 번째 마우스 노드도 설정을 따라야 하기 때문이다.

use crate::dbus::PointerDevice;

/// linux/input-event-codes.h의 BTN_LEFT
pub const BTN_LEFT: u32 = 0x110;

/// 포인터 능력이 있는 libinput 장치 노드 하나
pub struct PointerNode<G> {
    /// libinput의 장치 묶음. 한 물리 장치의 노드끼리 같다
    pub group: G,
    /// 왼쪽 단추(BTN_LEFT)를 알린다
    pub has_left_button: bool,
    pub device: PointerDevice,
}

/// 물리 장치마다 한 줄인 목록. 차례는 장치의 노드가 처음 나온 차례다
pub fn listed<G: PartialEq>(nodes: impl IntoIterator<Item = PointerNode<G>>) -> Vec<PointerDevice> {
    let mut rows: Vec<(G, PointerDevice)> = Vec::new();
    for node in nodes {
        // 트랙패드는 단추가 없어도 남긴다: 누르기를 표면 전체로 받는 트랙패드가 있을 수 있다
        if !node.has_left_button && !node.device.touchpad {
            continue;
        }
        let same_device = rows.iter_mut().find(|(group, row)| {
            *group == node.group
                && row.vendor == node.device.vendor
                && row.product == node.device.product
        });
        match same_device {
            Some((_, row)) => merge(row, node.device),
            None => rows.push((node.group, node.device)),
        }
    }
    rows.into_iter().map(|(_, row)| row).collect()
}

/// 한 물리 장치의 다른 노드를 앞 줄에 합친다. 앞 노드가 이름이나 연결 방식을 모르면 받아 온다. 트랙패드
/// 노드가 하나라도 있으면 트랙패드다(트랙패드 페이지가 연결 여부를 이것으로 본다)
fn merge(row: &mut PointerDevice, other: PointerDevice) {
    if row.name.trim().is_empty() {
        row.name = other.name;
    }
    if row.bus.is_empty() {
        row.bus = other.bus;
    }
    row.touchpad |= other.touchpad;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(group: u32, name: &str, product: u32, left: bool, touchpad: bool) -> PointerNode<u32> {
        PointerNode {
            group,
            has_left_button: left,
            device: PointerDevice {
                name: name.to_owned(),
                vendor: 0x373b,
                product,
                bus: "usb".to_owned(),
                touchpad,
            },
        }
    }

    fn names(rows: &[PointerDevice]) -> Vec<&str> {
        rows.iter().map(|row| row.name.as_str()).collect()
    }

    /// TB375FC에 독을 붙였을 때의 여섯 노드(2026-12-09 기기에서 읽은 이름과 차례)가 세 줄이 된다
    #[test]
    fn one_row_per_physical_device() {
        let rows = listed([
            node(1, "Lenovo Keyboard Pack Touchpad", 0x1, true, true),
            node(
                2,
                "Compx MAD 8K DONGLE Consumer Control",
                0x1040,
                false,
                false,
            ),
            node(2, "Compx MAD 8K DONGLE Mouse", 0x1040, true, false),
            node(2, "Compx MAD 8K DONGLE", 0x1040, true, false),
            node(3, "  Flow2@Lofree Mouse", 0x0002, true, false),
            node(3, "  Flow2@Lofree Consumer Control", 0x0002, false, false),
        ]);
        assert_eq!(
            names(&rows),
            [
                "Lenovo Keyboard Pack Touchpad",
                "Compx MAD 8K DONGLE Mouse",
                "  Flow2@Lofree Mouse"
            ]
        );
        assert!(rows[0].touchpad);
        assert!(!rows[1].touchpad);
    }

    /// 수신기 하나에 짝지은 장치들은 같은 묶음이어도 제품 번호가 달라 따로 남는다
    #[test]
    fn paired_devices_on_one_receiver_stay_apart() {
        let rows = listed([
            node(1, "Logitech M705", 0x101b, true, false),
            node(1, "Logitech T650", 0x4101, true, true),
        ]);
        assert_eq!(names(&rows), ["Logitech M705", "Logitech T650"]);
    }

    /// 똑같은 마우스 둘은 묶음(꽂힌 자리)이 달라 두 줄이다
    #[test]
    fn two_identical_mice_are_two_rows() {
        let rows = listed([
            node(1, "USB Optical Mouse", 0x2510, true, false),
            node(2, "USB Optical Mouse", 0x2510, true, false),
        ]);
        assert_eq!(rows.len(), 2);
    }

    /// 앞 노드에 이름이 없으면 뒤 노드의 이름을 쓰고, 연결 방식도 받아 온다
    #[test]
    fn merged_row_takes_the_first_known_name() {
        let mut unnamed = node(1, "  ", 0x1040, true, false);
        unnamed.device.bus.clear();
        let rows = listed([
            unnamed,
            node(1, "Compx MAD 8K DONGLE Mouse", 0x1040, true, false),
        ]);
        assert_eq!(names(&rows), ["Compx MAD 8K DONGLE Mouse"]);
        assert_eq!(rows[0].bus, "usb");
    }

    /// 한 장치의 트랙패드 노드는 어느 차례로 와도 그 줄을 트랙패드로 만든다
    #[test]
    fn touchpad_node_marks_the_merged_row() {
        let rows = listed([
            node(1, "Keyboard Mouse", 0x7, true, false),
            node(1, "Keyboard Touchpad", 0x7, true, true),
        ]);
        assert_eq!(names(&rows), ["Keyboard Mouse"]);
        assert!(rows[0].touchpad);
    }

    /// 단추 없는 트랙패드는 남기고, 단추 없는 다른 노드뿐이면 빈 목록이다
    #[test]
    fn buttonless_nodes() {
        assert_eq!(
            names(&listed([node(1, "Touchpad", 0x1, false, true)])),
            ["Touchpad"]
        );
        assert!(listed([node(1, "System Control", 0x1, false, false)]).is_empty());
        assert!(listed(Vec::<PointerNode<u32>>::new()).is_empty());
    }
}

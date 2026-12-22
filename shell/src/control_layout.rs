// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 제어 센터에 놓은 항목과 그 자리 (macOS 26). 항목은 4칸 격자에 놓은 차례대로 들어간다: 저마다 위에서부터, 같은 줄은
//! 왼쪽부터 처음으로 들어갈 수 있는 자리다. 그래서 작은 항목이 앞의 빈 칸을 채운다. 차례와 크기는 셸 설정
//! `control-center-layout`에 "이름:크기"로 적는다(예: `wifi:medium`). 화면과 상관없는 계산만 있다.

/// 한 줄의 칸 수와 가장 많은 줄 수 (macOS 26과 같다)
pub const COLUMNS: usize = 4;
pub const ROWS: usize = 8;
/// 모서리를 끈 만큼에 곱한다: 한 칸의 3분의 1을 끌면 다음 크기가 된다
const RESIZE_GAIN: f64 = 1.5;

/// 항목의 크기
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// 동그라미 하나 (소형)
    Small,
    /// 옆으로 두 칸: 동그라미, 이름, 상태 (중형)
    Medium,
    /// 두 칸씩 네모: 큰 동그라미, 이름, 상태 (대형)
    Large,
    /// 한 줄을 다 쓰는 막대 (디스플레이, 사운드). 크기를 바꿀 수 없다
    Wide,
}

impl Size {
    const ALL: [Self; 4] = [Self::Small, Self::Medium, Self::Large, Self::Wide];

    /// 차지하는 칸 (가로, 세로)
    pub fn span(self) -> (usize, usize) {
        match self {
            Self::Small => (1, 1),
            Self::Medium => (2, 1),
            Self::Large => (2, 2),
            Self::Wide => (COLUMNS, 1),
        }
    }

    /// 설정 값과 CSS 클래스의 이름
    pub fn name(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
            Self::Wide => "wide",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|size| size.name() == name)
    }
}

/// `from`의 오른쪽 아래 모서리를 그만큼(칸으로 센다) 끌었을 때 `sizes` 가운데 가장 가까운 크기
pub fn dragged(from: Size, sizes: &[Size], columns: f64, rows: f64) -> Size {
    let (width, height) = from.span();
    let width = width as f64 + columns * RESIZE_GAIN;
    let height = height as f64 + rows * RESIZE_GAIN;
    let distance = |size: &Size| {
        let span = size.span();
        (span.0 as f64 - width).hypot(span.1 as f64 - height)
    };
    sizes
        .iter()
        .copied()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(from)
}

/// 놓은 항목 하나
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub size: Size,
}

/// 놓은 항목들. 차례가 자리를 정한다
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout(Vec<Item>);

impl Layout {
    /// 설정 값을 읽는다. 읽을 수 없는 것과 같은 항목의 두 번째 것은 버린다. 모르는 이름은 둔다: 더 새 판에서 놓은
    /// 항목이 옛 판에서 고친 뒤에도 남는다
    pub fn parse<'a>(values: impl IntoIterator<Item = &'a str>) -> Self {
        let mut layout = Self::default();
        for value in values {
            let Some((id, size)) = value.split_once(':') else {
                continue;
            };
            if let Some(size) = Size::from_name(size)
                && !id.is_empty()
            {
                layout.add(id, size);
            }
        }
        layout
    }

    pub fn to_values(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|item| format!("{}:{}", item.id, item.size.name()))
            .collect()
    }

    pub fn items(&self) -> &[Item] {
        &self.0
    }

    pub fn position(&self, id: &str) -> Option<usize> {
        self.0.iter().position(|item| item.id == id)
    }

    /// 끝에 더한다. 이미 있으면 그대로 둔다
    pub fn add(&mut self, id: &str, size: Size) {
        if self.position(id).is_none() {
            self.0.push(Item {
                id: id.to_owned(),
                size,
            });
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.0.retain(|item| item.id != id);
    }

    pub fn resize(&mut self, id: &str, size: Size) {
        if let Some(index) = self.position(id) {
            self.0[index].size = size;
        }
    }

    /// `id`를 `target`이 있던 차례로 옮긴다. 뒤로 옮기면 `target` 다음, 앞으로 옮기면 `target` 앞이 된다
    pub fn move_onto(&mut self, id: &str, target: &str) {
        if let (Some(from), Some(to)) = (self.position(id), self.position(target)) {
            let item = self.0.remove(from);
            self.0.insert(to, item);
        }
    }

    /// 맨 뒤로 옮긴다
    pub fn move_to_end(&mut self, id: &str) {
        if let Some(from) = self.position(id) {
            let item = self.0.remove(from);
            self.0.push(item);
        }
    }
}

/// 항목이 놓인 자리 (칸으로 센다)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub column: usize,
    pub row: usize,
}

/// 크기들을 차례대로 격자에 놓는다. 자리들과 쓴 줄 수를 돌려준다
pub fn place(sizes: &[Size]) -> (Vec<Cell>, usize) {
    let mut taken: Vec<[bool; COLUMNS]> = Vec::new();
    let cells = sizes
        .iter()
        .map(|size| {
            let (width, height) = size.span();
            let cell = (0..)
                .flat_map(|row| (0..=COLUMNS - width).map(move |column| Cell { column, row }))
                .find(|cell| {
                    taken
                        .iter()
                        .skip(cell.row)
                        .take(height)
                        .all(|row| !row[cell.column..cell.column + width].contains(&true))
                })
                .expect("an empty row always fits");
            if taken.len() < cell.row + height {
                taken.resize(cell.row + height, [false; COLUMNS]);
            }
            for row in &mut taken[cell.row..cell.row + height] {
                row[cell.column..cell.column + width].fill(true);
            }
            cell
        })
        .collect();
    (cells, taken.len())
}

/// 이 크기들이 제어 센터 하나에 다 들어가는지
pub fn fits(sizes: &[Size]) -> bool {
    place(sizes).1 <= ROWS
}

/// 그 칸을 차지한 항목의 차례. 빈 칸이면 None
pub fn index_at(sizes: &[Size], cells: &[Cell], at: Cell) -> Option<usize> {
    sizes.iter().zip(cells).position(|(size, cell)| {
        let (width, height) = size.span();
        (cell.column..cell.column + width).contains(&at.column)
            && (cell.row..cell.row + height).contains(&at.row)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Size::{Large, Medium, Small, Wide};

    fn cell(column: usize, row: usize) -> Cell {
        Cell { column, row }
    }

    fn ids(layout: &Layout) -> Vec<&str> {
        layout.items().iter().map(|item| item.id.as_str()).collect()
    }

    #[test]
    fn a_layout_is_read_and_written_back() {
        let values = ["wifi:medium", "sound:wide", "from-the-future:small"];
        let layout = Layout::parse(values);
        assert_eq!(layout.to_values(), values);
        assert_eq!(layout.items()[0].size, Medium);
        // 읽을 수 없는 것과 두 번째 것은 버린다
        let broken = ["wifi", "focus:huge", ":small", "sound:wide", "sound:small"];
        assert_eq!(Layout::parse(broken).to_values(), ["sound:wide"]);
    }

    #[test]
    fn items_are_added_removed_and_resized_by_name() {
        let mut layout = Layout::parse(["wifi:medium", "focus:medium"]);
        layout.add("stay-awake", Small);
        layout.add("wifi", Small);
        layout.resize("focus", Large);
        layout.remove("wifi");
        layout.remove("missing");
        assert_eq!(layout.to_values(), ["focus:large", "stay-awake:small"]);
    }

    #[test]
    fn a_dragged_corner_picks_the_nearest_size() {
        let all = [Small, Medium, Large];
        // 끌지 않았거나 조금만 끌면 그대로다
        for size in all {
            assert_eq!(dragged(size, &all, 0.0, 0.0), size);
            assert_eq!(dragged(size, &all, 0.2, -0.2), size);
        }
        assert_eq!(dragged(Small, &all, 0.4, 0.0), Medium);
        assert_eq!(dragged(Small, &all, 1.0, 1.0), Large);
        assert_eq!(dragged(Medium, &all, 0.0, 0.4), Large);
        assert_eq!(dragged(Medium, &all, -0.4, 0.0), Small);
        assert_eq!(dragged(Large, &all, 0.0, -0.4), Medium);
        assert_eq!(dragged(Large, &all, -1.0, -1.0), Small);
        // 세로 두 칸짜리는 없다. 아래로만 끌면 대형이 된다
        assert_eq!(dragged(Small, &all, 0.0, 1.0), Large);
        // 고를 수 없는 크기로는 가지 않는다
        assert_eq!(dragged(Small, &[Small, Medium], 1.0, 1.0), Medium);
        assert_eq!(dragged(Small, &[Small], 3.0, 3.0), Small);
    }

    #[test]
    fn a_moved_item_takes_the_place_of_the_one_it_is_dropped_on() {
        let mut layout = Layout::parse(["a:small", "b:small", "c:small", "d:small"]);
        layout.move_onto("a", "c");
        assert_eq!(ids(&layout), ["b", "c", "a", "d"]);
        layout.move_onto("d", "b");
        assert_eq!(ids(&layout), ["d", "b", "c", "a"]);
        layout.move_onto("b", "b");
        layout.move_onto("b", "missing");
        assert_eq!(ids(&layout), ["d", "b", "c", "a"]);
        layout.move_to_end("d");
        assert_eq!(ids(&layout), ["b", "c", "a", "d"]);
    }

    #[test]
    fn items_fill_the_grid_in_order_and_small_ones_fill_the_gaps() {
        // 큰 것 옆에 중형 둘이 위아래로 놓이고, 막대 뒤의 작은 것은 앞줄의 빈 칸으로 온다
        let sizes = [Large, Medium, Medium, Small, Wide, Small];
        let (cells, rows) = place(&sizes);
        assert_eq!(
            cells,
            [
                cell(0, 0),
                cell(2, 0),
                cell(2, 1),
                cell(0, 2),
                cell(0, 3),
                cell(1, 2)
            ]
        );
        assert_eq!(rows, 4);
        assert_eq!(place(&[]), (Vec::new(), 0));
    }

    #[test]
    fn a_cell_finds_the_item_that_covers_it() {
        let sizes = [Large, Small, Wide];
        let (cells, _) = place(&sizes);
        assert_eq!(index_at(&sizes, &cells, cell(1, 1)), Some(0));
        assert_eq!(index_at(&sizes, &cells, cell(2, 0)), Some(1));
        assert_eq!(index_at(&sizes, &cells, cell(3, 0)), None);
        assert_eq!(index_at(&sizes, &cells, cell(3, 2)), Some(2));
        assert_eq!(index_at(&sizes, &cells, cell(0, 9)), None);
    }

    #[test]
    fn the_control_center_holds_eight_rows() {
        assert!(fits(&[Wide; ROWS]));
        assert!(!fits(&[Wide; ROWS + 1]));
        assert!(fits(&[Small; ROWS * COLUMNS]));
        assert!(!fits(&[Small; ROWS * COLUMNS + 1]));
    }
}

// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 입력기의 후보(병음, 한자)를 보이는 자리 (iPadOS의 후보 줄). 단축 줄의 빈 곳에 한 줄로 놓는 후보 줄과, 그 오른쪽 끝의
//! 단추를 누르면 글자판 자리에 여러 줄로 펼치는 판이다. 어디에 놓는지는 view.rs가 정한다.
//!
//! - 후보는 입력기가 준 차례대로 둔다. 쪽으로 나누지 않고 옆(줄)이나 아래(판)로 민다. 줄에는 앞의 60개까지, 판에는 모두 있다.
//! - 스페이스가 고를 후보에는 바탕이 있다. 덮개 키보드의 방향키로 옮기면 그 후보가 보이게 민다.
//! - 누른 후보에서 뗄 때 고른다. 밀면 고르지 않는다(GTK의 스크롤이 누르기를 가져간다). 누르는 사이 후보가 바뀌었으면
//!   고르지 않는다: 사람이 본 것과 다른 글이 들어가지 않는다.
//! - 후보의 접근성 이름은 그 글이고 접근성 동작은 없다: 화면 키보드는 사람만 누른다

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gtk4::{self as gtk, pango, prelude::*};

/// 펼침 판의 열 수
pub(crate) const PANEL_COLUMNS: u8 = 6;
/// 후보 글자의 크기 (tokens.css의 --osk-candidate-text와 같아야 한다)와 후보의 좌우 여백 (keyboard.css의 .osk-candidate)
const TEXT_SIZE: f32 = 22.0;
const TEXT_PADDING: f32 = 24.0;
/// 후보 줄에 놓는 수. 한 글자 병음("yi")은 후보가 수백 개인데, 줄은 글자를 칠 때마다 다시 채우므로 모두 두면 느리다. 나머지는
/// 펼치면 있다
const ROW_LIMIT: usize = 60;
/// 후보 하나의 가장 좁은 너비. HIG의 누를 영역
const MIN_WIDTH: i32 = 44;

/// 입력기가 지금 내놓은 후보
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Candidates {
    /// 이 후보들의 번호. 고를 때 함께 보낸다 (컴포지터가 매긴다)
    pub serial: u32,
    pub texts: Vec<String>,
    /// 스페이스가 고를 후보
    pub highlighted: Option<usize>,
}

/// 고른 후보를 받는 곳: (번호, 차례)
type OnSelect = Rc<dyn Fn(u32, u32)>;

/// 후보 하나의 자리
struct Chip {
    slot: gtk::Box,
    label: gtk::Label,
}

pub(crate) struct CandidateView(Rc<Inner>);

struct Inner {
    /// 단축 줄에 놓는 후보 줄
    row: gtk::ScrolledWindow,
    strip: gtk::Box,
    chips: RefCell<Vec<Chip>>,
    /// 글자판 자리에 펼치는 판
    panel: gtk::ScrolledWindow,
    sheet: gtk::Grid,
    shown: RefCell<Candidates>,
    /// 글자 모양을 고르는 언어 (간체와 한국 한자는 같은 글자도 모양이 다르다)
    language: RefCell<Option<pango::Language>>,
    on_select: RefCell<Option<OnSelect>>,
}

impl CandidateView {
    pub fn new() -> Self {
        let strip = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .build();
        let row = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .css_classes(["osk-candidates"])
            .child(&strip)
            .build();
        let sheet = gtk::Grid::builder()
            .column_homogeneous(true)
            .hexpand(true)
            .valign(gtk::Align::Start)
            .build();
        let panel = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .css_classes(["osk-candidates"])
            .visible(false)
            .child(&sheet)
            .build();
        for scroller in [&row, &panel] {
            scroller.set_focusable(false);
        }
        Self(Rc::new(Inner {
            row,
            strip,
            chips: RefCell::default(),
            panel,
            sheet,
            shown: RefCell::default(),
            language: RefCell::default(),
            on_select: RefCell::default(),
        }))
    }

    /// 단축 줄에 놓을 후보 줄
    pub fn row(&self) -> &gtk::Widget {
        self.0.row.upcast_ref()
    }

    /// 글자판 위에 겹칠 펼침 판
    pub fn panel(&self) -> &gtk::Widget {
        self.0.panel.upcast_ref()
    }

    pub fn is_empty(&self) -> bool {
        self.0.shown.borrow().texts.is_empty()
    }

    pub fn is_expanded(&self) -> bool {
        self.0.panel.is_visible()
    }

    pub fn connect_select(&self, f: impl Fn(u32, u32) + 'static) {
        self.0.on_select.replace(Some(Rc::new(f)));
    }

    /// 후보의 글자 모양을 고르는 언어 ("zh-cn", "ko")
    pub fn set_language(&self, language: Option<&str>) {
        let language = language.map(pango::Language::from_string);
        if *self.0.language.borrow() == language {
            return;
        }
        self.0.language.replace(language);
        for chip in self.0.chips.borrow().iter() {
            self.0.dress(&chip.label);
        }
    }

    /// 후보를 바꾼다. 후보가 그대로이고 고를 후보만 옮겼으면 밀어 둔 자리를 지키고, 새 후보면 처음부터 보인다
    pub fn update(&self, candidates: Candidates) {
        let inner = &self.0;
        let same = inner.shown.borrow().texts == candidates.texts;
        inner.shown.replace(candidates);
        if !same {
            inner.fill_row();
            inner.row.hadjustment().set_value(0.0);
        }
        inner.highlight();
        if self.is_expanded() {
            if !same {
                inner.panel.vadjustment().set_value(0.0);
            }
            inner.fill_sheet();
        }
    }

    pub fn set_expanded(&self, expanded: bool) {
        let inner = &self.0;
        if expanded == self.is_expanded() {
            return;
        }
        if expanded {
            inner.fill_sheet();
            inner.panel.vadjustment().set_value(0.0);
        } else {
            clear(&inner.sheet);
        }
        inner.panel.set_visible(expanded);
    }
}

impl Inner {
    /// 후보 하나의 자리를 만든다: 줄 높이 전체가 누를 자리이고 그 안에 보이는 글이 있다
    fn chip(self: &Rc<Self>, text: &str, index: usize) -> Chip {
        let label = gtk::Label::builder()
            .label(text)
            .single_line_mode(true)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["osk-candidate"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        self.dress(&label);
        let slot = gtk::Box::builder()
            .accessible_role(gtk::AccessibleRole::Button)
            .css_classes(["osk-slot"])
            .focusable(false)
            .build();
        slot.set_size_request(MIN_WIDTH, -1);
        slot.append(&label);
        slot.update_property(&[gtk::accessible::Property::Label(text)]);
        self.listen(&slot, index as u32);
        Chip { slot, label }
    }

    fn listen(self: &Rc<Self>, slot: &gtk::Box, index: u32) {
        let click = gtk::GestureClick::new();
        // 누를 때 본 후보의 번호. 뗄 때 다르면 그사이 바뀐 것이다
        let pressed = Rc::new(Cell::new(None));
        let (weak, seen) = (Rc::downgrade(self), pressed.clone());
        click.connect_pressed(move |click, _, _, _| {
            if let (Some(inner), Some(slot)) = (weak.upgrade(), click.widget()) {
                seen.set(Some(inner.shown.borrow().serial));
                slot.add_css_class("pressed");
            }
        });
        let (weak, seen) = (Rc::downgrade(self), pressed.clone());
        click.connect_released(move |click, _, x, y| {
            let (Some(inner), Some(slot)) = (weak.upgrade(), click.widget()) else {
                return;
            };
            slot.remove_css_class("pressed");
            let inside = slot.contains(x, y);
            let serial = inner.shown.borrow().serial;
            if seen.take() == Some(serial) && inside {
                let on_select = inner.on_select.borrow().clone();
                if let Some(on_select) = on_select {
                    on_select(serial, index);
                }
            }
        });
        // 밀어서 스크롤이 가져갔거나 손가락을 뗀 이벤트를 놓쳤다
        click.connect_cancel(move |click, _| {
            pressed.set(None);
            if let Some(slot) = click.widget() {
                slot.remove_css_class("pressed");
            }
        });
        slot.add_controller(click);
    }

    /// 후보 글자의 모양을 정하는 언어를 단다
    fn dress(&self, label: &gtk::Label) {
        let attributes = self.language.borrow().as_ref().map(|language| {
            let attributes = pango::AttrList::new();
            attributes.insert(pango::AttrLanguage::new(language));
            attributes
        });
        label.set_attributes(attributes.as_ref());
    }

    /// 후보 줄을 채운다. 글자를 칠 때마다 바뀌므로 위젯은 다시 쓴다
    fn fill_row(self: &Rc<Self>) {
        let shown = self.shown.borrow();
        let mut chips = self.chips.borrow_mut();
        for (index, text) in shown.texts.iter().take(ROW_LIMIT).enumerate() {
            if let Some(chip) = chips.get(index) {
                chip.label.set_label(text);
                chip.slot
                    .update_property(&[gtk::accessible::Property::Label(text)]);
                chip.slot.set_visible(true);
            } else {
                let chip = self.chip(text, index);
                self.strip.append(&chip.slot);
                chips.push(chip);
            }
        }
        for chip in chips.iter().skip(shown.texts.len()) {
            chip.slot.set_visible(false);
        }
    }

    /// 스페이스가 고를 후보에 바탕을 두고, 줄 밖이면 보이게 민다
    fn highlight(&self) {
        let highlighted = self.shown.borrow().highlighted;
        for (index, chip) in self.chips.borrow().iter().enumerate() {
            if Some(index) == highlighted {
                chip.label.add_css_class("on");
                // 새 후보는 아직 배치되지 않았다. 처음 것을 고르므로 밀 것도 없다
                if let Some(bounds) = chip.slot.compute_bounds(&self.strip) {
                    self.row.hadjustment().clamp_page(
                        f64::from(bounds.x()),
                        f64::from(bounds.x() + bounds.width()),
                    );
                }
            } else {
                chip.label.remove_css_class("on");
            }
        }
    }

    /// 펼침 판을 채운다: 여섯 열에 차례대로 놓고, 긴 후보는 여러 열을 쓴다
    fn fill_sheet(self: &Rc<Self>) {
        clear(&self.sheet);
        // 높이가 없는 첫 줄로 여섯 열을 지킨다: 후보가 적어도 열의 너비가 같다
        for column in 0..PANEL_COLUMNS {
            let rule = gtk::Box::builder()
                .accessible_role(gtk::AccessibleRole::Presentation)
                .hexpand(true)
                .build();
            self.sheet.attach(&rule, i32::from(column), 0, 1, 1);
        }
        let width = self.row.root().map_or(0, |root| root.width());
        let column_width = width as f32 / f32::from(PANEL_COLUMNS);
        let shown = self.shown.borrow();
        let spans = shown.texts.iter().map(|text| span(text, column_width));
        for (index, (at, text)) in place(spans).into_iter().zip(&shown.texts).enumerate() {
            let chip = self.chip(text, index);
            chip.label.set_ellipsize(pango::EllipsizeMode::End);
            if Some(index) == shown.highlighted {
                chip.label.add_css_class("on");
            }
            chip.slot.set_size_request(-1, crate::view::BAR_HEIGHT);
            // 첫 줄은 열을 지키는 줄이다
            self.sheet.attach(
                &chip.slot,
                i32::from(at.column),
                at.row + 1,
                i32::from(at.span),
                1,
            );
        }
    }
}

/// 판에서 후보 하나의 자리
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    row: i32,
    column: u8,
    span: u8,
}

/// 열 수마다 차례대로 놓는다. 줄에 남은 열이 모자라면 다음 줄로 간다
fn place(spans: impl Iterator<Item = u8>) -> Vec<Place> {
    let (mut row, mut column) = (0, 0);
    spans
        .map(|span| {
            if column + span > PANEL_COLUMNS {
                row += 1;
                column = 0;
            }
            let place = Place { row, column, span };
            column += span;
            place
        })
        .collect()
}

/// 후보가 쓸 열 수. 글자의 너비를 어림한다: 한자·한글은 글자 크기만큼, 라틴 글자와 빈칸은 그 절반 남짓이다
fn span(text: &str, column_width: f32) -> u8 {
    if column_width <= 0.0 {
        return 1;
    }
    let width: f32 = text
        .chars()
        .map(|character| if character < '\u{1100}' { 0.55 } else { 1.0 })
        .sum::<f32>()
        * TEXT_SIZE
        + 2.0 * TEXT_PADDING;
    ((width / column_width).ceil() as u8).clamp(1, PANEL_COLUMNS)
}

fn clear(grid: &gtk::Grid) {
    while let Some(child) = grid.first_child() {
        grid.remove(&child);
    }
}

#[cfg(test)]
impl CandidateView {
    /// 후보 줄에 보이는 글
    pub fn row_texts(&self) -> Vec<String> {
        let chips = self.0.chips.borrow();
        chips
            .iter()
            .filter(|chip| chip.slot.is_visible())
            .map(|chip| chip.label.label().into())
            .collect()
    }

    /// 후보 줄에서 그 후보의 자리 (`relative` 위젯의 좌표)
    pub fn row_bounds(
        &self,
        index: usize,
        relative: &impl IsA<gtk::Widget>,
    ) -> gtk::graphene::Rect {
        self.0.chips.borrow()[index]
            .slot
            .compute_bounds(relative)
            .expect("a laid out candidate")
    }

    /// 펼침 판에 놓인 후보의 수
    pub fn sheet_len(&self) -> usize {
        self.0
            .sheet
            .observe_children()
            .n_items()
            .saturating_sub(u32::from(PANEL_COLUMNS)) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_candidates_take_one_column_and_long_ones_more() {
        // 1280px 화면: 한 열이 213px. 두 글자와 일곱 글자는 한 열, 여덟 글자부터 두 열
        let column = 1280.0 / 6.0;
        assert_eq!(span("你好", column), 1);
        assert_eq!(span("中华人民共和国", column), 1);
        assert_eq!(span("中华人民共和国成", column), 2);
        // 뜻풀이가 붙은 한자
        assert_eq!(span("韓 나라 한", column), 1);
        // 세로로 세운 태블릿(920px)에서도 두 글자는 한 열이다
        assert_eq!(span("你好", 920.0 / 6.0), 1);
        // 아무리 길어도 한 줄이고, 아직 배치되지 않았으면 한 열이다
        assert_eq!(span(&"很".repeat(200), column), PANEL_COLUMNS);
        assert_eq!(span("你好", 0.0), 1);
    }

    #[test]
    fn candidates_fill_rows_in_order() {
        let at = |row, column, span| Place { row, column, span };
        assert_eq!(
            place([1, 1, 2, 3, 6, 1].into_iter()),
            [
                at(0, 0, 1),
                at(0, 1, 1),
                at(0, 2, 2),
                // 남은 두 열에 들지 않으면 다음 줄이다
                at(1, 0, 3),
                at(2, 0, 6),
                at(3, 0, 1)
            ]
        );
    }
}

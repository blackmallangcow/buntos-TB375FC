// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 소프트웨어 업데이트: 업데이트와 새 커널을 받아 설치하고(PackageKit), 설치 앞의 상태로 되돌린다(apt-guard의
//! 스냅숏, buntos-bootimg의 이전 커널).
//!
//! 맨 위 카드의 단추로 buntOS와 커널을, 그 아래 카드의 단추로 앱과 시스템 부품을 설치한다. 부품은 Debian의 것이라 한 번에
//! 수백 개가 바뀌기도 하고 저장소가 며칠씩 맞지 않기도 해서, buntOS의 새 판과 묶지 않는다. 켜지지 않을 수 있는 커널이
//! 들어 있을 때만 그 대처법을 보이며 한 번 더 묻고, 거기서 커널을 뺄 수 있다. 되돌리기는 한 줄이고, 어느 때로 갈지는
//! 시트에서 고른다.
//!
//! 설치는 사람이 누를 때만 한다. 설치할 때마다 되돌릴 시점이 하나 생기고 셋까지만 남으므로, 저절로 설치하면 쓰던
//! 시점이 모르는 사이에 밀려난다. 이미 깔린 패키지를 올리는 것은 인증을 묻지 않고, 커널과 보드 꾸러미를 새로 깔거나
//! 되돌리는 것은 묻는다.
//! 설치는 packagekitd가 하므로 이 창을 닫거나 이 프로그램이 업데이트로 바뀌어도 끝까지 간다. 다시 열면 이어서 보인다

mod text;

use std::{
    cell::{Cell, RefCell},
    os::fd::OwnedFd,
    rc::Rc,
};

use bunt_i18n::{FluentArgs, Translations};
use bunt_packagekit::{
    self as packagekit, Cancel, Failure, Progress, Watch,
    updates::{self as offers, Batch, BoardOffers, KernelRelease, Updates},
};
use gtk4::{self as gtk, gio, glib, prelude::*};

use super::{Context, bind_switch, has_key, shell_settings};
use crate::{
    dbus::{self, Remote},
    system as machine,
    updates::{self, Change, KernelAfter, Point, System},
    widgets::{
        BadgeSize, Sheet, Tint, badge, description_label, group, keep_alive, page, rich_row,
        set_group_visible, switch_row,
    },
};

/// 셸이 하루에 한 번 확인할지 (shell/src/updates.rs)
const AUTOMATIC_KEY: &str = "check-for-updates";
/// 목록이 이보다 오래됐으면 페이지를 열 때 새로 받는다 (초)
const STALE_SECONDS: u32 = 24 * 3600;
/// 배터리로 쓰는 중에 이보다 적으면 설치하지 않는다 (%)
const MIN_BATTERY: u32 = 20;
/// 자세히 시트의 목록이 이보다 길면 스크롤한다 (px)
const DETAILS_HEIGHT: i32 = 320;

const LOGIN: &str = "org.freedesktop.login1";
const LOGIN_PATH: &str = "/org/freedesktop/login1";
const LOGIN_MANAGER: &str = "org.freedesktop.login1.Manager";
const UPOWER: &str = "org.freedesktop.UPower";
const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const UPOWER_DEVICE: &str = "org.freedesktop.UPower.Device";
/// UPower의 State: 방전 중
const DISCHARGING: u32 = 2;

pub fn build(context: &Rc<Context>) -> gtk::Widget {
    let (scroller, column) = page();
    // 다시 시작하라는 카드는 맨 위에 온다
    let banner = section();
    column.append(&banner);
    let hero = StatusRow::new(BadgeSize::Hero);
    let card = group(&column, None, None);
    card.append(&hero.row);
    let checked = CheckedLine::new(&context.tr);
    if let Some(section) = card.parent().and_downcast::<gtk::Box>() {
        section.append(&checked.line);
    }
    let parts = StatusRow::new(BadgeSize::Medium);
    parts.details.set_label(&context.tr.get("update-details"));
    let parts_card = group(&column, None, None);
    parts_card.append(&parts.row);
    let rollback = section();
    column.append(&rollback);
    automatic_group(&context.tr, &column);

    let page = Rc::new(UpdatePage {
        context: context.clone(),
        banner,
        hero,
        card,
        checked,
        parts,
        parts_card,
        rollback,
        running: machine::kernel_release().and_then(|release| KernelRelease::parse(&release)),
        state: RefCell::default(),
    });
    page.hero.button.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| page.clicked(Card::Buntos)
    ));
    page.parts.button.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| page.clicked(Card::Parts)
    ));
    page.parts.details.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| page.show_details()
    ));
    page.checked.button.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| {
            glib::spawn_future_local(page.check());
        }
    ));
    page.draw();
    // 창을 열어 둔 채 다른 곳에서 설치했을 수 있으므로 페이지에 돌아올 때마다 다시 읽는다
    scroller.connect_map(glib::clone!(
        #[weak]
        page,
        move |_| {
            glib::spawn_future_local(page.load());
        }
    ));
    keep_alive(&scroller, page);
    scroller.upcast()
}

fn section() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(20)
        .visible(false)
        .build()
}

fn remove_children(section: &gtk::Box) {
    while let Some(child) = section.first_child() {
        section.remove(&child);
    }
}

fn automatic_group(tr: &Translations, column: &gtk::Box) {
    let Some(settings) = shell_settings().filter(|settings| has_key(settings, AUTOMATIC_KEY))
    else {
        return;
    };
    let list = group(column, None, None);
    let (row, switch) = switch_row(
        &tr.get("update-automatic"),
        Some(&tr.get("update-automatic-description")),
    );
    bind_switch(&settings, AUTOMATIC_KEY, &switch);
    list.append(&row);
}

/// 상태를 알리는 줄에 보일 것
struct Headline {
    icon: &'static str,
    tint: Tint,
    title: String,
    description: Option<String>,
    progress: Option<Activity>,
    button: Option<Action>,
}

/// 줄 끝의 단추
struct Action {
    label: String,
    /// 권하는 단추인가
    suggested: bool,
    /// 다른 일이 도는 동안에는 눌리지 않는다
    sensitive: bool,
}

/// 도는 일을 보이는 꼴
enum Activity {
    /// 얼마나 됐는지 안다 (0~1)
    Bar(f64),
    Spinner,
}

/// 상태를 알리는 줄. 진행 상황은 1초에 몇 번씩 바뀌므로 다시 만들지 않고 글만 바꾼다. 숨겼다 다시 보이는 것도 안 된다:
/// 그 사이에 누르고 있던 취소 단추가 눌리지 않는다
struct StatusRow {
    row: gtk::ListBoxRow,
    size: BadgeSize,
    badge: gtk::Box,
    /// 지금 배지의 기호와 색
    shown: Cell<Option<(&'static str, Tint)>>,
    title: gtk::Label,
    description: gtk::Label,
    bar: gtk::ProgressBar,
    spinner: gtk::Spinner,
    /// 자세히 시트를 여는 단추. 쓰는 줄에서만 보인다
    details: gtk::Button,
    button: gtk::Button,
}

impl StatusRow {
    /// Hero는 맨 위 카드의 큰 줄, 나머지는 보통 행이다
    fn new(size: BadgeSize) -> Self {
        let hero = size == BadgeSize::Hero;
        let badge = gtk::Box::builder().valign(gtk::Align::Center).build();
        let title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes([if hero { "update-title" } else { "row-title" }])
            .build();
        let description = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .css_classes([if hero {
                "hero-description"
            } else {
                "row-subtitle"
            }])
            .build();
        let bar = gtk::ProgressBar::builder()
            .css_classes(["update-progress"])
            .build();
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(if hero { 2 } else { 0 })
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        text.append(&title);
        text.append(&bar);
        text.append(&description);
        let spinner = gtk::Spinner::builder().valign(gtk::Align::Center).build();
        let details = gtk::Button::builder()
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        let button = gtk::Button::builder().valign(gtk::Align::Center).build();
        let buttons = gtk::Box::builder().spacing(8).build();
        buttons.append(&details);
        buttons.append(&button);
        let content = gtk::Box::builder()
            .spacing(if hero { 14 } else { 10 })
            .build();
        for child in [
            badge.upcast_ref::<gtk::Widget>(),
            text.upcast_ref(),
            spinner.upcast_ref(),
            buttons.upcast_ref(),
        ] {
            content.append(child);
        }
        let row = gtk::ListBoxRow::builder()
            .child(&content)
            .activatable(false)
            .build();
        if hero {
            row.add_css_class("hero-row");
        }
        Self {
            row,
            size,
            badge,
            shown: Cell::default(),
            title,
            description,
            bar,
            spinner,
            details,
            button,
        }
    }

    fn show(&self, headline: &Headline) {
        let badge_look = Some((headline.icon, headline.tint));
        if self.shown.replace(badge_look) != badge_look {
            remove_children(&self.badge);
            self.badge
                .append(&badge(headline.icon, headline.tint, self.size));
        }
        self.title.set_text(&headline.title);
        let description = headline.description.as_deref();
        self.description.set_visible(description.is_some());
        self.description.set_text(description.unwrap_or_default());
        let fraction = match headline.progress {
            Some(Activity::Bar(fraction)) => Some(fraction),
            _ => None,
        };
        self.bar.set_visible(fraction.is_some());
        self.bar.set_fraction(fraction.unwrap_or_default());
        let spinning = matches!(headline.progress, Some(Activity::Spinner));
        self.spinner.set_visible(spinning);
        self.spinner.set_spinning(spinning);
        self.button.set_visible(headline.button.is_some());
        if let Some(action) = &headline.button {
            if self.button.label().as_deref() != Some(&action.label) {
                self.button.set_label(&action.label);
            }
            self.button.set_sensitive(action.sensitive);
            if action.suggested {
                self.button.add_css_class("suggested-action");
            } else {
                self.button.remove_css_class("suggested-action");
            }
        }
    }
}

/// 카드 아래의 "마지막 확인: … 다시 확인"
struct CheckedLine {
    line: gtk::Box,
    label: gtk::Label,
    button: gtk::Button,
}

impl CheckedLine {
    fn new(tr: &Translations) -> Self {
        let label = description_label("");
        label.set_hexpand(true);
        let button = gtk::Button::builder()
            .label(tr.get("update-check-again"))
            .css_classes(["update-check-again"])
            .build();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        line.append(&label);
        line.append(&button);
        Self {
            line,
            label,
            button,
        }
    }
}

/// 설치 단추가 있는 카드
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Card {
    /// 맨 위: buntOS와 커널
    Buntos,
    /// 앱과 시스템 부품
    Parts,
}

/// 도는 일
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Task {
    /// 목록을 받고 업데이트를 찾는다
    Check,
    /// buntOS를 설치한다. 받을 크기(바이트)를 알면 함께 보인다
    Buntos { size: Option<u64> },
    /// 커널을 설치한다
    Kernel { size: Option<u64> },
    /// 앱과 시스템 부품을 설치한다
    Parts { size: Option<u64> },
    /// 다른 프로그램이 패키지를 설치하는 중이다
    Other,
}

impl Task {
    fn is_install(self) -> bool {
        self != Self::Check
    }

    /// 우리가 시작한 설치인가. 얼마나 됐는지 보이고 멈출 수 있다
    fn is_ours(self) -> bool {
        !matches!(self, Self::Check | Self::Other)
    }

    /// 진행과 실패를 보일 카드
    fn card(self) -> Card {
        match self {
            Self::Parts { .. } => Card::Parts,
            _ => Card::Buntos,
        }
    }

    fn size(self) -> Option<u64> {
        match self {
            Self::Buntos { size } | Self::Kernel { size } | Self::Parts { size } => size,
            Self::Check | Self::Other => None,
        }
    }
}

/// 설치 한 단계. 차례로 하고 하나가 실패하면 멈춘다
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    task: Task,
    /// 아직 없는 패키지를 깐다. 관리자 인증을 묻는다
    new: bool,
    ids: Vec<String>,
}

impl Step {
    async fn run(&self, flags: u64, watch: &Watch) -> Result<packagekit::Outcome, Failure> {
        let ids = self.ids.clone();
        if self.new {
            packagekit::install_packages(flags, ids, watch).await
        } else {
            packagekit::update_packages(flags, ids, watch).await
        }
    }
}

/// 인증을 묻는 단계가 이어지면 하나로 합쳐 한 번만 묻게 한다
fn ask_once(steps: Vec<Step>) -> Vec<Step> {
    let mut joined: Vec<Step> = Vec::new();
    for step in steps {
        match joined.last_mut() {
            Some(last) if last.new && step.new => {
                last.ids.extend(step.ids);
                last.task = Task::Buntos {
                    size: last.task.size().zip(step.task.size()).map(|(a, b)| a + b),
                };
            }
            _ => joined.push(step),
        }
    }
    joined
}

struct Job {
    task: Task,
    progress: Progress,
    cancel: Cancel,
}

/// 실패해 카드에 남긴 것
struct Problem {
    task: Task,
    reason: String,
}

impl Problem {
    fn title(&self) -> &'static str {
        match self.task {
            Task::Check => "update-check-failed",
            Task::Kernel { .. } => "update-kernel-failed",
            Task::Parts { .. } => "update-parts-failed",
            Task::Buntos { .. } | Task::Other => "update-install-failed",
        }
    }
}

/// 미리 해 보아 안 받을 크기
#[derive(Default)]
struct Sizes {
    buntos: Option<u64>,
    kernel: Option<u64>,
    parts: Option<u64>,
}

#[derive(Default)]
struct State {
    system: Option<System>,
    history: Vec<Change>,
    /// 깔려 있는 buntOS의 판
    installed: Option<String>,
    updates: Updates,
    board: BoardOffers,
    sizes: Sizes,
    /// 도는 설치에서 커널을 뺐다
    without_kernel: bool,
    /// 목록을 마지막으로 받은 때
    checked: Option<glib::DateTime>,
    job: Option<Job>,
    problem: Option<Problem>,
}

impl State {
    /// 맨 위 카드가 설치할 것이 있나
    fn has_buntos(&self) -> bool {
        !self.updates.buntos.is_empty() || self.board != BoardOffers::default()
    }

    fn is_installing(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.task.is_install())
    }

    fn is_installing_on(&self, card: Card) -> bool {
        self.is_installing() && self.job_on(card).is_some()
    }

    /// 이 카드에서 도는 일
    fn job_on(&self, card: Card) -> Option<&Job> {
        self.job.as_ref().filter(|job| job.task.card() == card)
    }

    fn problem_on(&self, card: Card) -> Option<&Problem> {
        self.problem
            .as_ref()
            .filter(|problem| problem.task.card() == card)
    }

    /// 카드의 단추가 설치할 것. 저장소가 서로 맞지 않으면 없다
    fn steps(&self, card: Card, with_kernel: bool) -> Vec<Step> {
        let mut steps = Vec::new();
        match card {
            // 커널은 먼저 한다. 늘 인증을 묻는 것이 그것뿐이라, 내려받기를 기다린 끝이 아니라 누르자마자 묻는다
            Card::Buntos if !self.updates.buntos_is_broken() => {
                if with_kernel && let Some(kernel) = &self.board.kernel {
                    steps.push(Step {
                        task: Task::Kernel {
                            size: self.sizes.kernel,
                        },
                        new: true,
                        ids: vec![kernel.id.clone()],
                    });
                }
                // 보드 꾸러미는 같은 판의 buntos-desktop에 기대므로 새 판과 한 번에 깐다
                let mut ids: Vec<_> = self.board.support.iter().cloned().collect();
                ids.extend_from_slice(&self.updates.buntos.ids);
                if !ids.is_empty() {
                    steps.push(Step {
                        task: Task::Buntos {
                            size: self.sizes.buntos,
                        },
                        new: self.board.support.is_some(),
                        ids,
                    });
                }
            }
            Card::Parts if !self.updates.parts.is_empty() && !self.updates.parts_break_buntos() => {
                steps.push(Step {
                    task: Task::Parts {
                        size: self.sizes.parts,
                    },
                    new: false,
                    ids: self.updates.parts.ids.clone(),
                });
            }
            _ => {}
        }
        steps
    }
}

struct UpdatePage {
    context: Rc<Context>,
    /// 다시 시작하라는 카드
    banner: gtk::Box,
    /// 업데이트 카드: 첫 줄 아래에 무엇이 바뀌는지 놓는다
    card: gtk::ListBox,
    hero: StatusRow,
    checked: CheckedLine,
    /// 앱과 시스템 부품의 카드. 새것이 있을 때만 보인다
    parts: StatusRow,
    parts_card: gtk::ListBox,
    /// 되돌리기 줄
    rollback: gtk::Box,
    /// 켜져 있는 커널. 우리 커널이 아니면 None이다
    running: Option<KernelRelease>,
    state: RefCell<State>,
}

impl UpdatePage {
    // ---- 읽기 ----

    /// 페이지가 보일 때. 도는 설치가 있으면 끝날 때까지 이어서 보이고, 목록이 오래됐으면 새로 받는다
    async fn load(self: Rc<Self>) {
        if self.is_busy() {
            return;
        }
        let watch = self.begin(Task::Check);
        self.read_system().await;
        while let Some(running) = packagekit::running_change().await {
            // 무엇을 설치하는지는 서비스가 알려 주지 않는다. 맨 위 카드에 보인다
            let watch = self.begin(if running.update {
                Task::Buntos { size: None }
            } else {
                Task::Other
            });
            // 실패는 시작한 쪽이 알린다. 이 창이 시작했다가 다시 열린 것이어도 남은 업데이트가 그대로 보인다
            if let Err(failure) = packagekit::follow(&running.path, &watch).await {
                eprintln!("bunt-settings: the running update: {}", failure.details);
            }
            self.read_system().await;
            self.begin(Task::Check);
        }
        let age = self.read_checked().await;
        self.read_updates(&watch).await;
        if age.is_none_or(|age| age >= STALE_SECONDS) {
            self.receive().await;
        }
        self.finish();
    }

    /// 지금 확인
    async fn check(self: Rc<Self>) {
        if self.is_busy() {
            return;
        }
        self.begin(Task::Check);
        self.receive().await;
        self.finish();
    }

    /// 패키지 목록을 새로 받고 업데이트를 찾는다. 받지 못했으면 있던 목록의 것이라도 보인다
    async fn receive(self: &Rc<Self>) {
        let watch = self.begin(Task::Check);
        let received = packagekit::refresh_cache(&watch).await;
        self.read_checked().await;
        self.read_updates(&watch).await;
        if let Err(failure) = received {
            self.fail(Task::Check, &failure);
        }
    }

    async fn read_system(&self) {
        let system = updates::system().await;
        let installed = updates::installed_version().await;
        let mut state = self.state.borrow_mut();
        state.installed = installed;
        state.system = match system {
            Ok(system) => Some(system),
            Err(err) => {
                eprintln!("bunt-settings: could not read the restore points: {err:?}");
                None
            }
        };
        state.history = updates::history();
    }

    /// 목록을 마지막으로 받은 때를 읽고, 몇 초 지났는지 돌려준다
    async fn read_checked(&self) -> Option<u32> {
        let age = packagekit::seconds_since_refresh().await.ok().flatten()?;
        self.state.borrow_mut().checked = glib::DateTime::now_local()
            .and_then(|now| now.add_seconds(-f64::from(age)))
            .ok();
        Some(age)
    }

    /// 있는 목록에서 업데이트와 새 커널을 찾는다
    async fn read_updates(&self, watch: &Watch) {
        let updates = match packagekit::get_updates(watch).await {
            Ok(lines) => offers::sort(&lines),
            Err(failure) => {
                self.fail(Task::Check, &failure);
                return;
            }
        };
        let board = self.board_offers(watch).await;
        let steps = {
            let mut state = self.state.borrow_mut();
            state.updates = updates;
            state.board = board;
            state.sizes = Sizes::default();
            [
                state.steps(Card::Buntos, true),
                state.steps(Card::Parts, true),
            ]
            .concat()
        };
        // 해 보면 받을 크기와, 목록에는 없던 지울 패키지를 안다
        for step in steps {
            let outcome = match step.run(packagekit::FLAG_SIMULATE, watch).await {
                Ok(outcome) => outcome,
                Err(failure) => {
                    eprintln!(
                        "bunt-settings: simulating {:?}: {}",
                        step.task, failure.details
                    );
                    continue;
                }
            };
            let mut state = self.state.borrow_mut();
            let size = Some(outcome.download_size);
            match step.task {
                Task::Kernel { .. } => state.sizes.kernel = size,
                Task::Parts { .. } => {
                    state.sizes.parts = size;
                    state.updates.parts.set_removals(&outcome.packages);
                }
                _ => {
                    state.sizes.buntos = size;
                    state.updates.buntos.set_removals(&outcome.packages);
                }
            }
        }
    }

    /// 이 보드의 새 커널과 아직 없는 보드 꾸러미. 우리 커널로 켠 기기에만 있다
    async fn board_offers(&self, watch: &Watch) -> BoardOffers {
        let Some(running) = &self.running else {
            return BoardOffers::default();
        };
        // 이미 깔고 다시 시작하지 않은 커널이 있으면 그것보다 새것만 본다
        let current = self
            .state
            .borrow()
            .system
            .as_ref()
            .and_then(|system| system.boot_kernel.clone())
            .map(|boot| {
                if running.build > boot.build {
                    running.clone()
                } else {
                    boot
                }
            });
        match offers::board_offers(&running.board, current.as_ref(), watch).await {
            Ok(found) => found,
            Err(failure) => {
                eprintln!("bunt-settings: looking for a kernel: {}", failure.details);
                BoardOffers::default()
            }
        }
    }

    // ---- 도는 일 ----

    fn is_busy(&self) -> bool {
        self.state.borrow().job.is_some()
    }

    fn begin(self: &Rc<Self>, task: Task) -> Watch {
        let page = Rc::downgrade(self);
        let watch = Watch::new(Rc::new(move |progress| {
            let Some(page) = page.upgrade() else { return };
            if let Some(job) = page.state.borrow_mut().job.as_mut() {
                job.progress = progress;
            }
            page.draw_status();
        }));
        let same = {
            let mut state = self.state.borrow_mut();
            state.problem = None;
            let same = state.job.as_ref().is_some_and(|job| job.task == task);
            state.job = Some(Job {
                task,
                progress: Progress::default(),
                cancel: watch.cancel.clone(),
            });
            same
        };
        if same {
            self.draw_status();
        } else {
            self.draw();
        }
        watch
    }

    fn finish(self: &Rc<Self>) {
        self.state.borrow_mut().job = None;
        self.draw();
    }

    fn fail(&self, task: Task, failure: &Failure) {
        if failure.is_cancelled() {
            return;
        }
        eprintln!("bunt-settings: {task:?}: {failure:?}");
        let reason = text::failure(&self.context.tr, failure);
        self.state.borrow_mut().problem = Some(Problem { task, reason });
    }

    /// 카드의 것을 설치한다. 되돌릴 시점은 단계마다가 아니라 하나다(apt-guard는 조금 앞에 만든 스냅숏을 다시 쓴다)
    async fn install(self: Rc<Self>, card: Card, with_kernel: bool) {
        if self.is_busy() {
            return;
        }
        let steps = {
            let mut state = self.state.borrow_mut();
            state.without_kernel = !with_kernel;
            ask_once(state.steps(card, with_kernel))
        };
        let Some(first) = steps.first().map(|step| step.task) else {
            return;
        };
        let download = steps.iter().filter_map(|step| step.task.size()).sum();
        self.begin(first);
        if let Err(reason) = self.preflight(download).await {
            self.state.borrow_mut().problem = Some(Problem {
                task: first,
                reason,
            });
            self.finish();
            return;
        }
        let stay = StayOpen::new(self.context.window());
        let awake = keep_awake(&self.context.tr.get("page-update")).await;
        let mut failed = None;
        for step in steps {
            let watch = self.begin(step.task);
            if let Err(failure) = step.run(packagekit::FLAG_ONLY_TRUSTED, &watch).await {
                failed = Some((step.task, failure));
                break;
            }
        }
        drop(awake);
        // 성공하든 실패하든 바뀐 것과 되돌릴 시점을 다시 읽는다
        let watch = self.begin(Task::Check);
        self.read_system().await;
        self.read_updates(&watch).await;
        if let Some((task, failure)) = failed {
            self.fail(task, &failure);
        }
        self.finish();
        drop(stay);
    }

    /// 설치하다 멈출 까닭이 있으면 시작하기 전에 알린다
    async fn preflight(&self, size: u64) -> Result<(), String> {
        let tr = &self.context.tr;
        if let Some(charge) = discharging_battery().await
            && charge < f64::from(MIN_BATTERY)
        {
            let mut args = FluentArgs::new();
            args.set("percent", MIN_BATTERY);
            return Err(tr.get_with("update-failure-battery", &args));
        }
        let min_free = self
            .state
            .borrow()
            .system
            .as_ref()
            .map_or(0, |system| system.min_free_gb << 30);
        if let Some((_, free)) = machine::disk_space()
            && let Some(missing) = missing_space(free, size, min_free)
        {
            return Err(text::size(tr, "update-failure-free-space", missing));
        }
        Ok(())
    }

    async fn roll_back(self: Rc<Self>, target: Target) {
        self.rollback.set_sensitive(false);
        let (error, result) = match &target {
            Target::Point(point) => ("update-rollback-error", updates::roll_back(point).await),
            Target::PreviousKernel(build) => (
                "update-previous-kernel-error",
                updates::use_previous_kernel(*build).await,
            ),
        };
        self.rollback.set_sensitive(true);
        if let Err(err) = result
            && let Some(reason) = text::helper_failure(&self.context.tr, &err)
        {
            eprintln!("bunt-settings: {error}: {err:?}");
            self.context
                .notify(&text::reason(&self.context.tr, error, reason));
        }
        self.read_system().await;
        self.draw();
    }

    async fn restart(self: Rc<Self>) {
        let result = async {
            let login = Remote::new(&dbus::system().await?, LOGIN, LOGIN_PATH);
            // interactive: polkit이 인증을 물을 수 있게 한다
            login
                .call(LOGIN_MANAGER, "Reboot", Some((true,).to_variant()))
                .await
        };
        if let Err(err) = result.await {
            self.context
                .notify_error("update-restart-error", dbus::message(&err));
        }
    }

    // ---- 그리기 ----

    fn draw(self: &Rc<Self>) {
        self.draw_banner();
        self.draw_cards();
        self.draw_rollback();
    }

    /// 되돌렸거나, 도는 프로그램이 옛 파일을 쓰고 있거나, 새 커널을 깔았으면 다시 시작하게 한다
    fn draw_banner(self: &Rc<Self>) {
        remove_children(&self.banner);
        let tr = &self.context.tr;
        let state = self.state.borrow();
        let text = state.system.as_ref().and_then(|system| {
            let changes = updates::changes_since_boot(&state.history);
            text::restart(tr, system, self.running.as_ref(), &changes)
        });
        // buntOS의 설치가 이어지는 동안에는 끝난 것처럼 보이지 않게 한다
        let text = text.filter(|_| !state.is_installing_on(Card::Buntos));
        self.banner.set_visible(text.is_some());
        let Some((title, description)) = text else {
            return;
        };
        let hero = StatusRow::new(BadgeSize::Hero);
        hero.show(&Headline {
            icon: "system-reboot-symbolic",
            tint: Tint::Orange,
            title,
            description,
            progress: None,
            button: Some(Action {
                label: tr.get("update-restart"),
                suggested: true,
                sensitive: !state.is_installing(),
            }),
        });
        hero.button.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.confirm_restart()
        ));
        let list = group(&self.banner, None, None);
        list.add_css_class("update-restart");
        list.append(&hero.row);
    }

    fn confirm_restart(self: &Rc<Self>) {
        let tr = &self.context.tr;
        let sheet = self.sheet(
            &tr.get("update-restart-title"),
            None,
            "update-restart-confirm",
        );
        self.on_confirm(&sheet.confirm, &sheet, |page| {
            glib::spawn_future_local(page.restart());
        });
        sheet.present();
    }

    fn draw_cards(self: &Rc<Self>) {
        self.draw_status();
        while let Some(row) = self.hero.row.next_sibling() {
            self.card.remove(&row);
        }
        let tr = &self.context.tr;
        let state = self.state.borrow();
        let installing = state.is_installing_on(Card::Buntos);
        let problem = state.problem_on(Card::Buntos);
        // 다시 시작할 것만 남았으면 위의 카드로 넉넉하다. 되돌린 뒤 다시 시작하기 전에 하는 설치는 사라지므로 권하지
        // 않는다
        let restart = self.banner.is_visible();
        let idle = !state.has_buntos() && !installing && problem.is_none();
        set_group_visible(&self.card, !is_rolled_back(&state) && !(restart && idle));
        set_group_visible(
            &self.parts_card,
            !is_rolled_back(&state)
                && (!state.updates.parts.is_empty()
                    || state.job_on(Card::Parts).is_some()
                    || state.problem_on(Card::Parts).is_some()),
        );
        // 카드의 단추가 확인이면 두 번 놓지 않는다
        self.checked.line.set_visible(
            state.job.is_none() && problem.is_none() && !state.steps(Card::Buntos, true).is_empty(),
        );
        self.checked
            .label
            .set_text(&self.checked_text(&state).unwrap_or_default());

        if !state.updates.buntos.is_empty() || state.board.support.is_some() {
            let badge = badge(
                "org.buntos.Logo-symbolic",
                Tint::Graphite,
                BadgeSize::Medium,
            );
            let change = match state.updates.version() {
                Some(version) => text::version_change(state.installed.as_deref(), version),
                None => tr.get("update-buntos-device"),
            };
            let (row, _) = rich_row(Some(badge.upcast_ref()), "buntOS", Some(&change));
            self.card.append(&row);
        }
        let without_kernel = installing && state.without_kernel;
        if let Some(kernel) = state.board.kernel.as_ref().filter(|_| !without_kernel) {
            let badge = badge(
                "application-x-firmware-symbolic",
                Tint::Gray,
                BadgeSize::Medium,
            );
            let change = text::kernel_change(tr, self.running.as_ref(), kernel.build);
            let (row, _) = rich_row(
                Some(badge.upcast_ref()),
                &tr.get("update-kernel-row"),
                Some(&change),
            );
            self.card.append(&row);
        }
    }

    fn checked_text(&self, state: &State) -> Option<String> {
        let tr = &self.context.tr;
        let mut args = FluentArgs::new();
        args.set("when", text::when(tr, state.checked.as_ref()?));
        Some(tr.get_with("update-last-check", &args))
    }

    /// 두 카드에서 진행에 따라 바뀌는 줄
    fn draw_status(&self) {
        let state = self.state.borrow();
        self.hero.show(&self.headline(&state));
        self.parts.show(&self.parts_line(&state));
        self.parts
            .details
            .set_visible(!state.updates.parts.is_empty() && state.job_on(Card::Parts).is_none());
    }

    /// 도는 일을 보이는 줄
    fn job_line(&self, job: &Job, icon: &'static str, tint: Tint) -> Headline {
        let tr = &self.context.tr;
        let ours = job.task.is_ours();
        Headline {
            icon,
            tint,
            title: tr.get(text::job_title(job)),
            description: text::job_detail(tr, job),
            progress: Some(match job.progress.percentage {
                Some(percentage) if ours => Activity::Bar(f64::from(percentage) / 100.0),
                _ => Activity::Spinner,
            }),
            button: (job.progress.can_cancel && ours).then(|| Action {
                label: tr.get("cancel"),
                suggested: false,
                sensitive: true,
            }),
        }
    }

    /// 하지 못했거나 할 수 없는 까닭을 알리는 줄
    fn warning(&self, title: &str, reason: String, button: Option<Action>) -> Headline {
        Headline {
            icon: "software-update-urgent-symbolic",
            tint: Tint::Orange,
            title: self.context.tr.get(title),
            description: Some(reason),
            progress: None,
            button,
        }
    }

    /// 맨 위 카드의 첫 줄: buntOS와 커널
    fn headline(&self, state: &State) -> Headline {
        let tr = &self.context.tr;
        let icon = super::Page::Update.icon();
        if let Some(job) = state.job_on(Card::Buntos) {
            let tint = if job.task.is_install() {
                Tint::Blue
            } else {
                Tint::Gray
            };
            return self.job_line(job, icon, tint);
        }
        // 부품을 설치하는 동안에는 그대로 두되 눌리지 않는다
        let action = |label: &str, suggested| {
            Some(Action {
                label: tr.get(label),
                suggested,
                sensitive: state.job.is_none(),
            })
        };
        if let Some(problem) = state.problem_on(Card::Buntos) {
            self.warning(
                problem.title(),
                problem.reason.clone(),
                action("update-retry", false),
            )
        } else if state.updates.buntos_is_broken() {
            let reason = tr.get("update-broken-description");
            self.warning("update-broken", reason, action("update-check", false))
        } else if state.has_buntos() {
            Headline {
                icon,
                tint: Tint::Blue,
                title: tr.get("update-available"),
                description: Some(self.offer_text(state)),
                progress: None,
                button: action("update-now", true),
            }
        } else {
            Headline {
                icon: "object-select-symbolic",
                tint: Tint::Green,
                title: tr.get(if state.updates.parts.is_empty() {
                    "update-none"
                } else {
                    "update-none-buntos"
                }),
                description: self.checked_text(state),
                progress: None,
                button: action("update-check", false),
            }
        }
    }

    /// 앱과 시스템 부품의 줄
    fn parts_line(&self, state: &State) -> Headline {
        let tr = &self.context.tr;
        let icon = "package-x-generic-symbolic";
        if let Some(job) = state.job_on(Card::Parts) {
            return self.job_line(job, icon, Tint::Gray);
        }
        // 저장소가 서로 맞지 않으면 단추가 없다
        let action = |label: &str| {
            (!state.steps(Card::Parts, true).is_empty()).then(|| Action {
                label: tr.get(label),
                suggested: false,
                sensitive: state.job.is_none(),
            })
        };
        if let Some(problem) = state.problem_on(Card::Parts) {
            return self.warning(
                problem.title(),
                problem.reason.clone(),
                action("update-retry"),
            );
        }
        Headline {
            icon,
            tint: Tint::Gray,
            title: tr.get("update-parts-title"),
            description: Some(if state.updates.parts_break_buntos() {
                tr.get("update-parts-broken")
            } else {
                text::parts(tr, &state.updates.parts, state.sizes.parts)
            }),
            progress: None,
            button: action("update-parts-now"),
        }
    }

    /// "84 MB · 설치한 뒤 다시 시작해야 합니다"
    fn offer_text(&self, state: &State) -> String {
        let restart = self.context.tr.get("update-needs-restart");
        let size = state.sizes.buntos.unwrap_or_default() + state.sizes.kernel.unwrap_or_default();
        if size > 0 {
            format!("{} · {restart}", glib::format_size(size))
        } else {
            restart
        }
    }

    /// 도는 중이면 취소, 설치할 것이 있으면 설치, 없으면 확인
    fn clicked(self: &Rc<Self>, card: Card) {
        let (cancel, install) = {
            let state = self.state.borrow();
            let cancel = state.job_on(card).map(|job| job.cancel.clone());
            let check_failed = state
                .problem_on(card)
                .is_some_and(|problem| problem.task == Task::Check);
            (cancel, !check_failed && !state.steps(card, true).is_empty())
        };
        if let Some(cancel) = cancel {
            cancel.request();
        } else if install {
            self.confirm_install(card);
        } else {
            glib::spawn_future_local(self.clone().check());
        }
    }

    /// 업데이트할 앱과 부품의 이름과 판
    fn show_details(self: &Rc<Self>) {
        let tr = &self.context.tr;
        let sheet = Sheet::new(
            self.context.window().as_ref(),
            None,
            &tr.get("update-parts-title"),
            None,
            None,
            &tr.get("ok"),
        );
        let lines = package_list();
        let state = self.state.borrow();
        let Batch {
            packages, removals, ..
        } = &state.updates.parts;
        // 보안 고침을 먼저 보인다
        let security = tr.get("update-details-security");
        let (first, rest): (Vec<_>, Vec<_>) = packages.iter().partition(|update| update.security);
        for update in first.iter().chain(&rest) {
            let mark = update.security.then_some(security.as_str());
            lines.append(&package_line(&update.name, &update.version, mark));
        }
        if !removals.is_empty() {
            lines.append(
                &gtk::Label::builder()
                    .label(tr.get("update-details-removals"))
                    .xalign(0.0)
                    .css_classes(["update-list-heading"])
                    .build(),
            );
            for name in removals {
                lines.append(&package_line(name, "", None));
            }
        }
        sheet.content.append(&scrolled(&lines));
        sheet.confirm.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            sheet.window,
            move |_| window.close()
        ));
        sheet.present();
    }

    /// 커널도 없고 지울 것도 없으면 바로 시작한다
    fn confirm_install(self: &Rc<Self>, card: Card) {
        let state = self.state.borrow();
        let (removals, kernel) = match card {
            Card::Buntos => (&state.updates.buntos.removals, state.board.kernel.is_some()),
            Card::Parts => (&state.updates.parts.removals, false),
        };
        if !kernel && removals.is_empty() {
            drop(state);
            glib::spawn_future_local(self.clone().install(card, true));
            return;
        }
        let tr = &self.context.tr;
        let removals_title = text::count(tr, "update-removals", removals.len());
        // 커널을 빼도 설치할 것이 남는가
        let more = kernel && !state.steps(card, false).is_empty();
        let sheet = if kernel {
            let title = tr.get(if more {
                "update-kernel-title"
            } else {
                "update-kernel-only-title"
            });
            let hint = state
                .system
                .as_ref()
                .and_then(|system| text::recovery(tr, "update-kernel-description", system));
            self.sheet(&title, hint.as_deref(), "update-confirm")
        } else {
            self.sheet(&removals_title, None, "update-confirm")
        };
        if !removals.is_empty() {
            if kernel {
                sheet.content.append(&sheet_text(&removals_title));
            }
            let lines = package_list();
            for name in removals {
                lines.append(&package_line(name, "", None));
            }
            sheet.content.append(&scrolled(&lines));
        }
        if more {
            let without = sheet.add_button(&tr.get("update-without-kernel"));
            self.on_confirm(&without, &sheet, move |page| {
                glib::spawn_future_local(page.install(card, false));
            });
        }
        self.on_confirm(&sheet.confirm, &sheet, move |page| {
            glib::spawn_future_local(page.install(card, true));
        });
        sheet.present();
    }

    fn draw_rollback(self: &Rc<Self>) {
        remove_children(&self.rollback);
        let state = self.state.borrow();
        let system = state.system.as_ref().filter(|system| {
            !system.rollback_pending
                && !state.is_installing()
                && (!system.points.is_empty() || system.previous_kernel.is_some())
        });
        self.rollback.set_visible(system.is_some());
        let Some(system) = system else { return };
        let tr = &self.context.tr;
        let list = group(&self.rollback, None, None);
        let (row, accessories) = rich_row(
            None,
            &tr.get("update-rollback-title"),
            Some(&tr.get(if system.home_apart {
                "update-rollback-description"
            } else {
                "update-rollback-description-home"
            })),
        );
        let button = self.button("update-rollback", Self::choose_point);
        button.set_sensitive(state.job.is_none());
        accessories.append(&button);
        list.append(&row);
    }

    /// 언제로 되돌릴지 고른다. 고른 것에 따라 사라지는 것을 적는다
    fn choose_point(self: &Rc<Self>) {
        let tr = &self.context.tr;
        let state = self.state.borrow();
        let Some(system) = &state.system else { return };
        let sheet = self.sheet(
            &tr.get("update-rollback-question"),
            None,
            "update-rollback-confirm",
        );
        let list = group(&sheet.content, None, None);
        let note = sheet_text("");
        let chosen: Rc<RefCell<Option<Target>>> = Rc::default();
        let mut first: Option<gtk::CheckButton> = None;
        for choice in choices(tr, system, &state.history) {
            let check = gtk::CheckButton::builder()
                .valign(gtk::Align::Center)
                .sensitive(choice.target.is_some())
                .build();
            let (row, _) = rich_row(
                Some(check.upcast_ref()),
                &choice.title,
                choice.subtitle.as_deref(),
            );
            row.set_sensitive(choice.target.is_some());
            row.set_activatable(true);
            list.append(&row);
            let Some(target) = choice.target else {
                continue;
            };
            let consequence = tr.get(match (&target, system.home_apart) {
                (Target::PreviousKernel(_), _) => "update-rollback-note-kernel",
                (Target::Point(_), true) => "update-rollback-note",
                (Target::Point(_), false) => "update-rollback-note-home",
            });
            check.connect_toggled(glib::clone!(
                #[strong]
                chosen,
                #[weak]
                note,
                move |check| {
                    if check.is_active() {
                        chosen.replace(Some(target.clone()));
                        note.set_text(&consequence);
                    }
                }
            ));
            match &first {
                Some(first) => check.set_group(Some(first)),
                None => first = Some(check),
            }
        }
        list.connect_row_activated(|_, row| {
            if let Some(check) = row
                .child()
                .and_then(|content| content.first_child())
                .and_downcast::<gtk::CheckButton>()
            {
                check.set_active(true);
            }
        });
        match &first {
            Some(first) => first.set_active(true),
            None => sheet.confirm.set_sensitive(false),
        }
        sheet.content.append(&note);
        if let Some(hint) = text::recovery(tr, "update-recovery-note", system) {
            let hint = sheet_text(&hint);
            hint.add_css_class("update-sheet-hint");
            sheet.content.append(&hint);
        }
        self.on_confirm(&sheet.confirm, &sheet, move |page| {
            let Some(target) = chosen.borrow().clone() else {
                return;
            };
            glib::spawn_future_local(page.roll_back(target));
        });
        sheet.present();
    }

    /// 취소와 확인이 있는 시트
    fn sheet(&self, title: &str, description: Option<&str>, confirm: &str) -> Sheet {
        let tr = &self.context.tr;
        Sheet::new(
            self.context.window().as_ref(),
            None,
            title,
            description,
            Some(&tr.get("cancel")),
            &tr.get(confirm),
        )
    }

    fn button(self: &Rc<Self>, label: &str, act: impl Fn(&Rc<Self>) + 'static) -> gtk::Button {
        let button = gtk::Button::builder()
            .label(self.context.tr.get(label))
            .valign(gtk::Align::Center)
            .build();
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| act(&page)
        ));
        button
    }

    /// 단추를 누르면 시트를 닫고 일을 한다
    fn on_confirm(
        self: &Rc<Self>,
        button: &gtk::Button,
        sheet: &Sheet,
        act: impl Fn(Rc<Self>) + 'static,
    ) {
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[weak(rename_to = window)]
            sheet.window,
            move |_| {
                window.close();
                act(page);
            }
        ));
    }
}

/// 되돌릴 곳
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    /// 시점의 상태로. 커널이 그 뒤에 바뀌었으면 커널도 함께 돌아간다
    Point(Point),
    /// 커널만 이전 빌드로
    PreviousKernel(u32),
}

/// 되돌리기 시트의 한 줄
#[derive(Debug, PartialEq, Eq)]
struct Choice {
    title: String,
    subtitle: Option<String>,
    /// 고를 수 없으면 None이다
    target: Option<Target>,
}

fn choices(tr: &Translations, system: &System, history: &[Change]) -> Vec<Choice> {
    let mut next = None;
    let mut choices = Vec::new();
    for point in &system.points {
        let changes = updates::changes_after(point, next.replace(point), history);
        let Some(time) = point.time() else { continue };
        let usable = point.kernel != KernelAfter::Missing;
        choices.push(Choice {
            title: text::when(tr, &time),
            subtitle: if usable {
                text::before(tr, &changes)
            } else {
                Some(tr.get("update-point-no-kernel"))
            },
            target: usable.then(|| Target::Point(point.clone())),
        });
    }
    if let Some(previous) = &system.previous_kernel {
        choices.push(Choice {
            title: tr.get("update-kernel-only"),
            subtitle: Some(text::kernel_change(
                tr,
                system.boot_kernel.as_ref(),
                previous.build,
            )),
            target: Some(Target::PreviousKernel(previous.build)),
        });
    }
    choices
}

/// 설치하는 동안 창을 닫으면 숨기기만 한다. 프로그램이 끝나면 잠자기 막기도 풀리기 때문이다. 다시 열면 이 창이 그대로
/// 나오고, 끝날 때까지 열지 않으면 그때 닫는다
struct StayOpen(Option<gtk::Window>);

impl StayOpen {
    fn new(window: Option<gtk::Window>) -> Self {
        if let Some(window) = &window {
            window.set_hide_on_close(true);
        }
        Self(window)
    }
}

impl Drop for StayOpen {
    fn drop(&mut self) {
        if let Some(window) = self.0.take() {
            window.set_hide_on_close(false);
            if !window.is_visible() {
                window.close();
            }
        }
    }
}

/// 설치가 끝날 때까지 잠들지 않게 한다. 다시 시작과 종료는 PackageKit이 막는다. 돌려준 것을 놓으면 풀린다
async fn keep_awake(why: &str) -> Option<OwnedFd> {
    let bus = dbus::system().await.ok()?;
    let arguments = ("sleep:handle-lid-switch", "bunt-settings", why, "block").to_variant();
    let reply = bus
        .call_with_unix_fd_list_future(
            Some(LOGIN),
            LOGIN_PATH,
            LOGIN_MANAGER,
            "Inhibit",
            Some(&arguments),
            None,
            gio::DBusCallFlags::NONE,
            -1,
            gio::UnixFDList::NONE,
        )
        .await;
    match reply {
        Ok((_, files)) => files?.get(0).ok(),
        Err(err) => {
            eprintln!("bunt-settings: could not hold off sleep: {}", err.message());
            None
        }
    }
}

/// 배터리로 쓰는 중이면 남은 양(%)
async fn discharging_battery() -> Option<f64> {
    let bus = dbus::system().await.ok()?;
    let device = Remote::new(&bus, UPOWER, DISPLAY_DEVICE);
    let state = device.get(UPOWER_DEVICE, "State").await.ok()?;
    if state.get::<u32>()? != DISCHARGING {
        return None;
    }
    let charge = device.get(UPOWER_DEVICE, "Percentage").await.ok()?;
    charge.get()
}

/// 받고 나서도 시점을 만들 여유가 남으려면 더 있어야 하는 크기
fn missing_space(free: u64, download: u64, min_free: u64) -> Option<u64> {
    let needed = download.saturating_add(min_free);
    (free < needed).then(|| needed - free)
}

fn is_rolled_back(state: &State) -> bool {
    state
        .system
        .as_ref()
        .is_some_and(|system| system.rollback_pending)
}

/// 시트의 본문 글
fn sheet_text(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(48)
        .css_classes(["update-sheet-text"])
        .build()
}

fn package_list() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["update-list"])
        .build()
}

fn package_line(name: &str, version: &str, mark: Option<&str>) -> gtk::Box {
    let line = gtk::Box::builder()
        .spacing(8)
        .css_classes(["update-line"])
        .build();
    line.append(
        &gtk::Label::builder()
            .label(name)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["row-title"])
            .build(),
    );
    if let Some(mark) = mark {
        line.append(
            &gtk::Label::builder()
                .label(mark)
                .css_classes(["update-security"])
                .build(),
        );
    }
    line.append(
        &gtk::Label::builder()
            .label(version)
            .xalign(1.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .css_classes(["row-subtitle"])
            .build(),
    );
    line
}

fn scrolled(lines: &gtk::Box) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(DETAILS_HEIGHT)
        .child(lines)
        .build()
}

#[cfg(test)]
mod tests {
    use bunt_packagekit::{PackageLine, info, updates::Kernel};

    use super::*;

    #[test]
    fn a_restore_point_needs_room_after_the_download() {
        let gb = 1 << 30;
        assert_eq!(missing_space(4 * gb, gb / 2, 3 * gb), None);
        assert_eq!(missing_space(3 * gb, gb / 2, 3 * gb), Some(gb / 2));
        // 여유를 정해 두지 않은 시스템(시점이 없다)에서는 받을 만큼만 있으면 된다
        assert_eq!(missing_space(gb, gb / 2, 0), None);
    }

    fn state(kernel: bool, support: bool, removals: &[&str]) -> State {
        let line = |id: &str| PackageLine {
            info: info::NORMAL,
            id: id.to_owned(),
            summary: String::new(),
        };
        let mut updates = offers::sort(&[
            line("buntos-desktop;1.0.6+r1020.gabc;arm64;buntos"),
            line("bash;5.3-4;arm64;debian"),
        ]);
        updates.parts.removals = removals.iter().map(|name| (*name).to_owned()).collect();
        State {
            updates,
            board: BoardOffers {
                kernel: kernel.then(|| Kernel {
                    build: 395,
                    id: "kernel".to_owned(),
                }),
                support: support.then(|| "board".to_owned()),
            },
            sizes: Sizes {
                buntos: Some(30),
                kernel: Some(20),
                parts: Some(1000),
            },
            ..State::default()
        }
    }

    #[test]
    fn each_card_installs_its_own() {
        let desktop = "buntos-desktop;1.0.6+r1020.gabc;arm64;buntos";
        let steps = |state: &State, card, with_kernel| -> Vec<_> {
            ask_once(state.steps(card, with_kernel))
                .into_iter()
                .map(|step| (step.task, step.new, step.ids.join(" ")))
                .collect()
        };
        let buntos = |size| Task::Buntos { size: Some(size) };
        let kernel = Task::Kernel { size: Some(20) };
        let both = state(true, false, &[]);
        assert_eq!(
            steps(&both, Card::Buntos, true),
            [
                (kernel, true, "kernel".to_owned()),
                (buntos(30), false, desktop.to_owned())
            ]
        );
        assert_eq!(
            steps(&both, Card::Buntos, false),
            [(buntos(30), false, desktop.to_owned())]
        );
        assert_eq!(
            steps(&both, Card::Parts, true),
            [(
                Task::Parts { size: Some(1000) },
                false,
                "bash;5.3-4;arm64;debian".to_owned()
            )]
        );
        // 보드 꾸러미도 인증을 물으므로 커널과 한 번에 깐다
        assert_eq!(
            steps(&state(true, true, &[]), Card::Buntos, true),
            [(buntos(50), true, format!("kernel board {desktop}"))]
        );
        assert_eq!(
            steps(&state(false, true, &[]), Card::Buntos, true),
            [(buntos(30), true, format!("board {desktop}"))]
        );
    }

    #[test]
    fn a_broken_repository_does_not_hold_buntos_back() {
        let state = state(false, false, &["buntos-desktop"]);
        assert!(state.steps(Card::Parts, true).is_empty());
        assert_eq!(state.steps(Card::Buntos, true).len(), 1);
    }

    #[test]
    fn a_point_is_chosen_by_what_it_undoes() {
        let tr = Translations::from_source(
            "ko",
            include_str!("../../../i18n/ko/bunt-settings-update.ftl"),
        );
        let point = |name: &str, kernel| Point {
            name: name.to_owned(),
            kernel,
        };
        let new = point("apt-20261222-093000", KernelAfter::Previous);
        let old = point("apt-20261211-192144", KernelAfter::Missing);
        let system = System {
            points: vec![new.clone(), old],
            boot_kernel: KernelRelease::parse("7.2.12-tb375fc-395"),
            previous_kernel: KernelRelease::parse("7.2.12-tb375fc-393"),
            ..System::default()
        };
        let choices = choices(&tr, &system, &[]);
        let targets: Vec<_> = choices.iter().map(|choice| choice.target.clone()).collect();
        // 맞는 커널이 없는 시점은 보이되 고를 수 없다
        assert_eq!(
            targets,
            [
                Some(Target::Point(new)),
                None,
                Some(Target::PreviousKernel(393))
            ]
        );
        assert_eq!(choices[2].title, "커널만");
        assert_eq!(choices[2].subtitle.as_deref(), Some("#395 → #393"));
    }
}

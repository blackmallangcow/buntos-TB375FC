// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 소프트웨어 업데이트: 업데이트와 새 커널을 받아 설치하고(PackageKit), 설치 앞의 상태로 되돌린다(apt-guard의
//! 스냅숏, buntos-bootimg의 이전 커널).
//!
//! 맨 위 카드의 단추 하나로 모두 설치한다. 켜지지 않을 수 있는 커널이 들어 있을 때만 그 대처법을 보이며 한 번 더
//! 묻고, 거기서 커널을 뺄 수 있다. 되돌리기는 한 줄이고, 어느 때로 갈지는 시트에서 고른다.
//!
//! 설치는 사람이 누를 때만 한다. 설치할 때마다 되돌릴 시점이 하나 생기고 셋까지만 남으므로, 저절로 설치하면 쓰던
//! 시점이 모르는 사이에 밀려난다. 이미 깔린 패키지를 올리는 것은 인증을 묻지 않고, 커널을 깔거나 되돌리는 것은 묻는다.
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
    updates::{self as offers, Kernel, KernelRelease, Updates},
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
    let hero = Hero::new();
    let card = group(&column, None, None);
    card.append(&hero.row);
    let checked = CheckedLine::new(&context.tr);
    if let Some(section) = card.parent().and_downcast::<gtk::Box>() {
        section.append(&checked.line);
    }
    let rollback = section();
    column.append(&rollback);
    automatic_group(&context.tr, &column);

    let page = Rc::new(UpdatePage {
        context: context.clone(),
        banner,
        hero,
        card,
        checked,
        rollback,
        running: machine::kernel_release().and_then(|release| KernelRelease::parse(&release)),
        state: RefCell::default(),
    });
    page.hero.button.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| page.hero_clicked()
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

/// 카드의 첫 줄에 보일 것
struct Headline {
    icon: &'static str,
    tint: Tint,
    title: String,
    description: Option<String>,
    progress: Option<Activity>,
    /// 단추의 글과, 권하는 단추인지
    button: Option<(String, bool)>,
}

/// 도는 일을 보이는 꼴
enum Activity {
    /// 얼마나 됐는지 안다 (0~1)
    Bar(f64),
    Spinner,
}

/// 카드의 첫 줄. 진행 상황은 1초에 몇 번씩 바뀌므로 다시 만들지 않고 글만 바꾼다. 숨겼다 다시 보이는 것도 안 된다:
/// 그 사이에 누르고 있던 취소 단추가 눌리지 않는다
struct Hero {
    row: gtk::ListBoxRow,
    badge: gtk::Box,
    /// 지금 배지의 기호와 색
    shown: Cell<Option<(&'static str, Tint)>>,
    title: gtk::Label,
    description: gtk::Label,
    bar: gtk::ProgressBar,
    spinner: gtk::Spinner,
    button: gtk::Button,
}

impl Hero {
    fn new() -> Self {
        let badge = gtk::Box::builder().valign(gtk::Align::Center).build();
        let title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["update-title"])
            .build();
        let description = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .css_classes(["hero-description"])
            .build();
        let bar = gtk::ProgressBar::builder()
            .css_classes(["update-progress"])
            .build();
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        text.append(&title);
        text.append(&bar);
        text.append(&description);
        let spinner = gtk::Spinner::builder().valign(gtk::Align::Center).build();
        let button = gtk::Button::builder().valign(gtk::Align::Center).build();
        let content = gtk::Box::builder().spacing(14).build();
        for child in [
            badge.upcast_ref::<gtk::Widget>(),
            text.upcast_ref(),
            spinner.upcast_ref(),
            button.upcast_ref(),
        ] {
            content.append(child);
        }
        let row = gtk::ListBoxRow::builder()
            .child(&content)
            .activatable(false)
            .css_classes(["hero-row"])
            .build();
        Self {
            row,
            badge,
            shown: Cell::default(),
            title,
            description,
            bar,
            spinner,
            button,
        }
    }

    fn show(&self, headline: &Headline) {
        let badge_look = Some((headline.icon, headline.tint));
        if self.shown.replace(badge_look) != badge_look {
            remove_children(&self.badge);
            self.badge
                .append(&badge(headline.icon, headline.tint, BadgeSize::Hero));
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
        if let Some((label, suggested)) = &headline.button {
            if self.button.label().as_deref() != Some(label) {
                self.button.set_label(label);
            }
            if *suggested {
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

/// 도는 일
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Task {
    /// 목록을 받고 업데이트를 찾는다
    Check,
    /// 업데이트를 설치한다. 받을 크기(바이트)를 알면 함께 보인다
    Update { size: Option<u64> },
    /// 커널을 설치한다
    Kernel { size: Option<u64> },
    /// 다른 프로그램이 패키지를 설치하는 중이다
    Other,
}

impl Task {
    fn is_install(self) -> bool {
        self != Self::Check
    }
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
            Task::Update { .. } | Task::Other => "update-install-failed",
        }
    }
}

#[derive(Default)]
struct State {
    system: Option<System>,
    history: Vec<Change>,
    updates: Updates,
    kernel: Option<Kernel>,
    /// 미리 해 보아 안, 업데이트와 커널의 받을 크기
    update_size: Option<u64>,
    kernel_size: Option<u64>,
    /// 도는 설치에서 커널을 뺐다
    without_kernel: bool,
    /// 목록을 마지막으로 받은 때
    checked: Option<glib::DateTime>,
    job: Option<Job>,
    problem: Option<Problem>,
}

impl State {
    fn has_updates(&self) -> bool {
        !self.updates.is_empty() || self.kernel.is_some()
    }

    fn is_installing(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.task.is_install())
    }
}

struct UpdatePage {
    context: Rc<Context>,
    /// 다시 시작하라는 카드
    banner: gtk::Box,
    /// 업데이트 카드: 첫 줄 아래에 무엇이 바뀌는지 놓는다
    card: gtk::ListBox,
    hero: Hero,
    checked: CheckedLine,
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
            let watch = self.begin(if running.update {
                Task::Update { size: None }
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
        let mut state = self.state.borrow_mut();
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
        let mut updates = match packagekit::get_updates(watch).await {
            Ok(lines) => offers::sort(&lines),
            Err(failure) => {
                self.fail(Task::Check, &failure);
                return;
            }
        };
        // 해 보면 받을 크기와, 목록에는 없던 지울 패키지를 안다
        let mut update_size = None;
        if !updates.is_empty() {
            let ids = updates.ids.clone();
            match packagekit::update_packages(packagekit::FLAG_SIMULATE, ids, watch).await {
                Ok(outcome) => {
                    updates.add_removals(&outcome.packages);
                    update_size = Some(outcome.download_size);
                }
                Err(failure) => {
                    eprintln!("bunt-settings: simulating the update: {}", failure.details);
                }
            }
        }
        let kernel = self.newer_kernel(watch).await;
        let mut kernel_size = None;
        if let Some(kernel) = &kernel {
            let ids = vec![kernel.id.clone()];
            match packagekit::install_packages(packagekit::FLAG_SIMULATE, ids, watch).await {
                Ok(outcome) => kernel_size = Some(outcome.download_size),
                Err(failure) => {
                    eprintln!("bunt-settings: simulating the kernel: {}", failure.details);
                }
            }
        }
        let mut state = self.state.borrow_mut();
        state.updates = updates;
        state.update_size = update_size;
        state.kernel = kernel;
        state.kernel_size = kernel_size;
    }

    async fn newer_kernel(&self, watch: &Watch) -> Option<Kernel> {
        // 이미 깔고 다시 시작하지 않은 커널이 있으면 그것보다 새것만 본다
        let current = {
            let state = self.state.borrow();
            let boot = state.system.as_ref()?.boot_kernel.clone()?;
            match &self.running {
                Some(running) if running.build > boot.build => running.clone(),
                _ => boot,
            }
        };
        match offers::newer_kernel(&current, watch).await {
            Ok(kernel) => kernel,
            Err(failure) => {
                eprintln!("bunt-settings: looking for a kernel: {}", failure.details);
                None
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
            page.draw_hero();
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
            self.draw_hero();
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

    /// 업데이트를 설치한다. 커널은 먼저 한다. 인증을 묻는 것이 그것뿐이라, 내려받기를 기다린 끝이 아니라 누르자마자
    /// 묻는다. 두 설치의 되돌릴 시점은 하나다(apt-guard는 조금 앞에 만든 스냅숏을 다시 쓴다)
    async fn install(self: Rc<Self>, with_kernel: bool) {
        if self.is_busy() {
            return;
        }
        let mut steps = Vec::new();
        {
            let mut state = self.state.borrow_mut();
            state.without_kernel = !with_kernel;
            if with_kernel && let Some(kernel) = &state.kernel {
                let size = state.kernel_size;
                steps.push((Task::Kernel { size }, vec![kernel.id.clone()]));
            }
            if !state.updates.is_empty() {
                let size = state.update_size;
                steps.push((Task::Update { size }, state.updates.ids.clone()));
            }
        }
        let Some((first, _)) = steps.first().cloned() else {
            return;
        };
        let download = steps
            .iter()
            .filter_map(|(task, _)| match task {
                Task::Update { size } | Task::Kernel { size } => *size,
                _ => None,
            })
            .sum();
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
        for (task, ids) in steps {
            let watch = self.begin(task);
            let flags = packagekit::FLAG_ONLY_TRUSTED;
            let installed = match task {
                Task::Kernel { .. } => packagekit::install_packages(flags, ids, &watch).await,
                _ => packagekit::update_packages(flags, ids, &watch).await,
            };
            if let Err(failure) = installed {
                failed = Some((task, failure));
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
        self.draw_card();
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
        // 설치가 이어지는 동안에는 끝난 것처럼 보이지 않게 한다
        let text = text.filter(|_| !state.is_installing());
        self.banner.set_visible(text.is_some());
        let Some((title, description)) = text else {
            return;
        };
        let hero = Hero::new();
        hero.show(&Headline {
            icon: "system-reboot-symbolic",
            tint: Tint::Orange,
            title,
            description,
            progress: None,
            button: Some((tr.get("update-restart"), true)),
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

    fn draw_card(self: &Rc<Self>) {
        self.draw_hero();
        while let Some(row) = self.hero.row.next_sibling() {
            self.card.remove(&row);
        }
        let tr = &self.context.tr;
        let state = self.state.borrow();
        // 다시 시작할 것만 남았으면 위의 카드로 넉넉하다. 되돌린 뒤 다시 시작하기 전에 하는 설치는 사라지므로 권하지
        // 않는다
        let restart = self.banner.is_visible();
        let idle = !state.has_updates() && !state.is_installing() && state.problem.is_none();
        set_group_visible(&self.card, !is_rolled_back(&state) && !(restart && idle));
        // 카드의 단추가 확인이면 두 번 놓지 않는다
        self.checked.line.set_visible(
            state.job.is_none()
                && state.problem.is_none()
                && state.has_updates()
                && !state.updates.removes_buntos(),
        );
        self.checked
            .label
            .set_text(&self.checked_text(&state).unwrap_or_default());

        if state.updates.buntos.is_some() {
            let badge = badge(
                "org.buntos.Logo-symbolic",
                Tint::Graphite,
                BadgeSize::Medium,
            );
            let description = tr.get("update-buntos-description");
            let (row, _) = rich_row(Some(badge.upcast_ref()), "buntOS", Some(&description));
            self.card.append(&row);
        }
        let parts = state.updates.packages.len();
        if parts > 0 || !state.updates.removals.is_empty() {
            let badge = badge("package-x-generic-symbolic", Tint::Gray, BadgeSize::Medium);
            let mut args = FluentArgs::new();
            args.set("count", parts);
            args.set("security", state.updates.security_count());
            let description = match state.updates.security_count() {
                0 => "update-parts-count",
                _ => "update-parts-security",
            };
            let description = (parts > 0).then(|| tr.get_with(description, &args));
            let (row, accessories) = rich_row(
                Some(badge.upcast_ref()),
                &tr.get("update-parts-title"),
                description.as_deref(),
            );
            if !state.is_installing() {
                accessories.append(&self.button("update-details", Self::show_details));
            }
            self.card.append(&row);
        }
        let kernel = state
            .kernel
            .as_ref()
            .filter(|_| !(state.is_installing() && state.without_kernel));
        if let Some(kernel) = kernel {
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

    fn draw_hero(&self) {
        let headline = self.headline(&self.state.borrow());
        self.hero.show(&headline);
    }

    fn headline(&self, state: &State) -> Headline {
        let tr = &self.context.tr;
        if let Some(job) = &state.job {
            let ours = matches!(job.task, Task::Update { .. } | Task::Kernel { .. });
            return Headline {
                icon: super::Page::Update.icon(),
                tint: if job.task.is_install() {
                    Tint::Blue
                } else {
                    Tint::Gray
                },
                title: tr.get(text::job_title(job)),
                description: text::job_detail(tr, job),
                progress: Some(match job.progress.percentage {
                    Some(percentage) if ours => Activity::Bar(f64::from(percentage) / 100.0),
                    _ => Activity::Spinner,
                }),
                button: (job.progress.can_cancel && ours).then(|| (tr.get("cancel"), false)),
            };
        }
        let warning = |title: &str, description: String, button: &str| Headline {
            icon: "software-update-urgent-symbolic",
            tint: Tint::Orange,
            title: tr.get(title),
            description: Some(description),
            progress: None,
            button: Some((tr.get(button), false)),
        };
        if let Some(problem) = &state.problem {
            warning(problem.title(), problem.reason.clone(), "update-retry")
        } else if state.updates.removes_buntos() {
            let description = tr.get("update-broken-description");
            warning("update-broken", description, "update-check")
        } else if state.has_updates() {
            Headline {
                icon: super::Page::Update.icon(),
                tint: Tint::Blue,
                title: tr.get("update-available"),
                description: self.offer_text(state),
                progress: None,
                button: Some((tr.get("update-now"), true)),
            }
        } else {
            Headline {
                icon: "object-select-symbolic",
                tint: Tint::Green,
                title: tr.get("update-none"),
                description: self.checked_text(state),
                progress: None,
                button: Some((tr.get("update-check"), false)),
            }
        }
    }

    /// "84 MB · 설치한 뒤 다시 시작해야 합니다"
    fn offer_text(&self, state: &State) -> Option<String> {
        let tr = &self.context.tr;
        let size = state.update_size.unwrap_or_default() + state.kernel_size.unwrap_or_default();
        let mut parts = Vec::new();
        if size > 0 {
            parts.push(glib::format_size(size).to_string());
        }
        if state.kernel.is_some() || state.updates.buntos.is_some() {
            parts.push(tr.get("update-needs-restart"));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// 도는 중이면 취소, 업데이트가 있으면 설치, 없으면 확인
    fn hero_clicked(self: &Rc<Self>) {
        let (cancel, install) = {
            let state = self.state.borrow();
            let cancel = state.job.as_ref().map(|job| job.cancel.clone());
            let check_failed =
                matches!(&state.problem, Some(problem) if problem.task == Task::Check);
            let install = state.has_updates() && !state.updates.removes_buntos() && !check_failed;
            (cancel, install)
        };
        if let Some(cancel) = cancel {
            cancel.request();
        } else if install {
            self.confirm_install();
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
        // 보안 고침을 먼저 보인다
        let security = tr.get("update-details-security");
        let (first, rest): (Vec<_>, Vec<_>) = state
            .updates
            .packages
            .iter()
            .partition(|update| update.security);
        for update in first.iter().chain(&rest) {
            let mark = update.security.then_some(security.as_str());
            lines.append(&package_line(&update.name, &update.version, mark));
        }
        if !state.updates.removals.is_empty() {
            lines.append(
                &gtk::Label::builder()
                    .label(tr.get("update-details-removals"))
                    .xalign(0.0)
                    .css_classes(["update-list-heading"])
                    .build(),
            );
            for name in &state.updates.removals {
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
    fn confirm_install(self: &Rc<Self>) {
        let state = self.state.borrow();
        let removals = &state.updates.removals;
        if state.kernel.is_none() && removals.is_empty() {
            drop(state);
            glib::spawn_future_local(self.clone().install(true));
            return;
        }
        let tr = &self.context.tr;
        let removals_title = text::count(tr, "update-removals", removals.len());
        let sheet = match &state.kernel {
            Some(_) => {
                let title = tr.get(if state.updates.is_empty() {
                    "update-kernel-only-title"
                } else {
                    "update-kernel-title"
                });
                let hint = state
                    .system
                    .as_ref()
                    .and_then(|system| text::recovery(tr, "update-kernel-description", system));
                self.sheet(&title, hint.as_deref(), "update-confirm")
            }
            None => self.sheet(&removals_title, None, "update-confirm"),
        };
        if !removals.is_empty() {
            if state.kernel.is_some() {
                sheet.content.append(&sheet_text(&removals_title));
            }
            let lines = package_list();
            for name in removals {
                lines.append(&package_line(name, "", None));
            }
            sheet.content.append(&scrolled(&lines));
        }
        if state.kernel.is_some() && !state.updates.is_empty() {
            let without = sheet.add_button(&tr.get("update-without-kernel"));
            self.on_confirm(&without, &sheet, |page| {
                glib::spawn_future_local(page.install(false));
            });
        }
        self.on_confirm(&sheet.confirm, &sheet, |page| {
            glib::spawn_future_local(page.install(true));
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
    use super::*;

    #[test]
    fn a_restore_point_needs_room_after_the_download() {
        let gb = 1 << 30;
        assert_eq!(missing_space(4 * gb, gb / 2, 3 * gb), None);
        assert_eq!(missing_space(3 * gb, gb / 2, 3 * gb), Some(gb / 2));
        // 여유를 정해 두지 않은 시스템(시점이 없다)에서는 받을 만큼만 있으면 된다
        assert_eq!(missing_space(gb, gb / 2, 0), None);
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

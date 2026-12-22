// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 소프트웨어 업데이트: 업데이트와 새 커널을 받아 설치하고(PackageKit), 설치 앞의 상태로 되돌린다(apt-guard의
//! 스냅숏, buntos-bootimg의 이전 커널).
//!
//! 설치는 사람이 누를 때만 한다. 설치할 때마다 되돌릴 시점이 하나 생기고 셋까지만 남으므로, 저절로 설치하면 쓰던
//! 시점이 모르는 사이에 밀려난다. 이미 깔린 패키지를 올리는 것은 인증을 묻지 않고, 커널을 깔거나 되돌리는 것은 묻는다.
//! 설치는 packagekitd가 하므로 이 창을 닫거나 이 프로그램이 업데이트로 바뀌어도 끝까지 간다. 다시 열면 이어서 보인다

use std::{cell::RefCell, os::fd::OwnedFd, rc::Rc};

use bunt_i18n::{FluentArgs, Translations};
use bunt_packagekit::{
    self as packagekit, Cancel, Failure, Progress, Watch, status,
    updates::{self as offers, Kernel, KernelRelease, Updates},
};
use gtk4::{self as gtk, gio, glib, prelude::*};

use super::{Context, bind_switch, has_key, interface_settings, shell_settings};
use crate::{
    dbus::{self, Remote},
    system as machine,
    updates::{self, Change, Changes, HelperError, KernelAfter, Point, System},
    widgets::{
        BadgeSize, Sheet, Tint, badge, description_label, group, keep_alive, page, rich_row,
        set_group_visible, subtitle_label, switch_row,
    },
};

/// 셸이 하루에 한 번 확인할지 (shell/src/updates.rs)
const AUTOMATIC_KEY: &str = "check-for-updates";
/// 목록이 이보다 오래됐으면 페이지를 열 때 새로 받는다 (초)
const STALE_SECONDS: u32 = 24 * 3600;
/// 배터리로 쓰는 중에 이보다 적으면 설치하지 않는다 (%)
const MIN_BATTERY: u32 = 20;
/// 바뀐 것에 이름을 적는 개수. 더 많으면 수만 적는다
const NAMED_CHANGES: usize = 2;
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
    let banner = section();
    let hero = Hero::new();
    let hero_group = group(&column, None, None);
    hero_group.append(&hero.row);
    let content = section();
    // 다시 시작하라는 줄은 맨 위에 온다
    column.prepend(&banner);
    column.append(&content);
    automatic_group(&context.tr, &column);

    let page = Rc::new(UpdatePage {
        context: context.clone(),
        banner,
        hero,
        hero_group,
        content,
        running: machine::kernel_release().and_then(|release| KernelRelease::parse(&release)),
        state: RefCell::default(),
    });
    page.hero.button.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| page.hero_clicked()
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

/// 맨 위 줄. 도는 일의 진행에 따라 자주 바뀌므로 다시 만들지 않고 글만 바꾼다
struct Hero {
    row: gtk::ListBoxRow,
    badge: gtk::Box,
    title: gtk::Label,
    description: gtk::Label,
    bar: gtk::ProgressBar,
    spinner: gtk::Spinner,
    button: gtk::Button,
}

impl Hero {
    fn new() -> Self {
        let badge = gtk::Box::builder().valign(gtk::Align::Start).build();
        let title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["hero-title"])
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
        text.append(&description);
        text.append(&bar);
        let spinner = gtk::Spinner::builder().valign(gtk::Align::Center).build();
        let button = gtk::Button::builder().valign(gtk::Align::Center).build();
        let content = gtk::Box::builder().spacing(12).build();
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
            title,
            description,
            bar,
            spinner,
            button,
        }
    }

    fn set_badge(&self, icon: &str, tint: Tint) {
        remove_children(&self.badge);
        self.badge.append(&badge(icon, tint, BadgeSize::Medium));
    }

    fn set_description(&self, text: Option<&str>) {
        self.description.set_visible(text.is_some());
        self.description.set_text(text.unwrap_or_default());
    }
}

/// 도는 일
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Task {
    /// 목록을 받고 업데이트를 찾는다
    Check,
    /// 업데이트를 설치한다. 받을 크기(바이트)를 알면 함께 보인다
    Update(Option<u64>),
    /// 커널을 설치한다
    Kernel,
    /// 다른 프로그램이 패키지를 설치하는 중이다
    Other,
}

struct Job {
    task: Task,
    progress: Progress,
    cancel: Cancel,
}

/// 실패해 맨 위 줄에 남긴 것
struct Problem {
    /// 제목의 메시지 ID
    title: &'static str,
    reason: String,
}

#[derive(Default)]
struct State {
    system: Option<System>,
    history: Vec<Change>,
    updates: Updates,
    /// 업데이트를 미리 해 보아 안 받을 크기
    size: Option<u64>,
    kernel: Option<Kernel>,
    /// 목록을 마지막으로 받은 때
    checked: Option<glib::DateTime>,
    job: Option<Job>,
    problem: Option<Problem>,
}

struct UpdatePage {
    context: Rc<Context>,
    banner: gtk::Box,
    hero: Hero,
    hero_group: gtk::ListBox,
    /// 업데이트, 커널, 되돌리기 묶음. 상태가 바뀔 때마다 다시 만든다
    content: gtk::Box,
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
                Task::Update(None)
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
            self.fail("update-check-failed", &failure);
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
        let updates = match packagekit::get_updates(watch).await {
            Ok(lines) => offers::sort(&lines),
            Err(failure) => {
                self.fail("update-check-failed", &failure);
                return;
            }
        };
        let size = if updates.is_empty() {
            None
        } else {
            // 해 보면 받을 크기와, 목록에는 없던 지울 패키지를 안다
            let simulated =
                packagekit::update_packages(packagekit::FLAG_SIMULATE, updates.ids.clone(), watch);
            match simulated.await {
                Ok(outcome) => Some(outcome),
                Err(failure) => {
                    eprintln!("bunt-settings: simulating the update: {}", failure.details);
                    None
                }
            }
        };
        let kernel = self.newer_kernel(watch).await;
        let mut state = self.state.borrow_mut();
        state.size = size.as_ref().map(|outcome| outcome.download_size);
        state.updates = updates;
        if let Some(outcome) = size {
            state.updates.add_removals(&outcome.packages);
        }
        state.kernel = kernel;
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

    fn fail(&self, title: &'static str, failure: &Failure) {
        if failure.is_cancelled() {
            return;
        }
        eprintln!("bunt-settings: {title}: {failure:?}");
        let reason = failure_reason(&self.context.tr, failure);
        self.state.borrow_mut().problem = Some(Problem { title, reason });
    }

    /// 업데이트나 커널을 설치한다
    async fn install(self: Rc<Self>, task: Task, ids: Vec<String>, size: Option<u64>) {
        if self.is_busy() {
            return;
        }
        let failed = match task {
            Task::Kernel => "update-kernel-install-failed",
            _ => "update-install-failed",
        };
        let watch = self.begin(task);
        if let Err(reason) = self.preflight(size.unwrap_or_default()).await {
            self.state.borrow_mut().problem = Some(Problem {
                title: failed,
                reason,
            });
            self.finish();
            return;
        }
        let stay = StayOpen::new(self.context.window());
        let awake = keep_awake(&self.context.tr.get("page-update")).await;
        let flags = packagekit::FLAG_ONLY_TRUSTED;
        let installed = match task {
            Task::Kernel => packagekit::install_packages(flags, ids, &watch).await,
            _ => packagekit::update_packages(flags, ids, &watch).await,
        };
        drop(awake);
        // 성공하든 실패하든 바뀐 것과 되돌릴 시점을 다시 읽는다
        let watch = self.begin(Task::Check);
        self.read_system().await;
        self.read_updates(&watch).await;
        if let Err(failure) = installed {
            self.fail(failed, &failure);
        }
        self.finish();
        drop(stay);
    }

    /// 설치하다 멈출 까닭이 있으면 시작하기 전에 알린다
    async fn preflight(&self, size: u64) -> Result<(), String> {
        let tr = &self.context.tr;
        let mut args = FluentArgs::new();
        if let Some(charge) = discharging_battery().await
            && charge < f64::from(MIN_BATTERY)
        {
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
            args.set("size", glib::format_size(missing).to_string());
            return Err(tr.get_with("update-failure-free-space", &args));
        }
        Ok(())
    }

    async fn roll_back(self: Rc<Self>, point: Point) {
        self.change_system("update-rollback-error", updates::roll_back(&point))
            .await;
    }

    async fn use_previous_kernel(self: Rc<Self>, build: u32) {
        self.change_system(
            "update-previous-kernel-error",
            updates::use_previous_kernel(build),
        )
        .await;
    }

    async fn change_system(
        self: &Rc<Self>,
        error: &str,
        work: impl Future<Output = Result<(), HelperError>>,
    ) {
        self.content.set_sensitive(false);
        let result = work.await;
        self.content.set_sensitive(true);
        if let Err(err) = result
            && let Some(reason) = helper_reason(&self.context.tr, &err)
        {
            eprintln!("bunt-settings: {error}: {err:?}");
            let mut args = FluentArgs::new();
            args.set("reason", reason);
            self.context.notify(&self.context.tr.get_with(error, &args));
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
        self.draw_hero();
        remove_children(&self.content);
        let state = self.state.borrow();
        let pending = is_rolled_back(&state);
        // 되돌린 뒤 다시 시작하기 전에 하는 설치는 사라진다. 다시 시작하라는 줄만 남긴다
        set_group_visible(&self.hero_group, !pending);
        if !pending {
            self.draw_updates(&state);
            self.draw_kernel(&state);
            self.draw_points(&state);
        }
        self.content
            .set_visible(self.content.first_child().is_some());
    }

    fn draw_banner(self: &Rc<Self>) {
        remove_children(&self.banner);
        let tr = &self.context.tr;
        let state = self.state.borrow();
        let text = state
            .system
            .as_ref()
            .and_then(|system| restart_text(tr, system, self.running.as_ref()));
        self.banner.set_visible(text.is_some());
        let Some((title, subtitle)) = text else {
            return;
        };
        let list = group(&self.banner, None, None);
        let badge = badge("system-reboot-symbolic", Tint::Orange, BadgeSize::Medium);
        let (row, accessories) = rich_row(Some(badge.upcast_ref()), &title, subtitle.as_deref());
        // 설치하는 동안 다시 시작하면 dpkg가 도중에 끊긴다
        let installing = state
            .job
            .as_ref()
            .is_some_and(|job| job.task != Task::Check);
        let button = self.button("update-restart", |page| {
            let tr = &page.context.tr;
            let sheet = Sheet::new(
                page.context.window().as_ref(),
                None,
                &tr.get("update-restart-title"),
                None,
                Some(&tr.get("cancel")),
                &tr.get("update-restart-confirm"),
            );
            page.on_confirm(&sheet, |page| {
                glib::spawn_future_local(page.restart());
            });
        });
        button.add_css_class("suggested-action");
        button.set_sensitive(!installing);
        accessories.append(&button);
        list.append(&row);
    }

    fn draw_hero(&self) {
        let tr = &self.context.tr;
        let state = self.state.borrow();
        let hero = &self.hero;
        let job = state.job.as_ref();
        hero.spinner.set_visible(false);
        hero.spinner.set_spinning(false);
        hero.bar.set_visible(false);
        hero.button.set_visible(false);
        if let Some(job) = job {
            hero.set_badge(super::Page::Update.icon(), Tint::Gray);
            hero.title.set_text(&tr.get(job_title(job)));
            hero.set_description(job_detail(tr, job).as_deref());
            match job.progress.percentage {
                Some(percentage) if job.task != Task::Other => {
                    hero.bar.set_visible(true);
                    hero.bar.set_fraction(f64::from(percentage) / 100.0);
                }
                _ => {
                    hero.spinner.set_visible(true);
                    hero.spinner.set_spinning(true);
                }
            }
            if job.progress.can_cancel && matches!(job.task, Task::Update(_) | Task::Kernel) {
                hero.button.set_label(&tr.get("cancel"));
                hero.button.set_visible(true);
            }
            return;
        }
        if let Some(problem) = &state.problem {
            hero.set_badge("software-update-urgent-symbolic", Tint::Orange);
            hero.title.set_text(&tr.get(problem.title));
            hero.set_description(Some(&problem.reason));
        } else {
            let available = !state.updates.is_empty() || state.kernel.is_some();
            if available {
                hero.set_badge(super::Page::Update.icon(), Tint::Blue);
                hero.title.set_text(&tr.get("update-available"));
            } else {
                hero.set_badge("object-select-symbolic", Tint::Green);
                hero.title.set_text(&tr.get("update-none"));
            }
            let checked = state.checked.as_ref().map(|time| {
                let mut args = FluentArgs::new();
                args.set("when", when(tr, time));
                tr.get_with("update-last-check", &args)
            });
            hero.set_description(checked.as_deref());
        }
        hero.button.set_label(&tr.get(match &state.problem {
            Some(_) => "update-retry",
            None => "update-check",
        }));
        hero.button.set_visible(true);
    }

    /// 도는 중이면 취소, 아니면 확인
    fn hero_clicked(self: &Rc<Self>) {
        let cancel = self
            .state
            .borrow()
            .job
            .as_ref()
            .map(|job| job.cancel.clone());
        match cancel {
            Some(cancel) => cancel.request(),
            None => {
                glib::spawn_future_local(self.clone().check());
            }
        }
    }

    fn draw_updates(self: &Rc<Self>, state: &State) {
        let updates = &state.updates;
        if updates.is_empty() {
            return;
        }
        let tr = &self.context.tr;
        let broken = updates.removes_buntos();
        let note = broken.then(|| tr.get("update-broken"));
        let list = group(
            &self.content,
            Some(&tr.get("update-group")),
            note.as_deref(),
        );
        let mut args = FluentArgs::new();
        if let Some(version) = &updates.buntos {
            args.set("version", offers::short_version(version).to_owned());
            let description = tr.get_with("update-buntos-description", &args);
            let badge = badge(
                "org.buntos.Logo-symbolic",
                Tint::Graphite,
                BadgeSize::Medium,
            );
            list.append(&rich_row(Some(badge.upcast_ref()), "buntOS", Some(&description)).0);
        }
        if !updates.packages.is_empty() {
            let badge = badge("package-x-generic-symbolic", Tint::Gray, BadgeSize::Medium);
            let title = count_text(tr, "update-packages", updates.packages.len());
            let security = match updates.security_count() {
                0 => None,
                count => Some(count_text(tr, "update-packages-security", count)),
            };
            list.append(&rich_row(Some(badge.upcast_ref()), &title, security.as_deref()).0);
        }
        // 설치하는 동안에는 할 것이 없다
        let checking = match &state.job {
            None => false,
            Some(job) if job.task == Task::Check => true,
            Some(_) => return,
        };
        let size = state.size.filter(|size| *size > 0).map(|size| {
            args.set("size", glib::format_size(size).to_string());
            tr.get_with("update-size", &args)
        });
        let actions = gtk::Box::builder().spacing(8).build();
        let size = subtitle_label(size.as_deref().unwrap_or_default());
        size.set_hexpand(true);
        actions.append(&size);
        actions.append(&self.button("update-details", Self::show_details));
        let update = self.button("update-now", Self::confirm_update);
        update.add_css_class("suggested-action");
        update.set_sensitive(!broken && !checking);
        actions.append(&update);
        list.append(
            &gtk::ListBoxRow::builder()
                .child(&actions)
                .activatable(false)
                .build(),
        );
    }

    /// 업데이트할 패키지의 이름과 판
    fn show_details(self: &Rc<Self>) {
        let tr = &self.context.tr;
        let sheet = Sheet::new(
            self.context.window().as_ref(),
            None,
            &tr.get("update-details-title"),
            None,
            None,
            &tr.get("ok"),
        );
        let lines = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["update-list"])
            .build();
        let state = self.state.borrow();
        if let Some(version) = &state.updates.buntos {
            lines.append(&package_line(
                "buntOS",
                offers::short_version(version),
                None,
            ));
        }
        // 보안 업데이트를 먼저 보인다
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

    /// 지울 것이 없으면 바로 시작한다
    fn confirm_update(self: &Rc<Self>) {
        let removals = self.state.borrow().updates.removals.clone();
        if removals.is_empty() {
            self.start_update();
            return;
        }
        let tr = &self.context.tr;
        let sheet = Sheet::new(
            self.context.window().as_ref(),
            None,
            &count_text(tr, "update-removals-title", removals.len()),
            None,
            Some(&tr.get("cancel")),
            &tr.get("update-removals-confirm"),
        );
        let lines = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["update-list"])
            .build();
        for name in &removals {
            lines.append(&package_line(name, "", None));
        }
        sheet.content.append(&scrolled(&lines));
        self.on_confirm(&sheet, |page| page.start_update());
    }

    fn start_update(self: &Rc<Self>) {
        let (ids, size) = {
            let state = self.state.borrow();
            (state.updates.ids.clone(), state.size)
        };
        glib::spawn_future_local(self.clone().install(Task::Update(size), ids, size));
    }

    fn draw_kernel(self: &Rc<Self>, state: &State) {
        let Some(kernel) = &state.kernel else { return };
        if matches!(&state.job, Some(job) if matches!(job.task, Task::Update(_) | Task::Other)) {
            return;
        }
        let tr = &self.context.tr;
        let list = group(&self.content, Some(&tr.get("update-kernel-group")), None);
        let current = self
            .running
            .as_ref()
            .map(|running| build_text(tr, "update-kernel-current", running.build));
        let badge = badge(
            "application-x-firmware-symbolic",
            Tint::Gray,
            BadgeSize::Medium,
        );
        let (row, accessories) = rich_row(
            Some(badge.upcast_ref()),
            &build_text(tr, "update-kernel", kernel.build),
            current.as_deref(),
        );
        if !matches!(&state.job, Some(job) if job.task == Task::Kernel) {
            let kernel = kernel.clone();
            let install = self.button("update-kernel-install", move |page| {
                page.confirm_kernel(&kernel);
            });
            install.set_sensitive(state.job.is_none());
            accessories.append(&install);
        }
        list.append(&row);
    }

    fn confirm_kernel(self: &Rc<Self>, kernel: &Kernel) {
        let tr = &self.context.tr;
        let sheet = Sheet::new(
            self.context.window().as_ref(),
            None,
            &build_text(tr, "update-kernel-title", kernel.build),
            Some(&tr.get("update-kernel-description")),
            Some(&tr.get("cancel")),
            &tr.get("update-kernel-confirm"),
        );
        let id = kernel.id.clone();
        self.on_confirm(&sheet, move |page| {
            glib::spawn_future_local(page.install(Task::Kernel, vec![id.clone()], None));
        });
    }

    fn draw_points(self: &Rc<Self>, state: &State) {
        let Some(system) = &state.system else { return };
        // 켜져 있는 커널로 돌아가는 것은 설치한 새 커널을 물리는 일이라 그것도 보인다
        let previous = system.previous_kernel.as_ref();
        if system.points.is_empty() && previous.is_none() {
            return;
        }
        if matches!(&state.job, Some(job) if job.task != Task::Check) {
            return;
        }
        let tr = &self.context.tr;
        // 복구 화면은 부트 이미지를 따로 두는 기기에만 있다
        let note = system
            .boot_kernel
            .is_some()
            .then(|| tr.get("update-recovery-note"));
        let list = group(
            &self.content,
            Some(&tr.get("update-rollback-group")),
            note.as_deref(),
        );
        for point in &system.points {
            let Some(time) = point.time() else { continue };
            let mut args = FluentArgs::new();
            args.set("when", when(tr, &time));
            let title = tr.get_with("update-point", &args);
            let usable = point.kernel != KernelAfter::Missing;
            let subtitle = if usable {
                changes_text(tr, &updates::changes_after(point, &state.history))
            } else {
                Some(tr.get("update-point-no-kernel"))
            };
            let (row, accessories) = rich_row(None, &title, subtitle.as_deref());
            let target = point.clone();
            let button = self.button("update-rollback", move |page| {
                page.confirm_rollback(&target);
            });
            button.set_sensitive(usable && state.job.is_none());
            accessories.append(&button);
            list.append(&row);
        }
        if let Some(previous) = previous {
            let build = previous.build;
            let (row, accessories) =
                rich_row(None, &build_text(tr, "update-previous-kernel", build), None);
            let button = self.button("update-previous-kernel-use", move |page| {
                page.confirm_previous_kernel(build);
            });
            button.set_sensitive(state.job.is_none());
            accessories.append(&button);
            list.append(&row);
        }
    }

    fn confirm_rollback(self: &Rc<Self>, point: &Point) {
        let tr = &self.context.tr;
        let Some(time) = point.time() else { return };
        let state = self.state.borrow();
        let Some(system) = &state.system else { return };
        let mut args = FluentArgs::new();
        args.set("when", when(tr, &time));
        let sheet = Sheet::new(
            self.context.window().as_ref(),
            None,
            &tr.get_with("update-rollback-title", &args),
            Some(&tr.get(if system.home_apart {
                "update-rollback-home-apart"
            } else {
                "update-rollback-home-inside"
            })),
            Some(&tr.get("cancel")),
            &tr.get("update-rollback-confirm"),
        );
        if point.kernel == KernelAfter::Previous
            && let Some(previous) = &system.previous_kernel
        {
            sheet.content.append(&description_label(&build_text(
                tr,
                "update-rollback-kernel",
                previous.build,
            )));
        }
        sheet.confirm.add_css_class("destructive-action");
        let point = point.clone();
        self.on_confirm(&sheet, move |page| {
            glib::spawn_future_local(page.roll_back(point.clone()));
        });
    }

    fn confirm_previous_kernel(self: &Rc<Self>, build: u32) {
        let tr = &self.context.tr;
        let state = self.state.borrow();
        // 아직 켜 보지 않은 새 커널은 이전 커널로 남지 않는다(buntos-bootimg)
        let kept = state
            .system
            .as_ref()
            .and_then(|system| system.boot_kernel.as_ref())
            .filter(|boot| Some(*boot) == self.running.as_ref())
            .map(|boot| build_text(tr, "update-previous-kernel-keeps", boot.build));
        let sheet = Sheet::new(
            self.context.window().as_ref(),
            None,
            &build_text(tr, "update-previous-kernel-title", build),
            kept.as_deref(),
            Some(&tr.get("cancel")),
            &tr.get("update-previous-kernel-confirm"),
        );
        self.on_confirm(&sheet, move |page| {
            glib::spawn_future_local(page.use_previous_kernel(build));
        });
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

    /// 확인을 누르면 시트를 닫고 일을 한다
    fn on_confirm(self: &Rc<Self>, sheet: &Sheet, act: impl Fn(Rc<Self>) + 'static) {
        sheet.confirm.connect_clicked(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[weak(rename_to = window)]
            sheet.window,
            move |_| {
                window.close();
                act(page);
            }
        ));
        sheet.present();
    }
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

/// 다시 시작하라는 줄의 제목과 설명. 다시 시작할 까닭이 없으면 None이다
fn restart_text(
    tr: &Translations,
    system: &System,
    running: Option<&KernelRelease>,
) -> Option<(String, Option<String>)> {
    if system.rollback_pending {
        return Some((
            tr.get("update-restart-rollback"),
            Some(tr.get("update-restart-rollback-note")),
        ));
    }
    let kernel = system
        .pending_kernel(running)
        .map(|build| build_text(tr, "update-kernel", build));
    if system.restart {
        Some((tr.get("update-restart-updates"), kernel))
    } else {
        kernel.map(|kernel| (tr.get("update-restart-kernel"), Some(kernel)))
    }
}

fn job_title(job: &Job) -> &'static str {
    match job.task {
        Task::Check => "update-checking",
        Task::Other => "update-waiting",
        Task::Update(_) | Task::Kernel => match job.progress.status {
            status::WAITING_FOR_LOCK => "update-waiting",
            status::WAITING_FOR_AUTH => "update-authorizing",
            status::DOWNLOAD => "update-downloading",
            status::INSTALL
            | status::UPDATE
            | status::COMMIT
            | status::REMOVE
            | status::CLEANUP => "update-installing",
            _ => "update-preparing",
        },
    }
}

fn job_detail(tr: &Translations, job: &Job) -> Option<String> {
    let mut args = FluentArgs::new();
    match (job.task, job_title(job)) {
        (_, "update-installing") => Some(tr.get("update-keep-power")),
        (task, "update-downloading") => {
            args.set("percent", job.progress.percentage?);
            if let Task::Update(Some(size)) = task
                && size > 0
            {
                args.set("size", glib::format_size(size).to_string());
                Some(tr.get_with("update-progress-size", &args))
            } else {
                Some(tr.get_with("update-progress-percent", &args))
            }
        }
        _ => None,
    }
}

/// PackageKit의 실패를 사람의 말로. 까닭을 모르면 서비스가 준 글을 그대로 보인다
fn failure_reason(tr: &Translations, failure: &Failure) -> String {
    use packagekit::error::*;
    let id = match failure.code {
        Some(
            NO_NETWORK
            | PACKAGE_DOWNLOAD_FAILED
            | REPO_NOT_AVAILABLE
            | NO_MORE_MIRRORS_TO_TRY
            | CANNOT_FETCH_SOURCES,
        ) => "update-failure-network",
        Some(CANNOT_GET_LOCK) => "update-failure-lock",
        Some(NO_SPACE_ON_DEVICE) => "update-failure-space",
        Some(DEP_RESOLUTION_FAILED | FILE_CONFLICTS | PACKAGE_CONFLICTS) => {
            "update-failure-mismatch"
        }
        Some(INVALID_PACKAGE_FILE | PACKAGE_CORRUPT) => "update-failure-corrupt",
        None if failure.details.contains("ServiceUnknown") => "update-failure-service",
        _ => return details_text(tr, &failure.details),
    };
    tr.get(id)
}

fn details_text(tr: &Translations, details: &str) -> String {
    let mut args = FluentArgs::new();
    args.set("error", details.trim().to_owned());
    tr.get_with("update-failure-details", &args)
}

/// 도우미가 실패한 까닭. 사람이 취소했으면 None이다
fn helper_reason(tr: &Translations, error: &HelperError) -> Option<String> {
    let id = match error {
        HelperError::Dismissed => return None,
        HelperError::NotAuthorized => "update-failure-not-authorized",
        HelperError::Busy => "update-failure-lock",
        HelperError::Pending => "update-failure-pending",
        HelperError::KernelGone => "update-failure-kernel-gone",
        HelperError::Other(details) => return Some(details_text(tr, details)),
    };
    Some(tr.get(id))
}

/// 이 뒤에 바뀐 것: buntOS 업데이트, 커널 #395, 패키지 10개 업데이트
fn changes_text(tr: &Translations, changes: &Changes) -> Option<String> {
    if changes.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    if changes.buntos {
        parts.push(tr.get("update-change-buntos"));
    }
    if let Some(build) = changes.kernel {
        parts.push(build_text(tr, "update-change-kernel", build));
    }
    if changes.upgraded > 0 {
        parts.push(count_text(tr, "update-change-upgraded", changes.upgraded));
    }
    let separator = tr.get("update-list-separator");
    let mut named = |names: &[String], by_name: &str, by_count: &str| {
        if names.len() > NAMED_CHANGES {
            parts.push(count_text(tr, by_count, names.len()));
        } else if !names.is_empty() {
            let mut args = FluentArgs::new();
            args.set("names", names.join(&separator));
            parts.push(tr.get_with(by_name, &args));
        }
    };
    named(
        &changes.installed,
        "update-change-installed-names",
        "update-change-installed-count",
    );
    named(
        &changes.removed,
        "update-change-removed-names",
        "update-change-removed-count",
    );
    let mut args = FluentArgs::new();
    args.set("list", parts.join(&separator));
    Some(tr.get_with("update-point-changes", &args))
}

fn count_text(tr: &Translations, id: &str, count: usize) -> String {
    let mut args = FluentArgs::new();
    args.set("count", count);
    tr.get_with(id, &args)
}

/// 빌드 번호는 이름이라 자릿수를 나누지 않는다. 글로 넣는다
fn build_text(tr: &Translations, id: &str, build: u32) -> String {
    let mut args = FluentArgs::new();
    args.set("build", build.to_string());
    tr.get_with(id, &args)
}

/// "오늘 오전 9:30", "12월 18일 오후 8:05". 메뉴 막대의 시계처럼 고른 12·24시간제를 따른다
fn when(tr: &Translations, time: &glib::DateTime) -> String {
    let use_24h =
        interface_settings().is_some_and(|settings| settings.string("clock-format") == "24h");
    let format = |id: &str| {
        time.format(&tr.get(id))
            .map(|text| text.to_string())
            .unwrap_or_default()
    };
    let day =
        glib::DateTime::now_local().map_or("update-day-year-format", |now| day_id(&now, time));
    let mut args = FluentArgs::new();
    args.set(
        "day",
        match day {
            "update-today" | "update-yesterday" => tr.get(day),
            pattern => format(pattern),
        },
    );
    args.set(
        "time",
        format(if use_24h {
            "update-time-format-24h"
        } else {
            "update-time-format-12h"
        }),
    );
    tr.get_with("update-when", &args)
}

fn day_id(now: &glib::DateTime, time: &glib::DateTime) -> &'static str {
    let same_day = |now: &glib::DateTime| now.ymd() == time.ymd();
    if same_day(now) {
        "update-today"
    } else if now.add_days(-1).is_ok_and(|yesterday| same_day(&yesterday)) {
        "update-yesterday"
    } else if now.year() == time.year() {
        "update-day-format"
    } else {
        "update-day-year-format"
    }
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

    fn korean() -> Translations {
        Translations::from_source(
            "ko",
            include_str!("../../../i18n/ko/bunt-settings-update.ftl"),
        )
    }

    fn job(task: Task, status: u32, percentage: Option<u32>) -> Job {
        Job {
            task,
            progress: Progress {
                status,
                percentage,
                can_cancel: false,
            },
            cancel: Cancel::default(),
        }
    }

    #[test]
    fn a_job_says_what_it_is_doing() {
        let tr = korean();
        let text = |job: &Job| (tr.get(job_title(job)), job_detail(&tr, job));
        let megabytes = 84_000_000;
        assert_eq!(
            text(&job(
                Task::Update(Some(megabytes)),
                status::DOWNLOAD,
                Some(42)
            )),
            (
                "내려받는 중…".to_owned(),
                Some(format!("{} 중 42%", glib::format_size(megabytes)))
            )
        );
        // 다시 열어 이어서 보는 설치는 크기를 모른다
        assert_eq!(
            text(&job(Task::Update(None), status::DOWNLOAD, Some(42))).1,
            Some("42%".to_owned())
        );
        assert_eq!(
            text(&job(Task::Kernel, status::INSTALL, Some(10))),
            (
                "설치하는 중…".to_owned(),
                Some("끝날 때까지 전원을 끄지 마십시오.".to_owned())
            )
        );
        // 목록을 받는 것도 내려받는 일이지만 설치하는 것처럼 보이지 않게 한다
        assert_eq!(
            text(&job(Task::Check, status::DOWNLOAD, Some(5))),
            ("업데이트를 확인하는 중…".to_owned(), None)
        );
    }

    #[test]
    fn changes_name_a_few_and_count_many() {
        let tr = korean();
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let changes = Changes {
            buntos: true,
            kernel: Some(1395),
            installed: names(&["mpv", "vlc"]),
            upgraded: 10,
            removed: names(&["a", "b", "c"]),
        };
        assert_eq!(
            changes_text(&tr, &changes).unwrap(),
            "이 뒤에 바뀐 것: buntOS 업데이트, 커널 #1395, 패키지 10개 업데이트, mpv, vlc 설치, 패키지 3개 제거"
        );
        assert_eq!(changes_text(&tr, &Changes::default()), None);
    }

    #[test]
    fn restarting_finishes_what_is_pending() {
        let tr = korean();
        let running = KernelRelease::parse("7.2.12-tb375fc-393");
        let text = |system: &System| restart_text(&tr, system, running.as_ref());
        let mut system = System {
            boot_kernel: running.clone(),
            ..System::default()
        };
        assert_eq!(text(&system), None);
        system.boot_kernel = KernelRelease::parse("7.2.12-tb375fc-395");
        assert_eq!(
            text(&system),
            Some((
                "다시 시작하면 커널이 바뀝니다".to_owned(),
                Some("커널 #395".to_owned())
            ))
        );
        system.restart = true;
        assert_eq!(
            text(&system).unwrap(),
            (
                "다시 시작하면 업데이트가 끝납니다".to_owned(),
                Some("커널 #395".to_owned())
            )
        );
        // 되돌렸으면 그 앞의 업데이트 이야기는 하지 않는다
        system.rollback_pending = true;
        assert_eq!(
            text(&system).unwrap().0,
            "다시 시작하면 되돌리기가 끝납니다"
        );
    }

    #[test]
    fn a_restore_point_needs_room_after_the_download() {
        let gigabyte = 1 << 30;
        assert_eq!(missing_space(10 * gigabyte, gigabyte, 3 * gigabyte), None);
        assert_eq!(
            missing_space(3 * gigabyte, gigabyte, 3 * gigabyte),
            Some(gigabyte)
        );
    }

    #[test]
    fn days_are_named_when_they_are_near() {
        let at =
            |day: &str| glib::DateTime::from_iso8601(day, Some(&glib::TimeZone::utc())).unwrap();
        let now = at("2027-01-01T00:10:00");
        for (day, id) in [
            ("2027-01-01T00:01:00", "update-today"),
            ("2026-12-31T23:59:00", "update-yesterday"),
            ("2026-12-30T23:59:00", "update-day-year-format"),
        ] {
            assert_eq!(day_id(&now, &at(day)), id, "{day}");
        }
        assert_eq!(
            day_id(&at("2026-12-22T09:00:00"), &at("2026-12-18T20:05:00")),
            "update-day-format"
        );
    }

    #[test]
    fn a_cancelled_password_is_not_an_error() {
        let tr = korean();
        assert_eq!(helper_reason(&tr, &HelperError::Dismissed), None);
        assert_eq!(
            helper_reason(&tr, &HelperError::Other("no space".to_owned())),
            Some("오류: no space".to_owned())
        );
    }
}

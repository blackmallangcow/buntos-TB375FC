// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 날짜와 시간: 시간대, 자동 시간 맞추기, 직접 설정은 timedated로, 시계 형식은 GNOME 공용 설정으로 바꾼다

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use bunt_i18n::FluentArgs;
use gtk4::{self as gtk, gio, glib, prelude::*};

use super::{Context, interface_settings};
use crate::{
    system::{self, TIMEDATE},
    widgets::{
        BadgeSize, Sheet, Tint, badge, group, keep_alive, page, row, row_parts, subtitle_label,
        while_mapped,
    },
};

/// 「지금 동기화」가 시간 서버의 답을 기다리는 시간. timesyncd는 답이 없는 서버를 10초쯤 뒤에 다음 서버로 바꾼다
const SYNC_WAIT: Duration = Duration::from_secs(25);
const SYNC_POLL: Duration = Duration::from_millis(500);

pub fn build(context: &Rc<Context>) -> gtk::Widget {
    let tr = &context.tr;
    let (scroller, column) = page();
    let clock = Clock::new(context);
    let list = group(&column, None, None);
    list.append(&clock.automatic_row);
    list.append(&clock.sync_row);
    list.append(&clock.now_row);
    keep_alive(&scroller, clock);
    let list = group(&column, None, None);
    list.append(&row(
        &tr.get("datetime-timezone"),
        &timezone_choice(context),
    ));
    if let Some(settings) = interface_settings() {
        list.append(&row(
            &tr.get("datetime-24h"),
            &clock_format_switch(&settings),
        ));
    }
    scroller.upcast()
}

/// 시간대 목록과 지금 시간대는 timedated에서 받아 온다. 목록에서 이름으로 찾을 수 있다
fn timezone_choice(context: &Rc<Context>) -> gtk::DropDown {
    let expression = gtk::PropertyExpression::new(
        gtk::StringObject::static_type(),
        None::<gtk::Expression>,
        "string",
    );
    let dropdown = gtk::DropDown::builder()
        .expression(&expression)
        .enable_search(true)
        .search_match_mode(gtk::StringFilterMatchMode::Substring)
        .sensitive(false)
        .build();

    let context = context.clone();
    glib::spawn_future_local(glib::clone!(
        #[weak]
        dropdown,
        async move {
            let zones = match TIMEDATE.call("ListTimezones", &().to_variant()).await {
                Ok(reply) => reply
                    .child_value(0)
                    .get::<Vec<String>>()
                    .unwrap_or_default(),
                Err(err) => {
                    context.notify_error("datetime-timezone-error", err.message());
                    return;
                }
            };
            let current = TIMEDATE
                .property("Timezone")
                .await
                .ok()
                .and_then(|value| value.get::<String>());
            let names: Vec<&str> = zones.iter().map(String::as_str).collect();
            dropdown.set_model(Some(&gtk::StringList::new(&names)));
            if let Some(index) = zones.iter().position(|zone| Some(zone) == current.as_ref()) {
                dropdown.set_selected(index as u32);
            }
            dropdown.set_sensitive(true);

            // 목록을 채운 뒤에 연결해야 처음 고른 항목으로 다시 바꾸지 않는다
            let applied = Rc::new(Cell::new(dropdown.selected()));
            dropdown.connect_selected_notify(move |dropdown| {
                let index = dropdown.selected();
                // 바꾸지 못해 아래에서 되돌린 것이다
                if index == applied.get() {
                    return;
                }
                let Some(zone) = dropdown.selected_item().and_downcast::<gtk::StringObject>()
                else {
                    return;
                };
                let (context, applied, dropdown) =
                    (context.clone(), applied.clone(), dropdown.clone());
                glib::spawn_future_local(async move {
                    let args = (zone.string().as_str(), true).to_variant();
                    match TIMEDATE.call("SetTimezone", &args).await {
                        Ok(_) => applied.set(index),
                        Err(err) => {
                            report(&context, "datetime-timezone-error", &err);
                            dropdown.set_selected(applied.get());
                        }
                    }
                });
            });
        }
    ));
    dropdown
}

/// 자동으로 맞추기, 지금 동기화, 직접 설정. 자동으로 맞추는 동안에는 직접 바꿀 수 없어(timedated가 거절한다)
/// 세 행이 같은 상태를 본다. 앞의 두 행은 시간 동기화 서비스(systemd-timesyncd)가 있을 때만 보인다
struct Clock {
    context: Rc<Context>,
    automatic_row: gtk::ListBoxRow,
    automatic: gtk::Switch,
    sync_row: gtk::ListBoxRow,
    sync_status: gtk::Label,
    sync: gtk::Button,
    now_row: gtk::ListBoxRow,
    now_hint: gtk::Label,
    now: gtk::Label,
    set: gtk::Button,
    /// 코드가 스위치를 시스템의 상태에 맞추는 동안에는 바꾸기를 요청하지 않는다
    updating: Cell<bool>,
    syncing: Cell<bool>,
    /// 자동 맞추기가 꺼져 있으면 서비스가 멈추며 기록도 지우므로, 이 창에서 맞춘 때를 기억한다
    last_sync: Cell<Option<SystemTime>>,
    ticker: RefCell<Option<glib::SourceId>>,
}

impl Clock {
    fn new(context: &Rc<Context>) -> Rc<Self> {
        let tr = &context.tr;
        let automatic = gtk::Switch::new();
        let automatic_row = row(&tr.get("datetime-automatic"), &automatic);
        automatic_row.set_visible(false);

        let sync_status = subtitle_label("");
        sync_status.set_visible(false);
        let sync = gtk::Button::with_label(&tr.get("datetime-sync-now"));
        let (sync_row, accessories) = row_parts(
            None,
            &tr.get("datetime-sync"),
            Some(sync_status.upcast_ref()),
        );
        accessories.append(&sync);
        sync_row.set_visible(false);

        let now_hint = subtitle_label(&tr.get("datetime-set-hint"));
        now_hint.set_visible(false);
        let now = gtk::Label::builder()
            .css_classes(["row-value", "numeric"])
            .build();
        let set = gtk::Button::with_label(&tr.get("datetime-set"));
        let (now_row, accessories) =
            row_parts(None, &tr.get("datetime-now"), Some(now_hint.upcast_ref()));
        accessories.append(&now);
        accessories.append(&set);

        let clock = Rc::new(Self {
            context: context.clone(),
            automatic_row,
            automatic,
            sync_row,
            sync_status,
            sync,
            now_row,
            now_hint,
            now,
            set,
            updating: Cell::new(false),
            syncing: Cell::new(false),
            last_sync: Cell::new(None),
            ticker: RefCell::new(None),
        });
        clock.automatic.connect_active_notify(glib::clone!(
            #[weak]
            clock,
            move |_| clock.choose_automatic()
        ));
        clock.sync.connect_clicked(glib::clone!(
            #[weak]
            clock,
            move |_| clock.sync_now()
        ));
        clock.set.connect_clicked(glib::clone!(
            #[weak]
            clock,
            move |_| clock.present_sheet()
        ));
        // 다른 곳(터미널의 timedatectl 등)에서 바꾼 것은 페이지를 다시 열 때 읽는다
        while_mapped(
            &clock.now_row,
            glib::clone!(
                #[weak]
                clock,
                move || clock.start()
            ),
            glib::clone!(
                #[weak]
                clock,
                move || clock.stop()
            ),
        );
        clock
    }

    fn start(self: &Rc<Self>) {
        self.stop();
        self.show_time();
        let ticker = glib::timeout_add_seconds_local(
            1,
            glib::clone!(
                #[weak(rename_to = clock)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    clock.show_time();
                    glib::ControlFlow::Continue
                }
            ),
        );
        self.ticker.replace(Some(ticker));
        let clock = self.clone();
        glib::spawn_future_local(async move { clock.refresh().await });
    }

    fn stop(&self) {
        if let Some(ticker) = self.ticker.take() {
            ticker.remove();
        }
    }

    /// 시스템의 지금 상태를 읽어 행에 보인다
    async fn refresh(&self) {
        let flag = |name| async move {
            TIMEDATE
                .property(name)
                .await
                .ok()
                .and_then(|value| value.get::<bool>())
                == Some(true)
        };
        let available = flag("CanNTP").await;
        let automatic = available && flag("NTP").await;
        self.automatic_row.set_visible(available);
        self.sync_row.set_visible(available);
        if !self.syncing.get() {
            self.show_automatic(automatic);
        }
    }

    fn show_automatic(&self, automatic: bool) {
        self.updating.set(true);
        self.automatic.set_active(automatic);
        self.updating.set(false);
        self.now_hint.set_visible(automatic);
        self.set.set_sensitive(!automatic && !self.syncing.get());
        self.show_time();
    }

    fn show_time(&self) {
        let tr = &self.context.tr;
        let now = glib::DateTime::now_local().ok();
        self.now
            .set_text(&now.and_then(|now| self.format(&now)).unwrap_or_default());
        if self.syncing.get() {
            return;
        }
        if let Some(stamp) = system::time_sync_stamp() {
            self.last_sync.set(Some(stamp.time));
        }
        let time = self
            .last_sync
            .get()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .and_then(|since| glib::DateTime::from_unix_local(since.as_secs() as i64).ok())
            .and_then(|time| self.format(&time));
        let status = match time {
            Some(time) => {
                let mut args = FluentArgs::new();
                args.set("time", time);
                Some(tr.get_with("datetime-sync-last", &args))
            }
            None if self.automatic.is_active() => Some(tr.get("datetime-sync-never")),
            None => None,
        };
        self.sync_status.set_visible(status.is_some());
        self.sync_status.set_text(&status.unwrap_or_default());
    }

    /// 메뉴 막대의 시계처럼 고른 12·24시간제를 따른다
    fn format(&self, time: &glib::DateTime) -> Option<String> {
        let use_24h =
            interface_settings().is_some_and(|settings| settings.string("clock-format") == "24h");
        let pattern = self.context.tr.get(if use_24h {
            "datetime-now-format-24h"
        } else {
            "datetime-now-format-12h"
        });
        time.format(&pattern).ok().map(Into::into)
    }

    fn choose_automatic(self: &Rc<Self>) {
        if self.updating.get() {
            return;
        }
        let automatic = self.automatic.is_active();
        self.show_automatic(automatic);
        let clock = self.clone();
        glib::spawn_future_local(async move {
            if let Err(err) = set_ntp(automatic).await {
                report(&clock.context, "datetime-automatic-error", &err);
                clock.show_automatic(!automatic);
            }
        });
    }

    /// 서비스를 다시 띄우면 다음 차례(길면 34분 뒤)를 기다리지 않고 바로 시간 서버에 묻는다.
    /// 자동으로 맞추기가 꺼져 있으면 한 번 맞추고 도로 끈다
    fn sync_now(self: &Rc<Self>) {
        let tr = &self.context.tr;
        let automatic = self.automatic.is_active();
        self.syncing.set(true);
        self.sync.set_sensitive(false);
        self.automatic.set_sensitive(false);
        self.set.set_sensitive(false);
        self.sync_status.set_text(&tr.get("datetime-sync-busy"));
        self.sync_status.set_visible(true);
        let clock = self.clone();
        glib::spawn_future_local(async move {
            let result = synchronize(automatic).await;
            clock.syncing.set(false);
            clock.sync.set_sensitive(true);
            clock.automatic.set_sensitive(true);
            let context = &clock.context;
            match result {
                Ok(Some(time)) => {
                    clock.last_sync.set(Some(time));
                    context.notify(&context.tr.get("datetime-sync-done"));
                }
                Ok(None) => context.notify(&context.tr.get("datetime-sync-failed")),
                Err(err) => report(context, "datetime-sync-error", &err),
            }
            clock.refresh().await;
        });
    }

    fn present_sheet(self: &Rc<Self>) {
        let tr = &self.context.tr;
        let Ok(now) = glib::DateTime::now_local() else {
            return;
        };
        let sheet = Sheet::new(
            self.context.window().as_ref(),
            Some(&badge(
                "preferences-system-time-symbolic",
                Tint::Gray,
                BadgeSize::Medium,
            )),
            &tr.get("datetime-set-title"),
            Some(&tr.get("datetime-set-description")),
            Some(&tr.get("cancel")),
            &tr.get("datetime-set-confirm"),
        );
        let calendar = gtk::Calendar::builder().hexpand(true).build();
        calendar.select_day(&now);
        sheet.content.append(&calendar);
        let hour = time_spin(23, now.hour(), &tr.get("datetime-set-hour"));
        let minute = time_spin(59, now.minute(), &tr.get("datetime-set-minute"));
        let time = gtk::Box::builder()
            .spacing(8)
            .halign(gtk::Align::Center)
            .build();
        time.append(&hour);
        time.append(&gtk::Label::new(Some(":")));
        time.append(&minute);
        sheet.content.append(&time);

        let window = sheet.window.clone();
        sheet.confirm.connect_clicked(glib::clone!(
            #[weak(rename_to = clock)]
            self,
            #[weak]
            window,
            #[weak]
            calendar,
            #[weak]
            hour,
            #[weak]
            minute,
            move |_| {
                // 숫자를 쳐 넣고 바로 단추를 누르면 아직 값에 들어가지 않은 글자가 있을 수 있다
                hour.update();
                minute.update();
                let date = calendar.date();
                let chosen = glib::DateTime::from_local(
                    date.year(),
                    date.month(),
                    date.day_of_month(),
                    hour.value_as_int(),
                    minute.value_as_int(),
                    0.0,
                );
                window.close();
                clock.set_time(chosen);
            }
        ));
        sheet.present();
    }

    fn set_time(self: &Rc<Self>, time: Result<glib::DateTime, glib::BoolError>) {
        let context = self.context.clone();
        let time = match time {
            Ok(time) => time,
            Err(err) => {
                context.notify_error("datetime-set-error", err.message);
                return;
            }
        };
        let clock = self.clone();
        glib::spawn_future_local(async move {
            // (1970년부터의 마이크로초, 지금에서 더하기인지, 물어봐도 되는지). timedated가 인증 창에 쓴 시간을 더하고
            // RTC에도 적는다
            let args = (time.to_unix() * 1_000_000, false, true).to_variant();
            match TIMEDATE.call("SetTime", &args).await {
                Ok(_) => context.notify(&context.tr.get("datetime-set-done")),
                Err(err) => report(&context, "datetime-set-error", &err),
            }
            clock.show_time();
        });
    }
}

/// 인증 창에서 취소한 것은 알리지 않는다
fn report(context: &Context, message_id: &str, err: &glib::Error) {
    if !system::authentication_dismissed(err) {
        context.notify_error(message_id, err.message());
    }
}

async fn set_ntp(on: bool) -> Result<(), glib::Error> {
    TIMEDATE
        .call("SetNTP", &(on, true).to_variant())
        .await
        .map(drop)
}

/// 시간 서버와 한 번 맞추고 맞춘 때를 돌려준다. 기다리는 동안 답이 없으면 None이다
async fn synchronize(automatic: bool) -> Result<Option<SystemTime>, glib::Error> {
    let before = system::time_sync_stamp();
    if automatic {
        set_ntp(false).await?;
    }
    set_ntp(true).await?;
    let mut waited = Duration::ZERO;
    let mut synced = None;
    while synced.is_none() && waited < SYNC_WAIT {
        glib::timeout_future(SYNC_POLL).await;
        waited += SYNC_POLL;
        synced = system::time_sync_stamp().filter(|stamp| Some(stamp) != before.as_ref());
    }
    if !automatic {
        set_ntp(false).await?;
    }
    Ok(synced.map(|stamp| stamp.time))
}

/// 두 자리로 보이는 시·분 칸. 끝에서 처음으로 돌아간다
fn time_spin(last: i32, value: i32, label: &str) -> gtk::SpinButton {
    let spin = gtk::SpinButton::with_range(0.0, f64::from(last), 1.0);
    spin.set_wrap(true);
    spin.set_numeric(true);
    spin.set_width_chars(2);
    spin.add_css_class("time-spin");
    spin.connect_output(|spin| {
        spin.set_text(&format!("{:02}", spin.value_as_int()));
        glib::Propagation::Stop
    });
    spin.set_value(f64::from(value));
    spin.set_text(&format!("{value:02}"));
    spin.set_tooltip_text(Some(label));
    spin.update_property(&[gtk::accessible::Property::Label(label)]);
    spin
}

fn clock_format_switch(settings: &gio::Settings) -> gtk::Switch {
    let switch = gtk::Switch::new();
    settings
        .bind("clock-format", &switch, "active")
        .mapping(|value, _| Some((value.str() == Some("24h")).to_value()))
        .set_mapping(|value, _| {
            let use_24h = value.get::<bool>().ok()?;
            Some(if use_24h { "24h" } else { "12h" }.to_variant())
        })
        .build();
    switch
}

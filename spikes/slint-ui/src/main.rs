//! tell の Slint の試作（#227）。人が #210 で動かして、今の画面と動きを再現できるかを確かめる。
//! 確かめ方は README.md を参照。

mod avatar;
mod fake_data;
mod list;
mod time_text;
mod tree;
mod window_state;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{
    ComponentHandle, Image, Model, ModelRc, PhysicalPosition, PhysicalSize, SharedString, Timer,
    TimerMode, VecModel,
};

use fake_data::{FakePullRequest, Review};
use list::{ListEntry, ListOptions, SortKey};
use time_text::Freshness as TimeFreshness;
use window_state::{Rect, WindowState};

slint::include_modules!();

/// 架空の PR の件数。
const PULL_REQUEST_COUNT: usize = 100;
/// 自動更新の間隔（試作では短くしている）。
const AUTO_RELOAD_SECONDS: u32 = 60;

macro_rules! log {
    ($($arg:tt)*) => {
        eprintln!("[spike] {}", format!($($arg)*))
    };
}

/// 画面の状態を持つストア（本番では今の zustand の usePullRequests に当たる）。
struct Store {
    pull_requests: Vec<FakePullRequest>,
    entries: Vec<ListEntry>,
    rows: Rc<VecModel<PullRequestRow>>,
    /// URL ごとのアバター。一度読み込んだら取り直さない。
    avatars: HashMap<String, Image>,
    failed_avatars: HashMap<String, String>,
    avatar_template: String,
    seconds_since_reload: u32,
    /// 最大化・フルスクリーンでないときの位置とサイズ（保存に使う）
    normal_bounds: Option<(PhysicalPosition, PhysicalSize)>,
    displays_signature: String,
}

thread_local! {
    static STORE: RefCell<Option<Store>> = const { RefCell::new(None) };
}

fn with_store<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    STORE.with(|store| f(store.borrow_mut().as_mut().expect("store is initialized")))
}

fn person(store: &Store, user: usize) -> Person {
    let url = fake_data::avatar_url(&store.avatar_template, user);
    let avatar = store.avatars.get(&url).cloned();
    let name = fake_data::user_name(user);
    let initial = name
        .trim_start_matches("sample-")
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    Person {
        name: name.into(),
        url: fake_data::user_url(user).into(),
        has_avatar: avatar.is_some(),
        avatar: avatar.unwrap_or_default(),
        initial: initial.into(),
    }
}

fn make_row(store: &Store, entry: &ListEntry) -> PullRequestRow {
    let pr = &store.pull_requests[entry.pr_index];
    let checks: Vec<CheckRow> = pr
        .checks
        .iter()
        .map(|(name, state)| CheckRow {
            name: name.into(),
            state: match state {
                fake_data::CheckState::Success => CheckState::Success,
                fake_data::CheckState::Failure => CheckState::Failure,
                fake_data::CheckState::InProgress => CheckState::InProgress,
                fake_data::CheckState::Skipped => CheckState::Skipped,
                fake_data::CheckState::Pending => CheckState::Pending,
            },
        })
        .collect();
    let assignees: Vec<Person> = pr.assignees.iter().map(|&u| person(store, u)).collect();
    let reviewers: Vec<ReviewerRow> = pr
        .reviewers
        .iter()
        .map(|&(user, review, comments)| ReviewerRow {
            person: person(store, user),
            state: match review {
                Review::Approved => ReviewState::Approved,
                Review::ChangesRequested => ReviewState::ChangesRequested,
                Review::Commented => ReviewState::Commented,
                Review::Pending => ReviewState::Pending,
                Review::Dismissed => ReviewState::Dismissed,
            },
            comments: comments as i32,
        })
        .collect();
    PullRequestRow {
        number: pr.number as i32,
        title: pr.title.as_str().into(),
        url: pr.html_url().into(),
        source_branch: pr.source_branch.as_str().into(),
        target_branch: pr.target_branch.as_str().into(),
        checks: ModelRc::new(VecModel::from(checks)),
        created_text: time_text::from_now(pr.created_minutes_ago).into(),
        updated_text: time_text::from_now(pr.updated_minutes_ago).into(),
        freshness: match time_text::freshness(pr.updated_minutes_ago) {
            TimeFreshness::Success => Freshness::Success,
            TimeFreshness::Warning => Freshness::Warning,
            TimeFreshness::Error => Freshness::Error,
            TimeFreshness::Critical => Freshness::Critical,
        },
        author: person(store, pr.author),
        assignees: ModelRc::new(VecModel::from(assignees)),
        reviewers: ModelRc::new(VecModel::from(reviewers)),
        indent: entry.indent as i32,
        depth: entry.depth as i32,
        first_child: entry.first_child,
        group_title: entry.group_title.clone().unwrap_or_default().into(),
    }
}

fn list_options(ui: &AppWindow) -> ListOptions {
    let state = ui.global::<PullRequestsState>();
    ListOptions {
        only_mine: state.get_only_mine(),
        sort_key: match state.get_sort_key() {
            0 => SortKey::CreatedAt,
            2 => SortKey::Author,
            _ => SortKey::UpdatedAt,
        },
        descending: state.get_descending(),
    }
}

/// 絞り込み・並べ替えをやり直し、一覧の行を作り直す。
fn rebuild_rows(ui: &AppWindow) {
    let options = list_options(ui);
    with_store(|store| {
        store.entries = list::build_entries(&store.pull_requests, options);
        let rows: Vec<PullRequestRow> = store
            .entries
            .iter()
            .map(|entry| make_row(store, entry))
            .collect();
        store.rows.set_vec(rows);
    });
}

/// アバターが届いたら、そのアバターを使う行だけを作り直す（一覧のスクロール位置を保つため）。
fn refresh_rows_for_avatar(url: &str) {
    with_store(|store| {
        for (row_index, entry) in store.entries.iter().enumerate() {
            let pr = &store.pull_requests[entry.pr_index];
            let uses = pr
                .users()
                .any(|user| fake_data::avatar_url(&store.avatar_template, user) == url);
            if uses {
                store.rows.set_row_data(row_index, make_row(store, entry));
            }
        }
    });
}

fn update_avatar_counts(ui: &AppWindow) {
    let (total, loaded, failed) = with_store(|store| {
        let mut urls: Vec<String> = store
            .pull_requests
            .iter()
            .flat_map(|pr| pr.users().collect::<Vec<_>>())
            .map(|user| fake_data::avatar_url(&store.avatar_template, user))
            .collect();
        urls.sort();
        urls.dedup();
        (urls.len(), store.avatars.len(), store.failed_avatars.len())
    });
    let state = ui.global::<PullRequestsState>();
    state.set_avatar_total(total as i32);
    state.set_avatar_loaded(loaded as i32);
    state.set_avatar_failed(failed as i32);
}

/// キャッシュに無いアバターだけを取得する。
fn load_missing_avatars(ui: &AppWindow) {
    let urls = with_store(|store| {
        let mut urls: Vec<String> = store
            .pull_requests
            .iter()
            .flat_map(|pr| pr.users().collect::<Vec<_>>())
            .map(|user| fake_data::avatar_url(&store.avatar_template, user))
            .collect();
        urls.sort();
        urls.dedup();
        let total = urls.len();
        urls.retain(|url| !store.avatars.contains_key(url));
        log!(
            "アバター: {} 件のうち、キャッシュにある {} 件は取り直さない。{} 件を取得する",
            total,
            total - urls.len(),
            urls.len()
        );
        store.failed_avatars.clear();
        urls
    });
    update_avatar_counts(ui);
    let weak = ui.as_weak();
    avatar::load_all(urls, move |url, result| {
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(pixels) => {
                    with_store(|store| {
                        store.avatars.insert(url.clone(), Image::from_rgba8(pixels));
                    });
                    refresh_rows_for_avatar(&url);
                }
                Err(error) => {
                    log!("アバターを取得できません: {url}: {error}");
                    with_store(|store| {
                        store.failed_avatars.insert(url, error);
                    });
                }
            }
            update_avatar_counts(&ui);
        });
    });
}

/// 更新（試作では通信の代わりに少し待つ）。
fn reload(ui: &AppWindow) {
    let state = ui.global::<PullRequestsState>();
    if state.get_reloading() {
        return;
    }
    state.set_reloading(true);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            with_store(|store| store.seconds_since_reload = 0);
            rebuild_rows(&ui);
            load_missing_avatars(&ui);
            let state = ui.global::<PullRequestsState>();
            state.set_reloading(false);
            state.set_next_reload_progress(0.0);
            state.set_last_updated_text(time_text::from_now(0).into());
            log!("更新しました");
        });
    });
}

fn state_file() -> PathBuf {
    std::env::temp_dir().join("tell-slint-spike-window-state.txt")
}

/// winit から取ったディスプレイの一覧（物理ピクセル）。
fn displays(ui: &AppWindow) -> Option<(Vec<DisplayRow>, Vec<Rect>)> {
    ui.window()
        .with_winit_window(|window: &winit::window::Window| {
            let current = window.current_monitor();
            let mut rows = Vec::new();
            let mut rects = Vec::new();
            for monitor in window.available_monitors() {
                let position = monitor.position();
                let size = monitor.size();
                rows.push(DisplayRow {
                    name: monitor.name().unwrap_or_else(|| "(no name)".into()).into(),
                    position: format!("({}, {})", position.x, position.y).into(),
                    size: format!("{}×{}", size.width, size.height).into(),
                    scale: format!("{:.2}", monitor.scale_factor()).into(),
                    current: current.as_ref() == Some(&monitor),
                });
                rects.push(Rect {
                    x: position.x,
                    y: position.y,
                    width: size.width,
                    height: size.height,
                });
            }
            (rows, rects)
        })
}

fn refresh_displays(ui: &AppWindow) {
    let info = ui.global::<WindowInfo>();
    let Some((rows, _)) = displays(ui) else {
        info.set_displays_message("winit のウィンドウが無いため、ディスプレイを取れません".into());
        return;
    };
    let signature = rows
        .iter()
        .map(|row| {
            format!(
                "{} {} {} {} {}",
                row.name, row.position, row.size, row.scale, row.current
            )
        })
        .collect::<Vec<_>>()
        .join(" / ");
    let changed = with_store(|store| {
        let changed = store.displays_signature != signature;
        store.displays_signature = signature.clone();
        changed
    });
    if changed {
        log!("ディスプレイ: {signature}");
    }
    info.set_displays_message(format!("{} display(s)", rows.len()).into());
    info.set_displays(ModelRc::new(VecModel::from(rows)));
}

fn refresh_window_info(ui: &AppWindow) {
    let window = ui.window();
    let position = window.position();
    let size = window.size();
    let maximized = window.is_maximized();
    let fullscreen = window.is_fullscreen();
    if !maximized && !fullscreen {
        with_store(|store| store.normal_bounds = Some((position, size)));
    }
    let info = ui.global::<WindowInfo>();
    info.set_position(format!("({}, {})", position.x, position.y).into());
    info.set_size(format!("{}×{}", size.width, size.height).into());
    info.set_scale(format!("{:.2}", window.scale_factor()).into());
    info.set_maximized(maximized);
    info.set_fullscreen(fullscreen);
}

fn save_window_state(ui: &AppWindow) {
    let window = ui.window();
    // 最大化・フルスクリーンのときは、その前の位置とサイズを保存する（Slint は元の大きさを返さないため自前で覚える）
    let (position, size) = with_store(|store| store.normal_bounds)
        .unwrap_or_else(|| (window.position(), window.size()));
    let state = WindowState {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        maximized: window.is_maximized(),
        fullscreen: window.is_fullscreen(),
    };
    match std::fs::write(state_file(), state.to_text()) {
        Ok(()) => log!("ウィンドウの状態を保存しました: {state:?}"),
        Err(error) => log!("ウィンドウの状態を保存できません: {error}"),
    }
}

/// 起動の前に、保存したサイズと位置を入れる（ディスプレイの確認は表示のあと）。
fn apply_saved_bounds(ui: &AppWindow) -> Option<WindowState> {
    let text = std::fs::read_to_string(state_file()).ok()?;
    let Some(state) = WindowState::parse(&text) else {
        log!(
            "ウィンドウの状態のファイルを読めません: {}",
            state_file().display()
        );
        return None;
    };
    ui.window()
        .set_size(PhysicalSize::new(state.width, state.height));
    ui.window()
        .set_position(PhysicalPosition::new(state.x, state.y));
    Some(state)
}

/// 表示のあとに、保存した位置がどれかのディスプレイの中にあるかを確かめ、最大化・フルスクリーンを戻す。
fn finish_restore(ui: &AppWindow, saved: Option<WindowState>) {
    let info = ui.global::<WindowInfo>();
    let Some(state) = saved else {
        info.set_restore_message("保存した状態はありません（既定の位置とサイズ）".into());
        return;
    };
    let rects = displays(ui).map(|(_, rects)| rects).unwrap_or_default();
    let message = if state.is_reachable_on(&rects) {
        ui.window()
            .set_position(PhysicalPosition::new(state.x, state.y));
        format!("保存した位置とサイズに戻しました: {state:?}")
    } else {
        // 画面の外なら、今のディスプレイの中央に置く
        let centered = ui
            .window()
            .with_winit_window(|window: &winit::window::Window| {
                let monitor = window
                    .current_monitor()
                    .or_else(|| window.primary_monitor())?;
                let (mp, ms) = (monitor.position(), monitor.size());
                let size = ui.window().size();
                Some(PhysicalPosition::new(
                    mp.x + (ms.width as i32 - size.width as i32) / 2,
                    mp.y + (ms.height as i32 - size.height as i32) / 2,
                ))
            });
        if let Some(Some(position)) = centered {
            ui.window().set_position(position);
        }
        format!(
            "保存した位置 ({}, {}) はどのディスプレイにも無いため、中央に置きました",
            state.x, state.y
        )
    };
    if state.maximized {
        ui.window().set_maximized(true);
    }
    if state.fullscreen {
        ui.window().set_fullscreen(true);
    }
    log!("{message}");
    info.set_restore_message(message.into());
}

fn winit_theme_is_dark(ui: &AppWindow) -> Option<bool> {
    ui.window()
        .with_winit_window(|window: &winit::window::Window| window.theme())
        .flatten()
        .map(|theme| theme == winit::window::Theme::Dark)
}

fn setup_theme(ui: &AppWindow) {
    // System のときにシステムの外観を読むため、winit の ThemeChanged を見る
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |_, event| {
        if let winit::event::WindowEvent::ThemeChanged(theme) = event {
            let dark = *theme == winit::window::Theme::Dark;
            log!(
                "システムの外観が変わりました: {}",
                if dark { "Dark" } else { "Light" }
            );
            if let Some(ui) = weak.upgrade()
                && ui.global::<Theme>().get_mode() == ThemeMode::System
            {
                ui.global::<Theme>().set_system_dark(dark);
            }
        }
        EventResult::Propagate
    });

    let weak = ui.as_weak();
    ui.global::<ThemeBridge>().on_mode_changed(move |mode| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        // macOS・Windows では、Slint は Palette.color-scheme を winit に伝えないので、
        // タイトルバーなどの外観は自分で合わせる
        ui.window()
            .with_winit_window(|window: &winit::window::Window| {
                window.set_theme(match mode {
                    ThemeMode::Light => Some(winit::window::Theme::Light),
                    ThemeMode::Dark => Some(winit::window::Theme::Dark),
                    _ => None,
                });
            });
        if mode == ThemeMode::System
            && let Some(dark) = winit_theme_is_dark(&ui)
        {
            ui.global::<Theme>().set_system_dark(dark);
        }
        log!("テーマ: {mode:?}");
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // winit のウィンドウとディスプレイを使うため、winit のバックエンドを選ぶ
    // （SLINT_BACKEND を指定したときは、そちらを使う。例: winit-software）
    if std::env::var_os("SLINT_BACKEND").is_none() {
        slint::BackendSelector::new()
            .backend_name("winit".into())
            .select()?;
    }

    let ui = AppWindow::new()?;
    let show_menu_bar =
        cfg!(target_os = "macos") || std::env::var_os("TELL_SPIKE_MENU_BAR").is_some();
    ui.set_show_menu_bar(show_menu_bar);
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    // 最初に開く画面（0: Pull requests, 1: Components, 2: Window / Displays, 3: Settings）
    if let Some(screen) = std::env::var("TELL_SPIKE_SCREEN")
        .ok()
        .and_then(|value| value.parse::<i32>().ok())
    {
        ui.set_screen(screen.clamp(0, 3));
    }
    // Only my PRs の初期値（今の画面と同じく既定は ON。0 で OFF にして全件を出す）
    if std::env::var("TELL_SPIKE_ONLY_MINE").as_deref() == Ok("0") {
        ui.global::<PullRequestsState>().set_only_mine(false);
    }

    let rows = Rc::new(VecModel::<PullRequestRow>::default());
    ui.global::<PullRequestsState>()
        .set_rows(ModelRc::from(rows.clone()));
    let avatar_template = std::env::var("TELL_SPIKE_AVATAR_URL")
        .unwrap_or_else(|_| fake_data::DEFAULT_AVATAR_URL_TEMPLATE.to_string());
    log!("アバターの取得元: {avatar_template}");
    STORE.with(|store| {
        *store.borrow_mut() = Some(Store {
            pull_requests: fake_data::generate(PULL_REQUEST_COUNT),
            entries: Vec::new(),
            rows,
            avatars: HashMap::new(),
            failed_avatars: HashMap::new(),
            avatar_template,
            seconds_since_reload: 0,
            normal_bounds: None,
            displays_signature: String::new(),
        });
    });

    // 一覧
    rebuild_rows(&ui);
    ui.global::<PullRequestsState>()
        .set_last_updated_text(time_text::from_now(0).into());
    let weak = ui.as_weak();
    ui.global::<PullRequestsState>()
        .on_options_changed(move || {
            if let Some(ui) = weak.upgrade() {
                rebuild_rows(&ui);
            }
        });
    let weak = ui.as_weak();
    ui.global::<PullRequestsState>().on_reload(move || {
        if let Some(ui) = weak.upgrade() {
            reload(&ui);
        }
    });

    // 自動更新: 1 秒ごとに数え、間隔に達したら更新する
    let auto_reload = Timer::default();
    let weak = ui.as_weak();
    auto_reload.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let seconds = with_store(|store| {
            store.seconds_since_reload += 1;
            store.seconds_since_reload
        });
        let state = ui.global::<PullRequestsState>();
        state.set_next_reload_progress(seconds as f32 / AUTO_RELOAD_SECONDS as f32);
        state.set_last_updated_text(time_text::from_now(seconds / 60).into());
        if seconds >= AUTO_RELOAD_SECONDS {
            reload(&ui);
        }
    });

    // リンクとコピー（試作ではブラウザやクリップボードは使わず、ログとトーストに出す）
    let weak = ui.as_weak();
    ui.global::<Actions>().on_open_url(move |url| {
        log!("リンクを開く: {url}");
        if let Some(ui) = weak.upgrade() {
            ui.global::<ToastState>()
                .invoke_show(SharedString::from(format!("Open: {url}")));
        }
    });
    let weak = ui.as_weak();
    ui.global::<Actions>().on_copy_text(move |text| {
        log!("コピー: {text}");
        if let Some(ui) = weak.upgrade() {
            ui.global::<ToastState>()
                .invoke_show(SharedString::from(format!("Copied: {text}")));
        }
    });

    // メニュー
    ui.on_menu_used(|name| log!("メニュー: {name}"));
    let weak = ui.as_weak();
    ui.on_quit_requested(move || {
        if let Some(ui) = weak.upgrade() {
            save_window_state(&ui);
        }
        let _ = slint::quit_event_loop();
    });

    // ウィンドウの状態
    ui.global::<WindowInfo>()
        .set_state_file(state_file().display().to_string().into());
    let saved = apply_saved_bounds(&ui);
    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        if let Some(ui) = weak.upgrade() {
            save_window_state(&ui);
        }
        slint::CloseRequestResponse::HideWindow
    });
    let info = ui.global::<WindowInfo>();
    let weak = ui.as_weak();
    info.on_move_to(move |x, y| {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_position(PhysicalPosition::new(x, y));
        }
    });
    let weak = ui.as_weak();
    info.on_resize_to(move |width, height| {
        if let Some(ui) = weak.upgrade() {
            ui.window()
                .set_size(PhysicalSize::new(width as u32, height as u32));
        }
    });
    let weak = ui.as_weak();
    info.on_set_maximized(move |value| {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_maximized(value);
        }
    });
    let weak = ui.as_weak();
    info.on_set_fullscreen(move |value| {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_fullscreen(value);
        }
    });
    let weak = ui.as_weak();
    info.on_save_now(move || {
        if let Some(ui) = weak.upgrade() {
            save_window_state(&ui);
            ui.global::<ToastState>()
                .invoke_show("Window state saved".into());
        }
    });

    let window_poll = Timer::default();
    let weak = ui.as_weak();
    window_poll.start(TimerMode::Repeated, Duration::from_millis(500), move || {
        if let Some(ui) = weak.upgrade() {
            refresh_window_info(&ui);
        }
    });
    let display_poll = Timer::default();
    let weak = ui.as_weak();
    display_poll.start(TimerMode::Repeated, Duration::from_secs(2), move || {
        if let Some(ui) = weak.upgrade() {
            refresh_displays(&ui);
        }
    });

    // 表示のあと（winit のウィンドウができてから）に行うこと。
    // Timer の 0 ms ではウィンドウがまだできていないことがあるため、できるのを待つ。
    let weak = ui.as_weak();
    slint::spawn_local(async move {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if let Err(error) = ui.window().winit_window().await {
            log!("winit のウィンドウを取れません: {error}");
            return;
        }
        setup_theme(&ui);
        if let Some(dark) = winit_theme_is_dark(&ui) {
            ui.global::<Theme>().set_system_dark(dark);
            log!("システムの外観: {}", if dark { "Dark" } else { "Light" });
        } else {
            log!("winit からシステムの外観を取れません");
        }
        finish_restore(&ui, saved);
        refresh_window_info(&ui);
        refresh_displays(&ui);
        load_missing_avatars(&ui);
    })?;

    ui.run()?;
    Ok(())
}

//! 開発ビルドだけの Debug Store ビューア（Debug の画面）。Electron 版の `debug-store.ts` に当たる。
//!
//! 設定（`settings.json`）を JSON で表示し（PAT などの秘密の値は伏せる）、設定フォルダを開けるようにする。
//! Cmd/Ctrl+Shift+D でも Debug の画面を開く。設定は [`SharedSettings`] を通して読み、ほかの画面で
//! 変わったら表示を読み直す。
//!
//! 更新の準備ができた状態にする切り替え（サイドバーの Update と再起動のダイアログを確かめるため）も
//! ここでつなぐ。状態は tell-core の [`ViewState`](tell_core::view_state::ViewState) が持つ。

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use slint::ComponentHandle;
use slint::winit_030::winit::event::{ElementState, WindowEvent};
use slint::winit_030::winit::keyboard::{Key, KeyCode, ModifiersState, PhysicalKey};
use tell_core::debug_store::{KeyModifiers, is_debug_store_shortcut, settings_json};
use tell_core::view_state::ViewEvent;

use crate::settings_screen::SettingsScreen;
use crate::shared_settings::SharedSettings;
use crate::store::Store;
use crate::system::show_toast;
use crate::{AppWindow, DebugState, ToastKind};

/// Debug の画面を Rust につなぐ。開発ビルドのときだけ呼ぶ。
pub fn install(ui: &AppWindow, settings: &Rc<SharedSettings>) {
    let state = ui.global::<DebugState>();
    let settings_path = settings.settings_path();
    state.set_settings_path(
        settings_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default()
            .into(),
    );

    let weak_ui = ui.as_weak();
    let show = move |json: String| {
        if let Some(ui) = weak_ui.upgrade() {
            ui.global::<DebugState>().set_store_json(json.into());
        }
    };
    show(settings.read(settings_json));
    {
        let show = show.clone();
        settings.subscribe(move |settings| show(settings_json(settings)));
    }
    let weak_settings = Rc::downgrade(settings);
    state.on_reload_store(move || {
        if let Some(settings) = weak_settings.upgrade() {
            show(settings.read(settings_json));
        }
    });

    let weak_ui = ui.as_weak();
    state.on_open_settings_folder(move || {
        let Some(folder) = settings_path.as_deref().and_then(Path::parent) else {
            return;
        };
        if let Err(error) = open::that_detached(folder) {
            tracing::warn!("Failed to open {}: {error}", folder.display());
            if let Some(ui) = weak_ui.upgrade() {
                show_toast(&ui, ToastKind::OpenFolderFailed, &error.to_string());
            }
        }
    });
}

/// Debug の画面の「更新の準備ができた状態にする」をストアにつなぐ。開発ビルドのときだけ呼ぶ。
/// 版には今の版を出す。
pub fn install_update_simulation(ui: &AppWindow, store: &Rc<Store>) {
    let weak_store = Rc::downgrade(store);
    ui.global::<DebugState>()
        .on_simulate_update_ready(move |enabled| {
            if let Some(store) = weak_store.upgrade() {
                store.dispatch(ViewEvent::SimulateUpdateReady {
                    version: enabled.then(|| env!("CARGO_PKG_VERSION").to_owned()),
                });
            }
        });
}

/// Debug の画面の「長い名前のアカウントの見本を出す」を設定の画面につなぐ。開発ビルドのときだけ呼ぶ。
/// 見本は設定の画面の表示だけで、設定・資格情報の保存場所・PR の取得には触らない。
pub fn install_sample_accounts(ui: &AppWindow, settings_screen: &Rc<SettingsScreen>) {
    let weak_screen = Rc::downgrade(settings_screen);
    ui.global::<DebugState>()
        .on_show_sample_accounts(move |enabled| {
            if let Some(screen) = weak_screen.upgrade() {
                screen.show_sample_accounts(enabled);
            }
        });
}

/// Cmd/Ctrl+Shift+D を見張る。修飾キーの状態は、winit の知らせから覚えておく。
#[derive(Default)]
pub struct ShortcutTracker {
    modifiers: Cell<ModifiersState>,
}

impl ShortcutTracker {
    /// winit の知らせを見て、Debug Store ビューアを開くショートカットが押されたら `true` を返す。
    pub fn handle_event(&self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers.set(modifiers.state());
                false
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                let state = self.modifiers.get();
                let modifiers = KeyModifiers {
                    control: state.control_key(),
                    shift: state.shift_key(),
                    alt: state.alt_key(),
                    meta: state.super_key(),
                };
                let macos = cfg!(target_os = "macos");
                // Control を押していると文字が変わる OS があるので、キーの位置（D）でも判定する
                let character = match &event.logical_key {
                    Key::Character(text) => text.as_str(),
                    _ => "",
                };
                let physical = if event.physical_key == PhysicalKey::Code(KeyCode::KeyD) {
                    "d"
                } else {
                    ""
                };
                is_debug_store_shortcut(character, modifiers, macos)
                    || is_debug_store_shortcut(physical, modifiers, macos)
            }
            _ => false,
        }
    }
}

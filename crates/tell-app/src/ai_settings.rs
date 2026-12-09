//! 設定の画面の AI（#159）を Rust につなぐ。
//!
//! 画面の `AiSettingsState`（ui/screens/settings/settings-state.slint）のコールバックを受ける。
//!
//! - 保存: キーを各社の API で確かめ（別スレッド）、拒まれなければ（401 / 403 でなければ）OS の
//!   資格情報の保存場所に置く（service は [`ai_service`]）。キーは `settings.json` にもログにも出さない
//! - 削除: 資格情報の保存場所から消し、その提供元を無効にする
//! - 有効 / 無効: `settings.json` の `ai` に [`SharedSettings`] を通して保存する
//!
//! 結果はトーストで知らせる（文言は画面の側で作る）。

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use slint::ComponentHandle;
use tell_core::ai::{AiKeyError, AiKeyForm, AiProvider, KeyDecision, SaveStart, decide_key};
use tell_core::settings::Settings;
use tell_core::settings_screen::SettingsNotice;

use crate::ai_client::AiKeyVerifier;
use crate::background::Background;
use crate::credentials::{AI_ACCOUNT, CredentialStore, Secret, ai_service};
use crate::settings_actions::{check_saved, credential_failed};
use crate::settings_screen::show_notice;
use crate::shared_settings::SharedSettings;
use crate::{AiProviderKind, AiProviderView, AiSettingsState, AppWindow};

/// 資格情報の保存場所に、`provider` のキーがあるか（空は無いのと同じ）。
pub fn has_key(
    credentials: &dyn CredentialStore,
    provider: AiProvider,
) -> Result<bool, SettingsNotice> {
    match credentials.get(ai_service(provider), AI_ACCOUNT) {
        Ok(key) => Ok(key.is_some_and(|key| !key.expose().is_empty())),
        Err(error) => Err(credential_failed(&error)),
    }
}

/// `provider` のキーを読む（AI の機能で使う）。無効にしている・キーが無いときは `None`。
#[allow(dead_code)] // AI の機能（#161 など）で使う
pub fn active_key(
    shared: &SharedSettings,
    credentials: &dyn CredentialStore,
    provider: AiProvider,
) -> Result<Option<Secret>, SettingsNotice> {
    if !shared.read(|settings| settings.ai.provider(provider).enabled) {
        return Ok(None);
    }
    match credentials.get(ai_service(provider), AI_ACCOUNT) {
        Ok(key) => Ok(key.filter(|key| !key.expose().is_empty())),
        Err(error) => Err(credential_failed(&error)),
    }
}

/// キーを確かめた結果を受け取り、資格情報の保存場所に置く。提供元に拒まれた（401 / 403）ときだけ
/// 置かない（前のキーがあれば残る）。一時的な失敗で確かめられなかったときは置いて、そのことを知らせる
/// （判断は [`decide_key`]）。
pub fn finish_verification(
    credentials: &dyn CredentialStore,
    provider: AiProvider,
    key: &Secret,
    verified: Result<(), AiKeyError>,
) -> Result<SettingsNotice, SettingsNotice> {
    let notice = match decide_key(verified) {
        KeyDecision::Verified => SettingsNotice::AiKeySaved { provider },
        KeyDecision::Unverified(error) => SettingsNotice::AiKeySavedUnverified { provider, error },
        KeyDecision::Rejected(error) => {
            return Err(SettingsNotice::AiKeyRejected { provider, error });
        }
    };
    credentials
        .set(ai_service(provider), AI_ACCOUNT, key)
        .map_err(|error| credential_failed(&error))?;
    Ok(notice)
}

/// キーを消し、その提供元を無効にする（`settings.json` の `enabled` も `false` にそろえ、次にキーを
/// 保存しても勝手に有効に戻らないようにする）。
///
/// `Err` はキーを消せなかったとき（設定も変えない）。`Ok` はキーを消せたときで、中は出す知らせ
/// （無効にした設定を保存できなければ [`SettingsNotice::SettingsNotSaved`]）。
pub fn delete_key(
    shared: &SharedSettings,
    credentials: &dyn CredentialStore,
    provider: AiProvider,
) -> Result<SettingsNotice, SettingsNotice> {
    credentials
        .delete(ai_service(provider), AI_ACCOUNT)
        .map_err(|error| credential_failed(&error))?;
    Ok(match set_enabled(shared, provider, false) {
        Ok(()) => SettingsNotice::AiKeyDeleted { provider },
        Err(notice) => notice,
    })
}

/// 有効 / 無効を保存する。
pub fn set_enabled(
    shared: &SharedSettings,
    provider: AiProvider,
    enabled: bool,
) -> Result<(), SettingsNotice> {
    let updated = shared.update(|settings| settings.ai.provider_mut(provider).enabled = enabled);
    check_saved(&updated.save)
}

fn provider_of(kind: AiProviderKind) -> AiProvider {
    match kind {
        AiProviderKind::Anthropic => AiProvider::Anthropic,
        AiProviderKind::Openai => AiProvider::OpenAi,
    }
}

/// 提供元ごとの入力欄の状態。
#[derive(Debug, Default)]
struct Forms {
    anthropic: AiKeyForm,
    openai: AiKeyForm,
}

impl Forms {
    fn get_mut(&mut self, provider: AiProvider) -> &mut AiKeyForm {
        match provider {
            AiProvider::Anthropic => &mut self.anthropic,
            AiProvider::OpenAi => &mut self.openai,
        }
    }

    fn get(&self, provider: AiProvider) -> AiKeyForm {
        match provider {
            AiProvider::Anthropic => self.anthropic,
            AiProvider::OpenAi => self.openai,
        }
    }
}

/// 設定の画面の AI の、Rust の側。
pub struct AiSettingsScreen {
    ui: slint::Weak<AppWindow>,
    shared: Rc<SharedSettings>,
    credentials: Arc<dyn CredentialStore>,
    verifier: Option<AiKeyVerifier>,
    background: Background,
    forms: RefCell<Forms>,
}

thread_local! {
    // 別スレッドの処理の結果を、画面のスレッドで受け取るため（Rc はスレッドをまたげない）
    static SCREEN: RefCell<Weak<AiSettingsScreen>> = const { RefCell::new(Weak::new()) };
}

fn with_screen(job: impl FnOnce(&AiSettingsScreen)) {
    if let Some(screen) = SCREEN.with(|screen| screen.borrow().upgrade()) {
        job(&screen);
    }
}

/// 設定の画面の AI を Rust につなぐ。返した値は、アプリの終わりまで持っておく。
pub fn install(
    ui: &AppWindow,
    shared: Rc<SharedSettings>,
    credentials: Arc<dyn CredentialStore>,
    background: Background,
) -> Rc<AiSettingsScreen> {
    let verifier = AiKeyVerifier::new()
        .inspect_err(|error| tracing::error!("Failed to create the AI API client: {error:?}"))
        .ok();
    let mut forms = Forms::default();
    for provider in AiProvider::ALL {
        // 読めなければ無いものとして出し、ログに残す（トーストは画面を開く前なので出さない）
        let has_key = has_key(credentials.as_ref(), provider)
            .inspect_err(|notice| tracing::warn!("AI settings ({provider}): {notice:?}"))
            .unwrap_or(false);
        *forms.get_mut(provider) = AiKeyForm::new(has_key);
    }
    let screen = Rc::new(AiSettingsScreen {
        ui: ui.as_weak(),
        shared,
        credentials,
        verifier,
        background,
        forms: RefCell::new(forms),
    });
    SCREEN.with(|current| *current.borrow_mut() = Rc::downgrade(&screen));

    let weak = Rc::downgrade(&screen);
    screen.shared.subscribe(move |settings| {
        if let Some(screen) = weak.upgrade() {
            screen.sync(settings);
        }
    });
    screen.sync(&screen.shared.get());

    let state = ui.global::<AiSettingsState>();
    let weak = Rc::downgrade(&screen);
    state.on_save_key(move |kind, input| {
        if let Some(screen) = weak.upgrade() {
            screen.save_key(provider_of(kind), &input);
        }
    });
    let weak = Rc::downgrade(&screen);
    state.on_delete_key(move |kind| {
        if let Some(screen) = weak.upgrade() {
            screen.delete_key(provider_of(kind));
        }
    });
    let weak = Rc::downgrade(&screen);
    state.on_set_enabled(move |kind, enabled| {
        if let Some(screen) = weak.upgrade() {
            screen.set_enabled(provider_of(kind), enabled);
        }
    });
    let weak = Rc::downgrade(&screen);
    state.on_key_edited(move |kind| {
        if let Some(screen) = weak.upgrade() {
            let provider = provider_of(kind);
            screen.forms.borrow_mut().get_mut(provider).edited();
            screen.sync_provider(provider);
        }
    });
    screen
}

impl AiSettingsScreen {
    fn save_key(&self, provider: AiProvider, input: &str) {
        let start = self.forms.borrow_mut().get_mut(provider).start_save(input);
        let key = match start {
            SaveStart::Verify(key) => Secret::new(key),
            SaveStart::Missing => {
                self.sync_provider(provider);
                return;
            }
            SaveStart::Busy => return,
        };
        let Some(verifier) = self.verifier.clone() else {
            // 通信の失敗と同じ扱い（保存して、確かめられなかったと知らせる）
            self.finish_save(
                provider,
                &key,
                Err(AiKeyError::Network {
                    detail: "the HTTP client is not available".to_owned(),
                }),
            );
            return;
        };
        self.sync_provider(provider);
        self.background.run(
            async move {
                let verified = verifier.verify(provider, &key).await;
                (key, verified)
            },
            move |(key, verified)| {
                with_screen(|screen| screen.finish_save(provider, &key, verified));
            },
        );
    }

    fn finish_save(&self, provider: AiProvider, key: &Secret, verified: Result<(), AiKeyError>) {
        let result = finish_verification(self.credentials.as_ref(), provider, key, verified);
        self.forms
            .borrow_mut()
            .get_mut(provider)
            .finish_save(result.is_ok());
        self.sync_provider(provider);
        match result {
            Ok(notice) | Err(notice) => self.notify(&notice),
        }
    }

    fn delete_key(&self, provider: AiProvider) {
        if !self.forms.borrow().get(provider).can_delete() {
            return;
        }
        let result = delete_key(&self.shared, self.credentials.as_ref(), provider);
        if result.is_ok() {
            self.forms.borrow_mut().get_mut(provider).deleted();
            self.sync_provider(provider);
        }
        match result {
            Ok(notice) | Err(notice) => self.notify(&notice),
        }
    }

    fn set_enabled(&self, provider: AiProvider, enabled: bool) {
        if let Err(notice) = set_enabled(&self.shared, provider, enabled) {
            self.notify(&notice);
        }
        // 保存できなくても今の値（メモリの上）に合わせる。変わらなかったときも、切り替えの表示を戻す
        self.sync_provider(provider);
    }

    /// 設定が変わった（または起動した）ので、画面に入れ直す。
    fn sync(&self, settings: &Settings) {
        for provider in AiProvider::ALL {
            self.sync_with(provider, settings.ai.provider(provider).enabled);
        }
    }

    fn sync_provider(&self, provider: AiProvider) {
        let enabled = self
            .shared
            .read(|settings| settings.ai.provider(provider).enabled);
        self.sync_with(provider, enabled);
    }

    fn sync_with(&self, provider: AiProvider, enabled: bool) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let view = view_of(self.forms.borrow().get(provider), enabled);
        let state = ui.global::<AiSettingsState>();
        match provider {
            AiProvider::Anthropic => state.set_anthropic(view),
            AiProvider::OpenAi => state.set_openai(view),
        }
    }

    fn notify(&self, notice: &SettingsNotice) {
        if let Some(ui) = self.ui.upgrade() {
            show_notice(&ui, notice);
        }
    }
}

fn view_of(form: AiKeyForm, enabled: bool) -> AiProviderView {
    AiProviderView {
        has_key: form.has_key,
        enabled,
        verifying: form.verifying,
        key_missing: form.key_missing,
        saved_serial: form.saved_serial,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::{CredentialError, MemoryStore};
    use crate::settings_store::SettingsStore;

    fn stored(credentials: &MemoryStore, provider: AiProvider) -> Option<String> {
        credentials
            .get(ai_service(provider), AI_ACCOUNT)
            .unwrap()
            .map(|secret| secret.expose().to_owned())
    }

    #[test]
    fn stores_a_verified_key_under_the_provider_service() {
        let credentials = MemoryStore::default();
        let notice = finish_verification(
            &credentials,
            AiProvider::Anthropic,
            &Secret::new("sk-ant"),
            Ok(()),
        )
        .unwrap();
        assert_eq!(
            notice,
            SettingsNotice::AiKeySaved {
                provider: AiProvider::Anthropic
            }
        );
        assert_eq!(
            credentials.keys(),
            [(
                "net.noncore.tell.ai.anthropic".to_owned(),
                "api-key".to_owned()
            )]
        );
        assert_eq!(
            stored(&credentials, AiProvider::Anthropic).as_deref(),
            Some("sk-ant")
        );
        assert_eq!(has_key(&credentials, AiProvider::Anthropic), Ok(true));
        assert_eq!(has_key(&credentials, AiProvider::OpenAi), Ok(false));

        // 変える
        finish_verification(
            &credentials,
            AiProvider::Anthropic,
            &Secret::new("sk-ant-2"),
            Ok(()),
        )
        .unwrap();
        assert_eq!(
            stored(&credentials, AiProvider::Anthropic).as_deref(),
            Some("sk-ant-2")
        );
    }

    #[test]
    fn does_not_store_a_rejected_key() {
        let credentials = MemoryStore::default();
        finish_verification(
            &credentials,
            AiProvider::OpenAi,
            &Secret::new("sk-old"),
            Ok(()),
        )
        .unwrap();
        let error = finish_verification(
            &credentials,
            AiProvider::OpenAi,
            &Secret::new("sk-bad"),
            Err(AiKeyError::InvalidKey),
        )
        .unwrap_err();
        assert_eq!(
            error,
            SettingsNotice::AiKeyRejected {
                provider: AiProvider::OpenAi,
                error: AiKeyError::InvalidKey
            }
        );
        // 前のキーが残る
        assert_eq!(
            stored(&credentials, AiProvider::OpenAi).as_deref(),
            Some("sk-old")
        );
    }

    #[test]
    fn reports_a_key_that_cannot_be_stored() {
        let credentials = MemoryStore::failing_on(AI_ACCOUNT);
        let error = finish_verification(
            &credentials,
            AiProvider::Anthropic,
            &Secret::new("sk-ant"),
            Ok(()),
        )
        .unwrap_err();
        assert!(
            matches!(error, SettingsNotice::CredentialFailed { .. }),
            "{error:?}"
        );
        assert_eq!(stored(&credentials, AiProvider::Anthropic), None);
    }

    #[test]
    fn stores_a_key_that_could_not_be_verified() {
        let credentials = MemoryStore::default();
        for error in [
            AiKeyError::RateLimited,
            AiKeyError::Server { status: 529 },
            AiKeyError::Http { status: 404 },
            AiKeyError::Network {
                detail: "timed out".into(),
            },
        ] {
            let notice = finish_verification(
                &credentials,
                AiProvider::OpenAi,
                &Secret::new("sk-unverified"),
                Err(error.clone()),
            )
            .unwrap();
            assert_eq!(
                notice,
                SettingsNotice::AiKeySavedUnverified {
                    provider: AiProvider::OpenAi,
                    error
                }
            );
            assert_eq!(
                stored(&credentials, AiProvider::OpenAi).as_deref(),
                Some("sk-unverified")
            );
            delete_key(
                &SharedSettings::new(Settings::default(), None),
                &credentials,
                AiProvider::OpenAi,
            )
            .unwrap();
        }
    }

    #[test]
    fn does_not_store_a_key_without_permission() {
        let credentials = MemoryStore::default();
        let error = finish_verification(
            &credentials,
            AiProvider::Anthropic,
            &Secret::new("sk-ant"),
            Err(AiKeyError::PermissionDenied),
        )
        .unwrap_err();
        assert_eq!(
            error,
            SettingsNotice::AiKeyRejected {
                provider: AiProvider::Anthropic,
                error: AiKeyError::PermissionDenied
            }
        );
        assert_eq!(stored(&credentials, AiProvider::Anthropic), None);
    }

    #[test]
    fn deletes_only_the_provider_key() {
        let credentials = MemoryStore::default();
        let shared = SharedSettings::new(Settings::default(), None);
        for provider in AiProvider::ALL {
            finish_verification(&credentials, provider, &Secret::new("sk"), Ok(())).unwrap();
        }
        assert_eq!(
            delete_key(&shared, &credentials, AiProvider::OpenAi),
            Ok(SettingsNotice::AiKeyDeleted {
                provider: AiProvider::OpenAi
            })
        );
        assert_eq!(has_key(&credentials, AiProvider::OpenAi), Ok(false));
        assert_eq!(has_key(&credentials, AiProvider::Anthropic), Ok(true));
        // 無いものを消しても成功
        assert!(delete_key(&shared, &credentials, AiProvider::OpenAi).is_ok());
    }

    #[test]
    fn deleting_the_key_disables_the_provider() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = SharedSettings::new(Settings::default(), Some(SettingsStore::new(dir.path())));
        for provider in AiProvider::ALL {
            finish_verification(&credentials, provider, &Secret::new("sk"), Ok(())).unwrap();
            set_enabled(&shared, provider, true).unwrap();
        }

        assert_eq!(
            delete_key(&shared, &credentials, AiProvider::Anthropic),
            Ok(SettingsNotice::AiKeyDeleted {
                provider: AiProvider::Anthropic
            })
        );
        let saved = SettingsStore::new(dir.path()).load().0;
        assert!(!saved.ai.anthropic.enabled);
        // ほかの提供元はそのまま
        assert!(saved.ai.openai.enabled);

        // キーを保存し直しても、勝手に有効に戻らない
        finish_verification(
            &credentials,
            AiProvider::Anthropic,
            &Secret::new("sk-new"),
            Ok(()),
        )
        .unwrap();
        assert!(!shared.get().ai.anthropic.enabled);
        assert!(!SettingsStore::new(dir.path()).load().0.ai.anthropic.enabled);
    }

    #[test]
    fn reports_disabling_that_cannot_be_saved_after_deleting() {
        let credentials = MemoryStore::default();
        // 設定フォルダが分からず、保存しない
        let shared = SharedSettings::new(Settings::default(), None);
        finish_verification(&credentials, AiProvider::OpenAi, &Secret::new("sk"), Ok(())).unwrap();
        let _ = set_enabled(&shared, AiProvider::OpenAi, true);
        assert_eq!(
            delete_key(&shared, &credentials, AiProvider::OpenAi),
            Ok(SettingsNotice::SettingsNotSaved {
                detail: String::new()
            })
        );
        // キーは消え、メモリの上では無効になる
        assert_eq!(has_key(&credentials, AiProvider::OpenAi), Ok(false));
        assert!(!shared.get().ai.openai.enabled);
    }

    /// 消すのに失敗する資格情報の保存場所。
    struct FailingDelete;

    impl CredentialStore for FailingDelete {
        fn get(&self, _: &str, _: &str) -> Result<Option<Secret>, CredentialError> {
            Ok(Some(Secret::new("sk")))
        }
        fn set(&self, _: &str, _: &str, _: &Secret) -> Result<(), CredentialError> {
            Ok(())
        }
        fn delete(&self, service: &str, account: &str) -> Result<(), CredentialError> {
            Err(CredentialError {
                service: service.to_owned(),
                account: account.to_owned(),
                detail: "failed on purpose".to_owned(),
            })
        }
    }

    #[test]
    fn keeps_settings_when_the_key_cannot_be_deleted() {
        let credentials = FailingDelete;
        let mut initial = Settings::default();
        initial.ai.anthropic.enabled = true;
        let shared = SharedSettings::new(initial, None);
        let error = delete_key(&shared, &credentials, AiProvider::Anthropic).unwrap_err();
        assert!(
            matches!(error, SettingsNotice::CredentialFailed { .. }),
            "{error:?}"
        );
        assert!(shared.get().ai.anthropic.enabled);
    }

    #[test]
    fn empty_key_is_not_a_key() {
        let credentials = MemoryStore::default();
        credentials
            .set(
                ai_service(AiProvider::Anthropic),
                AI_ACCOUNT,
                &Secret::new(""),
            )
            .unwrap();
        assert_eq!(has_key(&credentials, AiProvider::Anthropic), Ok(false));
    }

    #[test]
    fn saves_enabled_without_touching_other_items() {
        let dir = tempfile::tempdir().unwrap();
        let mut initial = Settings::default();
        initial.pull_requests.reload_interval = tell_core::settings::ReloadInterval::Ten;
        let shared = SharedSettings::new(initial, Some(SettingsStore::new(dir.path())));

        set_enabled(&shared, AiProvider::OpenAi, true).unwrap();
        let saved = SettingsStore::new(dir.path()).load().0;
        assert!(saved.ai.openai.enabled);
        assert!(!saved.ai.anthropic.enabled);
        // ほかの項目は消さない
        assert_eq!(
            saved.pull_requests.reload_interval,
            tell_core::settings::ReloadInterval::Ten
        );
        assert!(shared.get().ai.openai.enabled);

        set_enabled(&shared, AiProvider::OpenAi, false).unwrap();
        assert!(!SettingsStore::new(dir.path()).load().0.ai.openai.enabled);
        // 変わらなければ保存しない（成功のまま）
        assert_eq!(set_enabled(&shared, AiProvider::OpenAi, false), Ok(()));
    }

    #[test]
    fn reports_enabled_that_cannot_be_saved() {
        // 設定フォルダが分からず、保存しない
        let shared = SharedSettings::new(Settings::default(), None);
        assert_eq!(
            set_enabled(&shared, AiProvider::Anthropic, true),
            Err(SettingsNotice::SettingsNotSaved {
                detail: String::new()
            })
        );
        // メモリの上では変わる（この起動の間は有効）
        assert!(shared.get().ai.anthropic.enabled);
    }

    #[test]
    fn active_key_needs_enabled_and_a_key() {
        let credentials = MemoryStore::default();
        let shared = SharedSettings::new(Settings::default(), None);
        // キーも有効も無い
        assert_eq!(
            active_key(&shared, &credentials, AiProvider::Anthropic),
            Ok(None)
        );
        // キーがあっても無効なら使わない
        finish_verification(
            &credentials,
            AiProvider::Anthropic,
            &Secret::new("sk"),
            Ok(()),
        )
        .unwrap();
        assert_eq!(
            active_key(&shared, &credentials, AiProvider::Anthropic),
            Ok(None)
        );
        let _ = set_enabled(&shared, AiProvider::Anthropic, true);
        assert_eq!(
            active_key(&shared, &credentials, AiProvider::Anthropic)
                .unwrap()
                .map(|key| key.expose().to_owned())
                .as_deref(),
            Some("sk")
        );
        // 有効でもキーが無ければ使わない
        let _ = set_enabled(&shared, AiProvider::OpenAi, true);
        assert_eq!(
            active_key(&shared, &credentials, AiProvider::OpenAi),
            Ok(None)
        );
    }

    #[test]
    fn keys_stay_out_of_settings_json() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = MemoryStore::default();
        let shared = SharedSettings::new(Settings::default(), Some(SettingsStore::new(dir.path())));
        finish_verification(
            &credentials,
            AiProvider::Anthropic,
            &Secret::new("sk-ant-secret"),
            Ok(()),
        )
        .unwrap();
        set_enabled(&shared, AiProvider::Anthropic, true).unwrap();
        let json = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(!json.contains("sk-ant-secret"), "{json}");
    }

    #[test]
    fn view_reflects_the_form_and_settings() {
        let mut form = AiKeyForm::new(true);
        form.start_save("");
        let view = view_of(form, true);
        assert!(view.has_key);
        assert!(view.enabled);
        assert!(view.key_missing);
        assert!(!view.verifying);
        assert_eq!(view.saved_serial, 0);
    }
}

//! 資格情報（PAT・API キー）の保存。
//!
//! OS の資格情報の保存場所（macOS は Keychain、Windows は資格情報マネージャー）に、`service` と
//! `account` の組で置く。GitHub 専用にせず、`service` を引数で受け取る（#159 の AI の API キーにも
//! 使う）。GitHub の PAT は [`GITHUB_SERVICE`] に、アカウントの ID（UUID）を `account` にして置く。
//!
//! 値は [`Secret`] で受け渡し、`Debug` でログに出ても伏せるようにする。

use std::fmt;

use tell_core::ai::AiProvider;

/// GitHub の PAT を置く service。
pub const GITHUB_SERVICE: &str = "net.noncore.tell.github";

/// AI の API キー（#159）を置く account。service は提供元ごとに分ける（[`ai_service`]）。
pub const AI_ACCOUNT: &str = "api-key";

/// AI の API キーを置く service。
pub const fn ai_service(provider: AiProvider) -> &'static str {
    match provider {
        AiProvider::Anthropic => "net.noncore.tell.ai.anthropic",
        AiProvider::OpenAi => "net.noncore.tell.ai.openai",
    }
}

/// 伏せておく値（PAT・API キー）。`Debug` では中身を出さない。
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// 中身。通信のヘッダーに入れるときだけ使い、ログやファイルには出さない。
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// 資格情報の保存場所を使えなかった理由（値は含まない）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialError {
    pub service: String,
    pub account: String,
    pub detail: String,
}

impl fmt::Display for CredentialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "credential store error ({} / {}): {}",
            self.service, self.account, self.detail
        )
    }
}

impl std::error::Error for CredentialError {}

/// 資格情報の保存場所。
pub trait CredentialStore: Send + Sync {
    /// 値を読む。無ければ `None`。
    fn get(&self, service: &str, account: &str) -> Result<Option<Secret>, CredentialError>;
    /// 値を置く。あれば置き換える。
    fn set(&self, service: &str, account: &str, secret: &Secret) -> Result<(), CredentialError>;
    /// 値を消す。無くても成功にする。
    fn delete(&self, service: &str, account: &str) -> Result<(), CredentialError>;
}

/// OS の資格情報の保存場所（`keyring` クレート）。
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyringStore;

impl KeyringStore {
    fn entry(service: &str, account: &str) -> Result<keyring::Entry, CredentialError> {
        keyring::Entry::new(service, account).map_err(|error| error_of(service, account, &error))
    }
}

impl CredentialStore for KeyringStore {
    fn get(&self, service: &str, account: &str) -> Result<Option<Secret>, CredentialError> {
        match Self::entry(service, account)?.get_password() {
            Ok(value) => Ok(Some(Secret(value))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error_of(service, account, &error)),
        }
    }

    fn set(&self, service: &str, account: &str, secret: &Secret) -> Result<(), CredentialError> {
        Self::entry(service, account)?
            .set_password(secret.expose())
            .map_err(|error| error_of(service, account, &error))
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), CredentialError> {
        match Self::entry(service, account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error_of(service, account, &error)),
        }
    }
}

fn error_of(service: &str, account: &str, error: &keyring::Error) -> CredentialError {
    CredentialError {
        service: service.to_owned(),
        account: account.to_owned(),
        detail: error.to_string(),
    }
}

/// メモリに置く保存場所（テスト用）。`fail_on_set` で、置くときの失敗を再現できる。
#[cfg(test)]
#[derive(Debug, Default)]
pub struct MemoryStore {
    entries: std::sync::Mutex<std::collections::BTreeMap<(String, String), Secret>>,
    /// この account に置こうとすると失敗する
    pub fail_on_set: Option<String>,
}

#[cfg(test)]
impl MemoryStore {
    /// `account` に置こうとすると失敗する保存場所。
    pub fn failing_on(account: &str) -> Self {
        Self {
            fail_on_set: Some(account.to_owned()),
            ..Self::default()
        }
    }

    /// 置いてある (service, account) の一覧。
    pub fn keys(&self) -> Vec<(String, String)> {
        self.entries.lock().unwrap().keys().cloned().collect()
    }
}

#[cfg(test)]
impl CredentialStore for MemoryStore {
    fn get(&self, service: &str, account: &str) -> Result<Option<Secret>, CredentialError> {
        Ok(self
            .entries
            .lock()
            .unwrap()
            .get(&(service.to_owned(), account.to_owned()))
            .cloned())
    }

    fn set(&self, service: &str, account: &str, secret: &Secret) -> Result<(), CredentialError> {
        if self.fail_on_set.as_deref() == Some(account) {
            return Err(CredentialError {
                service: service.to_owned(),
                account: account.to_owned(),
                detail: "failed on purpose".to_owned(),
            });
        }
        self.entries
            .lock()
            .unwrap()
            .insert((service.to_owned(), account.to_owned()), secret.clone());
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), CredentialError> {
        self.entries
            .lock()
            .unwrap()
            .remove(&(service.to_owned(), account.to_owned()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 保存場所の振る舞い（KeyringStore と MemoryStore で同じであること）。
    fn behaves_as_a_store(store: &dyn CredentialStore, service: &str) {
        let account = "test-account";
        store.delete(service, account).unwrap();
        assert_eq!(store.get(service, account).unwrap(), None);

        store.set(service, account, &Secret::new("first")).unwrap();
        assert_eq!(
            store.get(service, account).unwrap(),
            Some(Secret::new("first"))
        );
        // 置き換える
        store.set(service, account, &Secret::new("second")).unwrap();
        assert_eq!(
            store.get(service, account).unwrap(),
            Some(Secret::new("second"))
        );
        // service が違えば別のもの
        let other_service = format!("{service}.other");
        assert_eq!(store.get(&other_service, account).unwrap(), None);

        store.delete(service, account).unwrap();
        assert_eq!(store.get(service, account).unwrap(), None);
        // 無いものを消しても成功
        store.delete(service, account).unwrap();
    }

    #[test]
    fn memory_store_behaves_as_a_store() {
        behaves_as_a_store(&MemoryStore::default(), GITHUB_SERVICE);
    }

    /// 実機の資格情報の保存場所に読み書きする。CI や手元で勝手に Keychain を触らないよう、
    /// `cargo test -p tell-app -- --ignored keyring` で明示して動かす。
    #[test]
    #[ignore = "OS の資格情報の保存場所を使う"]
    fn keyring_store_behaves_as_a_store() {
        behaves_as_a_store(&KeyringStore, "net.noncore.tell.test");
    }

    #[test]
    fn memory_store_can_fail_on_set() {
        let store = MemoryStore::failing_on("bad");
        assert!(store.set("s", "bad", &Secret::new("x")).is_err());
        assert!(store.set("s", "good", &Secret::new("x")).is_ok());
        assert_eq!(store.keys(), [("s".to_owned(), "good".to_owned())]);
    }

    #[test]
    fn ai_keys_have_their_own_services() {
        assert_eq!(
            ai_service(AiProvider::Anthropic),
            "net.noncore.tell.ai.anthropic"
        );
        assert_eq!(ai_service(AiProvider::OpenAi), "net.noncore.tell.ai.openai");
        assert_ne!(ai_service(AiProvider::Anthropic), GITHUB_SERVICE);
    }

    #[test]
    fn secrets_are_hidden_in_debug_output() {
        let secret = Secret::new("ghp_secret");
        assert_eq!(format!("{secret:?}"), "Secret(***)");
        assert_eq!(secret.expose(), "ghp_secret");
    }
}

//! テストでログを集める（テスト用）。
//!
//! `set_default` で範囲を決めた subscriber は、並行して動くほかのテストに callsite の可否の
//! キャッシュを書き換えられて、ログを取りこぼすことがある。そこで、すべてを出す subscriber を
//! テストの全体に 1 つ置き、書き込みはスレッドごとの入れ物に振り分ける（`#[test]` と
//! `#[tokio::test]` は 1 つのスレッドで動く）。

use std::cell::RefCell;
use std::io;
use std::sync::{Arc, Mutex, Once};

use tracing_subscriber::layer::SubscriberExt;

/// 集めたログ。
#[derive(Clone, Default)]
pub struct Logs(Arc<Mutex<Vec<u8>>>);

thread_local! {
    static CAPTURE: RefCell<Option<Logs>> = const { RefCell::new(None) };
}

struct ThreadWriter;

impl io::Write for ThreadWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        CAPTURE.with(|capture| {
            if let Some(logs) = capture.borrow().as_ref() {
                logs.0.lock().unwrap().extend_from_slice(buf);
            }
        });
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Logs {
    pub fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }

    /// このスレッドのログを集め始める。
    pub fn capture(&self) {
        static GLOBAL: Once = Once::new();
        GLOBAL.call_once(|| {
            let subscriber = tracing_subscriber::registry().with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(|| ThreadWriter),
            );
            let _ = tracing::subscriber::set_global_default(subscriber);
        });
        CAPTURE.with(|capture| *capture.borrow_mut() = Some(self.clone()));
    }
}

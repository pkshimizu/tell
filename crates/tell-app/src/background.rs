//! 時間のかかる処理（通信など）を、画面のスレッドとは別のスレッドの tokio で動かし、結果を画面の
//! スレッドに返す仕組み。
//!
//! 画面（Slint）の値は画面のスレッドでしか触れないため、結果を受け取る処理（`on_done`）は
//! [`UiDispatcher`] を通して画面のスレッドで動かす。本番では `slint::invoke_from_event_loop` を使う。

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

/// 画面のスレッドで処理を動かす。
pub trait UiDispatcher: Send + Sync + 'static {
    fn dispatch(&self, job: Box<dyn FnOnce() + Send>);
}

/// Slint のイベントループに処理を渡す。
pub struct SlintDispatcher;

impl UiDispatcher for SlintDispatcher {
    fn dispatch(&self, job: Box<dyn FnOnce() + Send>) {
        // イベントループが終わったあと（アプリの終了中）に届いた結果は捨てる
        if let Err(error) = slint::invoke_from_event_loop(job) {
            eprintln!("画面に結果を返せません（終了中）: {error}");
        }
    }
}

/// 別スレッドの tokio のランタイム。アプリの終了時に [`BackgroundRuntime::shutdown`] で止める。
pub struct BackgroundRuntime {
    runtime: tokio::runtime::Runtime,
    dispatcher: Arc<dyn UiDispatcher>,
}

impl BackgroundRuntime {
    pub fn new(dispatcher: Arc<dyn UiDispatcher>) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("tell-background")
            .enable_all()
            .build()?;
        Ok(Self {
            runtime,
            dispatcher,
        })
    }

    /// 処理を頼むための口。複製して、画面のコールバックなどに持たせる。
    pub fn handle(&self) -> Background {
        Background {
            handle: self.runtime.handle().clone(),
            dispatcher: Arc::clone(&self.dispatcher),
        }
    }

    /// 動いている処理を待たずに止める（通信が応答しなくても終了できるように、待つ時間に上限を設ける）。
    pub fn shutdown(self) {
        self.runtime.shutdown_timeout(Duration::from_secs(1));
    }
}

/// 別スレッドに処理を頼む口。
#[derive(Clone)]
pub struct Background {
    handle: tokio::runtime::Handle,
    dispatcher: Arc<dyn UiDispatcher>,
}

impl Background {
    /// `task` を別スレッドで動かし、終わったら `on_done` に結果を渡して画面のスレッドで動かす。
    ///
    /// `on_done` の中では、`slint::Weak::upgrade` で画面を取り出して値を入れる。
    pub fn run<T, F, D>(&self, task: F, on_done: D)
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
        D: FnOnce(T) + Send + 'static,
    {
        let dispatcher = Arc::clone(&self.dispatcher);
        self.handle.spawn(async move {
            let result = task.await;
            dispatcher.dispatch(Box::new(move || on_done(result)));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::mpsc;

    /// 画面のスレッドの代わり。届いた処理をチャンネルにためる。
    struct ChannelDispatcher(Mutex<mpsc::Sender<Box<dyn FnOnce() + Send>>>);

    impl UiDispatcher for ChannelDispatcher {
        fn dispatch(&self, job: Box<dyn FnOnce() + Send>) {
            self.0.lock().unwrap().send(job).unwrap();
        }
    }

    fn runtime() -> (BackgroundRuntime, mpsc::Receiver<Box<dyn FnOnce() + Send>>) {
        let (sender, receiver) = mpsc::channel();
        let runtime =
            BackgroundRuntime::new(Arc::new(ChannelDispatcher(Mutex::new(sender)))).unwrap();
        (runtime, receiver)
    }

    #[test]
    fn returns_the_result_through_the_dispatcher() {
        let (runtime, jobs) = runtime();
        let (results, received) = mpsc::channel();
        let task_thread = Arc::new(Mutex::new(None));
        let recorded = Arc::clone(&task_thread);
        runtime.handle().run(
            async move {
                *recorded.lock().unwrap() = Some(std::thread::current().id());
                21 * 2
            },
            move |value| results.send((value, std::thread::current().id())).unwrap(),
        );

        // 結果は、画面のスレッドに渡されるまで on_done に届かない
        let job = jobs.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(received.try_recv().is_err());

        // 渡された処理を「画面のスレッド」（ここではテストのスレッド）で動かす
        job();
        let (value, done_thread) = received.try_recv().unwrap();
        assert_eq!(value, 42);
        assert_eq!(done_thread, std::thread::current().id());
        assert_ne!(task_thread.lock().unwrap().unwrap(), done_thread);
        runtime.shutdown();
    }

    #[test]
    fn runs_tasks_concurrently() {
        let (runtime, jobs) = runtime();
        let background = runtime.handle();
        let (results, received) = mpsc::channel();
        // 遅い処理が先にあっても、速い処理の結果が先に届く
        for (label, delay) in [("slow", 300), ("fast", 10)] {
            let results = results.clone();
            background.run(
                async move {
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    label
                },
                move |label| results.send(label).unwrap(),
            );
        }
        for _ in 0..2 {
            jobs.recv_timeout(Duration::from_secs(5)).unwrap()();
        }
        assert_eq!(
            received.try_iter().collect::<Vec<_>>(),
            vec!["fast", "slow"]
        );
        runtime.shutdown();
    }

    #[test]
    fn shutdown_does_not_wait_for_hanging_tasks() {
        let (runtime, _jobs) = runtime();
        runtime.handle().run(
            async {
                tokio::time::sleep(Duration::from_secs(60)).await;
            },
            |()| {},
        );
        let started = std::time::Instant::now();
        runtime.shutdown();
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}

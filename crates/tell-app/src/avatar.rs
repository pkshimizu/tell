//! アバターの取得と、URL ごとのメモリの保存。
//!
//! 画面の `TAvatar`（ui/components/avatar.slint）が `AvatarImages.image(url)` を呼ぶと、保存して
//! あればその画像を返し、無ければ別スレッドで取得を始めて空の画像を返す。届いたら保存して
//! `AvatarImages.revision` を上げ、画面に引き直させる。丸く切り抜くのは画面の側で行う。
//!
//! `slint::Image` はスレッドをまたげないため、別スレッドでは `SharedPixelBuffer` まで作り、画面の
//! スレッドで `Image` にして保存する。

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

use crate::background::Background;
use crate::{AppWindow, AvatarImages};

/// 保存する画像の一辺の上限（px）。GitHub のアバターは 460px あり、そのままでは数が増えるとメモリを
/// 使いすぎるため縮める（40px の表示の 2 倍の密度でも足りる大きさ）。
pub const MAX_AVATAR_SIZE: u32 = 128;
/// 受け取るアバターの大きさの上限（バイト）。
const MAX_RESPONSE_BYTES: usize = 5 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// URL を引いた結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup<T> {
    /// 保存してある
    Ready(T),
    /// まだ取得していない。呼び出し側が取得を始める（以後は取得中として扱う）
    Fetch,
    /// 取得中か、取得に失敗した（失敗したものは [`UrlCache::forget_failures`] まで取り直さない）
    Unavailable,
}

#[derive(Debug, Clone)]
enum Entry<T> {
    Loading,
    Loaded(T),
    Failed,
}

/// URL ごとに、取得した値を保存する。同じ URL を同時に何度も取りにいかないようにする。
#[derive(Debug)]
pub struct UrlCache<T> {
    entries: HashMap<String, Entry<T>>,
}

impl<T> Default for UrlCache<T> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }
}

impl<T: Clone> UrlCache<T> {
    pub fn lookup(&mut self, url: &str) -> Lookup<T> {
        match self.entries.get(url) {
            Some(Entry::Loaded(value)) => Lookup::Ready(value.clone()),
            Some(Entry::Loading | Entry::Failed) => Lookup::Unavailable,
            None => {
                self.entries.insert(url.to_owned(), Entry::Loading);
                Lookup::Fetch
            }
        }
    }

    /// 取得が終わった。`None` は失敗。
    pub fn finish(&mut self, url: &str, value: Option<T>) {
        let entry = match value {
            Some(value) => Entry::Loaded(value),
            None => Entry::Failed,
        };
        self.entries.insert(url.to_owned(), entry);
    }

    /// 失敗した URL を忘れ、次に引いたときに取り直す（一覧を更新したときなどに呼ぶ）。
    pub fn forget_failures(&mut self) {
        self.entries
            .retain(|_, entry| !matches!(entry, Entry::Failed));
    }
}

/// 取りにいってよい URL か（http / https だけ）。
pub fn is_fetchable(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// 画像のバイト列を読み込み、大きければ縮めて RGBA にする。
pub fn decode(bytes: &[u8]) -> Result<Pixels, String> {
    let mut image = image::load_from_memory(bytes).map_err(|error| error.to_string())?;
    if image.width() > MAX_AVATAR_SIZE || image.height() > MAX_AVATAR_SIZE {
        image = image.thumbnail(MAX_AVATAR_SIZE, MAX_AVATAR_SIZE);
    }
    let rgba = image.to_rgba8();
    Ok(SharedPixelBuffer::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
}

async fn fetch(client: reqwest::Client, url: String) -> Result<Pixels, String> {
    let mut response = client
        .get(&url)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    // 上限を超える本文は読まない。Content-Length が無い・偽りのときに備え、読みながらも数える
    if let Some(length) = response.content_length()
        && length > MAX_RESPONSE_BYTES as u64
    {
        return Err(too_large(length));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        append_limited(&mut bytes, &chunk, MAX_RESPONSE_BYTES)?;
    }
    decode(&bytes)
}

fn too_large(length: u64) -> String {
    format!("{length} バイト以上あり、大きすぎます")
}

/// 受け取った本文に `chunk` を足す。合計が `limit` を超えたら失敗にする（そこで読むのをやめる）。
fn append_limited(bytes: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<(), String> {
    let total = bytes.len().saturating_add(chunk.len());
    if total > limit {
        return Err(too_large(total as u64));
    }
    bytes.extend_from_slice(chunk);
    Ok(())
}

thread_local! {
    // 画面のスレッドだけで使う
    static CACHE: RefCell<UrlCache<Image>> = RefCell::new(UrlCache::default());
}

/// 取得に失敗したアバターを忘れ、次に出すときに取り直す（PR の一覧を手動で更新したときに呼ぶ）。
pub fn forget_failures() {
    CACHE.with(|cache| cache.borrow_mut().forget_failures());
}

/// `AvatarImages.image` を Rust につなぐ。
pub fn install(ui: &AppWindow, background: Background) {
    let client = match reqwest::Client::builder()
        .user_agent(concat!("tell/", env!("CARGO_PKG_VERSION")))
        .timeout(REQUEST_TIMEOUT)
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            eprintln!("アバターを取得する HTTP クライアントを作れません: {error}");
            return;
        }
    };
    let weak = ui.as_weak();
    ui.global::<AvatarImages>().on_image(move |url, _revision| {
        let url = url.to_string();
        if !is_fetchable(&url) {
            return Image::default();
        }
        match CACHE.with(|cache| cache.borrow_mut().lookup(&url)) {
            Lookup::Ready(image) => image,
            Lookup::Unavailable => Image::default(),
            Lookup::Fetch => {
                let weak = weak.clone();
                background.run(fetch(client.clone(), url.clone()), move |result| {
                    let image = match result {
                        Ok(pixels) => Some(Image::from_rgba8(pixels)),
                        Err(error) => {
                            eprintln!("アバターを取得できません: {url}: {error}");
                            None
                        }
                    };
                    let loaded = image.is_some();
                    CACHE.with(|cache| cache.borrow_mut().finish(&url, image));
                    // 届いたら画面に引き直させる（失敗したときは人のアイコンのままなので何もしない）
                    if loaded && let Some(ui) = weak.upgrade() {
                        let avatars = ui.global::<AvatarImages>();
                        avatars.set_revision(avatars.get_revision().wrapping_add(1));
                    }
                });
                Image::default()
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, ImageFormat, Rgba};
    use std::io::Cursor;

    #[test]
    fn fetches_each_url_only_once() {
        let mut cache = UrlCache::<i32>::default();
        assert_eq!(cache.lookup("a"), Lookup::Fetch);
        // 取得中にもう一度引いても、取りにいかない
        assert_eq!(cache.lookup("a"), Lookup::Unavailable);
        assert_eq!(cache.lookup("b"), Lookup::Fetch);
        cache.finish("a", Some(1));
        assert_eq!(cache.lookup("a"), Lookup::Ready(1));
        assert_eq!(cache.lookup("a"), Lookup::Ready(1));
    }

    #[test]
    fn does_not_retry_failures_until_forgotten() {
        let mut cache = UrlCache::<i32>::default();
        assert_eq!(cache.lookup("a"), Lookup::Fetch);
        cache.finish("a", None);
        assert_eq!(cache.lookup("a"), Lookup::Unavailable);
        assert_eq!(cache.lookup("b"), Lookup::Fetch);
        cache.finish("b", Some(2));

        cache.forget_failures();
        assert_eq!(cache.lookup("a"), Lookup::Fetch);
        // 取得できたものは残る
        assert_eq!(cache.lookup("b"), Lookup::Ready(2));
    }

    #[test]
    fn fetches_only_http_urls() {
        assert!(is_fetchable(
            "https://avatars.githubusercontent.com/u/1?v=4"
        ));
        assert!(is_fetchable("http://localhost:8080/a.png"));
        assert!(!is_fetchable(""));
        assert!(!is_fetchable("file:///etc/passwd"));
        assert!(!is_fetchable("avatars.githubusercontent.com/u/1"));
    }

    #[test]
    fn stops_reading_when_the_body_exceeds_the_limit() {
        let mut bytes = Vec::new();
        append_limited(&mut bytes, b"abc", 5).unwrap();
        // ちょうど上限までは受け取る
        append_limited(&mut bytes, b"de", 5).unwrap();
        assert_eq!(bytes, b"abcde");
        // 超えたら失敗にし、足さない
        assert!(append_limited(&mut bytes, b"f", 5).is_err());
        assert_eq!(bytes, b"abcde");
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let source: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(width, height, Rgba([10, 20, 30, 255]));
        let mut bytes = Vec::new();
        source
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn decodes_small_images_as_they_are() {
        let pixels = decode(&png(3, 2)).unwrap();
        assert_eq!((pixels.width(), pixels.height()), (3, 2));
        assert_eq!(pixels.as_slice()[0], Rgba8Pixel::new(10, 20, 30, 255));
    }

    #[test]
    fn shrinks_large_images_keeping_the_aspect_ratio() {
        let pixels = decode(&png(460, 460)).unwrap();
        assert_eq!((pixels.width(), pixels.height()), (128, 128));
        let pixels = decode(&png(400, 200)).unwrap();
        assert_eq!((pixels.width(), pixels.height()), (128, 64));
    }

    #[test]
    fn rejects_data_that_is_not_an_image() {
        assert!(decode(b"<html>not an image</html>").is_err());
    }
}

//! アバターの取得と読み込み。
//!
//! reqwest（blocking）で別のスレッドから取り、`image` クレートで RGBA に読み込んで、
//! `SharedPixelBuffer`（スレッドをまたいで渡せる）にする。`slint::Image` はスレッドをまたげないため、
//! 画面のスレッドで `Image` にしてから URL ごとのキャッシュに入れる（キャッシュは main.rs の Store）。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use slint::{Rgba8Pixel, SharedPixelBuffer};

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// 同時に取得するスレッドの数。
const WORKERS: usize = 4;

pub fn decode(bytes: &[u8]) -> Result<Pixels, String> {
    let image = image::load_from_memory(bytes).map_err(|error| error.to_string())?;
    let rgba = image.to_rgba8();
    Ok(SharedPixelBuffer::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
}

fn fetch(client: &reqwest::blocking::Client, url: &str) -> Result<Pixels, String> {
    let response = client.get(url).send().map_err(|error| error.to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    let bytes = response.bytes().map_err(|error| error.to_string())?;
    decode(&bytes)
}

/// `urls` を別のスレッドで取得し、1 件ごとに `on_done` を呼ぶ（呼ぶのは取得したスレッド）。
pub fn load_all<F>(urls: Vec<String>, on_done: F)
where
    F: Fn(String, Result<Pixels, String>) + Send + Sync + 'static,
{
    if urls.is_empty() {
        return;
    }
    let queue = Arc::new(Mutex::new(VecDeque::from(urls)));
    let on_done = Arc::new(on_done);
    for _ in 0..WORKERS {
        let queue = Arc::clone(&queue);
        let on_done = Arc::clone(&on_done);
        std::thread::spawn(move || {
            let client = match reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(15))
                .user_agent("tell-slint-spike")
                .build()
            {
                Ok(client) => client,
                Err(error) => {
                    eprintln!("[avatar] HTTP クライアントを作れません: {error}");
                    return;
                }
            };
            loop {
                let next = queue.lock().ok().and_then(|mut queue| queue.pop_front());
                let Some(url) = next else {
                    break;
                };
                let result = fetch(&client, &url);
                on_done(url, result);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, ImageFormat, Rgba};
    use std::io::Cursor;

    #[test]
    fn pngを読み込んでrgbaにする() {
        let source: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(3, 2, Rgba([10, 20, 30, 255]));
        let mut bytes = Vec::new();
        source
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();

        let pixels = decode(&bytes).unwrap();
        assert_eq!((pixels.width(), pixels.height()), (3, 2));
        assert_eq!(pixels.as_slice()[0], Rgba8Pixel::new(10, 20, 30, 255));
    }

    #[test]
    fn 画像でなければエラーを返す() {
        assert!(decode(b"<html>not an image</html>").is_err());
    }
}

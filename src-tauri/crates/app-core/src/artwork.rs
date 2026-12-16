//! Public provider thumbnails, fetched without account cookies or redirects.
use sha1::{Digest, Sha1};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use tokio::sync::Semaphore;

const CACHE_ENTRIES: usize = 256;
const PRUNE_EVERY: usize = 32;
const JPEG_QUALITY: u8 = 85;

pub struct Artwork {
    directory: PathBuf,
    client: reqwest::Client,
    gate: Semaphore,
    writes: AtomicUsize,
}

fn artwork_url(raw: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(raw).map_err(|_| "Некорректная обложка")?;
    let host = url.host_str().unwrap_or_default();
    let trusted = host == "ytimg.com"
        || host.ends_with(".ytimg.com")
        || host == "googleusercontent.com"
        || host.ends_with(".googleusercontent.com")
        || host == "ggpht.com"
        || host.ends_with(".ggpht.com")
        || host == "cdn-images.dzcdn.net"
        || host == "www.gstatic.com"
        // Generated playlist artwork, including personalised mix collages.
        // No account cookies are sent, and redirects remain disabled.
        || host == "music.youtube.com" && url.path().starts_with("/image/");
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || !trusted
    {
        return Err("Недопустимый адрес обложки".into());
    }
    Ok(url)
}

impl Artwork {
    pub fn new(directory: PathBuf) -> Result<Self, String> {
        Ok(Self {
            directory: directory.join("remote-artwork"),
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(12))
                .build()
                .map_err(|_| "Не удалось создать клиент обложек")?,
            gate: Semaphore::new(2),
            writes: AtomicUsize::new(0),
        })
    }

    pub async fn load(&self, raw: &str) -> Result<PathBuf, String> {
        self.load_at(raw, 256).await
    }
    /// Expanded-player artwork has its own bounded cache entry. Small shelves
    /// retain 256px decoding and never need to hold a full cover in memory.
    pub async fn load_large(&self, raw: &str) -> Result<PathBuf, String> {
        self.load_at(raw, 1024).await
    }
    async fn load_at(&self, raw: &str, size: u32) -> Result<PathBuf, String> {
        let url = artwork_url(raw)?;
        let _permit = self
            .gate
            .acquire()
            .await
            .map_err(|_| "Загрузка обложек остановлена")?;
        let stem = if size == 256 {
            format!("{:x}", Sha1::digest(raw.as_bytes()))
        } else {
            format!("{:x}-{size}", Sha1::digest(raw.as_bytes()))
        };
        // Older builds stored every cover as PNG. Keep serving those until the
        // regular pruning removes them.
        for extension in ["jpg", "png"] {
            let path = self.directory.join(format!("{stem}.{extension}"));
            if path.is_file() {
                return Ok(path);
            }
        }
        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|_| "Обложка недоступна")?;
        let bytes = crate::network::bytes(response, 2 * 1024 * 1024).await?;
        let directory = self.directory.clone();
        let prune = self
            .writes
            .fetch_add(1, Ordering::Relaxed)
            .is_multiple_of(PRUNE_EVERY);
        tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
            let (encoded, extension) = encode(&bytes, size)?;
            std::fs::create_dir_all(&directory).map_err(|_| "Не удалось создать кэш обложек")?;
            let saved = directory.join(format!("{stem}.{extension}"));
            crate::api::private_cache_write(&saved, &encoded)?;
            if prune {
                prune_directory(&directory, &saved, CACHE_ENTRIES);
            }
            Ok(saved)
        })
        .await
        .map_err(|_| "Не удалось обработать обложку")?
    }
}

/// Covers are photographs, so JPEG is several times smaller than PNG at the
/// same size. PNG remains for the rare cover with transparency.
fn encode(bytes: &[u8], size: u32) -> Result<(Vec<u8>, &'static str), String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "Неизвестный формат обложки")?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let thumbnail = reader
        .decode()
        .map_err(|_| "Некорректное изображение")?
        .thumbnail(size, size);
    let mut output = Vec::new();
    if has_transparency(&thumbnail) {
        thumbnail
            .write_to(
                &mut std::io::Cursor::new(&mut output),
                image::ImageFormat::Png,
            )
            .map_err(|_| "Не удалось подготовить обложку")?;
        return Ok((output, "png"));
    }
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, JPEG_QUALITY)
        .encode_image(&thumbnail.to_rgb8())
        .map_err(|_| "Не удалось подготовить обложку")?;
    Ok((output, "jpg"))
}

fn has_transparency(image: &image::DynamicImage) -> bool {
    image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel[3] < 255)
}

/// Keep the newest `limit` covers. Runs after the first write and then every
/// `PRUNE_EVERY` writes, so the directory can briefly exceed the limit.
fn prune_directory(directory: &Path, keep: &Path, limit: usize) {
    let mut files = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|ext| ext == "jpg" || ext == "png")
        })
        .map(|entry| {
            (
                entry.metadata().and_then(|m| m.modified()).ok(),
                entry.path(),
            )
        })
        .collect::<Vec<_>>();
    files.sort_by_key(|(modified, _)| *modified);
    let excess = files.len().saturating_sub(limit);
    for (_, path) in files
        .into_iter()
        .filter(|(_, path)| path != keep)
        .take(excess)
    {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::{artwork_url, encode, prune_directory};

    #[test]
    fn generated_youtube_and_static_covers_keep_the_network_boundary() {
        for raw in [
            "https://music.youtube.com/image/synthetic-cover",
            "https://www.gstatic.com/youtube/media/ytm/images/synthetic.png",
            "https://lh3.googleusercontent.com/synthetic-cover",
        ] {
            assert!(artwork_url(raw).is_ok(), "{raw}");
        }
        for raw in [
            "http://music.youtube.com/image/synthetic",
            "https://music.youtube.com.evil.org/image/synthetic",
            "https://evil.gstatic.com/synthetic.png",
            "https://www.gstatic.com.evil.org/synthetic.png",
            "https://user@www.gstatic.com/synthetic.png",
            "https://music.youtube.com/youtubei/v1/browse",
            "https://www.gstatic.com:8443/synthetic.png",
            "file:///tmp/synthetic.png",
        ] {
            assert!(artwork_url(raw).is_err(), "{raw}");
        }
    }
    #[test]
    fn opaque_covers_are_jpeg_and_transparent_covers_stay_png() {
        let mut source = Vec::new();
        image::RgbImage::from_fn(600, 600, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 90])
        })
        .write_to(
            &mut std::io::Cursor::new(&mut source),
            image::ImageFormat::Png,
        )
        .unwrap();
        let (bytes, extension) = encode(&source, 256).unwrap();
        assert_eq!(extension, "jpg");
        assert_eq!(
            image::guess_format(&bytes).unwrap(),
            image::ImageFormat::Jpeg
        );
        let decoded = image::load_from_memory(&bytes).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (256, 256));

        let mut source = Vec::new();
        image::RgbaImage::from_pixel(300, 300, image::Rgba([10, 20, 30, 128]))
            .write_to(
                &mut std::io::Cursor::new(&mut source),
                image::ImageFormat::Png,
            )
            .unwrap();
        let (bytes, extension) = encode(&source, 256).unwrap();
        assert_eq!(extension, "png");
        assert_eq!(
            image::guess_format(&bytes).unwrap(),
            image::ImageFormat::Png
        );

        // An alpha channel that is fully opaque is still a photograph.
        let mut source = Vec::new();
        image::RgbaImage::from_pixel(300, 300, image::Rgba([10, 20, 30, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut source),
                image::ImageFormat::Png,
            )
            .unwrap();
        assert_eq!(encode(&source, 256).unwrap().1, "jpg");
    }

    #[test]
    fn pruning_keeps_the_newest_covers_of_both_formats() {
        let dir = std::env::temp_dir().join(format!("neisora-artwork-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let now = std::time::SystemTime::now();
        let mut paths = Vec::new();
        for i in 0..6 {
            let path = dir.join(format!("{i}.{}", if i % 2 == 0 { "png" } else { "jpg" }));
            std::fs::write(&path, b"x").unwrap();
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(now - std::time::Duration::from_secs(100 - i as u64))
                .unwrap();
            paths.push(path);
        }
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        // The oldest file was just written by this call and must survive.
        prune_directory(&dir, &paths[0], 3);
        let left = |i: usize| paths[i].exists();
        assert!(left(0));
        assert!(!left(1) && !left(2));
        assert!(!left(3) && left(4) && left(5));
        assert!(dir.join("notes.txt").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

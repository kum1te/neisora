//! Public provider thumbnails, fetched without account cookies or redirects.
use sha1::{Digest, Sha1};
use std::{path::PathBuf, time::Duration};
use tokio::sync::Semaphore;

pub struct Artwork {
    directory: PathBuf,
    client: reqwest::Client,
    gate: Semaphore,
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
        let path = self.directory.join(if size == 256 {
            format!("{:x}.png", Sha1::digest(raw.as_bytes()))
        } else {
            format!("{:x}-{size}.png", Sha1::digest(raw.as_bytes()))
        });
        if path.is_file() {
            return Ok(path);
        }
        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|_| "Обложка недоступна")?;
        let bytes = crate::network::bytes(response, 2 * 1024 * 1024).await?;
        let directory = self.directory.clone();
        let saved = path.clone();
        tokio::task::spawn_blocking(move || -> Result<(), String> {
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
            let mut output = std::io::Cursor::new(Vec::new());
            thumbnail
                .write_to(&mut output, image::ImageFormat::Png)
                .map_err(|_| "Не удалось подготовить обложку")?;
            std::fs::create_dir_all(&directory).map_err(|_| "Не удалось создать кэш обложек")?;
            crate::api::private_write(&saved, output.get_ref())?;
            let mut files = std::fs::read_dir(&directory)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "png"))
                .collect::<Vec<_>>();
            files.sort_by_key(|entry| entry.metadata().and_then(|m| m.modified()).ok());
            let excess = files.len().saturating_sub(256);
            for entry in files.into_iter().take(excess) {
                let _ = std::fs::remove_file(entry.path());
            }
            Ok(())
        })
        .await
        .map_err(|_| "Не удалось обработать обложку")??;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::artwork_url;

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
}

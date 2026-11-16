//! Public provider thumbnails, fetched without account cookies or redirects.
use sha1::{Digest, Sha1};
use std::{path::PathBuf, time::Duration};
use tokio::sync::Semaphore;

pub struct Artwork {
    directory: PathBuf,
    client: reqwest::Client,
    gate: Semaphore,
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
        let url = reqwest::Url::parse(raw).map_err(|_| "Некорректная обложка")?;
        let host = url.host_str().unwrap_or_default();
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || !(host == "ytimg.com"
                || host.ends_with(".ytimg.com")
                || host == "googleusercontent.com"
                || host.ends_with(".googleusercontent.com"))
        {
            return Err("Недопустимый адрес обложки".into());
        }
        let _permit = self
            .gate
            .acquire()
            .await
            .map_err(|_| "Загрузка обложек остановлена")?;
        let path = self
            .directory
            .join(format!("{:x}.png", Sha1::digest(raw.as_bytes())));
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
                .thumbnail(256, 256);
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

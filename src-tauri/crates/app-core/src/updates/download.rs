use super::{signed, Available};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use tokio::io::AsyncWriteExt;

fn allowed(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && url.fragment().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}
fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(600))
        .user_agent("neisora-updater")
        .build()
        .map_err(|_| "Не удалось начать загрузку обновления".into())
}
async fn response(client: &reqwest::Client, raw: &str) -> Result<reqwest::Response, String> {
    let mut url = reqwest::Url::parse(raw).map_err(|_| "Некорректный адрес обновления")?;
    for _ in 0..4 {
        if !allowed(&url) {
            return Err("Недопустимый адрес обновления".into());
        }
        let response = client
            .get(url.clone())
            .send()
            .await
            .map_err(|_| "Не удалось загрузить обновление")?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|h| h.to_str().ok())
                .filter(|s| s.len() <= 16384)
                .ok_or("Некорректное перенаправление обновления")?;
            url = url
                .join(location)
                .map_err(|_| "Некорректное перенаправление обновления")?;
            continue;
        }
        if !response.status().is_success() {
            return Err("Сервис обновлений временно недоступен".into());
        }
        return Ok(response);
    }
    Err("Слишком много перенаправлений обновления".into())
}
pub async fn fetch(
    available: &Available,
    directory: &Path,
    progress: impl Fn(u64, u64),
) -> Result<(), String> {
    fetch_with_client(available, directory, progress, &client()?, signed::verify).await
}
async fn fetch_with_client(
    available: &Available,
    directory: &Path,
    progress: impl Fn(u64, u64),
    client: &reqwest::Client,
    verify: impl Fn(&[u8], &str, &str) -> Result<signed::File, String>,
) -> Result<(), String> {
    let version =
        semver::Version::parse(&available.version).map_err(|_| "Некорректная версия обновления")?;
    let prefix = format!("https://github.com/kum1te/neisora/releases/download/v{version}/");
    if available.url != format!("{prefix}{}", available.filename)
        || available.filename.contains(['/', '\\'])
        || available.filename.len() > 160
    {
        return Err("Некорректный пакет обновления".into());
    }
    let metadata = response(client, &format!("{prefix}update-manifest.json")).await?;
    let bytes = crate::network::bytes(metadata, 128 * 1024).await?;
    let expected = verify(&bytes, &available.version, &available.filename)?;
    if expected.size != available.size || !expected.sha256.eq_ignore_ascii_case(&available.sha256) {
        return Err("Пакет обновления не соответствует подписи".into());
    }
    let response = response(client, &available.url).await?;
    if response
        .content_length()
        .is_some_and(|s| s != expected.size)
    {
        return Err("Некорректный размер обновления".into());
    }
    tokio::fs::write(directory.join("manifest.json"), &bytes)
        .await
        .map_err(|_| "Не удалось сохранить подпись обновления")?;
    let path = directory.join(&available.filename);
    let mut output = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .await
        .map_err(|_| "Не удалось сохранить обновление")?;
    let mut response = response;
    let mut hash = Sha256::new();
    let mut count = 0u64;
    let mut notified = std::time::Instant::now();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Загрузка обновления прервалась")?
    {
        count = count
            .checked_add(chunk.len() as u64)
            .filter(|n| *n <= expected.size)
            .ok_or("Некорректный размер обновления")?;
        hash.update(&chunk);
        output
            .write_all(&chunk)
            .await
            .map_err(|_| "Не удалось сохранить обновление. Проверь свободное место.")?;
        if notified.elapsed() >= Duration::from_millis(150) {
            progress(count, expected.size);
            notified = std::time::Instant::now();
        }
    }
    if count != expected.size || format!("{:x}", hash.finalize()) != expected.sha256.to_lowercase()
    {
        return Err("Проверка целостности обновления не пройдена".into());
    }
    output
        .sync_all()
        .await
        .map_err(|_| "Не удалось сохранить обновление")?;
    progress(count, expected.size);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redirects_never_carry_downloads_to_other_services() {
        for raw in [
            "http://github.com/x",
            "https://example.com/a",
            "https://github.com.evil/a",
            "https://user@github.com/a",
            "https://github.com:444/a",
            "https://github.com/a#b",
        ] {
            assert!(!allowed(&reqwest::Url::parse(raw).unwrap()));
        }
        assert!(allowed(
            &reqwest::Url::parse(
                "https://release-assets.githubusercontent.com/asset?token=synthetic"
            )
            .unwrap()
        ));
    }
    #[tokio::test]
    #[ignore = "requires tools/update-https-check.py"]
    async fn https_contract_checks_signatures_integrity_and_cancelled_downloads() {
        use std::{net::SocketAddr, path::PathBuf};
        let root = PathBuf::from(std::env::var("NEISORA_UPDATE_HTTPS_DIR").unwrap());
        let port = std::env::var("NEISORA_UPDATE_HTTPS_PORT")
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let data = std::fs::read(root.join("package.bin")).unwrap();
        let candidate=Available{version:"2.1.0".into(),page:String::new(),notes:String::new(),
            filename:"neisora-2.1.0-linux-x64-portable.tar.gz".into(),
            url:"https://github.com/kum1te/neisora/releases/download/v2.1.0/neisora-2.1.0-linux-x64-portable.tar.gz".into(),
            size:data.len() as u64,sha256:format!("{:x}",Sha256::digest(&data))};
        let public: [u8; 32] = std::fs::read(root.join("public.bin"))
            .unwrap()
            .try_into()
            .unwrap();
        for scenario in [
            "normal",
            "signature",
            "tamper",
            "oversize",
            "redirect",
            "slow",
        ] {
            let mut headers = reqwest::header::HeaderMap::new();
            headers.insert("X-Fixture", scenario.parse().unwrap());
            let client = reqwest::Client::builder()
                .no_proxy()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .default_headers(headers)
                .timeout(Duration::from_secs(3))
                .resolve("github.com", SocketAddr::from(([127, 0, 0, 1], port)))
                .add_root_certificate(
                    reqwest::Certificate::from_pem(&std::fs::read(root.join("cert.pem")).unwrap())
                        .unwrap(),
                )
                .build()
                .unwrap();
            let temp = tempfile::tempdir().unwrap();
            let verifier = |bytes: &[u8], version: &str, file: &str| {
                signed::verify_with_key(bytes, version, file, &public)
            };
            let request = fetch_with_client(&candidate, temp.path(), |_, _| {}, &client, verifier);
            if scenario == "slow" {
                assert!(tokio::time::timeout(Duration::from_millis(150), request)
                    .await
                    .is_err());
            } else {
                let result = request.await;
                if scenario == "normal" {
                    result.unwrap();
                    assert_eq!(
                        std::fs::read(temp.path().join(&candidate.filename)).unwrap(),
                        data
                    );
                } else {
                    assert!(result.is_err(), "{scenario}");
                }
            }
        }
        println!("Update HTTPS contract PASS");
    }
}

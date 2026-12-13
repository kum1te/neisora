//! Rust-side selection of direct YouTube audio formats.
//!
//! Signature and `n` challenge transforms are intentionally represented as explicit
//! unresolved states. Never pass a partially deciphered URL to the player.

use reqwest::Url;
use serde_json::Value;

const MAX_URL_BYTES: usize = 16 * 1024;

#[cfg(feature = "native-extractor")]
pub fn player_script_url(raw: &str) -> Result<Url, &'static str> {
    let url = Url::parse(raw)
        .or_else(|_| {
            raw.strip_prefix("/s/player/")
                .and_then(|_| Url::parse("https://www.youtube.com").ok()?.join(raw).ok())
                .ok_or(url::ParseError::RelativeUrlWithoutBase)
        })
        .map_err(|_| "YouTube не вернул адрес JS-плеера")?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https"
        || url.username() != ""
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
        || !(host == "youtube.com" || host.ends_with(".youtube.com"))
        || !url.path().starts_with("/s/player/")
        || !url.path().ends_with(".js")
    {
        return Err("Неожиданный адрес JS-плеера YouTube");
    }
    Ok(url)
}

#[cfg(feature = "native-extractor")]
pub fn player_signature_timestamp(source: &str) -> Option<u64> {
    ["signatureTimestamp", "sts"]
        .into_iter()
        .find_map(|marker| {
            source.match_indices(marker).find_map(|(index, _)| {
                let tail = source[index + marker.len()..]
                    .trim_start_matches(char::is_whitespace)
                    .strip_prefix(':')?
                    .trim_start_matches(char::is_whitespace);
                let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
                if digits != 5 || tail.as_bytes().get(digits).is_some_and(u8::is_ascii_digit) {
                    return None;
                }
                tail[..digits].parse().ok()
            })
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Challenge {
    None,
    Signature {
        encrypted: String,
        parameter: String,
    },
    Throttling,
    SignatureAndThrottling {
        encrypted: String,
        parameter: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioFormat {
    pub itag: u32,
    pub mime_type: String,
    pub bitrate: u64,
    pub content_length: Option<u64>,
    pub url: Url,
    pub challenge: Challenge,
}

impl AudioFormat {
    pub fn ready_url(&self) -> Option<&Url> {
        matches!(self.challenge, Challenge::None).then_some(&self.url)
    }

    #[cfg(feature = "native-extractor")]
    pub fn resolved_url(
        &self,
        results: &neisora_youtube_challenge::ChallengeResults,
    ) -> Option<Url> {
        let mut url = self.url.clone();
        match &self.challenge {
            Challenge::None => return Some(url),
            Challenge::Signature {
                encrypted,
                parameter,
            } => {
                let signature = results.signatures.get(encrypted)?;
                replace_query_pair(&mut url, parameter, signature);
            }
            Challenge::Throttling => {
                let throttled = single_query_value(&url, "n")?;
                let resolved = results.throttles.get(&throttled)?;
                replace_query_pair(&mut url, "n", resolved);
            }
            Challenge::SignatureAndThrottling {
                encrypted,
                parameter,
            } => {
                let signature = results.signatures.get(encrypted)?;
                replace_query_pair(&mut url, parameter, signature);
                let throttled = single_query_value(&url, "n")?;
                let resolved = results.throttles.get(&throttled)?;
                replace_query_pair(&mut url, "n", resolved);
            }
        }
        valid_media_url(&url).then_some(url)
    }
}

#[cfg(feature = "native-extractor")]
fn single_query_value(url: &Url, name: &str) -> Option<String> {
    let mut values = url
        .query_pairs()
        .filter(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned());
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

#[cfg(feature = "native-extractor")]
fn replace_query_pair(url: &mut Url, name: &str, value: &str) {
    let preserved: Vec<_> = url
        .query_pairs()
        .filter(|(key, _)| key != name)
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    url.query_pairs_mut()
        .clear()
        .extend_pairs(preserved)
        .append_pair(name, value);
}

fn valid_media_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && url
            .host_str()
            .is_some_and(|host| host.ends_with(".googlevideo.com"))
}

fn cipher_parts(value: &str) -> Option<(Url, Option<String>, Option<String>, String)> {
    let mut url = None;
    let mut encrypted = None;
    let mut signature = None;
    let mut parameter = "signature".to_owned();
    for (key, value) in url::form_urlencoded::parse(value.as_bytes()) {
        match key.as_ref() {
            "url" => url = Url::parse(&value).ok(),
            "s" => encrypted = Some(value.into_owned()),
            "sig" | "signature" => signature = Some(value.into_owned()),
            "sp" => {
                if value.is_empty()
                    || value.len() > 32
                    || !value
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
                {
                    return None;
                }
                parameter = value.into_owned();
            }
            _ => {}
        }
    }
    let mut url = url?;
    if let Some(signature) = signature.as_deref() {
        url.query_pairs_mut().append_pair(&parameter, signature);
    }
    Some((url, encrypted, signature, parameter))
}

fn parse_format(value: &Value) -> Option<AudioFormat> {
    let mime_type = value["mimeType"].as_str()?;
    if !mime_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .starts_with("audio/")
    {
        return None;
    }

    let (mut url, encrypted, parameter) = if let Some(raw) = value["url"].as_str() {
        (Url::parse(raw).ok()?, None, None)
    } else {
        let raw = value["signatureCipher"]
            .as_str()
            .or_else(|| value["cipher"].as_str())?;
        let (url, encrypted, _signed, parameter) = cipher_parts(raw)?;
        (url, encrypted, Some(parameter))
    };

    if url.as_str().len() > MAX_URL_BYTES || !valid_media_url(&url) {
        return None;
    }
    let has_n = url.query_pairs().any(|(key, _)| key == "n");
    let challenge = match (encrypted, has_n) {
        (Some(encrypted), true) => Challenge::SignatureAndThrottling {
            encrypted,
            parameter: parameter.unwrap_or_else(|| "signature".into()),
        },
        (Some(encrypted), false) => Challenge::Signature {
            encrypted,
            parameter: parameter.unwrap_or_else(|| "signature".into()),
        },
        (None, true) => Challenge::Throttling,
        (None, false) => Challenge::None,
    };

    // `Url::parse` canonicalizes the host and rejects malformed authority syntax.
    url.set_fragment(None);
    Some(AudioFormat {
        itag: value["itag"].as_u64()?.try_into().ok()?,
        mime_type: mime_type.to_owned(),
        bitrate: value["bitrate"].as_u64().unwrap_or_default(),
        content_length: value["contentLength"].as_str().and_then(|s| s.parse().ok()),
        url,
        challenge,
    })
}

pub fn audio_formats(player: &Value) -> Result<Vec<AudioFormat>, &'static str> {
    let status = player["playabilityStatus"]["status"].as_str();
    if status == Some("LOGIN_REQUIRED") {
        // Classify provider text in memory. Never propagate arbitrary provider
        // reasons, account details or response bodies into errors/logs.
        let reason = player["playabilityStatus"]["reason"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase();
        return Err(
            if reason.contains("not a bot") || reason.contains("confirm") {
                "YouTube требует подтверждения сессии"
            } else {
                "YouTube требует входа для этой записи"
            },
        );
    }
    if player["playabilityStatus"]["status"]
        .as_str()
        .is_some_and(|status| status != "OK")
    {
        return Err("YouTube не разрешил воспроизведение этого трека");
    }
    let formats = player["streamingData"]["adaptiveFormats"]
        .as_array()
        .ok_or("YouTube не вернул адаптивные форматы аудио")?;
    let mut parsed: Vec<_> = formats.iter().filter_map(parse_format).collect();
    parsed.sort_by(|left, right| {
        right
            .bitrate
            .cmp(&left.bitrate)
            .then_with(|| left.itag.cmp(&right.itag))
    });
    if parsed.is_empty() {
        return Err("YouTube не вернул доступный audio-only формат");
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn direct(itag: u32, bitrate: u64, mime: &str, url: &str) -> Value {
        json!({"itag":itag,"bitrate":bitrate,"mimeType":mime,"url":url,"contentLength":"1000"})
    }

    #[test]
    fn selects_best_audio_only_format_and_ignores_video_and_untrusted_hosts() {
        let player = json!({"playabilityStatus":{"status":"OK"},"streamingData":{"adaptiveFormats":[
            direct(140, 128_000, "audio/mp4; codecs=\"mp4a.40.2\"", "https://rr1---sn.googlevideo.com/videoplayback?id=a"),
            direct(251, 160_000, "audio/webm; codecs=\"opus\"", "https://rr1---sn.googlevideo.com/videoplayback?id=b"),
            direct(18, 256_000, "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"", "https://rr1---sn.googlevideo.com/videoplayback?id=c"),
            direct(250, 999_000, "audio/webm", "https://attacker.example/videoplayback?id=d")
        ]}});
        let best = audio_formats(&player).unwrap().remove(0);
        assert_eq!(best.itag, 251);
        assert_eq!(best.bitrate, 160_000);
        assert_eq!(best.content_length, Some(1000));
        assert!(best.ready_url().is_some());
    }

    #[test]
    fn signature_and_n_challenges_are_not_reported_as_ready() {
        let cipher = url::form_urlencoded::Serializer::new(String::new())
            .append_pair(
                "url",
                "https://rr1---sn.googlevideo.com/videoplayback?id=a&n=challenge",
            )
            .append_pair("s", "encrypted-signature")
            .append_pair("sp", "signature")
            .finish();
        let player = json!({"streamingData":{"adaptiveFormats":[{
            "itag":251,"bitrate":160000,"mimeType":"audio/webm; codecs=\"opus\"","signatureCipher":cipher
        }]}});
        let best = audio_formats(&player).unwrap().remove(0);
        assert_eq!(
            best.challenge,
            Challenge::SignatureAndThrottling {
                encrypted: "encrypted-signature".into(),
                parameter: "signature".into()
            }
        );
        assert!(best.ready_url().is_none());
    }

    #[test]
    fn signed_cipher_without_encrypted_signature_is_ready_if_it_has_no_n_challenge() {
        let cipher = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("url", "https://rr1---sn.googlevideo.com/videoplayback?id=a")
            .append_pair("sig", "already-deciphered")
            .append_pair("sp", "sig")
            .finish();
        let player = json!({"streamingData":{"adaptiveFormats":[{
            "itag":140,"bitrate":128000,"mimeType":"audio/mp4","signatureCipher":cipher
        }]}});
        let best = audio_formats(&player).unwrap().remove(0);
        assert_eq!(best.challenge, Challenge::None);
        assert_eq!(
            best.url.query_pairs().find(|(k, _)| k == "sig").unwrap().1,
            "already-deciphered"
        );
    }

    #[test]
    fn provider_failure_is_mapped_to_safe_generic_error() {
        let player = json!({"playabilityStatus":{"status":"LOGIN_REQUIRED","reason":"private title and data"}});
        assert_eq!(
            audio_formats(&player),
            Err("YouTube требует входа для этой записи")
        );
    }

    #[test]
    fn verification_required_is_distinct_from_unavailable_content_and_never_echoes_reason() {
        let bot = json!({"playabilityStatus":{"status":"LOGIN_REQUIRED","reason":"Sign in to confirm you’re not a bot; secret-fixture-only"}});
        assert_eq!(
            audio_formats(&bot),
            Err("YouTube требует подтверждения сессии")
        );
        let unavailable =
            json!({"playabilityStatus":{"status":"UNPLAYABLE","reason":"secret-fixture-only"}});
        assert_eq!(
            audio_formats(&unavailable),
            Err("YouTube не разрешил воспроизведение этого трека")
        );
        assert!(!audio_formats(&bot).unwrap_err().contains("secret-fixture"));
        assert!(!audio_formats(&unavailable)
            .unwrap_err()
            .contains("secret-fixture"));
    }

    #[test]
    fn rejects_non_https_and_non_googlevideo_stream_hosts() {
        for url in [
            "http://rr1---sn.googlevideo.com/videoplayback?id=a",
            "https://googlevideo.com/videoplayback?id=a",
            "https://rr1---sn.googlevideo.com.evil.example/videoplayback?id=a",
        ] {
            let player =
                json!({"streamingData":{"adaptiveFormats":[direct(140,128000,"audio/mp4",url)]}});
            assert!(audio_formats(&player).is_err());
        }
    }

    #[cfg(feature = "native-extractor")]
    #[test]
    fn player_javascript_url_is_restricted_to_youtube_player_assets() {
        assert!(player_script_url(
            "https://www.youtube.com/s/player/abc/player_ias.vflset/en_US/base.js"
        )
        .is_ok());
        assert!(player_script_url("/s/player/abc/player_ias.vflset/en_US/base.js").is_ok());
        for url in [
            "http://www.youtube.com/s/player/abc/base.js",
            "https://attacker.example/s/player/abc/base.js",
            "https://www.youtube.com.evil.example/s/player/abc/base.js",
            "https://user:pass@www.youtube.com/s/player/abc/base.js",
            "https://www.youtube.com/watch?v=player",
            "https://www.youtube.com:444/s/player/abc/base.js",
        ] {
            assert!(player_script_url(url).is_err(), "accepted {url}");
        }
    }

    #[cfg(feature = "native-extractor")]
    #[test]
    fn player_javascript_timestamp_fallback_reads_only_five_digit_sts() {
        assert_eq!(
            player_signature_timestamp("var x={signatureTimestamp: 20668};"),
            Some(20_668)
        );
        assert_eq!(player_signature_timestamp("{sts : 12345}"), Some(12_345));
        assert_eq!(player_signature_timestamp("{sts:123456}"), None);
        assert_eq!(player_signature_timestamp("{sts:'12345'}"), None);
        assert_eq!(player_signature_timestamp("no timestamp here"), None);
    }

    #[cfg(feature = "native-extractor")]
    #[test]
    fn decrypted_challenge_values_are_applied_without_creating_partial_streams() {
        let cipher = url::form_urlencoded::Serializer::new(String::new())
            .append_pair(
                "url",
                "https://rr1---sn.googlevideo.com/videoplayback?id=a&n=old_n",
            )
            .append_pair("s", "encrypted_sig")
            .append_pair("sp", "signature")
            .finish();
        let player = json!({"playabilityStatus":{"status":"OK"},"streamingData":{"adaptiveFormats":[{
            "itag":251,"bitrate":160000,"mimeType":"audio/webm","signatureCipher":cipher
        }]}});
        let format = audio_formats(&player).unwrap().remove(0);
        let mut results = neisora_youtube_challenge::ChallengeResults::default();
        results
            .signatures
            .insert("encrypted_sig".into(), "clear_sig".into());
        results.throttles.insert("old_n".into(), "clear_n".into());
        let url = format.resolved_url(&results).unwrap();
        assert_eq!(
            url.query_pairs()
                .find(|(key, _)| key == "signature")
                .unwrap()
                .1,
            "clear_sig"
        );
        assert_eq!(
            url.query_pairs().find(|(key, _)| key == "n").unwrap().1,
            "clear_n"
        );

        results.throttles.clear();
        assert!(format.resolved_url(&results).is_none());
    }
}

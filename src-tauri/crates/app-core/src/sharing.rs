//! Construct service links from identifiers, never accept arbitrary external URLs.
use serde::Deserialize;
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    kind: Kind,
    id: String,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Song,
    Playlist,
    Album,
}
pub fn url(target: Target) -> Result<String, String> {
    let id = &target.id;
    if id.is_empty()
        || id.len() > 200
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Для этого объекта нет ссылки YouTube Music".into());
    }
    match target.kind {
        Kind::Song if id.len() == 11 => Ok(format!("https://music.youtube.com/watch?v={id}")),
        Kind::Playlist
            if id.starts_with("PL")
                || id.starts_with("RD")
                || id.starts_with("OLAK")
                || id == "LM" =>
        {
            Ok(format!("https://music.youtube.com/playlist?list={id}"))
        }
        Kind::Album if id.starts_with("MPRE") => {
            Ok(format!("https://music.youtube.com/browse/{id}"))
        }
        _ => Err("Для этого объекта нет ссылки YouTube Music".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links_accept_service_identifiers_only() {
        for (kind, id, expected) in [
            ("song", "abcdefghijk", "watch?v=abcdefghijk"),
            ("playlist", "PLabc_123", "playlist?list=PLabc_123"),
            ("album", "MPREb_123", "browse/MPREb_123"),
        ] {
            let target = serde_json::from_value(serde_json::json!({"kind":kind,"id":id})).unwrap();
            assert_eq!(
                url(target).unwrap(),
                format!("https://music.youtube.com/{expected}")
            );
        }
        for id in [
            "https://evil.test",
            "../../secret",
            "abc?x=y",
            "local:abc",
            "--exec=sh",
            "abcdefghij\n",
            "",
            "abcdefghijk&list=PLx",
        ] {
            let target =
                serde_json::from_value(serde_json::json!({"kind":"song","id":id})).unwrap();
            assert!(url(target).is_err());
        }
        assert!(
            serde_json::from_str::<Target>(r#"{"kind":"url","id":"https://evil.test"}"#).is_err()
        );
    }
}

#[derive(Debug, PartialEq)]
pub enum Link {
    Track(String),
    Collection(String),
}

/// Only extract identifiers. Never request the pasted URL or forward share tokens.
pub fn parse_link(input: &str) -> Result<Option<Link>, String> {
    let input = input.trim();
    let raw = if input.contains("://") {
        input.to_string()
    } else if [
        "youtube.com/",
        "music.youtube.com/",
        "youtu.be/",
        "www.youtube.com/",
        "m.youtube.com/",
    ]
    .iter()
    .any(|h| input.starts_with(h))
    {
        format!("https://{input}")
    } else {
        return Ok(None);
    };
    let invalid = "Некорректная ссылка YouTube";
    let u = reqwest::Url::parse(&raw).map_err(|_| invalid)?;
    if !matches!(u.scheme(), "http" | "https")
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
    {
        return Err(invalid.into());
    }
    let param = |key: &str| {
        let mut values = u.query_pairs().filter(|(k, _)| k == key);
        let first = values.next()?.1.into_owned();
        values.next().is_none().then_some(first)
    };
    let path = u.path().trim_end_matches('/');
    let link = match u.host_str() {
        Some("youtu.be") => Link::Track(path.trim_start_matches('/').into()),
        Some("youtube.com" | "www.youtube.com" | "music.youtube.com" | "m.youtube.com") => {
            match path {
                "/watch" => Link::Track(param("v").ok_or(invalid)?),
                "/playlist" => Link::Collection(format!(
                    "VL{}",
                    param("list").filter(|s| !s.is_empty()).ok_or(invalid)?
                )),
                _ if path.starts_with("/browse/MPRE") => Link::Collection(path[8..].into()),
                _ => Link::Track(
                    path.strip_prefix("/shorts/")
                        .or_else(|| path.strip_prefix("/live/"))
                        .ok_or(invalid)?
                        .into(),
                ),
            }
        }
        _ => return Err(invalid.into()),
    };
    let id = match &link {
        Link::Track(id) if id.len() == 11 => id,
        Link::Collection(id) if id.len() <= 202 => id,
        _ => return Err(invalid.into()),
    };
    if !id
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(invalid.into());
    }
    Ok(Some(link))
}

#[test]
fn pasted_links_are_identifiers_only() {
    for raw in [
        "youtu.be/abcdefghijk?si=x",
        "https://music.youtube.com/watch?list=PLabc&v=abcdefghijk",
    ] {
        assert_eq!(
            parse_link(raw).unwrap(),
            Some(Link::Track("abcdefghijk".into()))
        );
    }
    assert_eq!(
        parse_link("https://www.youtube.com/playlist?list=PL_test").unwrap(),
        Some(Link::Collection("VLPL_test".into()))
    );
    for raw in [
        "https://youtube.com.evil/watch?v=abcdefghijk",
        "https://youtu.be/bad",
        "https://youtube.com/playlist?list=a%2Fb",
        "https://youtube.com/watch?v=abcdefghijk&v=abcdefghijk",
    ] {
        assert!(parse_link(raw).is_err())
    }
    assert_eq!(parse_link("music title").unwrap(), None);
}

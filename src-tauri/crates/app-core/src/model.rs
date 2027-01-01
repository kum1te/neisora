use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Credit {
    pub id: String,
    pub name: String,
}
impl Credit {
    pub fn valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.len() <= 512
            && !self.name.chars().any(char::is_control)
            && self.id.len() > 2
            && self.id.len() <= 200
            && ["UC", "MPLA", "MPRE"]
                .iter()
                .any(|prefix| self.id.strip_prefix(prefix).is_some_and(|s| !s.is_empty()))
            && self
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    }
    pub fn endpoint(&self) -> Value {
        json!({"browseEndpoint":{"browseId":self.id}})
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    #[serde(default, rename = "artistLinks", skip_serializing_if = "Vec::is_empty")]
    pub artist_links: Vec<Credit>,
    #[serde(default, rename = "albumLink", skip_serializing_if = "Option::is_none")]
    pub album_link: Option<Credit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<bool>,
    #[serde(
        default,
        rename = "localRevision",
        skip_serializing_if = "Option::is_none"
    )]
    pub local_revision: Option<u64>,
    #[serde(default)]
    pub liked: Option<bool>,
    #[serde(
        default,
        rename = "setVideoId",
        skip_serializing_if = "Option::is_none"
    )]
    pub set_video_id: Option<String>,
    #[serde(default, rename = "isMusicVideo")]
    pub is_music_video: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub manual: bool,
    #[serde(default, rename = "queueKey", skip_serializing_if = "Option::is_none")]
    pub queue_key: Option<String>,
    #[serde(
        default,
        rename = "shuffleOrder",
        skip_serializing_if = "Option::is_none"
    )]
    pub shuffle_order: Option<usize>,
    #[serde(
        default,
        rename = "queuePosition",
        skip_serializing_if = "Option::is_none"
    )]
    pub queue_position: Option<u64>,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub image: String,
    pub kind: String,
    pub endpoint: Value,
    pub play: Option<Value>,
    pub duration: String,
    pub selected: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Section {
    pub title: String,
    pub subtitle: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Feed {
    pub collection: Option<crate::library::Collection>,
    pub title: String,
    pub sections: Vec<Section>,
    pub continuation: Option<Value>,
    pub authenticated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Queue {
    #[serde(rename = "updateSection")]
    pub update_section: Option<String>,
    pub title: String,
    pub items: Vec<Item>,
    pub continuation: Option<Value>,
    pub context: Value,
    pub selected: usize,
    pub dynamic: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub shuffled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded: Vec<String>,
}

fn is_false(value: &bool) -> bool {
    !value
}

pub fn valid_local_track_id(id: &str) -> bool {
    id.len() == 46 && id.starts_with("local:") && id[6..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn keep_anchor(mut queue: Queue, anchor: Option<Item>) -> Queue {
    if let Some(anchor) = anchor {
        if let Some(index) = queue.items.iter().position(|item| item.id == anchor.id) {
            queue.selected = index;
        } else {
            queue.items.insert(0, anchor);
            queue.selected = 0;
        }
    }
    queue
}

pub fn text(value: &Value) -> String {
    if let Some(s) = value
        .as_str()
        .or_else(|| value.get("simpleText").and_then(Value::as_str))
    {
        return s.to_owned();
    }
    value
        .get("runs")
        .and_then(Value::as_array)
        .map(|runs| {
            runs.iter()
                .filter_map(|r| r.get("text").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default()
}

pub fn find<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
    match node {
        Value::Object(map) => map
            .get(key)
            .or_else(|| map.values().find_map(|v| find(v, key))),
        Value::Array(arr) => arr.iter().find_map(|v| find(v, key)),
        _ => None,
    }
}

fn image(node: &Value) -> String {
    node.get("thumbnail")
        .or_else(|| node.get("thumbnailRenderer"))
        .and_then(|thumbnail| find(thumbnail, "thumbnails"))
        .or_else(|| find(node, "thumbnails"))
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .filter(|v| v["url"].as_str().is_some_and(|s| !s.is_empty()))
                .max_by_key(|v| {
                    let w = v["width"].as_u64().unwrap_or(0);
                    let h = v["height"].as_u64().unwrap_or(0);
                    (w > 0 && w == h, w)
                })
        })
        .and_then(|v| v["url"].as_str())
        .unwrap_or_default()
        .to_owned()
}

pub fn watch_payload(endpoint: &Value) -> Option<Value> {
    endpoint
        .get("watchEndpoint")
        .or_else(|| endpoint.get("watchPlaylistEndpoint"))
        .cloned()
}

pub fn parse_item(node: &Value) -> Option<Item> {
    if let Some(button) = node
        .get("musicNavigationButtonRenderer")
        .or_else(|| node.get("chipCloudChipRenderer"))
    {
        let title = text(button.get("buttonText").unwrap_or(&button["text"]));
        let target = find(button, "browseEndpoint")?;
        let id = target["browseId"].as_str()?;
        if title.trim().is_empty()
            || title.len() > 512
            || id.is_empty()
            || id.len() > 256
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return None;
        }
        let mut endpoint = json!({"browseId":id});
        if let Some(params) = target["params"].as_str() {
            if params.len() > 8192 || params.chars().any(char::is_control) {
                return None;
            }
            endpoint["params"] = json!(params);
        }
        let mut item = parse_item(
            &json!({"musicTwoRowItemRenderer":{"title":title,"navigationEndpoint":{"browseEndpoint":endpoint}}}),
        )?;
        item.kind = "navigation".into();
        return Some(item);
    }
    let (r, kind) = if let Some(r) = node.get("musicMultiRowListItemRenderer") {
        (r, "song")
    } else if let Some(r) = node.get("musicTwoRowItemRenderer") {
        (r, "card")
    } else if let Some(r) = node.get("musicResponsiveListItemRenderer") {
        (r, "song")
    } else if let Some(r) = node.get("musicCardShelfRenderer") {
        (r, "song")
    } else if let Some(r) = node.get("playlistPanelVideoRenderer") {
        (r, "song")
    } else if let Some(r) = node.pointer("/playlistPanelVideoWrapperRenderer/primaryRenderer") {
        return parse_item(r);
    } else {
        return None;
    };

    let cols = r.get("flexColumns").and_then(Value::as_array);
    let title = text(r.get("title").unwrap_or_else(|| {
        cols.and_then(|c| c.first())
            .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
            .unwrap_or(&Value::Null)
    }));
    let subtitle = text(
        r.get("subtitle")
            .or_else(|| r.get("longBylineText"))
            .or_else(|| r.get("shortBylineText"))
            .unwrap_or_else(|| {
                cols.and_then(|c| c.get(1))
                    .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
                    .unwrap_or(&Value::Null)
            }),
    );
    let play = r
        .get("overlay")
        .or_else(|| r.get("thumbnailOverlay"))
        .or_else(|| r.get("thumbnailRenderer"))
        .and_then(|o| find(o, "playNavigationEndpoint"))
        .cloned();
    let endpoint = r
        .get("navigationEndpoint")
        .or_else(|| {
            r.get("onTap")
                .filter(|v| v.get("browseEndpoint").is_some() || v.get("watchEndpoint").is_some())
        })
        .cloned()
        .or_else(|| find(&r["title"], "navigationEndpoint").cloned())
        .or_else(|| {
            cols.and_then(|c| c.first())
                .and_then(|c| find(c, "navigationEndpoint"))
                .cloned()
        })
        .or_else(|| play.clone())
        .or_else(|| {
            r.pointer("/playlistItemData/videoId")
                .and_then(Value::as_str)
                .map(|id| json!({"watchEndpoint":{"videoId":id}}))
        })
        .unwrap_or(Value::Null);
    let id = r
        .get("videoId")
        .and_then(Value::as_str)
        .or_else(|| {
            r.pointer("/playlistItemData/videoId")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            endpoint
                .pointer("/browseEndpoint/browseId")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            endpoint
                .pointer("/watchEndpoint/videoId")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            endpoint
                .pointer("/watchEndpoint/playlistId")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            endpoint
                .pointer("/watchPlaylistEndpoint/playlistId")
                .and_then(Value::as_str)
        })
        .unwrap_or_default()
        .to_owned();
    if title.is_empty() || endpoint.is_null() {
        return None;
    }
    let page_type = endpoint.pointer("/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
        .and_then(Value::as_str).unwrap_or_default();
    let kind = match page_type {
        "MUSIC_PAGE_TYPE_ARTIST" => "artist",
        "MUSIC_PAGE_TYPE_ALBUM" => "album",
        "MUSIC_PAGE_TYPE_PLAYLIST" => "playlist",
        _ if endpoint.get("browseEndpoint").is_some()
            && (id.starts_with("UC") || id.starts_with("MPLA")) =>
        {
            "artist"
        }
        _ if endpoint.get("browseEndpoint").is_some() && id.starts_with("MPRE") => "album",
        _ if endpoint.get("browseEndpoint").is_some() && id.starts_with("VL") => "playlist",
        _ => kind,
    }
    .to_owned();
    let duration = text(&r["lengthText"]);
    let duration = if duration.is_empty() {
        ["fixedColumns", "flexColumns"]
            .iter()
            .flat_map(|key| r[*key].as_array().into_iter().flatten())
            .filter_map(|column| find(column, "text"))
            .map(text)
            .find(|s| s.contains(':') && s.chars().all(|c| c.is_ascii_digit() || c == ':'))
            .unwrap_or_default()
    } else {
        duration
    };
    // Credits come only from visible text runs, never menu/channel avatars.
    let mut artist_links = Vec::new();
    let mut album_link = None;
    fn credits(node: &Value, artists: &mut Vec<Credit>, album: &mut Option<Credit>) {
        if let Some(runs) = node.get("runs").and_then(Value::as_array) {
            for run in runs {
                let Some(id) = run
                    .pointer("/navigationEndpoint/browseEndpoint/browseId")
                    .and_then(Value::as_str)
                    .filter(|s| {
                        s.len() <= 200
                            && s.bytes()
                                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                    })
                else {
                    continue;
                };
                let name = run["text"].as_str().unwrap_or_default().trim();
                if name.is_empty() || name.len() > 512 {
                    continue;
                }
                let credit = Credit {
                    id: id.into(),
                    name: name.into(),
                };
                if (id.starts_with("UC") || id.starts_with("MPLA"))
                    && artists.len() < 16
                    && !artists.iter().any(|a| a.id == id)
                {
                    artists.push(credit)
                } else if id.starts_with("MPRE") && album.is_none() {
                    *album = Some(credit)
                }
            }
        }
    }
    for key in ["subtitle", "longBylineText", "shortBylineText"] {
        credits(&r[key], &mut artist_links, &mut album_link)
    }
    for col in cols.into_iter().flatten().skip(1) {
        credits(
            &col["musicResponsiveListItemFlexColumnRenderer"]["text"],
            &mut artist_links,
            &mut album_link,
        )
    }
    Some(Item {
        artist_links,
        album_link,
        source: None,
        album: None,
        available: None,
        local_revision: None,
        liked: crate::library::like_status(r),
        set_video_id: r
            .pointer("/playlistItemData/playlistSetVideoId")
            .and_then(Value::as_str)
            .map(str::to_owned),
        is_music_video: find(&endpoint, "musicVideoType").and_then(Value::as_str)
            == Some("MUSIC_VIDEO_TYPE_OMV")
            || title.to_lowercase().contains("official music video"),
        manual: false,
        queue_key: None,
        shuffle_order: None,
        queue_position: None,
        id,
        title,
        subtitle,
        image: image(r),
        kind,
        endpoint,
        play,
        duration,
        selected: r["selected"].as_bool().unwrap_or(false),
    })
}

fn collect_sections(node: &Value, sections: &mut Vec<Section>) {
    if let Some(list) = node.get("sectionListRenderer") {
        if let Some(chips) = find(&list["header"], "chips").and_then(Value::as_array) {
            let items: Vec<_> = chips
                .iter()
                .filter_map(parse_item)
                .filter(|i| i.kind == "navigation")
                .collect();
            if !items.is_empty() {
                sections.push(Section {
                    title: String::new(),
                    subtitle: String::new(),
                    items,
                });
            }
        }
        if let Some(rows) = list["contents"].as_array() {
            for row in rows {
                if let Some(item) = parse_item(row) {
                    sections.push(Section {
                        title: String::new(),
                        subtitle: String::new(),
                        items: vec![item],
                    });
                } else {
                    collect_sections(row, sections);
                }
            }
        }
        return;
    }
    if let Some(card) = node.get("musicCardShelfRenderer") {
        let mut items: Vec<Item> = parse_item(node).into_iter().collect();
        if let Some(contents) = card["contents"].as_array() {
            items.extend(contents.iter().filter_map(parse_item));
        }
        if !items.is_empty() {
            sections.push(Section {
                title: "Лучшее совпадение".into(),
                subtitle: String::new(),
                items,
            });
        }
        return;
    }
    for key in [
        "musicCarouselShelfRenderer",
        "musicImmersiveCarouselShelfRenderer",
        "musicNavigationButtonShelfRenderer",
        "musicShelfRenderer",
        "musicPlaylistShelfRenderer",
        "musicShelfContinuation",
        "musicPlaylistShelfContinuation",
        "gridRenderer",
        "gridContinuation",
    ] {
        if let Some(shelf) = node.get(key) {
            let header = shelf
                .pointer("/header/musicCarouselShelfBasicHeaderRenderer")
                .or_else(|| shelf.pointer("/header/gridHeaderRenderer"))
                .unwrap_or(shelf);
            let title = text(&header["title"]);
            let items = shelf
                .get("contents")
                .or_else(|| shelf.get("items"))
                .or_else(|| shelf.get("buttons"))
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(parse_item).collect::<Vec<_>>())
                .unwrap_or_default();
            if !items.is_empty() {
                sections.push(Section {
                    title,
                    subtitle: text(&header["strapline"]),
                    items,
                });
            }
            return;
        }
    }
    match node {
        Value::Object(m) => {
            for (key, v) in m {
                if key != "menu" && key != "background" {
                    collect_sections(v, sections);
                }
            }
        }
        Value::Array(a) => {
            for v in a {
                collect_sections(v, sections);
            }
        }
        _ => (),
    }
}

pub fn continuation(node: &Value) -> Option<String> {
    for key in [
        "nextRadioContinuationData",
        "nextContinuationData",
        "reloadContinuationData",
    ] {
        if let Some(token) = find(node, key)
            .and_then(|v| v.get("continuation"))
            .and_then(Value::as_str)
        {
            return Some(token.to_owned());
        }
    }
    find(node, "continuationCommand")
        .and_then(|v| v["token"].as_str())
        .map(str::to_owned)
}

pub fn history_feed(data: &Value) -> Result<Feed, String> {
    let mut result = feed(data, true);
    for section in &mut result.sections {
        section.items.retain_mut(|item| {
            let valid = |id: &str| {
                id.len() == 11
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            };
            for endpoint in item.play.iter().chain(std::iter::once(&item.endpoint)) {
                if let Some(id) = endpoint
                    .pointer("/watchEndpoint/videoId")
                    .and_then(Value::as_str)
                    .filter(|s| valid(s))
                {
                    item.id = id.to_owned();
                    item.endpoint = endpoint.clone();
                    item.kind = "song".into();
                    return true;
                }
            }
            item.kind == "song" && valid(&item.id)
        });
    }
    result.sections.retain(|s| !s.items.is_empty());
    if result.sections.is_empty() {
        if find(data, "musicNotifierShelfRenderer").is_some() {
            return Err(
                "YouTube Music показал уведомление вместо истории. Проверь настройки истории."
                    .into(),
            );
        }
        if !["sectionListRenderer", "musicShelfRenderer"]
            .iter()
            .any(|k| {
                find(data, k)
                    .and_then(|v| v["contents"].as_array())
                    .is_some_and(Vec::is_empty)
            })
        {
            return Err("Не удалось распознать формат истории YouTube Music.".into());
        }
    }
    Ok(result)
}
#[test]
fn history_distinguishes_empty_hidden_and_unknown() {
    assert!(
        history_feed(&json!({"sectionListRenderer":{"contents":[]}}))
            .unwrap()
            .sections
            .is_empty()
    );
    assert!(history_feed(&json!({"musicNotifierShelfRenderer":{}})).is_err());
    assert!(history_feed(&json!({"unknown":true})).is_err());
}
pub fn feed(data: &Value, authenticated: bool) -> Feed {
    let collection = crate::library::collection(data);
    let mut sections = Vec::new();
    collect_sections(
        data.get("contents")
            .or_else(|| data.get("continuationContents"))
            .unwrap_or(data),
        &mut sections,
    );
    let title = data
        .get("header")
        .or_else(|| find(data, "musicResponsiveHeaderRenderer"))
        .and_then(|h| find(h, "title"))
        .map(text)
        .unwrap_or_default();
    // Section-level continuation tokens belong to shelves, not the whole home feed.
    let section_list =
        find(data, "sectionListRenderer").or_else(|| find(data, "sectionListContinuation"));
    let next = section_list
        .and_then(|s| s.get("continuations"))
        .and_then(continuation)
        .or_else(|| {
            section_list?["contents"]
                .as_array()?
                .iter()
                .find_map(|row| row.get("continuationItemRenderer").and_then(continuation))
        })
        .or_else(|| {
            data.get("continuationContents").and_then(|c| {
                [
                    "gridContinuation",
                    "musicShelfContinuation",
                    "musicPlaylistShelfContinuation",
                ]
                .iter()
                .find_map(|key| {
                    c.get(*key)
                        .and_then(|s| s.get("continuations"))
                        .and_then(continuation)
                })
            })
        })
        .or_else(|| {
            if collection.is_some() || find(data, "twoColumnBrowseResultsRenderer").is_some() {
                find(data, "musicPlaylistShelfRenderer").and_then(continuation)
            } else {
                None
            }
        })
        .map(|t| json!({"continuation": t}));
    let authenticated = authenticated
        && data
            .pointer("/responseContext/mainAppWebResponseContext/loggedOut")
            .and_then(Value::as_bool)
            != Some(true);
    Feed {
        collection,
        title,
        sections,
        continuation: next,
        authenticated,
    }
}

pub fn queue(data: &Value, context: &Value) -> Option<Queue> {
    let panel =
        find(data, "playlistPanelRenderer").or_else(|| find(data, "playlistPanelContinuation"))?;
    let items: Vec<Item> = panel["contents"]
        .as_array()?
        .iter()
        .filter_map(parse_item)
        .collect();
    let selected = items.iter().position(|i| i.selected).unwrap_or(0);
    let mut context = context.clone();
    if let Some(object) = context.as_object_mut() {
        // A skip is a one-shot action. Continuations must never resend it.
        for key in ["watchNextType", "responsiveSignals", "continuation"] {
            object.remove(key);
        }
    }
    if let Some(id) = panel.get("playlistId") {
        context["playlistId"] = id.clone();
    }
    if let Some(value) = data.get("queueContextParams") {
        context["queueContextParams"] = value.clone();
    }
    let next = continuation(panel).map(|token| {
        let mut payload = context.clone();
        payload["continuation"] = json!(token);
        payload
    });
    let dynamic = panel["isInfinite"].as_bool().unwrap_or(false)
        || context["playlistId"]
            .as_str()
            .is_some_and(|id| id.starts_with("RD"));
    Some(Queue {
        update_section: find(data, "queueUpdateCommand")
            .and_then(|c| c.get("queueUpdateSection"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        title: text(panel.get("titleText").unwrap_or(&panel["title"])),
        items,
        continuation: next,
        context,
        selected,
        dynamic,
        shuffled: false,
        excluded: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_entry_identity_survives_parsing() {
        let item = parse_item(&json!({"musicResponsiveListItemRenderer":{
            "title":{"runs":[{"text":"Repeated song"}]},
            "navigationEndpoint":{"watchEndpoint":{"videoId":"abcdefghijk"}},
            "playlistItemData":{"videoId":"abcdefghijk","playlistSetVideoId":"unique-entry"}
        }}))
        .unwrap();
        assert_eq!(item.id, "abcdefghijk");
        assert_eq!(item.set_video_id.as_deref(), Some("unique-entry"));
    }
    #[test]
    fn playlist_pagination_does_not_adopt_an_unrelated_home_shelf_token() {
        let shelf = json!({"musicPlaylistShelfRenderer":{"contents":[{"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"playlist-page-2"}}}}]}});
        let playlist = json!({"contents":{"twoColumnBrowseResultsRenderer":{"secondaryContents":shelf.clone()}}});
        assert_eq!(
            feed(&playlist, true).continuation,
            Some(json!({"continuation":"playlist-page-2"}))
        );
        assert!(feed(
            &json!({"contents":{"singleColumnBrowseResultsRenderer":shelf}}),
            true
        )
        .continuation
        .is_none());
    }
    #[test]
    fn mix_keeps_server_endpoint_parameters() {
        let endpoint = json!({"watchPlaylistEndpoint":{"playlistId":"RDCLAK_mix","params":"dynamic-params"},"clickTrackingParams":"tracking"});
        let item = parse_item(&json!({"musicTwoRowItemRenderer":{"title":{"runs":[{"text":"Супермикс"}]},"navigationEndpoint":endpoint}})).unwrap();
        assert_eq!(item.endpoint, endpoint);
        assert_eq!(
            watch_payload(&item.endpoint).unwrap()["params"],
            "dynamic-params"
        );
    }

    #[test]
    fn radio_continuation_keeps_playlist_context() {
        let data = json!({"contents":{"playlistPanelRenderer":{"title":"Mix","playlistId":"RD_live","contents":[{"playlistPanelVideoRenderer":{"videoId":"abc12345678","title":{"simpleText":"Track"},"selected":true,"navigationEndpoint":{"watchEndpoint":{"videoId":"abc12345678","playlistId":"RD_live","index":17}}}}],"continuations":[{"nextRadioContinuationData":{"continuation":"opaque-next-token"}}]}}});
        let q = queue(&data, &json!({"videoId":"abc12345678","params":"opaque"})).unwrap();
        let next = q.continuation.unwrap();
        assert_eq!(next["playlistId"], "RD_live");
        assert_eq!(next["params"], "opaque");
        assert_eq!(next["continuation"], "opaque-next-token");
        assert_eq!(q.items[0].endpoint["watchEndpoint"]["index"], 17);
    }

    #[test]
    fn server_queue_context_rotates_with_the_response() {
        let data = json!({"queueContextParams":"new-session","contents":{"playlistPanelRenderer":{
            "contents":[],"playlistId":"RDmix","continuations":[{"nextRadioContinuationData":{"continuation":"tail"}}]
        }}});
        let q = queue(&data, &json!({"playlistId":"RDmix","queueContextParams":"old-session","watchNextType":"WATCH_NEXT_TYPE_SKIP_VIDEO","responsiveSignals":{"videoInteraction":[]}})).unwrap();
        assert_eq!(q.context["queueContextParams"], "new-session");
        let continuation = q.continuation.unwrap();
        assert_eq!(continuation["queueContextParams"], "new-session");
        assert!(continuation.get("watchNextType").is_none());
        assert!(continuation.get("responsiveSignals").is_none());
    }

    #[test]
    fn explore_keeps_filters_moods_and_server_page_order() {
        let data = json!({"contents":{"sectionListRenderer":{
          "header":{"chipCloudRenderer":{"chips":[{"chipCloudChipRenderer":{"text":"Party","navigationEndpoint":{"browseEndpoint":{"browseId":"FEmusic_home","params":"dynamic"}}}}]}},
          "contents":[
          {"gridRenderer":{"items":[{"musicNavigationButtonRenderer":{"buttonText":"Charts","clickCommand":{"browseEndpoint":{"browseId":"FEmusic_charts"}}}}]}},
          {"musicCarouselShelfRenderer":{"contents":[{"musicMultiRowListItemRenderer":{"title":"First","onTap":{"watchEndpoint":{"videoId":"abcdefghijk"}},"thumbnail":{"thumbnails":[{"width":600,"height":600,"url":"square"},{"width":1200,"height":800,"url":"wide"}]}}}]}},
          {"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"next"}}}}]}}});
        let f = feed(&data, true);
        assert_eq!(
            f.sections[0].items[0].endpoint["browseEndpoint"]["params"],
            "dynamic"
        );
        assert_eq!(f.sections[1].items[0].kind, "navigation");
        assert_eq!(f.sections[2].items[0].image, "square");
        assert_eq!(f.continuation.unwrap()["continuation"], "next");
    }
    #[test]
    fn home_continuation_is_not_shelf_continuation() {
        let data = json!({"contents":{"sectionListRenderer":{"contents":[{"musicShelfRenderer":{"contents":[],"continuations":[{"nextContinuationData":{"continuation":"shelf"}}]}}],"continuations":[{"nextContinuationData":{"continuation":"home"}}]}}});
        assert_eq!(
            feed(&data, false).continuation.unwrap()["continuation"],
            "home"
        );
    }

    #[test]
    fn errors_never_become_fabricated_recommendations() {
        assert!(feed(&json!({"error":{"message":"Unavailable"}}), false)
            .sections
            .is_empty());
    }

    #[test]
    fn radio_inline_update_is_identified_as_future_items() {
        let data = json!({"queueContextParams":"updated-session","onResponseReceivedEndpoints":[{"queueUpdateCommand":{
            "queueUpdateSection":"QUEUE_UPDATE_SECTION_QUEUE", "inlineContents":{"playlistPanelRenderer":{
                "contents":[],"isInfinite":true
            }}
        }}]});
        let q = queue(&data, &json!({"playlistId":"RDmix"})).unwrap();
        assert_eq!(
            q.update_section.as_deref(),
            Some("QUEUE_UPDATE_SECTION_QUEUE")
        );
        assert_eq!(q.context["queueContextParams"], "updated-session");
    }

    #[test]
    fn automix_does_not_skip_the_clicked_track() {
        let make = |id: &str| {
            parse_item(&json!({"playlistPanelVideoRenderer":{"videoId":id,"title":{"simpleText":"Track"},"navigationEndpoint":{"watchEndpoint":{"videoId":id}}}})).unwrap()
        };
        let q = Queue {
            update_section: None,
            title: String::new(),
            items: vec![make("next")],
            continuation: Some(json!({"continuation":"next-page"})),
            context: json!({"playlistId":"live-mix"}),
            selected: 0,
            dynamic: true,
            shuffled: false,
            excluded: Vec::new(),
        };
        let q = keep_anchor(q, Some(make("clicked")));
        assert_eq!(q.items[q.selected].id, "clicked");
        assert_eq!(q.items[1].id, "next");
        assert_eq!(q.continuation.unwrap()["continuation"], "next-page");
    }

    #[test]
    fn song_thumbnail_wins_over_menu_avatars_and_search_duration_is_read() {
        let data = json!({"musicResponsiveListItemRenderer":{
            "flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Song"}]}}}],
            "fixedColumns":[{"musicResponsiveListItemFixedColumnRenderer":{"text":{"runs":[{"text":"2:30"}]}}}],
            "navigationEndpoint":{"watchEndpoint":{"videoId":"abcdefghijk"}},
            "menu":{"thumbnails":[{"url":"https://yt3.googleusercontent.com/avatar","width":800}]},
            "thumbnail":{"musicThumbnailRenderer":{"thumbnail":{"thumbnails":[{"url":"https://lh3.googleusercontent.com/album","width":600}]}}}
        }});
        let item = parse_item(&data).unwrap();
        assert_eq!(item.image, "https://lh3.googleusercontent.com/album");
        assert_eq!(item.duration, "2:30");
    }
    #[test]
    fn search_card_is_a_playable_result() {
        let data = json!({"contents":{"musicCardShelfRenderer":{"title":{"runs":[{"text":"Best match","navigationEndpoint":{"watchEndpoint":{"videoId":"abc12345678"}}}]},"contents":[]}}});
        let f = feed(&data, false);
        assert_eq!(f.sections[0].items[0].id, "abc12345678");
    }
}

/// Stay on the catalog tab. Library and upload tabs have independent rankings.
pub fn search_feed(data: &Value, authenticated: bool) -> Feed {
    let tab = data
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content")
        .unwrap_or(data);
    let mut sections = Vec::new();
    if let Some(rows) = tab
        .pointer("/sectionListRenderer/contents")
        .and_then(Value::as_array)
    {
        // WEB_REMIX can return a ranked stream of one itemSectionRenderer
        // per hit instead of musicShelfRenderer groups. Preserve interleaving.
        let mut flat = false;
        for row in rows {
            if let Some(items) = row
                .pointer("/itemSectionRenderer/contents")
                .and_then(Value::as_array)
            {
                for child in items {
                    if let Some(item) = parse_item(child) {
                        if !flat {
                            sections.push(Section {
                                title: "Результаты".into(),
                                subtitle: String::new(),
                                items: vec![],
                            });
                            flat = true;
                        }
                        sections.last_mut().unwrap().items.push(item);
                    } else {
                        flat = false;
                        collect_sections(child, &mut sections);
                    }
                }
            } else {
                flat = false;
                collect_sections(row, &mut sections);
            }
        }
    } else {
        collect_sections(tab, &mut sections);
    }
    if sections.is_empty() {
        // Search can append bare rows instead of musicShelfContinuation.
        for key in ["onResponseReceivedCommands", "onResponseReceivedActions"] {
            for command in data[key].as_array().into_iter().flatten() {
                if let Some(rows) = command
                    .pointer("/appendContinuationItemsAction/continuationItems")
                    .and_then(Value::as_array)
                {
                    let items = rows.iter().filter_map(parse_item).collect::<Vec<_>>();
                    if !items.is_empty() {
                        sections.push(Section {
                            title: String::new(),
                            subtitle: String::new(),
                            items,
                        })
                    }
                }
            }
        }
    }
    // Search tokens must never be passed to browse.
    Feed {
        sections,
        collection: None,
        continuation: None,
        title: String::new(),
        authenticated: authenticated
            && data
                .pointer("/responseContext/mainAppWebResponseContext/loggedOut")
                .and_then(Value::as_bool)
                != Some(true),
    }
}

#[test]
fn catalog_search_keeps_top_hit_and_ignores_library_tab() {
    let card = |id: &str| json!({"musicCardShelfRenderer":{"title":{"runs":[{"text":"Track","navigationEndpoint":{"watchEndpoint":{"videoId":id}}}]}}});
    let tab = |id: &str| json!({"tabRenderer":{"content":card(id)}});
    let data = json!({"contents":{"tabbedSearchResultsRenderer":{"tabs":[tab("aaaaaaaaaaa"),tab("bbbbbbbbbbb")]}}});
    let result = search_feed(&data, false);
    assert_eq!(result.sections.len(), 1);
    assert_eq!(result.sections[0].items[0].id, "aaaaaaaaaaa");
}

#[test]
fn flat_music_search_keeps_server_order_and_browse_targets() {
    let row = |endpoint: Value| {
        json!({"itemSectionRenderer":{"contents":[{"musicResponsiveListItemRenderer":{
            "flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Result"}]}}}],
            "navigationEndpoint":endpoint
        }}]}})
    };
    let data = json!({"sectionListRenderer":{"contents":[
        row(json!({"watchEndpoint":{"videoId":"aaaaaaaaaaa"}})),
        row(json!({"browseEndpoint":{"browseId":"VLPLtest","browseEndpointContextSupportedConfigs":{"browseEndpointContextMusicConfig":{"pageType":"MUSIC_PAGE_TYPE_PLAYLIST"}}}})),
        row(json!({"watchEndpoint":{"videoId":"bbbbbbbbbbb"}}))
    ]}});
    let feed = search_feed(&data, false);
    assert_eq!(feed.sections.len(), 1);
    let results = &feed.sections[0].items;
    assert_eq!(
        results.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
        ["aaaaaaaaaaa", "VLPLtest", "bbbbbbbbbbb"]
    );
    assert_eq!(results[1].kind, "playlist");
}

#[test]
fn catalog_types_and_credit_navigation_do_not_depend_on_page_type() {
    let run = |id: &str, name: &str| json!({"text":name,"navigationEndpoint":{"browseEndpoint":{"browseId":id}}});
    let row = |id: &str| {
        json!({"musicResponsiveListItemRenderer":{
            "navigationEndpoint":{"browseEndpoint":{"browseId":id}},
            "flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Result"}]}}}]
        }})
    };
    assert_eq!(parse_item(&row("UCartist")).unwrap().kind, "artist");
    assert_eq!(parse_item(&row("MPREalbum")).unwrap().kind, "album");
    assert_eq!(parse_item(&row("VLplaylist")).unwrap().kind, "playlist");
    let data = json!({"musicResponsiveListItemRenderer":{
        "playlistItemData":{"videoId":"abcdefghijk"},
        "flexColumns":[
            {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Synthetic track"}]}}},
            {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[run("UCfirst","First"),{"text":" & "},run("UCsecond","Second"),{"text":" • "},run("MPREalbum","Album")]}}}
        ],
        "menu":{"runs":[run("UCavatar","Wrong account")]}
    }});
    let item = parse_item(&data).unwrap();
    assert_eq!(
        item.artist_links
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        ["UCfirst", "UCsecond"]
    );
    assert_eq!(item.album_link.unwrap().id, "MPREalbum");
}

#[test]
fn search_continuation_rows_stay_ranked_without_library_tab_leakage() {
    let row = |id: &str| json!({"musicResponsiveListItemRenderer":{"title":id,"navigationEndpoint":{"browseEndpoint":{"browseId":id}}}});
    let data = json!({"onResponseReceivedCommands":[{"appendContinuationItemsAction":{"continuationItems":[row("UCfirst"),row("MPREsecond"),{"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"next"}}}}]}}]});
    let feed = search_feed(&data, false);
    assert_eq!(
        feed.sections[0]
            .items
            .iter()
            .map(|i| i.id.as_str())
            .collect::<Vec<_>>(),
        ["UCfirst", "MPREsecond"]
    );
    assert!(
        feed.continuation.is_none(),
        "only search service may wrap a search cursor"
    );
}

#[test]
fn video_id_prefix_cannot_turn_a_track_into_an_artist() {
    let item=parse_item(&json!({"musicResponsiveListItemRenderer":{"title":"Synthetic","navigationEndpoint":{"watchEndpoint":{"videoId":"UCabcdefghi"}}}})).unwrap();
    assert_eq!(item.kind, "song");
    for id in [
        "UC/invalid",
        "UCoutside?token=x",
        "https://outside.invalid",
        "MPRE",
    ] {
        let c = Credit {
            id: id.into(),
            name: "Synthetic".into(),
        };
        assert!(!c.valid());
    }
}

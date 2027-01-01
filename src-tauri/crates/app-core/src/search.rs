//! Catalog search: provider ranking, explicit filters and search-owned cursors.
use crate::{
    api::Api,
    model::{self, Feed},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    #[default]
    All,
    Songs,
    Albums,
    Artists,
    Playlists,
}
impl Filter {
    fn params(self) -> Option<&'static str> {
        // WEB_REMIX catalog filters, with the provider's spelling correction.
        match self {
            Self::All => None,
            Self::Songs => Some("EgWKAQIIAWoMEA4QChADEAQQCRAF"),
            Self::Albums => Some("EgWKAQIYAWoMEA4QChADEAQQCRAF"),
            Self::Artists => Some("EgWKAQIgAWoMEA4QChADEAQQCRAF"),
            Self::Playlists => Some("Eg-KAQwIABAAGAAgACgBMABqChAEEAMQCRAFEAo%3D"),
        }
    }
}
impl Api {
    pub async fn request_for_track_page(&self, id: &str, account: u64) -> Result<Value, String> {
        if id.len() != 11
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err("Некорректный трек".into());
        }
        self.request_for_session(
            "next",
            json!({"videoId":id,"enablePersistentPlaylistPanel":true}),
            account,
        )
        .await
    }

    pub async fn search_filtered(&self, query: String, filter: Filter) -> Result<Feed, String> {
        if filter == Filter::All || crate::sharing::parse_link(query.trim())?.is_some() {
            return self.search(query).await;
        }
        self.catalog_search(query.trim(), filter, None).await
    }
    pub async fn search_more(&self, cursor: Value) -> Result<Feed, String> {
        let query = cursor["query"].as_str().ok_or("Некорректный запрос")?;
        let token = cursor["search"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 16384 && !s.chars().any(char::is_control))
            .ok_or("Некорректное продолжение поиска")?;
        let filter =
            serde_json::from_value(cursor["filter"].clone()).map_err(|_| "Некорректный фильтр")?;
        self.catalog_search(query, filter, Some(token)).await
    }
    pub(crate) async fn catalog_search(
        &self,
        query: &str,
        filter: Filter,
        token: Option<&str>,
    ) -> Result<Feed, String> {
        if query.is_empty() || query.len() > 512 || query.chars().any(char::is_control) {
            return Err("Некорректный запрос".into());
        }
        let account = self.session_generation();
        let mut payload = json!({"query":query});
        if let Some(params) = filter.params() {
            payload["params"] = json!(params)
        }
        if let Some(token) = token {
            payload["continuation"] = json!(token)
        }
        let data = self.request_for_session("search", payload, account).await?;
        let auth = self.authenticated().await;
        if account != self.session_generation() {
            return Err("Сессия изменилась".into());
        }
        let mut feed = model::search_feed(&data, auth);
        // Never leak a search continuation into browse. Keep its query/filter.
        let root = data
            .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content")
            .unwrap_or(&data);
        feed.continuation = model::continuation(root)
            .filter(|s| Some(s.as_str()) != token)
            .map(|s| json!({"search":s,"query":query,"filter":filter}));
        Ok(feed)
    }
}

#[test]
fn filters_are_explicit_and_unknown_values_fail() {
    assert!(Filter::All.params().is_none());
    assert_ne!(Filter::Songs.params(), Filter::Albums.params());
    assert_ne!(Filter::Artists.params(), Filter::Albums.params());
    assert!(serde_json::from_str::<Filter>("\"uploads\"").is_err());
}

#[tokio::test]
#[ignore = "Optional anonymous public catalog metadata check; never downloads audio"]
async fn public_catalog_filters_and_browse_targets() {
    let profile = tempfile::tempdir().unwrap();
    let api = Api::new(profile.path().to_path_buf()).unwrap();
    assert!(!api.authenticated().await);
    for (filter, kind) in [
        (Filter::All, None),
        (Filter::Songs, Some("song")),
        (Filter::Albums, Some("album")),
        (Filter::Artists, Some("artist")),
        (Filter::Playlists, Some("playlist")),
    ] {
        let feed = api.search_filtered("Bach".into(), filter).await.unwrap();
        let items: Vec<_> = feed.sections.iter().flat_map(|s| &s.items).collect();
        assert!(!items.is_empty(), "empty {filter:?} catalog");
        if let Some(kind) = kind {
            assert!(
                items.iter().any(|i| i.kind == kind),
                "missing {kind} result"
            )
        }
        eprintln!(
            "anonymous catalog {filter:?}: {} metadata results",
            items.len()
        );
        if filter == Filter::Albums || filter == Filter::Artists {
            let item = items
                .iter()
                .find(|i| Some(i.kind.as_str()) == kind)
                .unwrap();
            let page = api.browse(item.endpoint.clone()).await.unwrap();
            assert!(!page.sections.is_empty(), "empty browse page");
        }
    }
}

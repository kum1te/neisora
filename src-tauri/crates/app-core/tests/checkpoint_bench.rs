//! Run with cargo test --release -p neisora-core --test checkpoint_bench -- --ignored --nocapture
use neisora_core::{model::Queue, session::Session};
use serde_json::{json, Value};
use std::{sync::Arc, time::Instant};

#[tokio::test]
#[ignore = "manual checkpoint comparison on a disposable profile"]
async fn finite_queue_track_changes() {
    for count in [100, 500, 2000] {
        let dir = tempfile::tempdir().unwrap();
        let store = Session::new(dir.path().into());
        let items: Vec<_> = (0..count)
            .map(|i| {
                json!({
                    "id":format!("{i:011}"),"title":"Synthetic track","subtitle":"Artist",
                    "image":"","kind":"song","duration":"3:20","endpoint":{},
                    "play":null,"manual":false,"selected":false
                })
            })
            .collect();
        let mut queue: Arc<Queue> = Arc::new(
            serde_json::from_value(json!({
                "title":"Playlist","items":items,"context":{},"selected":0,"dynamic":false
            }))
            .unwrap(),
        );
        store.save_native(&queue, 0, 0.0, 200.0).await.unwrap();
        let mut times = Vec::new();
        for index in 1..=21 {
            Arc::make_mut(&mut queue).selected = index;
            let start = Instant::now();
            store.save_native(&queue, index, 1.0, 200.0).await.unwrap();
            times.push(start.elapsed());
        }
        times.sort();
        let restored: Value =
            serde_json::from_str(&Session::new(dir.path().into()).read().await.unwrap()).unwrap();
        assert_eq!(restored["queue"]["selected"], 21);
        let size = |name| {
            dir.path()
                .join(name)
                .metadata()
                .map(|m| m.len())
                .unwrap_or_default()
        };
        println!(
            "{count} tracks, median {:?}, queue {} bytes, position {} bytes",
            times[10],
            size("playback-session.json"),
            size("playback-position.json")
        );
    }
}

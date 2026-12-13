//! Local opt-in totals. This worker never feeds YouTube's listening reporter.
use super::{state, Item};
use rusqlite::{params, Connection, Result};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, SyncSender},
        Arc,
    },
    time::Instant,
};

enum Event {
    Sample(Instant, f64, bool, f64, Option<Item>),
    Control(String, u32),
    Genre(u64, String, String),
    Stop(std::sync::mpsc::Sender<()>),
}

pub struct Stats {
    tx: SyncSender<Event>,
    active: Arc<AtomicBool>,
    last: std::sync::atomic::AtomicU64,
}

#[derive(Default)]
struct Progress {
    last: Option<(Instant, f64)>,
    heard: f64,
    pending: f64,
    counted: bool,
}

impl Progress {
    fn qualifies(&self, duration: f64) -> bool {
        let minimum = if duration > 0. {
            30f64.min(duration / 2.)
        } else {
            30.
        };
        self.heard >= minimum
    }

    fn add(&mut self, now: Instant, pos: f64, playing: bool) {
        let before = self.last.take();
        if !playing || !pos.is_finite() {
            return;
        }
        self.last = Some((now, pos));
        let Some((then, old)) = before else { return };
        let dt = now.saturating_duration_since(then).as_secs_f64();
        let delta = pos - old;
        if dt <= 2. && delta > 0. && delta <= dt + 0.35 {
            let heard = dt.min(delta);
            self.heard += heard;
            self.pending += heard;
        }
    }
}

fn schema(db: &Connection) -> Result<()> {
    db.execute_batch("PRAGMA secure_delete=ON;
        CREATE TABLE IF NOT EXISTS totals(day TEXT,hour INTEGER,id TEXT,title TEXT,artist TEXT,seconds REAL,plays INTEGER,PRIMARY KEY(day,hour,id));
        CREATE TABLE IF NOT EXISTS preference(id INTEGER PRIMARY KEY,enabled INTEGER);
        CREATE TABLE IF NOT EXISTS genres(id TEXT PRIMARY KEY,genre TEXT);")?;
    // Keep RC4's schema readable on rollback. Its zero-play buckets include
    // skips. RC5 intervals after an hour rollover are already qualified.
    db.execute_batch("CREATE TABLE IF NOT EXISTS qualified_totals(day TEXT,hour INTEGER,id TEXT,title TEXT,artist TEXT,seconds REAL,plays INTEGER,PRIMARY KEY(day,hour,id));
        CREATE TEMP VIEW IF NOT EXISTS counted_totals AS
        SELECT * FROM totals WHERE plays>0 UNION ALL SELECT * FROM qualified_totals;")
}

fn summary(db: &Connection, days: u32) -> Result<Value> {
    let since = format!("-{} days", days.saturating_sub(1));
    let (seconds,plays,tracks):(f64,i64,i64)=db.query_row(
        "SELECT coalesce(sum(seconds),0.0),coalesce(sum(plays),0),count(distinct id) FROM counted_totals WHERE day>=date('now','localtime',?1)",
        [&since],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    fn rows(db: &Connection, sql: &str, since: &str) -> Result<Vec<Value>> {
        let mut stmt = db.prepare(sql)?;
        let rows=stmt.query_map([since],|r|Ok(json!({"label":r.get::<_,String>(0)?,"seconds":r.get::<_,f64>(1)?,"plays":r.get::<_,i64>(2)?})))?;
        rows.collect()
    }
    let top = |key: &str| {
        rows(db,&format!("SELECT {key},sum(seconds),sum(plays) FROM counted_totals LEFT JOIN genres USING(id) WHERE day>=date('now','localtime',?1) AND {key}!='' GROUP BY {key} ORDER BY 2 DESC,1 LIMIT 5"),&since)
    };
    let tracks_top=rows(db,"SELECT title,sum(seconds),sum(plays) FROM counted_totals WHERE day>=date('now','localtime',?1) GROUP BY id ORDER BY 2 DESC,1 LIMIT 5",&since)?;
    let bins = if days == 1 {
        24
    } else if days == 365 {
        12
    } else {
        days
    };
    let chart=rows(db,&format!("SELECT CAST(CASE WHEN {days}=1 THEN hour ELSE min({bins}-1,CAST((julianday(day)-julianday(date('now','localtime',?1)))*{bins}/{days} AS INTEGER)) END AS TEXT) AS bucket,sum(seconds),sum(plays) FROM counted_totals WHERE day>=date('now','localtime',?1) GROUP BY bucket"),&since)?;
    Ok(
        json!({"days":days,"seconds":seconds,"plays":plays,"tracks":tracks,"artists":top("artist")?,"genres":top("genre")?,"favorites":tracks_top,"chart":chart,"bins":bins}),
    )
}

struct Worker {
    db: Connection,
    current: Option<Item>,
    progress: Progress,
    days: u32,
    epoch: u64,
    duration: f64,
    enabled: bool,
    visible: bool,
}
impl Worker {
    fn display(&self) -> Result<()> {
        if self.visible {
            let totals = if self.enabled {
                summary(&self.db, self.days)?
            } else {
                Value::Null
            };
            state(json!({"statsEnabled":self.enabled,"statistics":totals,"statsError":false}));
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        let Some(item) = &self.current else {
            return Ok(());
        };
        let p = &mut self.progress;
        if p.pending <= 0. {
            return Ok(());
        }
        // A pause keeps pending time in memory. A new generation discards it.
        if !p.counted && !p.qualifies(self.duration) {
            return Ok(());
        }
        let play = !p.counted;
        let artist = if item.source.as_deref() == Some("local")
            && item.album.as_deref() == Some(item.subtitle.as_str())
        {
            ""
        } else {
            neisora_core::lyrics::performer(&item.subtitle)
        };
        self.db.execute("INSERT INTO qualified_totals VALUES(date('now','localtime'),CAST(strftime('%H','now','localtime') AS INTEGER),?1,?2,?3,?4,?5)
            ON CONFLICT(day,hour,id) DO UPDATE SET seconds=seconds+excluded.seconds,plays=plays+excluded.plays",
            params![item.id,item.title,artist,p.pending,play])?;
        p.pending = 0.;
        p.counted |= play;
        self.display()
    }
}
impl Stats {
    pub fn new(
        dir: PathBuf,
        local: Arc<neisora_core::local_music::LocalMusic>,
        runtime: tokio::runtime::Handle,
    ) -> Self {
        let (tx, rx) = sync_channel(128);
        let active = Arc::new(AtomicBool::new(false));
        let flag = active.clone();
        let sender = tx.clone();
        std::thread::spawn(move || {
            let path = dir.join("statistics.sqlite");
            let Ok(db) = Connection::open(path) else {
                return;
            };
            if schema(&db).is_err() {
                return;
            }
            let enabled = db
                .query_row("SELECT enabled FROM preference WHERE id=1", [], |row| {
                    row.get::<_, i32>(0)
                })
                .unwrap_or(0)
                == 1;
            flag.store(enabled, Ordering::Release);
            let mut w = Worker {
                db,
                current: None,
                progress: Progress::default(),
                days: 7,
                epoch: 0,
                duration: 0.,
                enabled,
                visible: false,
            };
            let mut genre_task: Option<tokio::task::JoinHandle<()>> = None;
            let mut looked = false;
            while let Ok(event) = rx.recv() {
                if let Event::Stop(done) = event {
                    let _ = w.flush();
                    let _ = done.send(());
                    break;
                }
                let result = (|| -> Result<()> {
                    match event {
                        Event::Control(cmd, days) => {
                            if cmd == "reset" {
                                w.visible = false;
                                if let Some(task) = genre_task.take() {
                                    task.abort()
                                }
                                w.epoch += 1;
                                w.flush()?;
                                w.current = None;
                                w.progress = Progress::default();
                                return Ok(());
                            }
                            if cmd == "hide" {
                                w.visible = false;
                                return Ok(());
                            }
                            w.visible = true;
                            w.days = days;
                            if ["enable", "disable", "clear"].contains(&cmd.as_str()) {
                                if cmd != "clear" {
                                    w.flush()?;
                                }
                                if let Some(task) = genre_task.take() {
                                    task.abort()
                                }
                                w.epoch += 1;
                                if cmd == "clear" {
                                    w.db.execute_batch(
                                        "BEGIN; DELETE FROM totals; DELETE FROM qualified_totals; DELETE FROM genres; COMMIT;",
                                    )?;
                                } else {
                                    let enabled = cmd == "enable";
                                    w.db.execute(
                                        "INSERT OR REPLACE INTO preference VALUES(1,?1)",
                                        [enabled],
                                    )?;
                                    w.enabled = enabled;
                                    flag.store(enabled, Ordering::Release);
                                }
                                w.progress = Progress::default();
                                looked = false;
                            } else {
                                w.flush()?;
                            }
                            w.display()?;
                        }
                        Event::Sample(now, pos, playing, duration, item) if w.enabled => {
                            if let Some(item) = item {
                                w.flush()?;
                                w.current = Some(item);
                                w.progress = Progress::default();
                                looked = false;
                            }
                            w.duration = duration;
                            w.progress.add(now, pos, playing);
                            if !playing
                                || (!w.progress.counted && w.progress.qualifies(duration))
                                || (w.progress.counted
                                    && w.progress.pending >= if w.visible { 2. } else { 10. })
                            {
                                w.flush()?;
                            }
                            if !looked && w.progress.counted {
                                looked = true;
                                if let Some(item) = w.current.as_ref() {
                                    if !w.db.query_row(
                                        "SELECT EXISTS(SELECT 1 FROM genres WHERE id=?1)",
                                        [&item.id],
                                        |r| r.get::<_, bool>(0),
                                    )? {
                                        let epoch = w.epoch;
                                        let item = item.clone();
                                        let tx = sender.clone();
                                        let local = local.clone();
                                        if let Some(task) = genre_task.take() {
                                            task.abort()
                                        }
                                        genre_task = Some(runtime.spawn(async move {
                                            let id = item.id.clone();
                                            let genre = if item.source.as_deref() == Some("local") {
                                                let track = id.clone();
                                                tokio::task::spawn_blocking(move || {
                                                    local.genre(&track)
                                                })
                                                .await
                                                .ok()
                                                .flatten()
                                            } else {
                                                neisora_core::catalog::genre(&item, duration).await
                                            };
                                            if let Some(v) = genre {
                                                let _ = tx.try_send(Event::Genre(epoch, id, v));
                                            }
                                        }));
                                    }
                                }
                            }
                        }
                        Event::Genre(epoch, id, genre) if w.enabled && epoch == w.epoch => {
                            w.db.execute(
                                "INSERT OR REPLACE INTO genres VALUES(?1,?2)",
                                params![id, genre],
                            )?;
                            w.display()?;
                        }
                        _ => {}
                    }
                    Ok(())
                })();
                if result.is_err() {
                    state(json!({"statsError":true}));
                }
            }
        });
        Self {
            tx,
            active,
            last: std::sync::atomic::AtomicU64::new(u64::MAX),
        }
    }
    pub fn sample(&self, gen: u64, item: &Item, v: &neisora_player::player::PlayerState) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        let changed = self.last.load(Ordering::Relaxed) != gen;
        let playing = v.active && !v.paused && !v.buffering;
        if self
            .tx
            .try_send(Event::Sample(
                Instant::now(),
                v.position,
                playing,
                v.duration,
                changed.then(|| item.clone()),
            ))
            .is_ok()
        {
            self.last.store(gen, Ordering::Relaxed);
        }
    }
    pub fn control(&self, cmd: &str, days: u32) {
        if cmd == "reset" {
            self.last.store(u64::MAX, Ordering::Relaxed);
        }
        if self.tx.try_send(Event::Control(cmd.into(), days)).is_err() {
            state(json!({"statsError":true}));
        }
    }
    pub fn stop(&self) {
        let (tx, rx) = std::sync::mpsc::channel();
        if self.tx.try_send(Event::Stop(tx)).is_ok() {
            let _ = rx.recv_timeout(std::time::Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn movement_only() {
        let mut p = Progress::default();
        let t = Instant::now();
        for (n, pos, playing) in [
            (0, 0., true),
            (1, 1., true),
            (2, 90., true),
            (3, 91., false),
            (4, 95., true),
            (10, 100., true),
        ] {
            p.add(t + std::time::Duration::from_secs(n), pos, playing);
        }
        assert_eq!(p.heard, 1.);
    }
    #[test]
    fn plays_cross_threshold_once_for_short_tracks() {
        let db = Connection::open_in_memory().unwrap();
        schema(&db).unwrap();
        let item:Item=serde_json::from_value(json!({"id":"abcdefghijk","title":"Test","subtitle":"Song • Test Artist","duration":"0:20","image":"","endpoint":{},"kind":"song","selected":false})).unwrap();
        let mut w = Worker {
            db,
            current: Some(item),
            progress: Progress::default(),
            days: 1,
            epoch: 0,
            duration: 20.,
            enabled: true,
            visible: false,
        };
        let now = Instant::now();
        w.duration = 180.;
        for sec in 0..=29 {
            w.progress
                .add(now + std::time::Duration::from_secs(sec), sec as f64, true);
            w.flush().unwrap();
            let report = summary(&w.db, 1).unwrap();
            assert_eq!(report["tracks"], 0);
            assert_eq!(report["seconds"], 0.);
            for key in ["artists", "favorites", "genres", "chart"] {
                assert_eq!(report[key], json!([]));
            }
        }
        w.progress = Progress::default();
        w.duration = 20.;
        for sec in 0..=19 {
            w.progress
                .add(now + std::time::Duration::from_secs(sec), sec as f64, true);
            w.flush().unwrap();
            let report = summary(&w.db, 1).unwrap();
            assert_eq!(report["plays"], i64::from(sec >= 10));
            assert_eq!(report["tracks"], i64::from(sec >= 10));
            assert_eq!(report["seconds"], if sec >= 10 { sec as f64 } else { 0. });
        }
        let report = summary(&w.db, 7).unwrap();
        assert_eq!(report["artists"][0]["label"], "Test Artist");
        assert_eq!(report["seconds"], 19.0);
    }
    #[test]
    fn threshold_is_inclusive_and_legacy_previews_are_hidden() {
        let mut p = Progress::default();
        p.heard = 29.99;
        assert!(!p.qualifies(0.) && !p.qualifies(180.));
        p.heard = 30.;
        assert!(p.qualifies(0.) && p.qualifies(180.));
        let db = Connection::open_in_memory().unwrap();
        schema(&db).unwrap();
        db.execute_batch(
            "INSERT INTO totals VALUES(date('now','localtime'),3,'skip','Preview','Artist',1,0);
            INSERT INTO totals VALUES(date('now','localtime'),3,'heard','Song','Artist',35,1);
            INSERT INTO qualified_totals VALUES(date('now','localtime'),4,'heard','Song','Artist',8,0);",
        )
        .unwrap();
        let report = summary(&db, 1).unwrap();
        assert_eq!(report["tracks"], 1);
        assert_eq!(report["seconds"], 43.);
    }

    #[test]
    fn totals_across_periods() {
        let db = Connection::open_in_memory().unwrap();
        schema(&db).unwrap();
        for delta in [0, 2, 15, 80, 400] {
            db.execute("INSERT INTO totals VALUES(date('now','localtime',?1),3,'id','Title','Artist',60,1)",[format!("-{delta} days")]).unwrap();
        }
        for (d, n) in [(1, 1), (7, 2), (30, 3), (365, 4)] {
            let v = summary(&db, d).unwrap();
            assert_eq!(v["plays"], n);
            assert_eq!(v["tracks"], 1);
            assert_eq!(v["artists"][0]["label"], "Artist");
            assert!(v["genres"].as_array().unwrap().is_empty());
        }
    }
}

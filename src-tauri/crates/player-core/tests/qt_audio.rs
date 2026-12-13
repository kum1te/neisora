//! Run only via tools/qt-audio-check.sh against its disposable server.
#![cfg(all(target_os = "linux", feature = "native-mpv"))]
use neisora_player::{api::Api, player_events::PlayerEvent, sleep_timer::SleepTimer, Player};
use std::{path::PathBuf, sync::Arc, time::Duration};

#[tokio::test]
#[ignore = "requires tools/qt-audio-check.sh and private PulseAudio"]
async fn hotplug_during_playback() {
    let root = PathBuf::from(std::env::var_os("NEISORA_AUDIO_FIXTURE").unwrap());
    assert!(
        root.starts_with("/tmp")
            && root
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("neisora-audio-")
    );
    let server = format!("unix:{}", root.join("pulse.sock").display());
    assert_eq!(std::env::var("PULSE_SERVER").unwrap(), server);
    assert_eq!(std::env::var("VESPER_MPV_AO").unwrap(), "pulse");
    let pactl = |args: &[&str]| {
        let result = std::process::Command::new("pactl")
            .arg("--server")
            .arg(&server)
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success());
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    };
    let add = || pactl(&["load-module", "module-null-sink", "sink_name=neisora_usb"]);
    let mut module = add();
    let dir = root.join("profile");
    let player = Player::new(
        dir.clone(),
        Arc::new(SleepTimer::default()),
        Api::new(dir.clone()).unwrap(),
    );
    let mut rx = player.events.take_receiver().unwrap();
    let output = player.audio_outputs().await.unwrap();
    let name = "pulse/neisora_usb";
    assert!(
        output.devices.iter().any(|d| d.name == name),
        "expected private USB sink"
    );
    assert_eq!(
        player.set_audio_output(name.into()).await.unwrap().selected,
        name
    );
    player
        .play_local(
            format!("local:{}", "a".repeat(40)),
            root.join("silent.wav"),
            0.,
            false,
        )
        .await
        .unwrap();
    let generation = player.generation();
    for _ in 0..3 {
        for plugged in [false, true] {
            while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(5), rx.recv()).await
            {
            }
            if plugged {
                module = add()
            } else {
                pactl(&["unload-module", &module]);
            }
            tokio::time::timeout(Duration::from_secs(4), async {
                while let Some(event) = rx.recv().await {
                    if matches!(event, PlayerEvent::AudioDevicesChanged) {
                        let s = player.reconcile_audio().await.unwrap();
                        if s.fallback != plugged {
                            assert_eq!(s.preferred, name);
                            assert_eq!(s.selected, if plugged { name } else { "auto" });
                            return;
                        }
                    }
                }
                panic!("event channel closed");
            })
            .await
            .expect("hotplug did not reconcile");
            if !plugged {
                assert!(player.set_audio_output(name.into()).await.is_err());
            }
            assert_eq!(
                neisora_player::audio_output::Output::new(dir.clone())
                    .preferred()
                    .await,
                name
            );
            assert_eq!(player.generation(), generation);
        }
    }
    let before = player.snapshot().await.position;
    tokio::time::sleep(Duration::from_millis(850)).await;
    let after = player.snapshot().await;
    assert!(after.active && !after.paused && after.position > before);
    let sinks = pactl(&["list", "short", "sinks"]);
    let selected = sinks
        .lines()
        .find(|line| line.contains("neisora_usb"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    assert!(pactl(&["list", "short", "sink-inputs"])
        .lines()
        .any(|s| s.split_whitespace().nth(1) == Some(selected)));
    player.shutdown().await;
    assert!(player.audio_outputs().await.is_err());
    assert!(!neisora_player::mpv_ipc::endpoint(&dir).exists());
}

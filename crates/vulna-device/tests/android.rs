#![cfg(unix)]
//! A real Android device or emulator, when adb sees exactly one and scrcpy
//! is installed. Without them the test says so and passes.

use std::{process::Command, time::Duration};

use vulna_device::{
    BrowserState, CLIP_TYPE, Device, DeviceCommand, DeviceOptions, DeviceSource, Pick,
    StartAndroidRequest, StreamItem,
    android::{self, Tools},
    types::MouseAction,
    video::CLIP_MAGIC,
};

async fn until(what: &str, mut check: impl FnMut() -> bool) {
    for _ in 0..150 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

#[tokio::test(flavor = "multi_thread")]
async fn mirrors_records_and_stops_a_real_device() {
    let tools = android::find_adb(None).zip(android::find_server(None));
    let Some((adb, server)) = tools else {
        eprintln!("no adb or scrcpy installed; skipping");
        return;
    };
    let ready = android::devices(&adb).await.map_or(0, |all| {
        all.into_iter().filter(|d| d.state == "device").count()
    });
    if ready != 1 {
        eprintln!("adb sees {ready} ready devices, not one; skipping");
        return;
    }
    let device = Device::new(DeviceOptions {
        android: Some(Tools {
            adb: adb.clone(),
            server,
        }),
        ..DeviceOptions::default()
    });
    let mut frames = device.frames();
    let status = device
        .start_android(StartAndroidRequest {
            serial: None,
            url: None,
        })
        .await
        .unwrap();
    assert_eq!(status.source, Some(DeviceSource::Android));
    assert_eq!(status.browser, BrowserState::Running);
    let serial = status.android.serial.clone().unwrap();

    // The configuration comes first, then a key frame.
    let first = tokio::time::timeout(Duration::from_secs(10), frames.recv())
        .await
        .expect("the screen within 10 s")
        .unwrap();
    let StreamItem::Config(config) = first else {
        panic!("a configuration first, got {first:?}");
    };
    assert!(config.codec.starts_with("avc1."));
    until("the screen's size", || device.status().viewport.is_some()).await;

    // A tap and a swipe, then Home, so the screen changes.
    for action in [MouseAction::Down, MouseAction::Move, MouseAction::Up] {
        device
            .command(DeviceCommand::Mouse {
                action,
                x: 100.0,
                y: 300.0,
                button: None,
                click_count: None,
                modifiers: None,
                delta_x: None,
                delta_y: None,
            })
            .await
            .unwrap();
    }
    device.command(DeviceCommand::Back).await.unwrap();
    until("a few frames", || device.status().recording.frames > 2).await;

    let moment = device
        .moment(u64::MAX, Pick::At)
        .expect("a recorded moment");
    assert_eq!(moment.mime, CLIP_TYPE);
    assert!(moment.data.starts_with(CLIP_MAGIC));

    let status = device.stop().await;
    assert_eq!(status.browser, BrowserState::Stopped);
    let forwards = Command::new(&adb)
        .args(["-s", &serial, "forward", "--list"])
        .output()
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&forwards.stdout).contains("scrcpy"),
        "the forward is gone"
    );
}

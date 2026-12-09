#![cfg(unix)]
//! A real headless Chromium, when one is installed (Playwright's, or
//! `VULNA_CHROMIUM`). Without one the test says so and passes.

use std::{sync::Arc, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use vulna_device::{
    BrowserState, Device, DeviceCommand, Pick, StartBrowserRequest, Viewport,
    types::{MouseAction, MouseButton},
};

const PAGE: &str = "<!doctype html><meta name=viewport content='width=device-width'>\
<body style='margin:0'><button id=b style='width:100%;height:200px;font-size:40px' \
onclick=\"this.textContent='clicked';document.title='clicked'\">tap</button>\
<p id=ua></p><script>ua.textContent=navigator.userAgent</script></body>";

/// Serves `PAGE` on every path.
async fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut buf = [0; 4096];
                let _ = stream.read(&mut buf).await;
                let res = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{PAGE}",
                    PAGE.len()
                );
                let _ = stream.write_all(res.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}")
}

async fn until(what: &str, mut check: impl FnMut() -> bool) {
    for _ in 0..100 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

fn chromium_processes(profile_marker: &str) -> usize {
    let out = std::process::Command::new("pgrep")
        .args(["-f", profile_marker])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).lines().count()
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_records_and_stops_a_real_chromium() {
    let configured = std::env::var_os("VULNA_CHROMIUM").map(std::path::PathBuf::from);
    let Some(chromium) = vulna_device::chromium::find(configured.as_deref()) else {
        eprintln!("no Chromium installed; skipping");
        return;
    };
    let base = serve().await;
    let device: Arc<Device> = Device::new(Some(chromium), false);
    let mut frames = device.frames();
    let phone = Viewport {
        width: 390,
        height: 844,
        scale: 2.0,
        mobile: true,
    };
    let status = device
        .start(StartBrowserRequest {
            url: Some(format!("{base}/first")),
            viewport: phone,
        })
        .await
        .unwrap();
    assert_eq!(status.browser, BrowserState::Running);
    assert!(chromium_processes("vulna-chromium-") > 0, "Chromium runs");

    let first = tokio::time::timeout(Duration::from_secs(10), frames.recv())
        .await
        .expect("a frame within 10 s")
        .unwrap();
    assert!(first.jpeg.starts_with(&[0xFF, 0xD8]), "a JPEG");
    until("the first page's address", || {
        device.status().url.as_deref() == Some(&format!("{base}/first"))
    })
    .await;

    // A tap on the button repaints the screen.
    let painted = device.latest_frame().unwrap().at_ms;
    for action in [MouseAction::Down, MouseAction::Up] {
        device
            .command(DeviceCommand::Mouse {
                action,
                x: 100.0,
                y: 100.0,
                button: Some(MouseButton::Left),
                click_count: Some(1),
                modifiers: None,
                delta_x: None,
                delta_y: None,
            })
            .await
            .unwrap();
    }
    until("a frame after the tap", || {
        device.latest_frame().is_some_and(|f| f.at_ms > painted)
    })
    .await;
    let after = device.latest_frame().unwrap();
    assert_eq!(
        device.frame(after.at_ms, Pick::At).unwrap().at_ms,
        after.at_ms
    );
    assert!(device.frame(painted, Pick::Next).is_some());

    device
        .command(DeviceCommand::Navigate {
            url: format!("{base}/second"),
        })
        .await
        .unwrap();
    until("the second page's address", || {
        device.status().url.as_deref() == Some(&format!("{base}/second"))
    })
    .await;
    device.command(DeviceCommand::Back).await.unwrap();
    until("back on the first page", || {
        device.status().url.as_deref() == Some(&format!("{base}/first"))
    })
    .await;

    let desktop = Viewport {
        width: 1024,
        height: 700,
        scale: 1.0,
        mobile: false,
    };
    device
        .command(DeviceCommand::Viewport { viewport: desktop })
        .await
        .unwrap();
    assert_eq!(device.status().viewport, Some(desktop));

    let status = device.stop().await;
    assert_eq!(status.browser, BrowserState::Stopped);
    assert!(
        status.recording.frames > 0,
        "the recording outlives the browser"
    );
    until("Chromium to exit", || {
        chromium_processes("vulna-chromium-") == 0
    })
    .await;
}

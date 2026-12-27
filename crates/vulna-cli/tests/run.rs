//! `vulna run` end to end: the release-shaped binary, a stub upstream and
//! real child commands.
#![cfg(unix)]

use std::{
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

use serde_json::Value;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(name: &str) -> TempDir {
    let dir = std::env::temp_dir().join(format!("vulna-run-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

/// An upstream that answers every request with a small JSON body.
fn upstream() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });
    format!("http://{addr}")
}

fn answer(stream: TcpStream) {
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        let mut length = 0;
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap_or(0);
            }
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        let reply = br#"{"ok":true,"items":[1,2,3]}"#;
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
            reply.len()
        );
        let stream = reader.get_mut();
        if stream.write_all(head.as_bytes()).is_err() || stream.write_all(reply).is_err() {
            return;
        }
    }
}

fn vulna(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vulna"));
    command
        .current_dir(dir)
        .args(["run", "-q", "-p", "0", "--panel-port", "0"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    strip_vulna_env(&mut command);
    command
}

/// Keeps the developer's own `VULNA_*` settings out of the tests.
fn strip_vulna_env(command: &mut Command) {
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("VULNA_") {
            command.env_remove(key);
        }
    }
}

/// Waits for `child` to exit, killing it after `limit`.
fn wait(child: &mut Child, limit: Duration) -> ExitStatus {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("vulna did not exit within {limit:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn run(dir: &Path, args: &[&str]) -> (i32, String) {
    let mut child = vulna(dir, args).spawn().unwrap();
    let status = wait(&mut child, Duration::from_secs(30));
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    (status.code().expect("exited on its own"), stderr)
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn report_ends_with_the_run(path: &Path) -> bool {
    let report = json(path);
    report["plays"]
        .as_array()
        .unwrap()
        .iter()
        .chain(report["timeline"].as_array().unwrap())
        .all(|s| s["end_ms"].is_u64())
}

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[test]
fn runs_the_command_through_the_scenario_and_reports() {
    let dir = temp_dir("command");
    let up = upstream();
    let script = r#"
        for i in 1 2 3; do curl -s -o /dev/null "$VULNA_PROXY_URL/api/items/$i?token=secret"; done
        curl -sf "$VULNA_PANEL_URL/api/status" > /dev/null || exit 9
        exit 3
    "#;
    let (code, stderr) = run(
        &dir.0,
        &[
            "-t",
            &up,
            "--scenario",
            "preset:bad-deploy",
            "--report",
            "out/report.json",
            "--report",
            "out/report.md",
            "--report",
            "junit:out/junit",
            "--report",
            "out/run.har",
            "--",
            "sh",
            "-c",
            script,
        ],
    );
    assert_eq!(code, 3, "the command's code: {stderr}");
    assert!(
        stderr.contains("vulna: ready, playing preset:bad-deploy, proxy http://127.0.0.1:"),
        "{stderr}"
    );
    assert!(
        report_ends_with_the_run(&dir.0.join("out/report.json")),
        "the timeline closes when the run ends"
    );

    let report = json(&dir.0.join("out/report.json"));
    assert_eq!(report["report_version"], 1);
    let totals = &report["totals"];
    assert_eq!(totals["requests"], 3, "{report:#}");
    // The first 10 s of bad-deploy answer 503.
    assert_eq!(totals["failed"], 3);
    assert_eq!(totals["statuses"][0]["status"], 503);
    assert_eq!(report["endpoints"][0]["route"], "/api/items/:id");
    assert_eq!(report["timeline"][0]["scenario"], "preset:bad-deploy");
    assert_eq!(report["timeline"][0]["fired"], 3);
    let run = &report["run"];
    assert_eq!(run["scenario"], "preset:bad-deploy");
    assert_eq!(run["ended_by"], "command");
    assert_eq!(run["command"]["code"], 3);
    assert_eq!(run["exit_code"], 3);
    assert_eq!(run["har"], "out/run.har");
    assert!(!report.to_string().contains("secret"));

    let md = std::fs::read_to_string(dir.0.join("out/report.md")).unwrap();
    assert!(md.starts_with("## Vulna report"), "{md}");
    assert!(md.contains("The command exited with 3."), "{md}");
    let xml = std::fs::read_to_string(dir.0.join("out/junit")).unwrap();
    assert!(xml.starts_with("<?xml"), "{xml}");
    let har = json(&dir.0.join("out/run.har"));
    assert_eq!(har["log"]["entries"].as_array().unwrap().len(), 3);
}

#[test]
fn checks_decide_the_exit_code_when_the_command_passes() {
    let dir = temp_dir("checks");
    let up = upstream();
    let curl = "curl -s -o /dev/null \"$VULNA_PROXY_URL/x\"";
    let (code, stderr) = run(
        &dir.0,
        &[
            "-t",
            &up,
            "-s",
            "preset:bad-deploy",
            "--expect",
            "requests>=1",
            "--expect",
            "failed<=0",
            "-r",
            "r.json",
            "--",
            "sh",
            "-c",
            curl,
        ],
    );
    assert_eq!(code, 69, "{stderr}");
    assert!(
        stderr.contains("vulna: expected failed<=0, got 1"),
        "{stderr}"
    );
    let report = json(&dir.0.join("r.json"));
    let checks = &report["run"]["checks"];
    assert_eq!(checks[0]["passed"], true);
    assert_eq!(checks[1]["passed"], false);
    assert_eq!(report["run"]["exit_code"], 69);

    let (code, _) = run(
        &dir.0,
        &[
            "-t",
            &up,
            "-s",
            "preset:bad-deploy",
            "--expect",
            "scenario_fired>=1",
            "--",
            "sh",
            "-c",
            curl,
        ],
    );
    assert_eq!(code, 0);
}

#[test]
fn without_a_command_the_scenario_plays_once() {
    let dir = temp_dir("scenario");
    let up = upstream();
    std::fs::write(
        dir.0.join("vulna.toml"),
        r#"
[[scenario]]
id = "blip"
loop = true

[[scenario.block]]
name = "slow"
track = "network"
start_ms = 0
duration_ms = 300
module = "latency"
delay_ms = 10

[[scenario.block]]
track = "api"
start_ms = 300
duration_ms = 300
module = "error"
status = 500
"#,
    )
    .unwrap();
    let before = std::fs::read(dir.0.join("vulna.toml")).unwrap();
    let started = Instant::now();
    let (code, stderr) = run(&dir.0, &["-t", &up, "-s", "blip", "-r", "r.json"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "a looping scenario still plays once"
    );
    let report = json(&dir.0.join("r.json"));
    assert_eq!(report["run"]["ended_by"], "scenario");
    assert_eq!(report["run"]["command"], Value::Null);
    let spans = report["timeline"].as_array().unwrap();
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[0]["name"], "slow");
    assert_eq!(spans[1]["module"], "error");
    assert!(spans.iter().all(|s| s["end_ms"].is_u64()));
    assert_eq!(report["plays"][0]["passes"], 0);
    assert_eq!(
        std::fs::read(dir.0.join("vulna.toml")).unwrap(),
        before,
        "a run never writes the config"
    );
}

#[test]
fn the_ready_file_says_where_to_send_traffic() {
    let dir = temp_dir("ready");
    let up = upstream();
    let ready = dir.0.join("state/ready.json");
    std::fs::create_dir_all(ready.parent().unwrap()).unwrap();
    std::fs::write(&ready, "stale").unwrap();
    let mut child = vulna(
        &dir.0,
        &[
            "-t",
            &up,
            "--duration",
            "1500ms",
            "--ready-file",
            "state/ready.json",
            "-r",
            "r.json",
        ],
    )
    .spawn()
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let info = loop {
        if let Ok(text) = std::fs::read_to_string(&ready)
            && let Ok(info) = serde_json::from_str::<Value>(&text)
        {
            break info;
        }
        assert!(Instant::now() < deadline, "no ready file");
        std::thread::sleep(Duration::from_millis(20));
    };
    let proxy = info["proxy_url"].as_str().unwrap();
    assert!(
        info["panel_url"]
            .as_str()
            .unwrap()
            .starts_with("http://127.0.0.1:")
    );
    assert_eq!(info["pid"], child.id());
    let addr = proxy.strip_prefix("http://").unwrap();
    let mut stream = TcpStream::connect(addr).unwrap();
    write!(
        stream,
        "GET /ping HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");

    let status = wait(&mut child, Duration::from_secs(15));
    assert_eq!(status.code(), Some(0));
    assert!(!ready.exists(), "removed when Vulna stops");
    let report = json(&dir.0.join("r.json"));
    assert_eq!(report["run"]["ended_by"], "duration");
    assert_eq!(report["totals"]["requests"], 1);
}

#[test]
fn sigterm_stops_the_whole_command_and_still_reports() {
    let dir = temp_dir("sigterm");
    let up = upstream();
    // The background sleep ignores SIGTERM, so only the SIGKILL after the
    // grace period ends it.
    let script = r#"
        trap '' TERM
        sleep 300 &
        echo $! > sleeper.pid
        trap - TERM
        curl -s -o /dev/null "$VULNA_PROXY_URL/x"
        wait
    "#;
    let mut child = vulna(
        &dir.0,
        &[
            "-t",
            &up,
            "-s",
            "preset:subway-tunnel",
            "--grace",
            "500ms",
            "-r",
            "r.json",
            "--",
            "sh",
            "-c",
            script,
        ],
    )
    .spawn()
    .unwrap();
    let pid_file = dir.0.join("sleeper.pid");
    let deadline = Instant::now() + Duration::from_secs(10);
    let sleeper = loop {
        if let Ok(pid) = std::fs::read_to_string(&pid_file)
            && !pid.trim().is_empty()
        {
            break pid.trim().to_owned();
        }
        assert!(Instant::now() < deadline, "the command never started");
        std::thread::sleep(Duration::from_millis(20));
    };
    std::thread::sleep(Duration::from_millis(300));
    assert!(alive(&sleeper));
    let started = Instant::now();
    Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    let status = wait(&mut child, Duration::from_secs(15));
    assert_eq!(status.code(), Some(143));
    assert!(started.elapsed() < Duration::from_secs(8));
    assert!(!alive(&sleeper), "the command's whole group is gone");
    let report = json(&dir.0.join("r.json"));
    assert_eq!(report["run"]["ended_by"], "signal");
    assert_eq!(report["run"]["exit_code"], 143);
    assert_eq!(report["totals"]["requests"], 1);
}

#[test]
fn ctrl_c_reaches_background_jobs_too() {
    let dir = temp_dir("sigint");
    let up = upstream();
    // A shell's background job ignores SIGINT, so it only goes when Vulna
    // follows up with SIGTERM, well before the default 10 s grace.
    let script = "sleep 300 & echo $! > sleeper.pid; wait";
    let mut child = vulna(
        &dir.0,
        &["-t", &up, "--duration", "60s", "--", "sh", "-c", script],
    )
    .spawn()
    .unwrap();
    let pid_file = dir.0.join("sleeper.pid");
    let deadline = Instant::now() + Duration::from_secs(10);
    let sleeper = loop {
        if let Ok(pid) = std::fs::read_to_string(&pid_file)
            && !pid.trim().is_empty()
        {
            break pid.trim().to_owned();
        }
        assert!(Instant::now() < deadline, "the command never started");
        std::thread::sleep(Duration::from_millis(20));
    };
    let started = Instant::now();
    Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    let status = wait(&mut child, Duration::from_secs(15));
    assert_eq!(status.code(), Some(130));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert!(!alive(&sleeper));
}

#[test]
fn a_signal_while_leftovers_go_still_counts() {
    let dir = temp_dir("reap-signal");
    let up = upstream();
    // The command exits at once and leaves a job that ignores SIGTERM, so
    // Vulna waits out the grace for it; Ctrl-C then ends the wait. The trap
    // is set before the fork: set inside the job, it could come after the
    // SIGTERM Vulna sends when the command exits.
    let script = "trap '' TERM; sleep 300 & echo $! > sleeper.pid; exit 0";
    let mut child = vulna(
        &dir.0,
        &[
            "-t",
            &up,
            "--duration",
            "60s",
            "--grace",
            "30s",
            "-r",
            "r.json",
            "--",
            "sh",
            "-c",
            script,
        ],
    )
    .spawn()
    .unwrap();
    let pid_file = dir.0.join("sleeper.pid");
    let deadline = Instant::now() + Duration::from_secs(10);
    let sleeper = loop {
        if let Ok(pid) = std::fs::read_to_string(&pid_file)
            && !pid.trim().is_empty()
        {
            break pid.trim().to_owned();
        }
        assert!(Instant::now() < deadline, "the command never started");
        std::thread::sleep(Duration::from_millis(20));
    };
    std::thread::sleep(Duration::from_millis(500));
    Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    let status = wait(&mut child, Duration::from_secs(15));
    assert_eq!(status.code(), Some(130));
    assert!(!alive(&sleeper));
    let report = json(&dir.0.join("r.json"));
    assert_eq!(report["run"]["ended_by"], "signal");
    assert_eq!(report["run"]["command"]["code"], 0);
}

#[test]
fn a_duration_outlasts_the_scenario() {
    let dir = temp_dir("outlast");
    let up = upstream();
    std::fs::write(
        dir.0.join("vulna.toml"),
        "[[scenario]]\nid = \"short\"\n[[scenario.block]]\ntrack = \"api\"\nstart_ms = 0\nduration_ms = 100\nmodule = \"error\"\nstatus = 500\n",
    )
    .unwrap();
    let started = Instant::now();
    let (code, stderr) = run(
        &dir.0,
        &[
            "-t",
            &up,
            "-s",
            "short",
            "--duration",
            "1500ms",
            "-r",
            "r.json",
        ],
    );
    assert_eq!(code, 0, "{stderr}");
    assert!(started.elapsed() >= Duration::from_millis(1500));
    assert_eq!(json(&dir.0.join("r.json"))["run"]["ended_by"], "duration");
}

#[test]
fn stdout_belongs_to_the_command() {
    let dir = temp_dir("stdout");
    let up = upstream();
    let output = vulna(
        &dir.0,
        &[
            "-t",
            &up,
            "--duration",
            "60s",
            "--",
            "echo",
            "{\"ok\":true}",
        ],
    )
    .stdout(Stdio::piped())
    .output()
    .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "{\"ok\":true}\n");
    assert!(String::from_utf8_lossy(&output.stderr).contains("vulna 0.1.1"));
}

#[test]
fn the_request_log_stays_out_of_the_commands_stdout() {
    let dir = temp_dir("request-log");
    let up = upstream();
    let script = r#"
        for i in 1 2 3; do curl -s -o /dev/null "$VULNA_PROXY_URL/api/items/$i"; done
        echo CMD-OUT
    "#;
    let mut command = Command::new(env!("CARGO_BIN_EXE_vulna"));
    strip_vulna_env(&mut command);
    // Without -q, so the request log is on.
    let output = command
        .current_dir(&dir.0)
        .args([
            "run",
            "-p",
            "0",
            "--panel-port",
            "0",
            "-t",
            &up,
            "-s",
            "preset:bad-deploy",
        ])
        .args(["--", "sh", "-c", script])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "CMD-OUT\n");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.matches("/api/items/").count(), 3, "{stderr}");
    assert!(stderr.contains("503"), "{stderr}");
}

#[test]
fn a_hangup_stops_the_run_like_sigterm() {
    let dir = temp_dir("sighup");
    let up = upstream();
    let mut child = vulna(
        &dir.0,
        &[
            "-t",
            &up,
            "--duration",
            "60s",
            "-r",
            "r.json",
            "--",
            "sh",
            "-c",
            "touch started; exec sleep 300",
        ],
    )
    .spawn()
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dir.0.join("started").exists() {
        assert!(Instant::now() < deadline, "the command never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    Command::new("kill")
        .args(["-HUP", &child.id().to_string()])
        .status()
        .unwrap();
    let status = wait(&mut child, Duration::from_secs(15));
    assert_eq!(status.code(), Some(129));
    assert_eq!(json(&dir.0.join("r.json"))["run"]["command"]["signal"], 1);
}

#[test]
fn a_scenario_stopped_through_the_api_is_not_its_end() {
    let dir = temp_dir("api-stop");
    let up = upstream();
    let mut child = vulna(
        &dir.0,
        &[
            "-t",
            &up,
            "-s",
            "preset:subway-tunnel",
            "--ready-file",
            "ready.json",
            "-r",
            "r.json",
        ],
    )
    .spawn()
    .unwrap();
    let ready = dir.0.join("ready.json");
    let deadline = Instant::now() + Duration::from_secs(10);
    let info = loop {
        if let Ok(text) = std::fs::read_to_string(&ready)
            && let Ok(info) = serde_json::from_str::<Value>(&text)
        {
            break info;
        }
        assert!(Instant::now() < deadline, "no ready file");
        std::thread::sleep(Duration::from_millis(20));
    };
    let addr = info["panel_url"]
        .as_str()
        .unwrap()
        .strip_prefix("http://")
        .unwrap()
        .to_owned();
    let mut stream = TcpStream::connect(&addr).unwrap();
    write!(
        stream,
        "POST /api/playback/stop HTTP/1.1\r\nhost: {addr}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let status = wait(&mut child, Duration::from_secs(15));
    assert_eq!(status.code(), Some(0));
    assert_eq!(json(&dir.0.join("r.json"))["run"]["ended_by"], "stopped");
}

#[test]
fn leftovers_of_a_finished_command_are_stopped() {
    let dir = temp_dir("leftovers");
    let up = upstream();
    let script = "sleep 300 & echo $! > sleeper.pid";
    let (code, stderr) = run(
        &dir.0,
        &["-t", &up, "--duration", "60s", "--", "sh", "-c", script],
    );
    assert_eq!(code, 0, "{stderr}");
    let sleeper = std::fs::read_to_string(dir.0.join("sleeper.pid")).unwrap();
    assert!(!alive(sleeper.trim()));
}

#[test]
fn failures_get_their_own_codes() {
    let dir = temp_dir("failures");
    let up = upstream();

    let (code, stderr) = run(
        &dir.0,
        &["-t", &up, "-s", "nope", "-r", "r.json", "--", "true"],
    );
    assert_eq!(code, 70, "{stderr}");
    assert!(stderr.contains("no scenario with id `nope`"), "{stderr}");
    assert_eq!(json(&dir.0.join("r.json"))["run"]["ended_by"], "error");

    let (code, stderr) = run(
        &dir.0,
        &["-t", &up, "-s", "preset:bad-data", "--", "./not-there"],
    );
    assert_eq!(code, 127, "{stderr}");

    let (code, _) = run(
        &dir.0,
        &[
            "-t",
            &up,
            "-s",
            "preset:bad-data",
            "--",
            "sh",
            "-c",
            "kill -9 $$",
        ],
    );
    assert_eq!(code, 137);

    let (code, stderr) = run(&dir.0, &["-s", "preset:bad-data", "--", "true"]);
    assert_eq!(code, 70, "no upstream: {stderr}");

    let (code, stderr) = run(&dir.0, &["-t", &up]);
    assert_eq!(code, 2, "nothing to wait for: {stderr}");
    let (code, stderr) = run(&dir.0, &["-t", &up, "-s", "x", "-r", "report.txt"]);
    assert_eq!(code, 2, "{stderr}");
    let (code, stderr) = run(&dir.0, &["-t", &up, "-s", "x", "--expect", "speed>1"]);
    assert_eq!(code, 2, "{stderr}");

    let (code, stderr) = run(
        &dir.0,
        &[
            "-t",
            &up,
            "-s",
            "preset:bad-data",
            "-r",
            "ok.json",
            "-r",
            "r.json/inside.json",
            "--",
            "true",
        ],
    );
    assert_eq!(code, 70, "a report that can't be written: {stderr}");
    let written = json(&dir.0.join("ok.json"));
    assert_eq!(
        written["run"]["exit_code"], 70,
        "the reports that made it agree"
    );
    assert_eq!(written["run"]["ended_by"], "error");
}

#[test]
fn without_run_vulna_serves_until_stopped() {
    let dir = temp_dir("serve");
    let up = upstream();
    let mut command = Command::new(env!("CARGO_BIN_EXE_vulna"));
    strip_vulna_env(&mut command);
    let mut child = command
        .current_dir(&dir.0)
        .args(["-q", "-p", "0", "--panel-port", "0", "-t", &up])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut banner = String::new();
    while !banner.contains("panel") {
        assert!(stdout.read_line(&mut banner).unwrap() > 0, "{banner}");
    }
    Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    let status = wait(&mut child, Duration::from_secs(15));
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert_eq!(status.code(), Some(0), "{banner}{stderr}");
    assert!(stderr.contains("vulna: stopped"), "{stderr}");
}

/// A Vulna that is killed if the test fails before it stops it.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A GET over a connection of its own, as a browser asks for a page: the
/// status line and the body.
fn get(addr: &str, path: &str) -> (String, String) {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nhost: {addr}\r\naccept: text/html,*/*\r\nconnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
    (
        head.lines().next().unwrap_or("").to_owned(),
        body.to_owned(),
    )
}

/// `localhost:PORT` from a banner line such as `  proxy     http://localhost:PORT`.
fn banner_addr(banner: &str, label: &str) -> String {
    let line = banner
        .lines()
        .find(|line| line.trim_start().starts_with(label))
        .unwrap_or_else(|| panic!("no {label} in {banner}"));
    let url = line.split_whitespace().nth(1).unwrap();
    url.strip_prefix("http://")
        .unwrap()
        .replace("localhost", "127.0.0.1")
}

#[test]
fn demo_serves_its_own_app_and_saves_nothing() {
    let dir = temp_dir("demo");
    let mut command = Command::new(env!("CARGO_BIN_EXE_vulna"));
    strip_vulna_env(&mut command);
    // A shell set up for a real app can still try the demo.
    let mut child = Running(
        command
            .env("VULNA_TARGET", "http://127.0.0.1:9")
            .env("VULNA_CONFIG", "missing.toml")
            .current_dir(&dir.0)
            .args([
                "--demo",
                "-q",
                "-p",
                "0",
                "--panel-port",
                "0",
                "--frontend-port",
                "0",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut stdout = BufReader::new(child.0.stdout.take().unwrap());
    let mut banner = String::new();
    while !banner.contains("rules ") {
        assert!(stdout.read_line(&mut banner).unwrap() > 0, "{banner}");
    }
    assert!(
        banner.contains("demo      built-in demo app, nothing is saved"),
        "{banner}"
    );
    assert!(
        banner.contains("(demo)"),
        "the upstream is the demo: {banner}"
    );
    assert!(banner.contains("saving    off"), "{banner}");
    let proxy = banner_addr(&banner, "proxy");
    let panel = banner_addr(&banner, "panel");
    let frontend = banner_addr(&banner, "frontend");

    let (status, body) = get(&panel, "/api/status");
    assert!(status.contains(" 200"), "{status}");
    let status: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(status["demo"], true);
    assert_eq!(status["config_path"], Value::Null);
    assert_eq!(status["upstreams"][0]["name"], "demo");
    assert!(status["frontend"]["url"].is_string());

    let (status, body) = get(&proxy, "/api/items");
    assert!(status.contains(" 200"), "{status}");
    assert!(body.contains("Orbit lamp"), "{body}");
    let (status, body) = get(&frontend, "/");
    assert!(status.contains(" 200"), "{status}");
    assert!(body.contains("Vulna demo app"), "{body}");
    assert!(body.contains("/__vulna/frame.js"), "served as a frontend");
    let (_, body) = get(&frontend, "/config.json");
    let config: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        config["proxy_port"].as_u64().unwrap().to_string(),
        proxy.rsplit(':').next().unwrap()
    );

    // The demo's own visitors keep the log busy without a browser open.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (_, body) = get(&panel, "/api/report");
        let report: Value = serde_json::from_str(&body).unwrap();
        if report["totals"]["requests"].as_u64().unwrap_or(0) >= 3 {
            break;
        }
        assert!(Instant::now() < deadline, "no traffic of its own: {report}");
        std::thread::sleep(Duration::from_millis(200));
    }

    // Edits stay in memory: a new rule writes no vulna.toml.
    let mut stream = TcpStream::connect(&panel).unwrap();
    let rule = r#"{"id":"slow-all","module":"latency","delay_ms":5}"#;
    write!(
        stream,
        "POST /api/rules HTTP/1.1\r\nhost: {panel}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{rule}",
        rule.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 201"), "{response}");

    Command::new("kill")
        .args(["-TERM", &child.0.id().to_string()])
        .status()
        .unwrap();
    let exit = wait(&mut child.0, Duration::from_secs(15));
    let mut stderr = String::new();
    child
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert_eq!(exit.code(), Some(0), "{stderr}");
    assert!(
        std::fs::read_dir(&dir.0).unwrap().next().is_none(),
        "the demo leaves the folder empty"
    );
}

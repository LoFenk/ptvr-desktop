use eframe::egui;
use serde_json::Value;
use std::{collections::HashMap, time::Instant};
use std::{
    env,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

pub enum Task {
    Boot,
    #[cfg(feature = "ui-test")]
    Demo,
    ScanCameras,
    SpeedTest {
        peer: String,
        lan: bool,
        result: mpsc::Sender<Result<Value, &'static str>>,
    },
    Run(Vec<String>),
    Refresh(String),
    Exit,
}
impl Task {
    pub fn watch(id: &str, limit_bytes: u64) -> Self {
        // Request machine-readable session data even when PTVR_BIN points
        // to a legacy CLI that would otherwise open the system browser.
        Self::Run(
            [
                "watch",
                id,
                "--max-spend",
                &format!("{limit_bytes}B"),
                "--yes",
                "--player",
                "url",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        )
    }
}

pub type Cameras = Vec<(String, String)>;
#[derive(Default)]
pub struct Snapshot {
    pub status: Value,
    pub rows: Vec<Value>,
    pub camera_scan: Option<Cameras>,
    pub notice: String,
    pub stills: HashMap<String, (u64, egui::TextureHandle)>,
    pub speed: [f64; 2],
    pub booted: bool,
    pub playback: Option<Value>,
    pub watch_attempted: bool,
    pub capture_attempted: bool,
}
#[derive(Clone)]
struct Client {
    exe: PathBuf,
    profile: Option<PathBuf>,
}
pub(crate) fn command(exe: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null());
    #[cfg(target_os = "macos")]
    {
        let mut paths = env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
        paths.push(":/opt/homebrew/bin:/usr/local/bin");
        cmd.env("PATH", paths);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

impl Client {
    fn cmd(&self) -> Command {
        let mut cmd = command(&self.exe);
        if let Some(home) = &self.profile {
            cmd.arg("--home").arg(home);
        }
        cmd.arg("--json");
        cmd
    }
    fn run(&self, args: &[&str]) -> Result<Value, String> {
        let o = self
            .cmd()
            .args(args)
            .output()
            .map_err(|e| format!("{}: {e}", self.exe.display()))?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).trim().to_owned());
        }
        serde_json::from_slice(&o.stdout).map_err(|e| e.to_string())
    }
    fn start(&self, lan: bool) -> Result<Child, String> {
        let mut cmd = self.cmd();
        cmd.args(["node", "run", "--init"]);
        if lan {
            cmd.args(["--lan", "--listen", "/ip4/0.0.0.0/udp/0/quic-v1"]);
        }
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        for _ in 0..50 {
            if child.try_wait().ok().flatten().is_some() {
                return Err("Node exited. Run ptvr node run in a terminal for details.".into());
            }
            if let Ok(v) = self.run(&["status"])
                && v["addresses"][0].is_string()
            {
                return Ok(child);
            }
            thread::sleep(Duration::from_millis(100));
        }
        let _ = child.kill();
        let _ = child.wait();
        Err("Timed out starting ptvr.".into())
    }
}
#[cfg(any(test, feature = "ui-test"))]
struct Demo {
    source: Client,
    child: Child,
    _temp: tempfile::TempDir,
}
#[cfg(feature = "ui-test")]
impl Demo {
    fn start(to: &Client, title: &str, projection: &str) -> Result<Self, String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let source = Client {
            exe: to.exe.clone(),
            profile: Some(dir.path().to_owned()),
        };
        let child = source.start(false)?;
        let demo = Self {
            source,
            child,
            _temp: dir,
        };
        let addr = demo.source.run(&["status"])?["addresses"][0]
            .as_str()
            .unwrap()
            .to_owned();
        demo.source.run(&["wallet", "nickname", "Studio test"])?;
        demo.source.run(&[
            "stream",
            "start",
            "--title",
            title,
            "--projection",
            projection,
            "--description",
            "Local FFmpeg source with a 440 Hz tone",
            "--tag",
            "test",
            "--width",
            "1280",
            "--mbps",
            "2",
            "--test-pattern",
            "--confirm-live",
        ])?;
        to.run(&["peers", "add", &addr])?;
        Ok(demo)
    }
}
#[cfg(any(test, feature = "ui-test"))]
impl Drop for Demo {
    fn drop(&mut self) {
        if self.source.run(&["node", "stop"]).is_err() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}
fn thumbnail(encoded: &str) -> Option<egui::ColorImage> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    if encoded.len() > 90_000 {
        return None;
    }
    let bytes = STANDARD.decode(encoded).ok()?;
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(320);
    limits.max_image_height = Some(180);
    limits.max_alloc = Some(4 * 1024 * 1024);
    reader.limits(limits);
    let rgb = reader.decode().ok()?.to_rgb8();
    if rgb.dimensions() != (320, 180) {
        return None;
    }
    Some(egui::ColorImage::from_rgb([320, 180], rgb.as_raw()))
}

#[derive(Default)]
struct Meter {
    last: Option<(Instant, [u64; 2])>,
    speed: [f64; 2],
}
impl Meter {
    fn sample(&mut self, status: &Value) -> [f64; 2] {
        if !status.is_object() {
            *self = Self::default();
            return self.speed;
        }
        let now = Instant::now();
        let totals = ["sent_total", "received_total"].map(|key| status[key].as_u64().unwrap_or(0));
        if let Some((at, prev)) = self.last {
            let elapsed = now.duration_since(at).as_secs_f64();
            if elapsed < 0.8 {
                return self.speed;
            }
            for i in 0..2 {
                self.speed[i] = totals[i].saturating_sub(prev[i]) as f64 * 8.0 / elapsed / 1e6;
            }
        }
        self.last = Some((now, totals));
        self.speed
    }
}

#[test]
fn disconnect_clears_previous_traffic() {
    let mut meter = Meter {
        last: Some((Instant::now(), [500, 200])),
        speed: [2., 4.],
    };
    assert_eq!(meter.sample(&Value::Null), [0., 0.]);
    assert!(meter.last.is_none());
}

pub fn connect(
    ctx: eframe::egui::Context,
    profile: Option<PathBuf>,
) -> (
    mpsc::Sender<Task>,
    mpsc::Receiver<Snapshot>,
    thread::JoinHandle<()>,
) {
    let (tx, tasks) = mpsc::channel();
    let (updates, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let name = if cfg!(windows) { "ptvr.exe" } else { "ptvr" };
        let bundled = env::current_exe().unwrap().with_file_name(name);
        let dev = bundled
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .filter(|p| p.file_name().is_some_and(|n| n == "ptvr-desktop"))
            .map(|p| p.join("../ptvr-node/target/release").join(name));
        let exe = env::var_os("PTVR_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                if bundled.is_file() {
                    bundled
                } else {
                    dev.filter(|p| p.is_file()).unwrap_or(bundled)
                }
            });
        let cli = Client { exe, profile };
        #[cfg(feature = "ui-test")]
        let mut demo = Vec::new();
        let mut stills = HashMap::<String, (u64, egui::TextureHandle)>::new();
        let mut meter = Meter::default();
        let mut started = None;
        // A user can reopen this window while their background relay is running.
        // Remember captures started here even when we do not own the process.
        let mut capture: Option<String> = None;
        let mut playback: Option<String> = None;
        let mut session: Option<String> = None;
        let mut query = String::new();
        let mut note = String::new();
        while let Ok(work) = tasks.recv() {
            if matches!(work, Task::Exit) {
                break;
            }
            let booted = matches!(work, Task::Boot);
            let mut camera_scan = None;
            let capture_attempted = matches!(&work, Task::Run(args)
                if matches!(args.as_slice(), [command, action, ..] if command == "stream" && action == "start"));
            let mut opened = None;
            let watch_attempted =
                matches!(&work, Task::Run(args) if args.first().is_some_and(|a| a == "watch"));
            let notice = || -> Result<Option<String>, String> {
                Ok(match work {
                    Task::Boot => {
                        // Never replace a node independently started by the CLI.
                        if cli.run(&["status"]).is_err() {
                            started = Some(cli.start(!cfg!(feature = "ui-test"))?);
                        }
                        Some(String::new())
                    }
                    #[cfg(feature = "ui-test")]
                    Task::Demo => {
                        for (title, format) in [
                            ("Panorama test pattern", "360"),
                            ("Studio camera", "flat"),
                            ("180° panorama", "180"),
                        ] {
                            demo.push(Demo::start(&cli, title, format)?);
                        }
                        None
                    }
                    Task::ScanCameras => {
                        // Even a failed scan must clear the previous device selection.
                        let cameras = camera_scan.insert(Vec::new());
                        let res = cli.run(&["devices"])?;
                        for input in res["video_inputs"].as_array().into_iter().flatten() {
                            if let (Some(id), Some(name)) =
                                (input["id"].as_str(), input["name"].as_str())
                            {
                                let label = if name.is_empty() || name == id {
                                    id.to_owned()
                                } else {
                                    format!("{name}  ({id})")
                                };
                                cameras.push((id.to_owned(), label));
                            }
                        }
                        Some(if cameras.is_empty() {
                            "No cameras detected. Check camera access and FFmpeg, then refresh."
                                .into()
                        } else {
                            String::new()
                        })
                    }
                    Task::SpeedTest { peer, lan, result } => {
                        // A slow device must never hold up Stop broadcast or status polls.
                        let client = cli.clone();
                        let ctx = ctx.clone();
                        thread::spawn(move || {
                            let mut args = vec!["peers", "speed-test", "--peer", &peer];
                            if lan {
                                args.push("--lan-only");
                            }
                            let sample = client.run(&args).map_err(|error| match error.as_str() {
                                "ptvr: speed test busy" => {
                                    "This device is busy. Try again in a moment."
                                }
                                "ptvr: speed test data limit" => {
                                    "One device has reached its internet data limit."
                                }
                                _ => {
                                    "The test couldn’t finish. Check the connection and try again."
                                }
                            });
                            let _ = result.send(sample);
                            ctx.request_repaint();
                        });
                        None
                    }
                    Task::Run(args) => {
                        let refs = args.iter().map(String::as_str).collect::<Vec<_>>();
                        let res = cli.run(&refs).map_err(|error| {
                            if refs.starts_with(&["peers", "add"]) {
                                "Couldn’t connect. Paste the full address from the other device."
                                    .to_owned()
                            } else if refs.starts_with(&["wallet", "nickname"]) {
                                "Couldn’t save that nickname. Try a shorter name.".to_owned()
                            } else {
                                error
                            }
                        })?;
                        if refs.starts_with(&["stream", "start"]) {
                            capture = res["id"].as_str().map(str::to_owned);
                        } else if refs.starts_with(&["stream", "stop"]) && res["stopped"] != false {
                            capture = None;
                        } else if refs.first() == Some(&"watch") {
                            playback = res["id"].as_str().map(str::to_owned);
                            session = res["session"].as_str().map(str::to_owned);
                            opened = Some(res.clone());
                        } else if refs.first() == Some(&"close") && res["closed"] != false {
                            playback = None;
                            session = None;
                        }
                        if refs == ["node", "stop"] {
                            capture = None;
                            playback = None;
                            session = None;
                            #[cfg(feature = "ui-test")]
                            demo.clear();
                            if let Some(mut child) = started.take() {
                                let _ = child.wait();
                            }
                        }
                        Some(if refs.get(1) == Some(&"allocate") {
                            format!(
                                "Device total set to {} bytes. You have {} test bytes left.",
                                res["allocated_total"], res["test_bytes"]
                            )
                        } else if refs.get(1) == Some(&"balance") {
                            format!("Publisher balance   {} test bytes", res["test_bytes"])
                        } else {
                            String::new()
                        })
                    }
                    Task::Refresh(q) => {
                        query = q;
                        None
                    }
                    Task::Exit => None,
                })
            };

            match notice() {
                Ok(Some(s)) | Err(s) => note = s,
                Ok(None) => {}
            }
            let status = cli.run(&["status"]).unwrap_or_default();
            if status["capture"] == false {
                capture = None;
            }
            if status.is_object() && status["viewing"].is_null() {
                playback = None;
                session = None;
                opened = None;
            } else if let Some(active) = status["playback_id"].as_str()
                && session.as_deref() != Some(active)
            {
                // A watch command in a terminal can also open the Watch tab.
                opened = cli
                    .run(&["playback"])
                    .ok()
                    .filter(|info| info["session"] == active);
                if let Some(info) = &opened {
                    playback = info["id"].as_str().map(str::to_owned);
                    session = Some(active.into());
                }
            }
            let mut rows = if status["credit_bytes"].is_u64() {
                if note.starts_with("Search failed. ") {
                    note.clear();
                }
                let known: HashMap<_, _> = stills.iter().map(|(id, (t, _))| (id, *t)).collect();
                let cache = serde_json::to_string(&known).unwrap_or_default();
                match cli.run(&[
                    "search",
                    "--thumbnails",
                    "--known-previews",
                    &cache,
                    "--",
                    &query,
                ]) {
                    Ok(mut result) => match result["streams"].take() {
                        Value::Array(rows) => rows,
                        _ => Vec::new(),
                    },
                    Err(error) => {
                        note = format!("Search failed. {error}");
                        Vec::new()
                    }
                }
            } else {
                vec![]
            };
            let speed = meter.sample(&status);
            stills.retain(|id, (captured, _)| {
                rows.iter()
                    .any(|row| row["id"] == *id && row["captured"].as_u64() == Some(*captured))
            });
            for row in &mut rows {
                let (Some(id), Some(time)) = (
                    row["id"].as_str().map(str::to_owned),
                    row["captured"].as_u64(),
                ) else {
                    continue;
                };
                let encoded = row["thumbnail"].take();
                if stills.get(&id).is_none_or(|(t, _)| *t != time)
                    && let Some(image) = encoded.as_str().and_then(thumbnail)
                {
                    let texture = ctx.load_texture(
                        format!("still-{id}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    stills.insert(id, (time, texture));
                }
            }
            if updates
                .send(Snapshot {
                    status,
                    rows,
                    camera_scan,
                    notice: note.clone(),
                    stills: stills.clone(),
                    speed,
                    booted,
                    playback: opened,
                    watch_attempted,
                    capture_attempted,
                })
                .is_err()
            {
                break;
            }
            ctx.request_repaint();
        }
        #[cfg(feature = "ui-test")]
        drop(demo);
        if let Ok(status) = cli.run(&["status"]) {
            if let Some(id) = capture
                && status["capture_id"] == id
            {
                let _ = cli.run(&["stream", "stop", "--capture", &id]);
            }
            if playback.is_some_and(|id| status["viewing"] == id) {
                if let Some(key) = session {
                    let _ = cli.run(&["close", "--session", &key]);
                } else {
                    let _ = cli.run(&["close"]);
                }
            }
        }
        if let Some(mut child) = started
            && child.try_wait().ok().flatten().is_none()
        {
            // Test and stop under the node's own lock. A separate status
            // check here could race a new capture or relay activation.
            match cli.run(&["node", "stop", "--if-idle"]) {
                Ok(result) if result["stopping"] == true => {
                    let _ = child.wait();
                }
                Ok(_) => {} // Another user of this profile still needs the node.
                Err(_) => {
                    // Only terminate a process we launched, and only if it
                    // cannot answer a follow-up status request either.
                    if cli.run(&["status"]).is_err() {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                }
            }
        }
    });
    (tx, rx, handle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the release CLI, FFmpeg and loopback sockets"]
    fn quit_stops_capture_on_existing_relay() {
        let dir = tempfile::tempdir().unwrap();
        let profile = Some(dir.path().to_owned());
        let cli = Client {
            exe: PathBuf::from(
                env::var_os("PTVR_BIN").expect("set PTVR_BIN to the release binary"),
            ),
            profile: profile.clone(),
        };
        let child = cli.start(false).unwrap();
        let host = Demo {
            source: cli,
            child,
            _temp: dir,
        };
        host.source.run(&["relay", "resume"]).unwrap();
        let (tx, rx, worker) = connect(Default::default(), profile);
        let args = [
            "stream",
            "start",
            "--title",
            "Lifecycle test",
            "--test-pattern",
            "--width",
            "960",
            "--mbps",
            "1",
            "--confirm-live",
        ];
        tx.send(Task::Run(args.iter().map(|s| s.to_string()).collect()))
            .unwrap();
        let data = rx.recv_timeout(Duration::from_secs(8)).unwrap();
        assert_eq!(data.status["capture"], true, "{}", data.notice);
        tx.send(Task::Exit).unwrap();
        worker.join().unwrap();
        for _ in 0..40 {
            let status = host.source.run(&["status"]).unwrap();
            assert_eq!(status["relay"], true);
            if status["capture"] == false {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("capture still active after closing the app");
    }

    fn local_peer() -> Demo {
        let dir = tempfile::tempdir().unwrap();
        let source = Client {
            exe: PathBuf::from(
                env::var_os("PTVR_BIN").expect("set PTVR_BIN to the release binary"),
            ),
            profile: Some(dir.path().to_owned()),
        };
        let child = source.start(false).unwrap();
        Demo {
            source,
            child,
            _temp: dir,
        }
    }

    #[test]
    #[ignore = "requires the release CLI, FFmpeg and loopback sockets"]
    fn embedded_playback_formats_and_shutdown() {
        use crate::playback::Player;
        use std::time::Instant;
        let publisher = local_peer();
        let viewer = local_peer();
        let addr = publisher.source.run(&["status"]).unwrap();
        viewer
            .source
            .run(&["peers", "add", addr["addresses"][0].as_str().unwrap()])
            .unwrap();
        let silent = publisher._temp.path().join("silent.mp4");
        assert!(
            command("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=640x480:rate=30",
                    "-t",
                    "2",
                    "-an",
                    "-c:v",
                    "libx264"
                ])
                .arg(&silent)
                .status()
                .unwrap()
                .success()
        );
        for (projection, layout) in [
            ("flat", "mono"),
            ("180", "mono"),
            ("180", "sbs-lr"),
            ("360", "mono"),
        ] {
            let mut args = vec![
                "stream",
                "start",
                "--title",
                "Embedded playback test",
                "--projection",
                projection,
                "--layout",
                layout,
                "--width",
                "960",
                "--mbps",
                "1",
                "--confirm-live",
            ];
            if projection == "flat" {
                args.extend(["--file", silent.to_str().unwrap()]);
            } else {
                args.push("--test-pattern");
            }
            let stream = publisher.source.run(&args).unwrap();
            let id = stream["id"].as_str().unwrap();
            let start = Instant::now();
            loop {
                let result = viewer.source.run(&["search"]).unwrap();
                if result["streams"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["id"] == id && r["segments"].as_u64().unwrap() >= 3)
                {
                    break;
                }
                assert!(
                    start.elapsed().as_secs() < 24,
                    "timeout waiting for {projection} {layout}"
                );
                thread::sleep(Duration::from_millis(200));
            }
            let (tx, rx, worker) = connect(Default::default(), viewer.source.profile.clone());
            if projection == "360" {
                // The CLI can hand a session to the existing desktop app.
                viewer
                    .source
                    .run(&["watch", id, "--max-spend", "20MB", "--yes"])
                    .unwrap();
                tx.send(Task::Refresh(String::new())).unwrap();
            } else {
                tx.send(Task::watch(id, 0)).unwrap();
            }
            let data = rx.recv_timeout(Duration::from_secs(6)).unwrap();
            let info = data.playback.expect("no session");
            assert_eq!(info["id"], id);
            let player = Player::new(&Default::default(), &info);
            let start = Instant::now();
            let mut sound = false;
            while player.frame_number() < 140 {
                assert_eq!(player.error(), None, "{projection} {layout}");
                assert!(
                    start.elapsed().as_secs() < 14,
                    "decoder stalled on {projection} {layout}"
                );
                if player.frame_number() > 60 {
                    sound |= player.has_audio_sample();
                }
                thread::sleep(Duration::from_millis(33));
            }
            eprintln!(
                "decoded {projection} {layout}, {} frames in {:?}, sound {sound}",
                player.frame_number(),
                start.elapsed()
            );
            assert_eq!(sound, projection != "flat");
            drop(player);
            tx.send(Task::Exit).unwrap();
            worker.join().unwrap();
            assert!(viewer.source.run(&["status"]).unwrap()["viewing"].is_null());
            publisher.source.run(&["stream", "stop"]).unwrap();
        }
    }
}

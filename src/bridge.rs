use serde_json::Value;
use std::{
    env,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

pub enum Task {
    Boot { lan: bool, trial: bool },
    Demo(bool),
    Run(Vec<String>),
    Refresh(String),
    Exit,
}
#[derive(Default)]
pub struct Snapshot {
    pub status: Value,
    pub rows: Vec<Value>,
    pub cameras: Vec<(String, String)>,
    pub notice: String,
    pub demo: bool,
}
struct Client {
    exe: PathBuf,
    profile: Option<PathBuf>,
}
impl Client {
    fn cmd(&self) -> Command {
        let mut cmd = Command::new(&self.exe);
        #[cfg(target_os = "macos")]
        {
            let mut paths = env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
            paths.push(":/opt/homebrew/bin:/usr/local/bin");
            cmd.env("PATH", paths);
        }
        if let Some(home) = &self.profile {
            cmd.arg("--home").arg(home);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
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
    fn start(&self, lan: bool, trial: bool) -> Result<Child, String> {
        let mut cmd = self.cmd();
        cmd.args(["node", "run", "--init"]);
        if trial {
            cmd.args(["--test-credit", "1GB"]);
        }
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
struct Demo {
    source: Client,
    child: Child,
    _temp: tempfile::TempDir,
}
impl Demo {
    fn start(to: &Client) -> Result<Self, String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let source = Client {
            exe: to.exe.clone(),
            profile: Some(dir.path().to_owned()),
        };
        let child = source.start(false, true)?;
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
            "Panorama test pattern",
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
impl Drop for Demo {
    fn drop(&mut self) {
        if self.source.run(&["node", "stop"]).is_err() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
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
        let mut demo = None;
        let mut started = None;
        // A user can reopen this window while their background relay is running.
        // Remember captures started here even when we do not own the process.
        let mut capture: Option<String> = None;
        let mut playback: Option<String> = None;
        let mut query = String::new();
        let mut note = String::new();
        let mut cameras = Vec::new();
        while let Ok(work) = tasks.recv() {
            if matches!(work, Task::Exit) {
                break;
            }
            let notice = || -> Result<Option<String>, String> {
                Ok(match work {
                    Task::Boot { lan, trial } => {
                        started = Some(cli.start(lan, trial)?);
                        Some("Node ready".into())
                    }
                    Task::Demo(enable) => {
                        demo = if enable {
                            Some(Demo::start(&cli)?)
                        } else {
                            None
                        };
                        Some(
                            if enable {
                                "Local test broadcast running"
                            } else {
                                "Test stopped"
                            }
                            .into(),
                        )
                    }
                    Task::Run(args) => {
                        let refs = args.iter().map(String::as_str).collect::<Vec<_>>();
                        if refs == ["devices"] {
                            cameras.clear();
                        }
                        let res = cli.run(&refs)?;
                        if refs.starts_with(&["stream", "start"]) {
                            capture = res["id"].as_str().map(str::to_owned);
                        } else if refs == ["stream", "stop"] {
                            capture = None;
                        } else if refs.first() == Some(&"watch") {
                            playback = res["playing"].as_str().map(str::to_owned);
                        } else if refs == ["close"] {
                            playback = None;
                        }
                        if refs == ["node", "stop"] {
                            capture = None;
                            playback = None;
                            demo = None;
                            if let Some(mut child) = started.take() {
                                let _ = child.wait();
                            }
                        }
                        Some(if refs == ["devices"] {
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
                            if cameras.is_empty() {
                                "No cameras detected. Check camera access and FFmpeg, then refresh."
                                    .into()
                            } else {
                                "Choose a camera. Capture starts when you go live.".into()
                            }
                        } else if refs.get(1) == Some(&"allocate") {
                            format!(
                                "Device total set to {} bytes. You have {} test bytes left.",
                                res["allocated_total"], res["test_bytes"]
                            )
                        } else if refs.get(1) == Some(&"balance") {
                            format!("Publisher balance   {} test bytes", res["test_bytes"])
                        } else if refs.contains(&"watch") {
                            "Player launched".into()
                        } else {
                            "Updated".into()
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
            }
            let rows = if status.is_object() {
                cli.run(&["search", &query]).unwrap_or_default()["streams"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            } else {
                vec![]
            };
            if let Some(d) = &demo
                && let Ok(st) = d.source.run(&["status"])
                && let Some(err) = st["capture_error"].as_str()
            {
                note = err.into();
                demo = None;
            }
            if updates
                .send(Snapshot {
                    status,
                    rows,
                    cameras: cameras.clone(),
                    notice: note.clone(),
                    demo: demo.is_some(),
                })
                .is_err()
            {
                break;
            }
            ctx.request_repaint();
        }
        drop(demo);
        if let Ok(status) = cli.run(&["status"]) {
            if let Some(id) = capture
                && status["capture_id"] == id
            {
                let _ = cli.run(&["stream", "stop"]);
            }
            if playback.is_some_and(|id| status["viewing"] == id) {
                let _ = cli.run(&["close"]);
            }
        }
        if let Some(mut child) = started
            && child.try_wait().ok().flatten().is_none()
        {
            // Leave only an explicitly enabled background relay running.
            if !cli.run(&["status"]).unwrap_or_default()["relay"]
                .as_bool()
                .unwrap_or(false)
            {
                if cli.run(&["node", "stop"]).is_err() {
                    let _ = child.kill();
                }
                let _ = child.wait();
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
        let child = cli.start(false, false).unwrap();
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
}

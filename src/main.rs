#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod bridge;
mod network;
mod playback;
#[cfg(feature = "ui-test")]
mod ui_test;
mod watch;
use bridge::{Cameras, Snapshot, Task};
use eframe::egui::{self, Color32 as C, RichText as Text, Ui, vec2};
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const INK: C = C::from_rgb(17, 23, 32);
const PANEL: C = C::from_rgb(24, 32, 43);
const MUTED: C = C::from_rgb(159, 178, 199);
const LIGHT: C = C::from_rgb(232, 239, 247);
const MINT: C = C::from_rgb(118, 228, 200);
const LIVE: C = C::from_rgb(255, 144, 130);

fn main() -> eframe::Result {
    eframe::run_native(
        "Pepper Tube VR",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([970., 680.])
                .with_min_inner_size([790., 580.]),
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
fn action(ui: &mut Ui, label: &str, fill: C) -> bool {
    ui.add(
        egui::Button::new(Text::new(label).color(INK).strong())
            .fill(fill)
            .min_size(vec2(96., 34.)),
    )
    .clicked()
}
fn hint(ui: &mut Ui, text: &str) {
    ui.label(Text::new(text).color(MUTED));
}
fn field(ui: &mut Ui, label: &str, value: &mut String) -> bool {
    ui.horizontal(|ui| {
        ui.add_sized([104., 28.], egui::Label::new(Text::new(label).color(MUTED)));
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(f32::INFINITY)
                .margin(8),
        )
        .changed()
    })
    .inner
}
fn mac_camera_selection(cameras: &[(String, String)], previous: &str) -> String {
    // A refresh should preserve a user's explicit choice. Never switch to
    // a different source automatically if the previous camera disappeared.
    if !previous.is_empty() {
        return cameras
            .iter()
            .find(|(id, _)| id == previous)
            .map(|(id, _)| id.clone())
            .unwrap_or_default();
    }
    let mut built_in = cameras.iter().filter(|(_, label)| {
        matches!(
            label.trim().to_ascii_lowercase().as_str(),
            "facetime hd camera"
                | "facetime hd camera (built-in)"
                | "facetime camera"
                | "facetime camera (built-in)"
                | "built-in isight"
                | "macbook camera"
                | "macbook air camera"
                | "macbook pro camera"
        )
    });
    match (built_in.next(), built_in.next()) {
        (Some((id, _)), None) => id.clone(),
        _ => String::new(),
    }
}
fn add_format_args(args: &mut Vec<String>, source: usize, format: usize) {
    if source == 1 {
        // Never reuse the manual format of a test pattern or file on a camera.
        args.push("--projection=auto".into());
    } else {
        args.push(format!(
            "--projection={}",
            ["360", "180", "180", "flat"][format]
        ));
        args.push(format!(
            "--layout={}",
            if format == 2 { "sbs-lr" } else { "mono" }
        ));
    }
}

fn broadcast_format(status: &serde_json::Value) -> Option<&'static str> {
    match (
        status["broadcast_projection"].as_u64()?,
        status["broadcast_layout"].as_str()?,
    ) {
        (0, "mono") => Some("2D video"),
        (180, "mono") => Some("180° video"),
        (180, "sbs-lr") => Some("180° stereo video"),
        (360, "mono") => Some("360° video"),
        _ => None,
    }
}
fn human(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1e6)
    } else if bytes >= 1_000 {
        format!("{:.1} KB", bytes as f64 / 1e3)
    } else {
        format!("{bytes} B")
    }
}
struct App {
    #[cfg(feature = "ui-test")]
    smoke: ui_test::Smoke,
    tx: mpsc::Sender<Task>,
    rx: mpsc::Receiver<Snapshot>,
    worker: Option<thread::JoinHandle<()>>,
    data: Snapshot,
    last: Instant,
    tab: usize,
    booting: bool,
    relay_open: bool,
    limits_dirty: bool,
    broadcast_visited: bool,
    starting_camera: bool,
    query: String,
    network: network::Network,
    title: String,
    desc: String,
    tags: String,
    source: usize,
    cameras: Option<Cameras>,
    input: String,
    mic: String,
    format: usize,
    rate: u32,
    width: u32,
    confirmed: bool,
    up: u32,
    monthly: u32,
    player: Option<playback::Player>,
    renderer: playback::Renderer,
    opening: bool,
    playback_error: Option<&'static str>,
    issuer: String,
    headset: String,
    total: u32,
    reviewed: bool,
}
impl Drop for App {
    fn drop(&mut self) {
        self.player = None;
        let _ = self.tx.send(Task::Exit);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}
impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        let mut style = egui::Style::default();
        let mut colors = egui::Visuals::dark();
        colors.panel_fill = INK;
        colors.window_fill = PANEL;
        colors.extreme_bg_color = C::from_rgb(10, 16, 23);
        colors.override_text_color = Some(LIGHT);
        colors.selection.bg_fill = C::from_rgb(39, 83, 81);
        colors.widgets.inactive.bg_fill = C::from_rgb(47, 61, 78);
        colors.widgets.inactive.weak_bg_fill = C::from_rgb(39, 51, 67);
        style.visuals = colors;
        style.spacing.item_spacing = vec2(10., 10.);
        style.spacing.button_padding = vec2(12., 8.);
        for t in [egui::TextStyle::Body, egui::TextStyle::Button] {
            style.text_styles.insert(t, egui::FontId::proportional(15.));
        }
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        cc.egui_ctx.set_style_of(egui::Theme::Dark, style);
        #[cfg(feature = "ui-test")]
        let smoke = ui_test::Smoke::new();
        let (tx, rx, worker) = bridge::connect(cc.egui_ctx.clone(), None);
        let _ = tx.send(Task::Boot);
        Self {
            #[cfg(feature = "ui-test")]
            smoke,
            tx,
            rx,
            worker: Some(worker),
            data: Default::default(),
            last: Instant::now(),
            tab: 0,
            booting: true,
            relay_open: false,
            limits_dirty: false,
            broadcast_visited: false,
            starting_camera: false,
            query: String::new(),
            network: Default::default(),
            title: "My panorama".into(),
            desc: String::new(),
            tags: String::new(),
            source: 0,
            cameras: Some(Vec::new()),
            input: String::new(),
            mic: String::new(),
            format: 0,
            rate: 8,
            width: 1920,
            confirmed: false,
            up: 50,
            monthly: 500,
            player: None,
            renderer: Default::default(),
            opening: false,
            playback_error: None,
            issuer: String::new(),
            headset: String::new(),
            total: 50,
            reviewed: false,
        }
    }
    fn send(&self, t: Task) {
        let _ = self.tx.send(t);
    }
    fn command(&self, args: &[&str]) {
        self.send(Task::Run(args.iter().map(|s| s.to_string()).collect()));
    }
    fn camera_preset(&mut self) {
        self.source = 1;
        self.width = 1280;
        self.rate = 3;
        self.input.clear();
        self.mic.clear();
        self.confirmed = false;
        if self.title == "My panorama" || self.title.is_empty() {
            let wallet = self.data.status["wallet"].as_str().unwrap_or_default();
            self.title = format!("Webcam {}", &wallet[wallet.len().saturating_sub(6)..]);
        }
    }
    fn scan_cameras(&mut self) {
        self.confirmed = false;
        if self.cameras.take().is_some() {
            self.send(Task::ScanCameras);
        }
    }
    fn cameras_found(&mut self, cameras: Cameras) {
        if self.source == 1 {
            self.confirmed = false;
            self.input = if cfg!(target_os = "macos") {
                mac_camera_selection(&cameras, &self.input)
            } else {
                String::new()
            };
        }
        self.cameras = Some(cameras);
    }
    fn stop_broadcast(&self) {
        if let Some(id) = self.data.status["capture_id"].as_str() {
            self.command(&["stream", "stop", "--capture", id]);
        }
    }
    fn stop_player(&mut self) {
        let player = self.player.take();
        if let Some(session) = player
            .as_ref()
            .and_then(|p| p.session.as_deref())
            .or_else(|| self.data.status["playback_id"].as_str())
        {
            self.command(&["close", "--session", session]);
        }
    }
    fn show_player(&mut self, ui: &mut Ui) {
        if self
            .player
            .as_mut()
            .is_some_and(|p| p.ui(ui, &self.renderer))
        {
            self.stop_player();
        }
    }
    fn broadcast(&mut self, ui: &mut Ui) {
        ui.label(Text::new("Broadcast").strong().size(26.));
        if self.starting_camera {
            ui.horizontal(|ui| {
                ui.spinner();
                hint(ui, "Checking camera… Allow camera access if prompted.");
            });
            return;
        }
        if self.data.status["capture"] == true {
            if self.data.status["broadcast"].is_string() {
                ui.colored_label(MINT, "Live to connected peers");
                if let Some(format) = broadcast_format(&self.data.status) {
                    hint(ui, format);
                }
                hint(ui, "Open Watch to see other laptops while you broadcast.");
            } else {
                hint(ui, "Starting capture… Allow camera access if prompted.");
            }
            if action(ui, "Stop broadcast", LIVE) {
                self.stop_broadcast();
            }
            return;
        }
        ui.horizontal(|ui| {
            for (i, t) in ["Test pattern", "Camera", "MP4 file"].iter().enumerate() {
                if ui.selectable_value(&mut self.source, i, *t).changed() {
                    self.input.clear();
                    self.mic.clear();
                    self.confirmed = false;
                    if i == 1 {
                        self.camera_preset();
                        self.scan_cameras();
                    }
                }
            }
            if self.source == 1 && self.cameras.is_some() && ui.button("Refresh cameras").clicked()
            {
                self.scan_cameras();
            }
        });
        if self.source == 1 {
            let Some(cameras) = self.cameras.as_ref() else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    hint(ui, "Looking for cameras…");
                });
                return;
            };
            if cameras.is_empty() && cfg!(target_os = "macos") {
                ui.strong("No camera found");
                hint(
                    ui,
                    "Check camera access in System Settings → Privacy & Security → Camera, then click Refresh cameras.",
                );
                hint(
                    ui,
                    "If you launched from Terminal, check its camera access too. Camera detection requires FFmpeg.",
                );
                return;
            }
            if cameras.is_empty() {
                if field(ui, "Camera ID", &mut self.input) {
                    self.confirmed = false;
                }
                hint(
                    ui,
                    if cfg!(windows) {
                        "Enter the exact camera name from ptvr devices."
                    } else {
                        "Enter the camera path, e.g. /dev/video0."
                    },
                );
            } else {
                let label = cameras
                    .iter()
                    .find(|(id, _)| id == &self.input)
                    .map_or("Choose a camera on this computer", |(_, name)| {
                        name.as_str()
                    });
                egui::ComboBox::from_id_salt("camera")
                    .width(ui.available_width())
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for (id, name) in cameras {
                            if ui
                                .selectable_value(&mut self.input, id.clone(), name)
                                .changed()
                            {
                                self.confirmed = false;
                            }
                        }
                    });
            }
            if field(ui, "Optional mic", &mut self.mic) {
                self.confirmed = false;
            }
            hint(ui, "Leave the microphone blank for video only.");
        }
        if self.source == 2 {
            field(ui, "File path", &mut self.input);
        }
        if self.source != 1 {
            ui.horizontal_wrapped(|ui| {
                for (i, p) in ["360° mono", "180° mono", "180° stereo L/R", "2D flat"]
                    .iter()
                    .enumerate()
                {
                    ui.selectable_value(&mut self.format, i, *p);
                }
            });
        }
        let mono_180 = self.source != 1 && self.format == 1;
        ui.horizontal_wrapped(|ui| {
            hint(ui, "Width");
            for w in [1280, 1920, 3840] {
                ui.add_enabled_ui(w < 3840 || !mono_180, |ui| {
                    ui.selectable_value(&mut self.width, w, w.to_string());
                });
            }
            ui.add(egui::Slider::new(&mut self.rate, 1..=20).suffix(" Mbps"));
        });
        if mono_180 {
            self.width = self.width.min(1920);
        }
        field(ui, "Title", &mut self.title);
        field(ui, "Description", &mut self.desc);
        field(ui, "Tags", &mut self.tags);
        hint(
            ui,
            if self.source == 1 {
                "Separate tags with commas."
            } else if self.format == 3 {
                "2D preserves the image proportions. Separate tags with commas."
            } else {
                "Use commas between tags. Choose an already stitched image in the selected format."
            },
        );
        let source_ready = self.source == 0 || !self.input.trim().is_empty();
        ui.add_enabled(
            source_ready,
            egui::Checkbox::new(
                &mut self.confirmed,
                "I understand this feed will be public to connected peers.",
            ),
        );
        ui.add_enabled_ui(
            self.confirmed && !self.title.trim().is_empty() && source_ready,
            |ui| {
                if action(ui, "Go live", MINT) {
                    let mut a = vec![
                        "stream".to_string(),
                        "start".into(),
                        "--confirm-live".into(),
                    ];
                    for (k, v) in [
                        ("--title", self.title.clone()),
                        ("--description", self.desc.clone()),
                        ("--width", self.width.to_string()),
                        ("--mbps", self.rate.to_string()),
                    ] {
                        a.push(format!("{k}={v}"));
                    }
                    for tag in self
                        .tags
                        .split(',')
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                    {
                        a.push(format!("--tag={tag}"));
                    }
                    add_format_args(&mut a, self.source, self.format);
                    if self.source == 0 {
                        a.push("--test-pattern".into())
                    } else if self.source == 2 {
                        a.push(format!("--file={}", self.input))
                    } else {
                        a.push(format!("--camera={}", self.input));
                        if !self.mic.is_empty() {
                            a.push(format!("--mic={}", self.mic));
                        }
                    }
                    self.confirmed = false;
                    self.starting_camera = self.source == 1;
                    self.send(Task::Run(a));
                }
            },
        );
    }
    fn allocate(&mut self, ui: &mut Ui) {
        hint(
            ui,
            "Connect to the publisher and your other device. Match its full wallet ID before sending.",
        );
        let mut peers = self.data.status["peers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>();
        peers.sort();
        for (label, choice) in [
            ("Publisher", &mut self.issuer),
            ("Device", &mut self.headset),
        ] {
            ui.horizontal(|ui| {
                hint(ui, label);
                egui::ComboBox::from_id_salt(label)
                    .selected_text(if choice.is_empty() {
                        "Select a connected peer"
                    } else {
                        choice.as_str()
                    })
                    .show_ui(ui, |ui| {
                        for &peer in &peers {
                            if ui.selectable_value(choice, peer.to_owned(), peer).changed() {
                                self.reviewed = false;
                            }
                        }
                    });
            });
        }
        ui.horizontal(|ui| {
            hint(ui, "Lifetime total");
            if ui
                .add(
                    egui::DragValue::new(&mut self.total)
                        .range(1..=1_000_000)
                        .suffix(" MB"),
                )
                .changed()
            {
                self.reviewed = false;
            }
        });
        hint(
            ui,
            "Only the increase is sent. Going from 50 MB to 75 MB moves 25 MB. This cannot be reversed.",
        );
        let valid = self.issuer != self.headset
            && peers.contains(&self.issuer.as_str())
            && peers.contains(&self.headset.as_str());
        if !valid {
            self.reviewed = false;
        }
        ui.add_enabled_ui(valid, |ui| {
            ui.checkbox(
                &mut self.reviewed,
                "I checked both wallet IDs and the lifetime total",
            );
            if ui
                .add_enabled(self.reviewed, egui::Button::new("Send earned test credit"))
                .clicked()
            {
                self.reviewed = false;
                self.command(&[
                    "wallet",
                    "allocate",
                    "--publisher",
                    &self.issuer,
                    "--to",
                    &self.headset,
                    "--total",
                    &format!("{}MB", self.total),
                    "--yes",
                ]);
            }
        });
    }
}
impl eframe::App for App {
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.player = None;
        if let Some(gl) = gl {
            self.renderer.destroy(gl);
        }
    }

    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(data) = self.rx.try_recv() {
            self.data = data;
            self.network.refresh(&self.data.status);
            if self.data.capture_attempted {
                self.starting_camera = false;
            }
            if self.data.watch_attempted {
                self.opening = false;
            }
            if let Some(mut info) = self.data.playback.take() {
                if info["title"].is_null()
                    && let Some(row) = self.data.rows.iter().find(|r| r["id"] == info["id"])
                {
                    info["title"] = row["title"].clone();
                }
                self.player = Some(playback::Player::new(ctx, &info));
                self.playback_error = None;
                self.tab = 0;
            } else if self.data.status.is_object()
                && self.data.status["viewing"].is_null()
                && self.player.take().is_some()
                && self.tab == 0
            {
                self.playback_error =
                    Some("Playback ended. Select a live broadcast to watch again.");
            }
            if let Some(cameras) = self.data.camera_scan.take() {
                self.cameras_found(cameras);
            }
            if self.data.booted {
                self.booting = false;
            }
            if !self.limits_dirty && self.data.status.is_object() {
                self.up = (self.data.status["upload_bytes_per_second"]
                    .as_u64()
                    .unwrap_or_default()
                    / 125000)
                    .clamp(1, 10000) as u32;
                self.monthly = (self.data.status["monthly_bytes"]
                    .as_u64()
                    .unwrap_or_default()
                    / 1_000_000_000)
                    .clamp(1, 100000) as u32;
            }
        }
        if self.last.elapsed() >= Duration::from_secs(2) {
            self.last = Instant::now();
            self.send(Task::Refresh(self.query.clone()));
        }
        ctx.request_repaint_after(Duration::from_millis(500));
        #[cfg(feature = "ui-test")]
        if self.tab == 1 {
            // Exercise the camera form without querying or opening a device.
            self.camera_preset();
            self.cameras_found(vec![
                ("External".into(), "USB camera".into()),
                ("Built-in".into(), "FaceTime HD Camera".into()),
            ]);
        }
        if let Some(reason) = self.player.as_ref().and_then(|p| p.error()) {
            self.playback_error = Some(reason);
            self.stop_player();
        }
        if self.player.as_ref().is_some_and(|p| p.fullscreen) {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(C::BLACK).inner_margin(6))
                .show(ctx, |ui| self.show_player(ui));
            return;
        }
        let on = self.data.status.is_object();
        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(18, 10)),
            )
            .show(ctx, |ui| self.relay_bar(ui));
        egui::SidePanel::left("navigation")
            .resizable(false)
            .exact_width(200.)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(18))
            .show(ctx, |ui| {
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(30., 30.), egui::Sense::hover());
                    let p = ui.painter();
                    let c = rect.center();
                    for dx in [-5., 5.] {
                        p.circle_stroke(c + vec2(dx, 0.), 9., egui::Stroke::new(2_f32, MINT));
                    }
                    ui.label(Text::new("Pepper Tube VR").size(17.).strong());
                });
                ui.add_space(20.);
                for (i, label) in ["Watch", "Broadcast", "Network"].into_iter().enumerate() {
                    let active = self.tab == i;
                    let button = egui::Button::new(Text::new(label).color(if active {
                        MINT
                    } else {
                        LIGHT
                    }))
                    .min_size(vec2(160., 38.))
                    .fill(if active {
                        C::from_rgb(33, 62, 65)
                    } else {
                        PANEL
                    });
                    if ui.add_enabled(on || i != 1, button).clicked() {
                        self.tab = i;
                        if i == 1 && !self.broadcast_visited && self.data.status["capture"] != true
                        {
                            self.broadcast_visited = true;
                            self.camera_preset();
                            self.scan_cameras();
                        }
                    }
                }
                ui.add_space(24.);
                ui.separator();
                if self.tab != 2 {
                    network::summary(ui, &self.data.status, self.booting);
                }
                if on {
                    if self.data.status["capture"] == true && action(ui, "Stop broadcast", LIVE) {
                        self.stop_broadcast();
                    }
                    if self.data.status["viewing"].is_string()
                        && (self.tab != 0 || self.player.is_none())
                        && ui.button("Stop watching").clicked()
                    {
                        self.stop_player();
                    }
                }
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(INK).inner_margin(28))
            .show(ctx, |ui| {
                if self.tab == 0 && self.player.is_some() {
                    self.show_player(ui);
                    return;
                }
                if self.tab == 0 && self.opening {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        hint(ui, "Joining broadcast…");
                    });
                    return;
                }
                if self.tab == 0 || (!on && self.tab != 2) {
                    self.discover(ui);
                    return;
                }
                egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
                    1 => self.broadcast(ui),
                    _ => self.network(ui),
                });
            });
        #[cfg(feature = "ui-test")]
        self.smoke.frame(
            ctx,
            &self.data,
            &self.tx,
            (&mut self.tab, &mut self.relay_open, &mut self.network),
            self.player.as_ref(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cameras_never_inherit_a_file_or_test_format() {
        for previous in 0..4 {
            let mut args = Vec::new();
            add_format_args(&mut args, 1, previous);
            assert_eq!(args, ["--projection=auto"]);
        }
        let mut args = Vec::new();
        add_format_args(&mut args, 0, 2);
        assert_eq!(args, ["--projection=180", "--layout=sbs-lr"]);
        assert_eq!(
            broadcast_format(
                &serde_json::json!({"broadcast_projection":180,"broadcast_layout":"sbs-lr"})
            ),
            Some("180° stereo video")
        );
    }

    #[test]
    fn selects_builtin_by_name_and_keeps_an_explicit_choice() {
        let cameras = vec![
            ("phone".into(), "Phone Camera".into()),
            ("desk".into(), "Phone Desk View Camera".into()),
            ("mac".into(), "FaceTime HD Camera".into()),
        ];
        assert_eq!(mac_camera_selection(&cameras, ""), "mac");
        assert_eq!(mac_camera_selection(&cameras, "phone"), "phone");
        assert!(mac_camera_selection(&cameras, "removed").is_empty());
        assert!(mac_camera_selection(&cameras[..2], "").is_empty());
        assert!(mac_camera_selection(&[], "").is_empty());
    }

    #[test]
    fn ambiguous_camera_names_require_a_choice() {
        let cameras = vec![
            ("a".into(), "FaceTime HD Camera".into()),
            ("b".into(), "FaceTime HD Camera (Built-in)".into()),
        ];
        assert!(mac_camera_selection(&cameras, "").is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "lists local Mac cameras with the release CLI, requires a built-in camera"]
    fn detects_mac_camera_through_desktop_worker() {
        let profile = tempfile::tempdir().unwrap();
        let (tx, rx, worker) = bridge::connect(Default::default(), Some(profile.path().to_owned()));
        tx.send(Task::ScanCameras).unwrap();
        let data = rx.recv_timeout(Duration::from_secs(12)).unwrap();
        tx.send(Task::Exit).unwrap();
        worker.join().unwrap();
        let cameras = data.camera_scan.unwrap();
        let selected = mac_camera_selection(&cameras, "");
        assert!(!selected.is_empty(), "{}", data.notice);
        assert!(!selected.contains(':'));
        assert!(
            !data.status.is_object(),
            "Camera discovery must not start a node"
        );
    }
}

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod bridge;
#[cfg(feature = "ui-test")]
mod ui_test;
use bridge::{Snapshot, Task};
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
        "PeerTubeVR",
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
fn loopback(addr: &str) -> bool {
    addr.starts_with("/ip4/127.") || addr.starts_with("/ip6/::1/")
}
fn human(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1e9)
    } else {
        format!("{:.1} MB", bytes as f64 / 1e6)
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
    lan: bool,
    trial: bool,
    webcam_setup: bool,
    query: String,
    address: String,
    nick: String,
    title: String,
    desc: String,
    tags: String,
    source: usize,
    input: String,
    mic: String,
    format: usize,
    rate: u32,
    width: u32,
    confirmed: bool,
    cap: u32,
    up: u32,
    monthly: u32,
    player: usize,
    issuer: String,
    headset: String,
    total: u32,
    reviewed: bool,
}
impl Drop for App {
    fn drop(&mut self) {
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
        let (tx, rx, worker) = bridge::connect(cc.egui_ctx.clone(), None);
        let _ = tx.send(Task::Refresh(String::new()));
        Self {
            #[cfg(feature = "ui-test")]
            smoke: ui_test::Smoke::new(),
            tx,
            rx,
            worker: Some(worker),
            data: Default::default(),
            last: Instant::now(),
            tab: 0,
            lan: false,
            trial: false,
            webcam_setup: false,
            query: String::new(),
            address: String::new(),
            nick: String::new(),
            title: "My panorama".into(),
            desc: String::new(),
            tags: String::new(),
            source: 0,
            input: String::new(),
            mic: String::new(),
            format: 0,
            rate: 8,
            width: 1920,
            confirmed: false,
            cap: 500,
            up: 50,
            monthly: 500,
            player: 0,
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
        self.format = 3;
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
    fn start(&mut self, ui: &mut Ui) {
        ui.label(Text::new("Start a node").size(31.).strong());
        hint(
            ui,
            "Your node finds public broadcasts, handles playback and tracks bandwidth.",
        );
        ui.add_space(10.);
        if action(ui, "Set up LAN webcam", MINT) {
            self.webcam_setup = true;
            self.send(Task::Boot {
                lan: true,
                trial: true,
            });
        }
        hint(
            ui,
            "Use on a trusted network. Discovers peers on all interfaces and offers 1 GB of test credit per new viewer. Choose a camera before going live.",
        );
        ui.separator();
        ui.strong("Custom setup");
        ui.checkbox(&mut self.lan, "Discover and accept peers on the network");
        hint(
            ui,
            if self.lan {
                "Listens on all network interfaces. Use only on a trusted test network."
            } else {
                "Local only. Run the test broadcast on this computer."
            },
        );
        ui.checkbox(
            &mut self.trial,
            "Offer 1 GB of starting test credit to each new viewer",
        );
        hint(
            ui,
            "Applies to your broadcasts on this node. Test balances have no monetary value.",
        );
        ui.add_space(10.);
        if action(
            ui,
            if self.lan {
                "Start network node"
            } else {
                "Start local node"
            },
            MINT,
        ) {
            self.webcam_setup = false;
            self.tab = 0;
            self.send(Task::Boot {
                lan: self.lan,
                trial: self.trial,
            });
        }
        ui.add_space(18.);
        ui.separator();
        hint(
            ui,
            "The first start creates a local identity. Camera, microphone and relay stay off.",
        );
    }
    fn discover(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(Text::new("Live broadcasts").strong().size(26.));
            if ui
                .button(if self.data.demo {
                    "End local demo"
                } else {
                    "Try local demo"
                })
                .clicked()
            {
                self.send(Task::Demo(!self.data.demo));
            }
        });
        ui.add_space(4.);
        let resp = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .margin(10)
                .desired_width(f32::INFINITY)
                .hint_text("Search by title, description, nickname or tag"),
        );
        if resp.changed() {
            self.last = Instant::now() - Duration::from_millis(1750);
        }
        ui.horizontal_wrapped(|ui| {
            hint(ui, "Player");
            for (i, p) in ["Browser", "VLC", "FFplay"].into_iter().enumerate() {
                ui.selectable_value(&mut self.player, i, p);
            }
            hint(ui, "Limit");
            ui.add(
                egui::DragValue::new(&mut self.cap)
                    .range(1..=10000)
                    .suffix(" MB"),
            );
        });
        hint(
            ui,
            "The browser plays 2D and panoramic feeds. Each session spends up to the limit in test credits.",
        );
        ui.separator();
        if self.data.rows.is_empty() {
            ui.add_space(18.);
            ui.label(
                Text::new(if self.data.demo {
                    "Waiting for the first fragments…"
                } else {
                    "No matching streams"
                })
                .strong()
                .size(19.),
            );
            hint(
                ui,
                "Go live on another laptop. If it doesn't appear, connect by address in Network.",
            );
            if ui.button("Connect a peer").clicked() {
                self.tab = 3;
            }
        }
        let mut requested_tag = None;
        for row in &self.data.rows {
            let id = row["id"].as_str().unwrap_or_default();
            let host = row["publisher"].as_str().unwrap_or_default();
            let ready = row["segments"].as_u64().unwrap_or(0) >= 3;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    Text::new(if ready { "LIVE" } else { "BUFFERING" })
                        .color(MINT)
                        .strong(),
                );
                ui.label(
                    Text::new(row["title"].as_str().unwrap_or(""))
                        .size(20.)
                        .strong(),
                );
                if row["projection"] == 0 {
                    hint(ui, "2D");
                } else {
                    hint(
                        ui,
                        &format!(
                            "{}°   {}",
                            row["projection"],
                            row["layout"].as_str().unwrap_or_default()
                        ),
                    );
                }
            });
            hint(
                ui,
                &format!(
                    "{}   /   …{}",
                    row["nickname"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Publisher"),
                    &host[host.len().saturating_sub(9)..]
                ),
            );
            if let Some(d) = row["description"].as_str().filter(|v| !v.is_empty()) {
                ui.label(d);
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(ready, egui::Button::new("Watch live"))
                    .clicked()
                {
                    self.command(&[
                        "watch",
                        id,
                        "--max-spend",
                        &format!("{}MB", self.cap),
                        "--yes",
                        "--player",
                        ["browser", "vlc", "ffplay"][self.player],
                    ]);
                }
                if ui.button("Check balance").clicked() {
                    self.command(&["wallet", "balance", "--publisher", host]);
                }
                for tag in row["tags"].as_array().into_iter().flatten() {
                    if ui
                        .link(format!("#{}", tag.as_str().unwrap_or_default()))
                        .clicked()
                    {
                        requested_tag = tag.as_str().map(str::to_owned);
                    }
                }
            });
            ui.separator();
        }
        if let Some(tag) = requested_tag {
            self.query = tag;
            self.send(Task::Refresh(self.query.clone()));
        }
    }
    fn broadcast(&mut self, ui: &mut Ui) {
        ui.label(Text::new("Broadcast").strong().size(26.));
        if self.data.status["capture"] == true {
            if self.data.status["broadcast"].is_string() {
                ui.colored_label(MINT, "Live to connected peers");
                hint(ui, "Open Watch to see other laptops while you broadcast.");
            } else {
                hint(ui, "Starting capture… Allow camera access if prompted.");
            }
            if action(ui, "Stop broadcast", LIVE) {
                self.command(&["stream", "stop"]);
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
                        self.command(&["devices"]);
                    }
                }
            }
            if self.source == 1 && ui.button("Refresh cameras").clicked() {
                self.input.clear();
                self.confirmed = false;
                self.command(&["devices"]);
            }
        });
        if self.source == 1 {
            if self.data.cameras.is_empty() {
                if field(ui, "Camera ID", &mut self.input) {
                    self.confirmed = false;
                }
                hint(
                    ui,
                    if cfg!(target_os = "macos") {
                        "Enter the camera name or index from ptvr devices."
                    } else if cfg!(windows) {
                        "Enter the exact camera name from ptvr devices."
                    } else {
                        "Enter the camera path, e.g. /dev/video0."
                    },
                );
            } else {
                let label = self
                    .data
                    .cameras
                    .iter()
                    .find(|(id, _)| id == &self.input)
                    .map_or("Choose a camera on this computer", |(_, name)| {
                        name.as_str()
                    });
                egui::ComboBox::from_id_salt("camera")
                    .width(ui.available_width())
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for (id, name) in &self.data.cameras {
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
            if self.data.status["addresses"]
                .as_array()
                .is_some_and(|addresses| addresses.iter().all(|a| a.as_str().is_some_and(loopback)))
            {
                hint(
                    ui,
                    "Local only. To reach another laptop, stop the node in Network and choose Set up LAN webcam.",
                );
            } else if self.data.status["test_credit"] == 0 {
                hint(
                    ui,
                    "New viewers need credit. For testing, stop the node in Network and choose Set up LAN webcam.",
                );
            }
        }
        if self.source == 2 {
            field(ui, "File path", &mut self.input);
        }
        ui.horizontal_wrapped(|ui| {
            for (i, p) in ["360° mono", "180° mono", "180° stereo L/R", "2D flat"]
                .iter()
                .enumerate()
            {
                ui.selectable_value(&mut self.format, i, *p);
            }
        });
        ui.horizontal_wrapped(|ui| {
            hint(ui, "Width");
            for w in [1280, 1920, 3840] {
                ui.add_enabled_ui(w < 3840 || self.format != 1, |ui| {
                    ui.selectable_value(&mut self.width, w, w.to_string());
                });
            }
            ui.add(egui::Slider::new(&mut self.rate, 1..=20).suffix(" Mbps"));
        });
        if self.format == 1 {
            self.width = self.width.min(1920);
        }
        field(ui, "Title", &mut self.title);
        field(ui, "Description", &mut self.desc);
        field(ui, "Tags", &mut self.tags);
        hint(
            ui,
            if self.format == 3 {
                "2D preserves the image proportions. Separate tags with commas."
            } else {
                "Use commas between tags. Choose an already stitched image in the selected format."
            },
        );
        ui.checkbox(
            &mut self.confirmed,
            "I understand this feed will be public to connected peers.",
        );
        ui.add_enabled_ui(
            self.confirmed
                && !self.title.trim().is_empty()
                && (self.source == 0 || !self.input.trim().is_empty())
                && (self.source != 1
                    || self.data.cameras.is_empty()
                    || self.data.cameras.iter().any(|(id, _)| id == &self.input)),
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
                        (
                            "--projection",
                            ["360", "180", "180", "flat"][self.format].into(),
                        ),
                        (
                            "--layout",
                            if self.format == 2 { "sbs-lr" } else { "mono" }.into(),
                        ),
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
                    self.send(Task::Run(a));
                }
            },
        );
    }
    fn relay(&mut self, ui: &mut Ui) {
        ui.label(Text::new("Relay bandwidth").strong().size(26.));
        let on = self.data.status["relay"] == true;
        hint(
            ui,
            "Forward encrypted fragments when another viewer needs them. Idle time earns no credit.",
        );
        if action(
            ui,
            if on { "Pause relay" } else { "Enable relay" },
            if on { LIVE } else { MINT },
        ) {
            self.command(&["relay", if on { "pause" } else { "resume" }]);
        }
        hint(
            ui,
            "An enabled relay keeps the node running after you close this window.",
        );
        ui.separator();
        let s = &self.data.status;
        for (key, label) in [
            ("uploaded", "Media sent"),
            ("downloaded", "Media requested"),
            ("relayed", "Forwarded for other peers"),
            ("cached", "In memory"),
        ] {
            ui.horizontal(|ui| {
                ui.add_sized([220., 25.], egui::Label::new(label));
                ui.strong(human(s[key].as_u64().unwrap_or_default()));
            });
        }
        ui.separator();
        hint(
            ui,
            &format!(
                "Current limits    {} Mbps   /   {} monthly",
                s["upload_bytes_per_second"].as_u64().unwrap_or(0) / 125000,
                human(s["monthly_bytes"].as_u64().unwrap_or(0))
            ),
        );
        ui.horizontal(|ui| {
            ui.add(
                egui::DragValue::new(&mut self.up)
                    .range(1..=10000)
                    .suffix(" Mbps"),
            );
            ui.add(
                egui::DragValue::new(&mut self.monthly)
                    .range(1..=100000)
                    .suffix(" GB"),
            );
            if ui.button("Apply limits").clicked() {
                self.command(&[
                    "relay",
                    "limits",
                    "--upload",
                    &format!("{}Mbps", self.up),
                    "--monthly",
                    &format!("{}GB", self.monthly),
                ]);
            }
        });
        hint(
            ui,
            "Counts media payloads in both directions. Protocol overhead is extra. Changes apply until restart.",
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
    fn network(&mut self, ui: &mut Ui) {
        ui.label(Text::new("Network").strong().size(26.));
        hint(
            ui,
            "To connect laptops manually, copy the address for your Wi-Fi or Ethernet network. Paste it in Peer address on the other laptop.",
        );
        for addr in self.data.status["addresses"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
        {
            ui.horizontal_wrapped(|ui| {
                let label = if loopback(addr) {
                    "Copy (this computer only)"
                } else {
                    "Copy"
                };
                if ui.button(label).clicked() {
                    ui.ctx().copy_text(addr.into());
                }
                ui.monospace(addr);
            });
        }
        field(ui, "Peer address", &mut self.address);
        if ui.button("Connect").clicked() {
            self.command(&["peers", "add", self.address.trim()]);
        }
        ui.separator();
        ui.strong("Wallet");
        ui.monospace(self.data.status["wallet"].as_str().unwrap_or(""));
        hint(
            ui,
            &format!(
                "Current nickname    {}",
                self.data.status["nickname"].as_str().unwrap_or("")
            ),
        );
        field(ui, "Nickname", &mut self.nick);
        if ui.button("Save nickname").clicked() {
            self.command(&["wallet", "nickname", &self.nick]);
        }
        hint(
            ui,
            "Name changes appear on your next broadcast. Test balances are held by each publisher.",
        );
        ui.collapsing("Send earnings to another device", |ui| self.allocate(ui));
        ui.add_space(14.);
        if action(ui, "Stop node", LIVE) {
            self.command(&["node", "stop"]);
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(data) = self.rx.try_recv() {
            self.data = data;
            if self.webcam_setup && self.data.status.is_object() {
                self.webcam_setup = false;
                self.tab = 1;
                self.camera_preset();
                self.command(&["devices"]);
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
            self.data.cameras = vec![("0".into(), "Test webcam".into())];
            self.input = "0".into();
        }
        let on = self.data.status.is_object();
        egui::TopBottomPanel::bottom("status")
            .frame(egui::Frame::new().fill(PANEL).inner_margin(14))
            .show(ctx, |ui| {
                let err = self.data.status["capture_error"].as_str();
                egui::ScrollArea::vertical().max_height(90.).show(ui, |ui| {
                    if let Some(e) = err {
                        ui.colored_label(LIVE, e);
                    }
                    if !self.data.notice.is_empty() {
                        ui.label(&self.data.notice);
                    } else {
                        hint(
                            ui,
                            "Experimental network    /    Publisher-local test credit",
                        );
                    }
                });
            });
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
                    ui.label(Text::new("PeerTubeVR").size(20.).strong());
                });
                ui.add_space(20.);
                ui.add_enabled_ui(on, |ui| {
                    for (i, label) in ["Watch", "Broadcast", "Relay", "Network"]
                        .into_iter()
                        .enumerate()
                    {
                        let active = self.tab == i;
                        if ui
                            .add_sized(
                                [160., 38.],
                                egui::Button::new(Text::new(label).color(if active {
                                    MINT
                                } else {
                                    LIGHT
                                }))
                                .fill(if active {
                                    C::from_rgb(33, 62, 65)
                                } else {
                                    PANEL
                                }),
                            )
                            .clicked()
                        {
                            self.tab = i;
                        }
                    }
                });
                ui.add_space(24.);
                ui.separator();
                ui.colored_label(
                    if on { MINT } else { MUTED },
                    if on { "Node online" } else { "Node offline" },
                );
                if on {
                    let n = self.data.status["peers"].as_array().map_or(0, Vec::len);
                    hint(
                        ui,
                        &if n == 1 {
                            "1 peer connected".into()
                        } else {
                            format!("{n} peers connected")
                        },
                    );
                    hint(
                        ui,
                        if self.data.status["relay"] == true {
                            "Relay enabled"
                        } else {
                            "Relay paused"
                        },
                    );
                    if self.data.status["capture"] == true && action(ui, "Stop broadcast", LIVE) {
                        self.command(&["stream", "stop"]);
                    }
                    if self.data.status["viewing"].is_string()
                        && ui.button("Stop watching").clicked()
                    {
                        self.command(&["close"]);
                    }
                }
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(INK).inner_margin(28))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if !on {
                        self.start(ui);
                    } else {
                        match self.tab {
                            0 => self.discover(ui),
                            1 => self.broadcast(ui),
                            2 => self.relay(ui),
                            _ => self.network(ui),
                        }
                    }
                });
            });
        #[cfg(feature = "ui-test")]
        self.smoke.frame(ctx, &self.data, &self.tx, &mut self.tab);
    }
}

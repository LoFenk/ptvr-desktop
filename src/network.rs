//! Keep network identifiers out of the main view. The speed check targets a
//! connected Pepper Tube VR device and doesn't depend on a hosted service.
use super::*;
use serde_json::Value;

#[derive(PartialEq, Debug)]
enum Connection {
    Starting,
    Offline,
    Searching,
    Connected { local: usize, internet: usize },
}

impl Connection {
    fn read(status: &Value, booting: bool) -> Self {
        if !status.is_object() {
            return if booting {
                Self::Starting
            } else {
                Self::Offline
            };
        }
        let total = status["peers"].as_array().map_or(0, Vec::len);
        if total == 0 {
            return Self::Searching;
        }
        let local = status["lan_peers"]
            .as_array()
            .map_or(0, Vec::len)
            .min(total);
        Self::Connected {
            local,
            internet: total - local,
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Starting => "Connecting…".into(),
            Self::Offline => "Disconnected".into(),
            Self::Searching => "Looking for devices".into(),
            Self::Connected { local, internet } => match local + internet {
                1 => "Connected to 1 device".into(),
                n => format!("Connected to {n} devices"),
            },
        }
    }

    fn detail(&self) -> String {
        match self {
            Self::Starting => "Starting Pepper Tube VR on this computer.".into(),
            Self::Offline => "Reconnect to watch, broadcast or relay video.".into(),
            Self::Searching => {
                "Open Pepper Tube VR on another device on the same Wi-Fi or Ethernet network."
                    .into()
            }
            Self::Connected { internet: 0, .. } => {
                "On your local network. Watching local broadcasts is free.".into()
            }
            Self::Connected { local: 0, .. } => {
                "Connected over the internet. Watching uses credit.".into()
            }
            Self::Connected { local, internet } => {
                format!("{local} on your local network  ·  {internet} over the internet")
            }
        }
    }
}

pub(super) fn summary(ui: &mut Ui, status: &Value, booting: bool) {
    let connection = Connection::read(status, booting);
    if let Connection::Connected { local, internet } = connection {
        ui.colored_label(MINT, "Connected");
        hint(ui, &format!("{local} local  ·  {internet} internet"));
    } else {
        hint(ui, &connection.label());
    }
}

fn contains(status: &Value, key: &str, peer: &str) -> bool {
    status[key]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|id| id == peer))
}

fn target(status: &Value) -> Option<(&str, bool)> {
    let peer = status["speed_test_peer"].as_str()?;
    contains(status, "peers", peer).then(|| (peer, contains(status, "lan_peers", peer)))
}

type Sample = Result<Value, &'static str>;

struct Check {
    peer: String,
    lan: bool,
    started: Instant,
    reply: mpsc::Receiver<Sample>,
    result: Option<Sample>,
}

impl Check {
    fn poll(&mut self) {
        if self.result.is_none() {
            self.result = match self.reply.try_recv() {
                Ok(sample) => Some(sample.and_then(|v| {
                    if v["peer"] == self.peer
                        && v["lan"] == self.lan
                        && ["download_mbps", "upload_mbps", "latency_ms"]
                            .iter()
                            .all(|k| v[*k].as_f64().is_some_and(|n| n.is_finite() && n > 0.))
                    {
                        Ok(v)
                    } else {
                        Err("The connection changed. Run the test again.")
                    }
                })),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Err("The test stopped. Try again.")),
            };
        }
    }

    fn current(&self, status: &Value) -> bool {
        contains(status, "peers", &self.peer)
            && contains(status, "lan_peers", &self.peer) == self.lan
            && target(status).is_some_and(|(_, lan)| lan == self.lan)
            && self.started.elapsed() < Duration::from_secs(300)
    }
}

#[derive(Default)]
pub(super) struct Network {
    check: Option<Check>,
    address: String,
    copied: Option<Instant>,
    pending: Option<(String, Instant)>,
    nickname: Option<String>,
}

impl Network {
    #[cfg(feature = "ui-test")]
    pub fn measured(&self) -> bool {
        matches!(
            self.check.as_ref().and_then(|c| c.result.as_ref()),
            Some(Ok(_))
        )
    }

    pub fn refresh(&mut self, status: &Value) {
        if self.check.as_ref().is_some_and(|c| !c.current(status)) {
            self.check = None;
        }
        if !status.is_object() {
            self.pending = None;
            self.copied = None;
        }
        if self
            .nickname
            .as_deref()
            .is_some_and(|n| status["nickname"] == n)
        {
            self.nickname = None;
        }
    }

    pub fn start(&mut self, status: &Value, tx: &mpsc::Sender<Task>) {
        if let Some((peer, lan)) = target(status) {
            let (result, reply) = mpsc::channel();
            let _ = tx.send(Task::SpeedTest {
                peer: peer.into(),
                lan,
                result,
            });
            self.check = Some(Check {
                peer: peer.into(),
                lan,
                started: Instant::now(),
                reply,
                result: None,
            });
        }
    }

    fn speed(&mut self, ui: &mut Ui, status: &Value, tx: &mpsc::Sender<Task>) {
        ui.label(Text::new("Speed test").size(18.).strong());
        let Some((_, lan)) = target(status) else {
            if status["peers"].as_array().is_some_and(|p| !p.is_empty()) {
                hint(
                    ui,
                    "Waiting for a compatible device. Check that both apps are up to date.",
                );
            } else {
                hint(
                    ui,
                    "Connect a second device to test upload and download speed.",
                );
            }
            ui.add_enabled(false, egui::Button::new("Run speed test"));
            return;
        };
        let mut cooldown = 0;
        let mut label = "Run speed test";
        if let Some(check) = &mut self.check {
            check.poll();
            let Some(sample) = &check.result else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    hint(ui, "Testing upload and download…");
                });
                return;
            };
            match sample {
                Ok(measurement) => {
                    let where_to = if check.lan {
                        "Local network"
                    } else {
                        "Internet"
                    };
                    let age = check.started.elapsed().as_secs() / 60;
                    let when = if age == 0 {
                        "Just now".into()
                    } else {
                        format!("{age} min ago")
                    };
                    hint(
                        ui,
                        &format!("{where_to}  ·  {when}  ·  Estimated speed to one device"),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for (key, name, unit, help) in [
                            ("download_mbps", "Download", "Mbps", "How fast you can receive video from this device."),
                            ("upload_mbps", "Upload", "Mbps", "How fast you can send video to this device when broadcasting or relaying."),
                            ("latency_ms", "Response time", "ms", "How long it took the device to reply. A shorter time is better."),
                        ] {
                            let number = measurement[key].as_f64().unwrap_or_default();
                            let value = if number < 0.1 {
                                "<0.1".to_owned()
                            } else {
                                format!("{number:.1}")
                            };
                            ui.vertical(|ui| {
                                ui.set_min_width(140.);
                                ui.spacing_mut().item_spacing.y = 4.;
                                hint(ui, name);
                                ui.label(Text::new(format!("{value} {unit}")).size(19.).strong());
                            }).response.on_hover_text(help);
                        }
                    });
                    label = "Test again";
                }
                Err(message) => {
                    ui.colored_label(LIVE, *message);
                    label = "Try again";
                }
            }
            cooldown = (if check.lan { 8_u64 } else { 30 })
                .saturating_sub(check.started.elapsed().as_secs());
        } else if lan {
            hint(
                ui,
                "Estimate upload and download speeds to one device on your local network.",
            );
        } else {
            hint(
                ui,
                "Test one internet connection. This uses 500 KB of data and no credit.",
            );
        }
        ui.add_space(2.);
        if cooldown > 0 {
            ui.add_enabled(false, egui::Button::new(format!("{label} in {cooldown}s")));
        } else if action(ui, label, MINT) {
            self.start(status, tx);
        }
    }
}

impl App {
    pub(super) fn network(&mut self, ui: &mut Ui) {
        ui.label(Text::new("Network").strong().size(26.));
        ui.add_space(12.);
        let status = &self.data.status;
        let connection = Connection::read(status, self.booting);
        ui.horizontal(|ui| {
            if matches!(connection, Connection::Connected { .. }) {
                let (rect, _) = ui.allocate_exact_size(vec2(22., 22.), egui::Sense::hover());
                let center = rect.center();
                let line = egui::Stroke::new(1.8_f32, MINT);
                ui.painter().circle_stroke(center, 10., line);
                ui.painter().add(egui::Shape::line(
                    vec![
                        center + vec2(-5., 0.),
                        center + vec2(-1., 4.),
                        center + vec2(5., -4.),
                    ],
                    line,
                ));
            } else if connection != Connection::Offline {
                ui.spinner();
            }
            ui.label(Text::new(connection.label()).strong().size(20.));
        });
        hint(ui, &connection.detail());
        if !status.is_object() {
            if !self.booting && action(ui, "Reconnect", MINT) {
                self.booting = true;
                self.send(Task::Boot);
            }
            return;
        }
        ui.add_space(10.);
        ui.separator();
        ui.add_space(6.);
        self.network.speed(ui, status, &self.tx);
        ui.add_space(14.);
        ui.separator();
        ui.add_space(2.);
        ui.collapsing("Connect manually", |ui| self.manual(ui));
        ui.collapsing("More options", |ui| self.options(ui));
    }

    fn manual(&mut self, ui: &mut Ui) {
        hint(
            ui,
            "If a device doesn’t appear automatically, paste its address below. To connect from the other device, copy this computer’s address instead.",
        );
        let addresses: Vec<_> = self.data.status["addresses"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|a| shareable(a))
            .collect();
        if !addresses.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for &addr in &addresses {
                    let label = if addresses.len() == 1 {
                        "Copy my address".into()
                    } else {
                        format!("Copy {}", addr.split('/').nth(2).unwrap_or_default())
                    };
                    if ui.button(label).clicked() {
                        ui.ctx().copy_text(addr.into());
                        self.network.copied = Some(Instant::now());
                    }
                }
                if self
                    .network
                    .copied
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(3))
                {
                    ui.colored_label(MINT, "Copied");
                }
            });
        }
        hint(
            ui,
            "Only share addresses with people you trust. This app remembers devices you add.",
        );
        ui.horizontal(|ui| {
            let entry = ui.add(
                egui::TextEdit::singleline(&mut self.network.address)
                    .password(true)
                    .hint_text("Paste the other device’s address")
                    .desired_width((ui.available_width() - 128.).max(140.))
                    .char_limit(513)
                    .margin(8),
            );
            if entry.changed() {
                self.network.pending = None;
            }
            let addr = self.network.address.trim();
            if ui
                .add_enabled(!addr.is_empty(), egui::Button::new("Connect"))
                .clicked()
                || (entry.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && !addr.is_empty())
            {
                let id = addr.rsplit('/').next().unwrap_or_default().to_owned();
                self.command(&["peers", "add", "--", addr]);
                self.network.pending = Some((id, Instant::now()));
                self.network.address.clear();
            }
        });
        if let Some((id, at)) = &self.network.pending {
            if contains(&self.data.status, "peers", id) {
                ui.colored_label(MINT, "Device connected");
            } else if !self.data.notice.starts_with("Couldn’t connect") {
                hint(
                    ui,
                    if at.elapsed() < Duration::from_secs(12) {
                        "Trying to connect…"
                    } else {
                        "Still waiting. Check that the other device is online and the address is current."
                    },
                );
            }
        }
    }

    fn options(&mut self, ui: &mut Ui) {
        ui.strong("Broadcast nickname");
        hint(
            ui,
            "Viewers can search for your next broadcast by this name.",
        );
        let current = self.data.status["nickname"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let mut name = self
            .network
            .nickname
            .clone()
            .unwrap_or_else(|| current.clone());
        ui.horizontal(|ui| {
            let input = egui::TextEdit::singleline(&mut name)
                .hint_text("Nickname")
                .desired_width((ui.available_width() - 132.).clamp(120., 320.))
                .margin(8)
                .char_limit(48);
            if ui.add(input).changed() {
                self.network.nickname = Some(name.clone());
            }
            if ui
                .add_enabled(
                    name != current && name.len() <= 48,
                    egui::Button::new("Save"),
                )
                .clicked()
            {
                self.command(&["wallet", "nickname", "--", &name]);
            }
        });
        if name.len() > 48 {
            ui.colored_label(LIVE, "That name is too long. Try a shorter nickname.");
        }
        if cfg!(feature = "device-transfers") {
            ui.collapsing("Send earnings to another device", |ui| self.allocate(ui));
        }
        ui.add_space(8.);
        hint(
            ui,
            "Disconnecting stops playback, broadcasting and relaying on this computer.",
        );
        if ui.button(Text::new("Disconnect").color(LIVE)).clicked() {
            self.player = None;
            self.command(&["node", "stop"]);
        }
    }
}

fn shareable(address: &str) -> bool {
    let mut parts = address.split('/');
    matches!(
        (parts.next(), parts.next()),
        (Some(""), Some("ip4" | "ip6"))
    ) && parts
        .next()
        .and_then(|s| s.parse::<std::net::IpAddr>().ok())
        .is_some_and(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn running_alone_is_not_connected() {
        assert_eq!(Connection::read(&Value::Null, true), Connection::Starting);
        assert_eq!(Connection::read(&Value::Null, false), Connection::Offline);
        let alone = json!({"peers":[], "addresses":["/ip4/127.0.0.1"], "wallet":"secret"});
        assert_eq!(Connection::read(&alone, false), Connection::Searching);
        assert!(target(&alone).is_none());
        let s = json!({"peers":["A","B"],"lan_peers":["B"],"speed_test_peer":"B"});
        assert_eq!(
            Connection::read(&s, false),
            Connection::Connected {
                local: 1,
                internet: 1
            }
        );
        assert_eq!(target(&s), Some(("B", true)));
        assert!(target(&json!({"peers":["old"]})).is_none());
    }

    #[test]
    fn only_copy_usable_addresses() {
        assert!(shareable("/ip4/192.168.1.2/udp/9999/quic-v1/p2p/id"));
        assert!(shareable("/ip6/fd00::22/tcp/9999/p2p/id"));
        for ip in ["/ip4/127.0.0.1", "/ip4/0.0.0.0", "/ip6/::1", "/ip6/::"] {
            assert!(!shareable(ip));
        }
    }

    #[test]
    fn speed_result_must_match_the_device_and_connection() {
        let mut network = Network::default();
        let status = json!({"peers":["A","B"],"lan_peers":["B"],"speed_test_peer":"B"});
        let (tx, rx) = mpsc::channel();
        network.start(&status, &tx);
        let Task::SpeedTest { peer, lan, result } = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(peer, "B");
        assert!(lan);
        result
            .send(Ok(
                json!({"peer":"A", "lan":true,"upload_mbps":1,"download_mbps":2,"latency_ms":3}),
            ))
            .unwrap();
        let check = network.check.as_mut().unwrap();
        check.poll();
        assert!(matches!(check.result, Some(Err(_))));
        network.refresh(&json!({"peers":["B"], "lan_peers":[]}));
        assert!(network.check.is_none());
    }
}

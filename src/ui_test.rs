//! Optional self-test. Render the application's own frames with temporary peers.
use super::*;
pub struct Smoke {
    step: usize,
    pending: bool,
    start: Instant,
}
impl Smoke {
    pub fn new() -> Self {
        let profile = std::env::var_os("PTVR_HOME").expect("use a new test profile");
        assert!(
            !std::path::Path::new(&profile).exists(),
            "use a new test profile"
        );
        assert!(std::env::var_os("PTVR_TEST_OUTPUT").is_some());
        Self {
            step: 0,
            pending: false,
            start: Instant::now(),
        }
    }
    pub fn frame(
        &mut self,
        ctx: &egui::Context,
        data: &Snapshot,
        tx: &mpsc::Sender<Task>,
        controls: (&mut usize, &mut bool, &mut network::Network),
        player: Option<&playback::Player>,
    ) {
        let (tab, expanded, network) = controls;
        if self.start.elapsed() > Duration::from_secs(55) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|event| {
                if let egui::Event::Screenshot { image, .. } = event {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        if let Some(image) = shot {
            let dest = std::path::PathBuf::from(std::env::var_os("PTVR_TEST_OUTPUT").unwrap())
                .join(format!("desktop-{}.png", self.step));
            let mut encoder = png::Encoder::new(
                std::fs::File::create(dest).unwrap(),
                image.width() as u32,
                image.height() as u32,
            );
            encoder.set_color(png::ColorType::Rgba);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(
                    &image
                        .pixels
                        .iter()
                        .flat_map(|p| p.to_array())
                        .collect::<Vec<_>>(),
                )
                .unwrap();
            self.pending = false;
            self.step += 1;
            match self.step {
                1 => {
                    tx.send(Task::Demo).unwrap();
                }
                2 => {
                    let id = data.rows[0]["id"].as_str().unwrap();
                    tx.send(Task::watch(id, 0)).unwrap();
                }
                3..=5 => {
                    if self.step == 3 {
                        tx.send(Task::Run(vec!["close".into()])).unwrap();
                    }
                    *expanded = self.step == 4;
                    *tab = match self.step {
                        3 => 1,
                        4 => 0,
                        _ => 2,
                    };
                }
                6 => {
                    network.start(&data.status, tx);
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(790., 580.)));
                }
                7 => {
                    tx.send(Task::Run(vec!["node".into(), "stop".into()]))
                        .unwrap();
                }
                8 => {
                    tx.send(Task::Boot).unwrap();
                }
                _ => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        } else if !self.pending
            && (self.step != 2 || player.is_some_and(|p| p.frame_number() >= 45))
            && (self.step != 0 || data.status.is_object())
            && (self.step != 6 || network.measured())
            && (self.step != 7 || !data.status.is_object())
            && (self.step != 8 || data.status.is_object())
            && (self.step < 3 || player.is_none())
            && (self.step != 1
                || (data.stills.len() == 3
                    && data
                        .rows
                        .iter()
                        .all(|v| v["segments"].as_u64().unwrap_or_default() >= 3)))
        {
            self.pending = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

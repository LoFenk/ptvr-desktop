//! Optional self-test. Render the application's own frames with temporary peers.
use super::*;
pub struct Smoke {
    step: usize,
    pending: bool,
    start: Instant,
}
impl Smoke {
    pub fn new() -> Self {
        assert!(
            std::env::var_os("PTVR_HOME").is_some()
                && std::env::var_os("PTVR_TEST_OUTPUT").is_some()
        );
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
        tab: &mut usize,
    ) {
        if self.start.elapsed() > Duration::from_secs(35) {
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
                    tx.send(Task::Boot {
                        lan: false,
                        trial: true,
                    })
                    .unwrap();
                    tx.send(Task::Demo(true)).unwrap();
                }
                2..=4 => *tab = self.step - 1,
                _ => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        } else if !self.pending
            && (self.step != 1
                || data
                    .rows
                    .first()
                    .is_some_and(|v| v["segments"].as_u64().unwrap_or_default() >= 3))
        {
            self.pending = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

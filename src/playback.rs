//! Embedded playback. The node authorizes fragments, FFmpeg decodes them
//! without a window, and this window owns the display and audio device.
mod audio;
mod decoder;
mod render;

use crate::{LIVE, MINT, MUTED, Text, Ui, action, hint};
use eframe::egui::{self, vec2};
pub(crate) use render::Renderer;
use serde_json::Value;
use std::{
    process::Child,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

struct Frame {
    size: [usize; 2],
    bytes: Vec<u8>,
    #[cfg(any(test, feature = "ui-test"))]
    number: u64,
    at: Instant,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    sound: AtomicBool,
    pcm: Arc<Mutex<audio::Pcm>>,
    frame: Mutex<Option<Arc<Frame>>>,
    child: Mutex<Option<Child>>,
    ctx: egui::Context,
    error: Mutex<Option<&'static str>>,
}

impl Shared {
    fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    fn fail(&self, reason: &'static str) {
        if !self.stop.swap(true, Ordering::AcqRel) {
            *self.error.lock().unwrap() = Some(reason);
            self.stop();
            self.ctx.request_repaint();
        }
    }
}

pub(crate) struct Player {
    pub session: Option<String>,
    title: String,
    projection: u16,
    stereo: bool,
    shared: Arc<Shared>,
    audio: Option<audio::Device>,
    audio_error: bool,
    pub fullscreen: bool,
    yaw: f32,
    pitch: f32,
    zoom: f32,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop();
        if self.fullscreen {
            self.shared
                .ctx
                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
    }
}

impl Player {
    pub fn new(ctx: &egui::Context, info: &Value) -> Self {
        let shared = Arc::new(Shared {
            ctx: ctx.clone(),
            ..Default::default()
        });
        let state = shared.clone();
        let playlist = info["playlist"].as_str().unwrap_or_default().to_owned();
        thread::spawn(move || {
            if let Err(reason) = decoder::run(&playlist, &state) {
                state.fail(reason);
            }
        });
        Self {
            session: info["session"].as_str().map(str::to_owned),
            title: info["title"].as_str().unwrap_or("Live broadcast").into(),
            projection: info["projection"].as_u64().unwrap_or_default() as u16,
            stereo: info["layout"] == "sbs-lr",
            shared,
            audio: None,
            audio_error: false,
            fullscreen: false,
            yaw: 0.,
            pitch: 0.,
            zoom: 1.,
        }
    }

    pub fn error(&self) -> Option<&'static str> {
        *self.shared.error.lock().unwrap()
    }

    #[cfg(any(test, feature = "ui-test"))]
    pub fn frame_number(&self) -> u64 {
        self.shared
            .frame
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |f| f.number)
    }

    #[cfg(test)]
    pub fn has_audio_sample(&self) -> bool {
        let mut samples = [0; 1920];
        self.shared.pcm.lock().unwrap().render(&mut samples);
        samples.iter().any(|b| *b != 0)
    }

    fn toggle_fullscreen(&mut self) {
        self.fullscreen = !self.fullscreen;
        self.shared
            .ctx
            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
    }

    // Return true when the viewer requests Stop.
    pub fn ui(&mut self, ui: &mut Ui, renderer: &Renderer) -> bool {
        let frame = self.shared.frame.lock().unwrap().clone();
        let vr = self.projection != 0;
        if !self.fullscreen {
            ui.horizontal(|ui| {
                ui.label(
                    Text::new(if frame.is_some() { "LIVE" } else { "JOINING" })
                        .color(MINT)
                        .strong(),
                );
                hint(
                    ui,
                    match (self.projection, self.stereo) {
                        (180, true) => "180° · Left eye",
                        (180, _) => "180°",
                        (360, _) => "360°",
                        _ => "2D",
                    },
                );
                ui.add(egui::Label::new(Text::new(&self.title).size(21.).strong()).truncate());
            });
        }
        let size = vec2(ui.available_width(), (ui.available_height() - 48.).max(64.));
        let (area, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        ui.painter().rect_filled(area, 0., egui::Color32::BLACK);
        if let Some(frame) = frame {
            let rect = if vr {
                if response.dragged() {
                    let delta = response.drag_delta() * (0.004 * self.zoom);
                    self.yaw -= delta.x;
                    if self.projection == 180 {
                        self.yaw = self.yaw.clamp(-1.57, 1.57);
                    }
                    self.pitch = (self.pitch + delta.y).clamp(-1.56, 1.56);
                }
                if response.hovered() {
                    self.zoom = (self.zoom - ui.input(|i| i.smooth_scroll_delta.y) * 0.002)
                        .clamp(0.32, 1.25);
                    ui.ctx().set_cursor_icon(if response.dragged() {
                        egui::CursorIcon::Grabbing
                    } else {
                        egui::CursorIcon::Grab
                    });
                }
                area
            } else {
                let original = vec2(frame.size[0] as f32, frame.size[1] as f32);
                egui::Rect::from_center_size(
                    area.center(),
                    original * (size.x / original.x).min(size.y / original.y),
                )
            };
            let view = render::View {
                camera: [self.yaw, self.pitch, rect.aspect_ratio(), self.zoom],
                projection: self.projection,
                stereo: self.stereo,
            };
            let waiting = frame.at.elapsed() > Duration::from_millis(1200);
            renderer.paint(ui, rect, view, frame, self.shared.clone());
            if waiting {
                egui::Spinner::new().color(MINT).paint_at(
                    ui,
                    egui::Rect::from_center_size(area.center(), vec2(36., 36.)),
                );
            }
        } else {
            egui::Spinner::new().color(MINT).paint_at(
                ui,
                egui::Rect::from_center_size(area.center() - vec2(0., 14.), vec2(32., 32.)),
            );
            ui.painter().text(
                area.center() + vec2(0., 22.),
                egui::Align2::CENTER_CENTER,
                "Loading live video…",
                egui::FontId::proportional(16.),
                MUTED,
            );
        }
        let mut stop = false;
        ui.horizontal_centered(|ui| {
            stop = action(ui, "Stop watching", LIVE);
            if self.shared.sound.load(Ordering::Acquire) {
                let label = if self.audio.is_some() {
                    "Mute"
                } else if self.audio_error {
                    "Retry audio"
                } else {
                    "Unmute"
                };
                let button = ui.button(label);
                if self.audio_error {
                    button.clone().on_hover_text(
                        "Audio unavailable. Check the sound output on this computer.",
                    );
                }
                if button.clicked() && self.audio.take().is_none() {
                    self.audio = audio::output(self.shared.pcm.clone());
                    self.audio_error = self.audio.is_none();
                }
            } else if self.shared.frame.lock().unwrap().is_some() {
                hint(ui, "Video only");
            }
            if vr {
                if ui.button("Recenter").clicked() {
                    self.yaw = 0.;
                    self.pitch = 0.;
                    self.zoom = 1.;
                }
                if ui.available_width() > 345. {
                    hint(ui, "Drag to look · Scroll to zoom");
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(if self.fullscreen {
                        "Exit fullscreen"
                    } else {
                        "Fullscreen"
                    })
                    .clicked()
                    || response.double_clicked()
                    || self.fullscreen && ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    self.toggle_fullscreen();
                }
            });
        });
        stop
    }
}

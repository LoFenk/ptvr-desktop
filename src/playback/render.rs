use super::{Frame, Shared};
use eframe::{
    egui, egui_glow,
    glow::{self, HasContext},
};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

#[derive(Default)]
pub(crate) struct Renderer(Arc<Mutex<Option<Gpu>>>);

#[derive(Clone, Copy)]
pub(super) struct View {
    pub camera: [f32; 4],
    pub projection: u16,
    pub stereo: bool,
}

impl Renderer {
    pub(super) fn paint(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        view: View,
        frame: Arc<Frame>,
        shared: Arc<Shared>,
    ) {
        let slot = self.0.clone();
        let callback = egui_glow::CallbackFn::new(move |_info, painter| {
            let mut gpu = slot.lock().unwrap();
            // SAFETY: egui_glow runs the callback on the current GL context,
            // with the viewport set to the video rectangle. All handles stay
            // in this renderer until eframe calls on_exit on the same context.
            unsafe {
                if gpu.is_none() {
                    match Gpu::new(painter.gl()) {
                        Ok(g) => *gpu = Some(g),
                        Err(e) => {
                            eprintln!("Video renderer: {e}");
                            shared.fail("This display could not initialize the video renderer.");
                            return;
                        }
                    }
                }
                gpu.as_mut().unwrap().draw(painter.gl(), &frame, view);
            }
        });
        ui.painter().add(egui::PaintCallback {
            rect,
            callback: Arc::new(callback),
        });
    }

    pub fn destroy(&self, gl: &glow::Context) {
        if let Some(g) = self.0.lock().unwrap().take() {
            // SAFETY: called once from on_exit with the original GL context.
            unsafe {
                for texture in g.planes {
                    gl.delete_texture(texture);
                }
                gl.delete_program(g.program);
                gl.delete_vertex_array(g.vao);
            }
        }
    }
}

struct Gpu {
    program: glow::Program,
    vao: glow::VertexArray,
    planes: [glow::Texture; 3],
    last: Option<Instant>,
    size: [usize; 2],
}

const VERTEX: &str = r#"
out vec2 ray;
void main() {
    ray = vec2(gl_VertexID == 1 ? 3. : -1., gl_VertexID == 2 ? 3. : -1.);
    gl_Position = vec4(ray, 0., 1.);
}"#;

const FRAGMENT: &str = r#"
in vec2 ray;
uniform vec4 camera;
uniform int projection;
uniform float eyeWidth;
uniform sampler2D luma, chromaU, chromaV;
out vec4 pixel;
void main() {
    vec2 uv = vec2(ray.x, -ray.y) * 0.5 + 0.5;
    if (projection != 0) {
        vec3 d = normalize(vec3(ray * vec2(camera.z, 1.) * camera.w, 1.));
        float c = cos(camera.y), s = sin(camera.y);
        vec2 yz = mat2(c, -s, s, c) * d.yz;
        float u = fract((atan(d.x, yz.y) + camera.x) / 6.283185307 + 0.5);
        if (projection == 180) { u = u * 2. - 0.5; }
        if (u < 0. || u > 1.) { pixel = vec4(0., 0., 0., 1.); return; }
        uv = vec2(clamp(u, 0.0005, 0.9995) * eyeWidth,
                  0.5 - asin(clamp(yz.x, -1., 1.)) / 3.141592654);
    }
    float y = 1.16438 * (texture(luma, uv).r - 16. / 255.);
    float u = texture(chromaU, uv).r - 128. / 255.;
    float v = texture(chromaV, uv).r - 128. / 255.;
    pixel = vec4(y + 1.596 * v, y - 0.392 * u - 0.813 * v, y + 2.017 * u, 1.);
}"#;

impl Gpu {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let version = if gl.version().is_embedded {
                "#version 300 es\nprecision highp float;\n"
            } else {
                "#version 150\n"
            };
            let program = gl.create_program()?;
            for (kind, src) in [
                (glow::VERTEX_SHADER, VERTEX),
                (glow::FRAGMENT_SHADER, FRAGMENT),
            ] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{version}{src}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    let msg = gl.get_shader_info_log(shader);
                    gl.delete_shader(shader);
                    gl.delete_program(program);
                    return Err(msg);
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                let msg = gl.get_program_info_log(program);
                gl.delete_program(program);
                return Err(msg);
            }
            let vao = gl.create_vertex_array()?;
            let planes = [
                gl.create_texture()?,
                gl.create_texture()?,
                gl.create_texture()?,
            ];
            gl.use_program(Some(program));
            for (i, name) in ["luma", "chromaU", "chromaV"].iter().enumerate() {
                gl.uniform_1_i32(gl.get_uniform_location(program, name).as_ref(), i as i32);
                gl.bind_texture(glow::TEXTURE_2D, Some(planes[i]));
                for key in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, key, glow::LINEAR as i32);
                }
                for key in [glow::TEXTURE_WRAP_S, glow::TEXTURE_WRAP_T] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, key, glow::CLAMP_TO_EDGE as i32);
                }
            }
            Ok(Self {
                program,
                vao,
                planes,
                last: None,
                size: [0; 2],
            })
        }
    }

    unsafe fn draw(&mut self, gl: &glow::Context, frame: &Frame, view: View) {
        unsafe {
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let mut offset = 0;
            for (i, texture) in self.planes.iter().enumerate() {
                gl.active_texture(glow::TEXTURE0 + i as u32);
                gl.bind_texture(glow::TEXTURE_2D, Some(*texture));
                if self.last == Some(frame.at) {
                    continue;
                }
                let [w, h] = frame.size.map(|v| if i == 0 { v } else { v / 2 });
                let end = offset + w * h;
                let data = glow::PixelUnpackData::Slice(Some(&frame.bytes[offset..end]));
                if self.size == frame.size {
                    gl.tex_sub_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        0,
                        0,
                        w as i32,
                        h as i32,
                        glow::RED,
                        glow::UNSIGNED_BYTE,
                        data,
                    );
                } else {
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::R8 as i32,
                        w as i32,
                        h as i32,
                        0,
                        glow::RED,
                        glow::UNSIGNED_BYTE,
                        data,
                    );
                }
                offset = end;
            }
            self.last = Some(frame.at);
            self.size = frame.size;
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.active_texture(glow::TEXTURE0);
            let uniform = |name| gl.get_uniform_location(self.program, name);
            gl.uniform_4_f32_slice(uniform("camera").as_ref(), &view.camera);
            gl.uniform_1_i32(uniform("projection").as_ref(), view.projection as i32);
            gl.uniform_1_f32(
                uniform("eyeWidth").as_ref(),
                if view.stereo { 0.5 } else { 1. },
            );
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
    }
}

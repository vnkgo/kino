use crate::ui::theme::ThemeTokens;
use eframe::egui_glow::{
    self,
    glow::{self, HasContext as _},
    ShaderVersion,
};
use egui::epaint::{CornerRadius, Mesh, PaintCallback, Shape, Stroke, Vertex};
use egui::{pos2, Color32, Pos2, Rect, Ui};
use std::sync::{Arc, Mutex};

pub const DEFAULT_GLASS_SATURATION: f32 = 1.30;
pub const DEFAULT_GLASS_NOISE: f32 = 0.015;

const FULLSCREEN_QUAD_VERTS: [f32; 8] = [
    -1.0, -1.0, //
    1.0, -1.0, //
    -1.0, 1.0, //
    1.0, 1.0, //
];

const BLUR_VERT_SRC: &str = r#"
#if NEW_SHADER_INTERFACE
in vec2 a_pos;
out vec2 v_uv;
#else
attribute vec2 a_pos;
varying vec2 v_uv;
#endif
uniform vec2 u_used_uv;
void main() {
    v_uv = (a_pos * 0.5 + 0.5) * u_used_uv;
    gl_Position = vec4(a_pos, 0.0, 1.0);
}
"#;

const BLUR_FRAG_SRC: &str = r#"
#if NEW_SHADER_INTERFACE
in vec2 v_uv;
out vec4 frag_color;
#define TEX_SAMPLE texture
#else
varying vec2 v_uv;
#define frag_color gl_FragColor
#define TEX_SAMPLE texture2D
#endif

uniform sampler2D u_tex;
uniform vec2 u_texel_size;
uniform vec2 u_uv_min;
uniform vec2 u_uv_max;
uniform float u_offset;

void main() {
    vec2 d = u_texel_size * u_offset;
    vec3 c0 = TEX_SAMPLE(u_tex, clamp(v_uv, u_uv_min, u_uv_max)).rgb;
    vec3 c1 = TEX_SAMPLE(u_tex, clamp(v_uv + vec2(-d.x, -d.y), u_uv_min, u_uv_max)).rgb;
    vec3 c2 = TEX_SAMPLE(u_tex, clamp(v_uv + vec2( d.x, -d.y), u_uv_min, u_uv_max)).rgb;
    vec3 c3 = TEX_SAMPLE(u_tex, clamp(v_uv + vec2(-d.x,  d.y), u_uv_min, u_uv_max)).rgb;
    vec3 c4 = TEX_SAMPLE(u_tex, clamp(v_uv + vec2( d.x,  d.y), u_uv_min, u_uv_max)).rgb;
    vec3 sum = c0 * 0.24 + (c1 + c2 + c3 + c4) * 0.19;
    frag_color = vec4(sum, 1.0);
}
"#;

const COMPOSITE_VERT_SRC: &str = r#"
#if NEW_SHADER_INTERFACE
in vec2 a_pos;
#else
attribute vec2 a_pos;
#endif
void main() {
    gl_Position = vec4(a_pos, 0.0, 1.0);
}
"#;

const COMPOSITE_FRAG_SRC: &str = r#"
#if NEW_SHADER_INTERFACE
out vec4 frag_color;
#define TEX_SAMPLE texture
#else
#define frag_color gl_FragColor
#define TEX_SAMPLE texture2D
#endif

uniform sampler2D u_tex;
uniform vec4 u_src_px;
uniform vec2 u_used_uv;
uniform vec2 u_uv_min;
uniform vec2 u_uv_max;
uniform vec4 u_rect_px;
uniform float u_radius_px;
uniform float u_rim_px;
uniform float u_saturation;
uniform float u_noise_strength;
uniform vec4 u_tint;
uniform vec4 u_specular_rim;

void main() {
    vec2 uv = ((gl_FragCoord.xy - u_src_px.xy) / max(u_src_px.zw, vec2(1.0))) * u_used_uv;
    uv = clamp(uv, u_uv_min, u_uv_max);
    vec3 bg = TEX_SAMPLE(u_tex, uv).rgb;

    float luma = dot(bg, vec3(0.2126, 0.7152, 0.0722));
    vec3 sat = clamp(mix(vec3(luma), bg, u_saturation), 0.0, 1.0);
    vec3 rgb = mix(sat, u_tint.rgb, u_tint.a);

    vec2 half_size = 0.5 * (u_rect_px.zw - u_rect_px.xy);
    vec2 center = 0.5 * (u_rect_px.xy + u_rect_px.zw);
    float r = min(u_radius_px, min(half_size.x, half_size.y));
    vec2 q = abs(gl_FragCoord.xy - center) - (half_size - vec2(r));
    float dist = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
    float cov = 1.0 - smoothstep(-0.75, 0.75, dist);

    if (cov > 0.0 && u_noise_strength > 0.0) {
        float ign = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
        rgb = clamp(rgb + vec3((ign - 0.5) * u_noise_strength), 0.0, 1.0);
    }

    float inner_band = (1.0 - smoothstep(0.0, max(u_rim_px, 0.75), abs(dist + 0.5 * u_rim_px)))
                     * step(dist, 0.25);
    float perimeter_band = smoothstep(-2.0, 0.0, dist) * step(dist, 0.25);
    float top_fade = smoothstep(center.y + half_size.y - max(r + 6.0, 12.0), u_rect_px.w, gl_FragCoord.y);
    float rim_alpha = clamp(
        inner_band * top_fade * u_specular_rim.a + perimeter_band * (0.22 * u_specular_rim.a),
        0.0,
        1.0
    );
    rgb = mix(rgb, u_specular_rim.rgb, rim_alpha);

    frag_color = vec4(rgb * cov, cov);
}
"#;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlBlurRegion {
    pub src_x0: i32,
    pub src_y0: i32,
    pub src_w: i32,
    pub src_h: i32,
    pub rect_px: [f32; 4],
    pub used_w: i32,
    pub used_h: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvBounds {
    pub used_uv: [f32; 2],
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
}

/// Compute GL bottom-up pixel source box and 1/4-scale downsample dimensions clamped to screen bounds.
pub fn compute_gl_blur_region(
    rect: Rect,
    clip_rect: Rect,
    pixels_per_point: f32,
    screen_size_px: [u32; 2],
    blur_margin_px: f32,
    max_tex_side: i32,
) -> Option<GlBlurRegion> {
    if !rect.is_positive()
        || !clip_rect.is_positive()
        || pixels_per_point <= 0.0
        || screen_size_px[0] == 0
        || screen_size_px[1] == 0
    {
        return None;
    }

    let screen_w = screen_size_px[0].min(i32::MAX as u32) as i32;
    let screen_h = screen_size_px[1].min(i32::MAX as u32) as i32;
    if screen_w <= 0 || screen_h <= 0 {
        return None;
    }
    let screen_h_f = screen_h as f32;

    let rect_min_x = rect.min.x * pixels_per_point;
    let rect_max_x = rect.max.x * pixels_per_point;
    let rect_min_y = screen_h_f - rect.max.y * pixels_per_point;
    let rect_max_y = screen_h_f - rect.min.y * pixels_per_point;

    let margin = blur_margin_px.max(0.0);
    let src_x0 = ((rect_min_x - margin).floor() as i32).clamp(0, screen_w);
    let src_y0 = ((rect_min_y - margin).floor() as i32).clamp(0, screen_h);
    let src_x1 = ((rect_max_x + margin).ceil() as i32).clamp(0, screen_w);
    let src_y1 = ((rect_max_y + margin).ceil() as i32).clamp(0, screen_h);

    let src_w = src_x1 - src_x0;
    let src_h = src_y1 - src_y0;
    if src_w <= 0 || src_h <= 0 {
        return None;
    }

    let cap = max_tex_side.max(64);
    let used_w = ((src_w as f32 / 4.0).ceil() as i32).max(64).min(cap);
    let used_h = ((src_h as f32 / 4.0).ceil() as i32).max(64).min(cap);

    Some(GlBlurRegion {
        src_x0,
        src_y0,
        src_w,
        src_h,
        rect_px: [rect_min_x, rect_min_y, rect_max_x, rect_max_y],
        used_w,
        used_h,
    })
}

/// Compute active UV rectangle and half-texel inset bounds so padding texels are never sampled.
pub fn clamp_uv_bounds(used_w: i32, used_h: i32, tex_w: i32, tex_h: i32) -> UvBounds {
    let tw = tex_w.max(1) as f32;
    let th = tex_h.max(1) as f32;
    let uw = (used_w.clamp(1, tex_w.max(1))) as f32;
    let uh = (used_h.clamp(1, tex_h.max(1))) as f32;

    let used_uv = [uw / tw, uh / th];
    let half_x = (0.5 / tw).min(used_uv[0] * 0.5);
    let half_y = (0.5 / th).min(used_uv[1] * 0.5);

    UvBounds {
        used_uv,
        uv_min: [half_x, half_y],
        uv_max: [(used_uv[0] - half_x).max(half_x), (used_uv[1] - half_y).max(half_y)],
    }
}

struct BlurProgramUniforms {
    program: glow::Program,
    u_tex: Option<glow::UniformLocation>,
    u_used_uv: Option<glow::UniformLocation>,
    u_texel_size: Option<glow::UniformLocation>,
    u_uv_min: Option<glow::UniformLocation>,
    u_uv_max: Option<glow::UniformLocation>,
    u_offset: Option<glow::UniformLocation>,
}

struct CompositeProgramUniforms {
    program: glow::Program,
    u_tex: Option<glow::UniformLocation>,
    u_src_px: Option<glow::UniformLocation>,
    u_used_uv: Option<glow::UniformLocation>,
    u_uv_min: Option<glow::UniformLocation>,
    u_uv_max: Option<glow::UniformLocation>,
    u_rect_px: Option<glow::UniformLocation>,
    u_radius_px: Option<glow::UniformLocation>,
    u_rim_px: Option<glow::UniformLocation>,
    u_saturation: Option<glow::UniformLocation>,
    u_noise_strength: Option<glow::UniformLocation>,
    u_tint: Option<glow::UniformLocation>,
    u_specular_rim: Option<glow::UniformLocation>,
}

struct GlassBlurResources {
    blur: BlurProgramUniforms,
    composite: CompositeProgramUniforms,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    fbo_src: Option<glow::Framebuffer>,
    tex_src: Option<glow::Texture>,
    fbo_a: glow::Framebuffer,
    fbo_b: glow::Framebuffer,
    tex_a: glow::Texture,
    tex_b: glow::Texture,
    src_tex_w: i32,
    src_tex_h: i32,
    tex_w: i32,
    tex_h: i32,
}

static GLASS_BLUR_RES: Mutex<Option<GlassBlurResources>> = Mutex::new(None);
static GL_INIT_FAILED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// Cached framebuffer capture path so we never pay a synchronous `glGetError()` pipeline stall
/// after the first frame:
/// - `0`: unprobed
/// - `1`: direct hardware LINEAR downsample blit (`intermediate_fbo -> fbo_a` at 1/4 scale)
/// - `2`: 1:1 NEAREST resolve blit into lazy `fbo_src` + Pass-0 downsample shader (MSAA safe)
/// - `3`: `glCopyTexSubImage2D` into lazy `tex_src` + Pass-0 downsample shader
static BLIT_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

unsafe fn compile_gl_shader(
    gl: &glow::Context,
    shader_type: u32,
    header: &str,
    body: &str,
) -> Result<glow::Shader, String> {
    let shader = gl
        .create_shader(shader_type)
        .map_err(|e| format!("create_shader: {e}"))?;
    let source = format!("{header}{body}");
    gl.shader_source(shader, &source);
    gl.compile_shader(shader);
    if !gl.get_shader_compile_status(shader) {
        let log = gl.get_shader_info_log(shader);
        gl.delete_shader(shader);
        return Err(format!("shader compile failed: {log}"));
    }
    Ok(shader)
}

unsafe fn link_gl_program(
    gl: &glow::Context,
    vert: glow::Shader,
    frag: glow::Shader,
) -> Result<glow::Program, String> {
    let prog = gl
        .create_program()
        .map_err(|e| format!("create_program: {e}"))?;
    gl.attach_shader(prog, vert);
    gl.attach_shader(prog, frag);
    gl.bind_attrib_location(prog, 0, "a_pos");
    gl.link_program(prog);
    gl.detach_shader(prog, vert);
    gl.detach_shader(prog, frag);
    gl.delete_shader(vert);
    gl.delete_shader(frag);
    if !gl.get_program_link_status(prog) {
        let log = gl.get_program_info_log(prog);
        gl.delete_program(prog);
        return Err(format!("program link failed: {log}"));
    }
    Ok(prog)
}

unsafe fn create_rgba8_texture(gl: &glow::Context, width: i32, height: i32) -> Result<glow::Texture, String> {
    let tex = gl
        .create_texture()
        .map_err(|e| format!("create_texture: {e}"))?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    gl.tex_image_2d(
        glow::TEXTURE_2D,
        0,
        glow::RGBA8 as i32,
        width,
        height,
        0,
        glow::RGBA,
        glow::UNSIGNED_BYTE,
        glow::PixelUnpackData::Slice(None),
    );
    gl.bind_texture(glow::TEXTURE_2D, None);
    Ok(tex)
}

unsafe fn attach_texture_to_fbo(
    gl: &glow::Context,
    fbo: glow::Framebuffer,
    tex: glow::Texture,
) -> Result<(), String> {
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
    gl.framebuffer_texture_2d(
        glow::FRAMEBUFFER,
        glow::COLOR_ATTACHMENT0,
        glow::TEXTURE_2D,
        Some(tex),
        0,
    );
    let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
    if status != glow::FRAMEBUFFER_COMPLETE {
        return Err(format!("incomplete FBO status: 0x{status:X}"));
    }
    Ok(())
}

impl GlassBlurResources {
    unsafe fn init(gl: &glow::Context, init_w: i32, init_h: i32) -> Result<Self, String> {
        let sv = ShaderVersion::get(gl);
        let precision = if sv.is_embedded() {
            "precision highp float;\n"
        } else {
            ""
        };
        let header = format!(
            "{}#define NEW_SHADER_INTERFACE {}\n{}",
            sv.version_declaration(),
            sv.is_new_shader_interface() as i32,
            precision
        );

        let blur_vert = compile_gl_shader(gl, glow::VERTEX_SHADER, &header, BLUR_VERT_SRC)?;
        let blur_frag = match compile_gl_shader(gl, glow::FRAGMENT_SHADER, &header, BLUR_FRAG_SRC) {
            Ok(s) => s,
            Err(e) => {
                gl.delete_shader(blur_vert);
                return Err(e);
            }
        };
        let blur_prog = link_gl_program(gl, blur_vert, blur_frag)?;

        let comp_vert =
            compile_gl_shader(gl, glow::VERTEX_SHADER, &header, COMPOSITE_VERT_SRC).inspect_err(
                |_| {
                    gl.delete_program(blur_prog);
                },
            )?;
        let comp_frag =
            compile_gl_shader(gl, glow::FRAGMENT_SHADER, &header, COMPOSITE_FRAG_SRC).inspect_err(
                |_| {
                    gl.delete_shader(comp_vert);
                    gl.delete_program(blur_prog);
                },
            )?;
        let comp_prog = link_gl_program(gl, comp_vert, comp_frag).inspect_err(|_| {
            gl.delete_program(blur_prog);
        })?;

        let vao = gl
            .create_vertex_array()
            .map_err(|e| format!("create_vertex_array: {e}"))?;
        let vbo = gl
            .create_buffer()
            .map_err(|e| format!("create_buffer: {e}"))?;

        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        let bytes: &[u8] = std::slice::from_raw_parts(
            FULLSCREEN_QUAD_VERTS.as_ptr() as *const u8,
            std::mem::size_of_val(&FULLSCREEN_QUAD_VERTS),
        );
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);

        let tex_w = init_w.max(64);
        let tex_h = init_h.max(64);
        let tex_a = create_rgba8_texture(gl, tex_w, tex_h)?;
        let tex_b = create_rgba8_texture(gl, tex_w, tex_h)?;
        let fbo_a = gl
            .create_framebuffer()
            .map_err(|e| format!("create_framebuffer a: {e}"))?;
        let fbo_b = gl
            .create_framebuffer()
            .map_err(|e| format!("create_framebuffer b: {e}"))?;

        attach_texture_to_fbo(gl, fbo_a, tex_a)?;
        attach_texture_to_fbo(gl, fbo_b, tex_b)?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);

        let blur = BlurProgramUniforms {
            u_tex: gl.get_uniform_location(blur_prog, "u_tex"),
            u_used_uv: gl.get_uniform_location(blur_prog, "u_used_uv"),
            u_texel_size: gl.get_uniform_location(blur_prog, "u_texel_size"),
            u_uv_min: gl.get_uniform_location(blur_prog, "u_uv_min"),
            u_uv_max: gl.get_uniform_location(blur_prog, "u_uv_max"),
            u_offset: gl.get_uniform_location(blur_prog, "u_offset"),
            program: blur_prog,
        };

        let composite = CompositeProgramUniforms {
            u_tex: gl.get_uniform_location(comp_prog, "u_tex"),
            u_src_px: gl.get_uniform_location(comp_prog, "u_src_px"),
            u_used_uv: gl.get_uniform_location(comp_prog, "u_used_uv"),
            u_uv_min: gl.get_uniform_location(comp_prog, "u_uv_min"),
            u_uv_max: gl.get_uniform_location(comp_prog, "u_uv_max"),
            u_rect_px: gl.get_uniform_location(comp_prog, "u_rect_px"),
            u_radius_px: gl.get_uniform_location(comp_prog, "u_radius_px"),
            u_rim_px: gl.get_uniform_location(comp_prog, "u_rim_px"),
            u_saturation: gl.get_uniform_location(comp_prog, "u_saturation"),
            u_noise_strength: gl.get_uniform_location(comp_prog, "u_noise_strength"),
            u_tint: gl.get_uniform_location(comp_prog, "u_tint"),
            u_specular_rim: gl.get_uniform_location(comp_prog, "u_specular_rim"),
            program: comp_prog,
        };

        Ok(Self {
            blur,
            composite,
            vao,
            vbo,
            fbo_src: None,
            tex_src: None,
            fbo_a,
            fbo_b,
            tex_a,
            tex_b,
            src_tex_w: 0,
            src_tex_h: 0,
            tex_w,
            tex_h,
        })
    }

    unsafe fn ensure_src_capacity(
        &mut self,
        gl: &glow::Context,
        req_w: i32,
        req_h: i32,
    ) -> Option<(glow::Framebuffer, glow::Texture)> {
        if self.fbo_src.is_none() || self.tex_src.is_none() {
            let w = req_w.max(64);
            let h = req_h.max(64);
            let tex = create_rgba8_texture(gl, w, h).ok()?;
            let fbo = gl.create_framebuffer().ok()?;
            if attach_texture_to_fbo(gl, fbo, tex).is_err() {
                gl.delete_framebuffer(fbo);
                gl.delete_texture(tex);
                return None;
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            self.fbo_src = Some(fbo);
            self.tex_src = Some(tex);
            self.src_tex_w = w;
            self.src_tex_h = h;
            return Some((fbo, tex));
        }
        let fbo = self.fbo_src?;
        let tex = self.tex_src?;
        if req_w <= self.src_tex_w && req_h <= self.src_tex_h {
            return Some((fbo, tex));
        }
        let next_w = req_w.max(self.src_tex_w);
        let next_h = req_h.max(self.src_tex_h);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            next_w,
            next_h,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
        let _ = attach_texture_to_fbo(gl, fbo, tex);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        self.src_tex_w = next_w;
        self.src_tex_h = next_h;
        Some((fbo, tex))
    }

    unsafe fn ensure_capacity(&mut self, gl: &glow::Context, req_w: i32, req_h: i32) {
        if req_w <= self.tex_w && req_h <= self.tex_h {
            return;
        }
        let next_w = req_w.max(self.tex_w);
        let next_h = req_h.max(self.tex_h);
        for (fbo, tex) in [(self.fbo_a, self.tex_a), (self.fbo_b, self.tex_b)] {
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                next_w,
                next_h,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
            let _ = attach_texture_to_fbo(gl, fbo, tex);
        }
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        self.tex_w = next_w;
        self.tex_h = next_h;
    }

    unsafe fn destroy(self, gl: &glow::Context) {
        if let Some(fbo) = self.fbo_src {
            gl.delete_framebuffer(fbo);
        }
        if let Some(tex) = self.tex_src {
            gl.delete_texture(tex);
        }
        gl.delete_framebuffer(self.fbo_a);
        gl.delete_framebuffer(self.fbo_b);
        gl.delete_texture(self.tex_a);
        gl.delete_texture(self.tex_b);
        gl.delete_buffer(self.vbo);
        gl.delete_vertex_array(self.vao);
        gl.delete_program(self.blur.program);
        gl.delete_program(self.composite.program);
    }
}

#[inline]
fn color_to_straight_rgba_f32(c: Color32) -> [f32; 4] {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    [
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    ]
}

fn execute_blur_callback(
    info: egui::PaintCallbackInfo,
    painter: &egui_glow::Painter,
    rect: Rect,
    rounding: f32,
    blur_px: f32,
    tint: Color32,
    specular_rim: Color32,
    saturation: f32,
) {
    if GL_INIT_FAILED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }

    let vp = info.viewport_in_pixels();
    let clip = info.clip_rect_in_pixels();
    if vp.width_px <= 0 || vp.height_px <= 0 || clip.width_px <= 0 || clip.height_px <= 0 {
        return;
    }

    let ppp = info.pixels_per_point.max(0.5);
    let blur_px_phys = (blur_px * ppp).max(4.0);
    let blur_margin_phys = (blur_px_phys * 1.25).ceil().max(4.0);
    let radius_phys = (rounding.max(0.0)) * ppp;
    let rim_phys = 1.0 * ppp;

    let Some(region) = compute_gl_blur_region(
        rect,
        info.clip_rect,
        ppp,
        info.screen_size_px,
        blur_margin_phys,
        painter.max_texture_side().min(i32::MAX as usize) as i32,
    ) else {
        return;
    };

    let gl = painter.gl();
    let Ok(mut guard) = GLASS_BLUR_RES.lock() else {
        return;
    };

    unsafe {
        if guard.is_none() {
            match GlassBlurResources::init(gl, region.used_w, region.used_h) {
                Ok(res) => *guard = Some(res),
                Err(_) => {
                    GL_INIT_FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
                    return;
                }
            }
        }

        let Some(res) = guard.as_mut() else {
            return;
        };

        res.ensure_capacity(gl, region.used_w, region.used_h);
        let bounds = clamp_uv_bounds(region.used_w, region.used_h, res.tex_w, res.tex_h);

        // Offscreen passes: disable scissor, blend, depth, cull; ensure full RGBA writes.
        // Zero `glGet*` queries — `egui_glow::Painter::paint_primitives` calls `prepare_painting`
        // immediately after every `PaintCallback` returns, and we explicitly restore `intermediate_fbo`.
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);
        gl.color_mask(true, true, true, true);
        gl.active_texture(glow::TEXTURE0);

        let blur_scale = (blur_px / 24.0).clamp(0.5, 1.6);
        let mut mode = BLIT_MODE.load(std::sync::atomic::Ordering::Relaxed);

        // 1. Capture & downsample source region into `fbo_a` (1/4 scale).
        // Mode 1 (default non-MSAA): single hardware LINEAR downsample blit -> skips full-res
        // `fbo_src` VRAM allocation AND Pass-0 downsample shader with zero `glGetError` stalls.
        let mut direct_downsampled = false;
        if mode == 0 || mode == 1 {
            if mode == 0 {
                while gl.get_error() != glow::NO_ERROR {}
            }
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, painter.intermediate_fbo());
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(res.fbo_a));
            gl.blit_framebuffer(
                region.src_x0,
                region.src_y0,
                region.src_x0 + region.src_w,
                region.src_y0 + region.src_h,
                0,
                0,
                region.used_w,
                region.used_h,
                glow::COLOR_BUFFER_BIT,
                glow::LINEAR,
            );
            if mode == 1 {
                direct_downsampled = true;
            } else if gl.get_error() == glow::NO_ERROR {
                BLIT_MODE.store(1, std::sync::atomic::Ordering::Relaxed);
                direct_downsampled = true;
            } else {
                while gl.get_error() != glow::NO_ERROR {}
                mode = 0; // fall through to MSAA-safe 1:1 probe
            }
        }

        gl.bind_vertex_array(Some(res.vao));
        gl.use_program(Some(res.blur.program));
        gl.viewport(0, 0, region.used_w, region.used_h);
        if let Some(loc) = res.blur.u_tex.as_ref() {
            gl.uniform_1_i32(Some(loc), 0);
        }

        if !direct_downsampled {
            let Some((fbo_src, tex_src)) = res.ensure_src_capacity(gl, region.src_w, region.src_h)
            else {
                gl.bind_framebuffer(glow::FRAMEBUFFER, painter.intermediate_fbo());
                gl.bind_vertex_array(None);
                return;
            };
            let src_bounds =
                clamp_uv_bounds(region.src_w, region.src_h, res.src_tex_w, res.src_tex_h);

            if mode == 0 || mode == 2 {
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, painter.intermediate_fbo());
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(fbo_src));
                gl.blit_framebuffer(
                    region.src_x0,
                    region.src_y0,
                    region.src_x0 + region.src_w,
                    region.src_y0 + region.src_h,
                    0,
                    0,
                    region.src_w,
                    region.src_h,
                    glow::COLOR_BUFFER_BIT,
                    glow::NEAREST,
                );
                if mode == 0 {
                    if gl.get_error() == glow::NO_ERROR {
                        BLIT_MODE.store(2, std::sync::atomic::Ordering::Relaxed);
                        mode = 2;
                    } else {
                        while gl.get_error() != glow::NO_ERROR {}
                        BLIT_MODE.store(3, std::sync::atomic::Ordering::Relaxed);
                        mode = 3;
                    }
                }
            }
            if mode == 3 {
                gl.bind_framebuffer(glow::FRAMEBUFFER, painter.intermediate_fbo());
                gl.bind_texture(glow::TEXTURE_2D, Some(tex_src));
                gl.copy_tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    0,
                    0,
                    region.src_x0,
                    region.src_y0,
                    region.src_w,
                    region.src_h,
                );
            }

            // Pass 0: downsample 1:1 `tex_src` -> `fbo_a` at 1/4 scale.
            if let Some(loc) = res.blur.u_used_uv.as_ref() {
                gl.uniform_2_f32(Some(loc), src_bounds.used_uv[0], src_bounds.used_uv[1]);
            }
            if let Some(loc) = res.blur.u_texel_size.as_ref() {
                gl.uniform_2_f32(
                    Some(loc),
                    1.0 / res.src_tex_w.max(1) as f32,
                    1.0 / res.src_tex_h.max(1) as f32,
                );
            }
            if let Some(loc) = res.blur.u_uv_min.as_ref() {
                gl.uniform_2_f32(Some(loc), src_bounds.uv_min[0], src_bounds.uv_min[1]);
            }
            if let Some(loc) = res.blur.u_uv_max.as_ref() {
                gl.uniform_2_f32(Some(loc), src_bounds.uv_max[0], src_bounds.uv_max[1]);
            }
            if let Some(loc) = res.blur.u_offset.as_ref() {
                gl.uniform_1_f32(Some(loc), 2.0 * blur_scale);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(res.fbo_a));
            gl.bind_texture(glow::TEXTURE_2D, Some(tex_src));
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        }

        // 2. Two crisp 1/4-scale Kawase passes (`tex_a -> fbo_b -> fbo_a`), matching creamy
        // ~24px Apple Liquid Glass while halving offscreen shader passes vs the legacy 4-pass chain.
        if let Some(loc) = res.blur.u_used_uv.as_ref() {
            gl.uniform_2_f32(Some(loc), bounds.used_uv[0], bounds.used_uv[1]);
        }
        if let Some(loc) = res.blur.u_texel_size.as_ref() {
            gl.uniform_2_f32(
                Some(loc),
                1.0 / res.tex_w.max(1) as f32,
                1.0 / res.tex_h.max(1) as f32,
            );
        }
        if let Some(loc) = res.blur.u_uv_min.as_ref() {
            gl.uniform_2_f32(Some(loc), bounds.uv_min[0], bounds.uv_min[1]);
        }
        if let Some(loc) = res.blur.u_uv_max.as_ref() {
            gl.uniform_2_f32(Some(loc), bounds.uv_max[0], bounds.uv_max[1]);
        }

        let passes = [
            (res.tex_a, res.fbo_b, 1.05 * blur_scale),
            (res.tex_b, res.fbo_a, 2.45 * blur_scale),
        ];

        for (src_tex, dst_fbo, offset) in passes {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(dst_fbo));
            gl.bind_texture(glow::TEXTURE_2D, Some(src_tex));
            if let Some(loc) = res.blur.u_offset.as_ref() {
                gl.uniform_1_f32(Some(loc), offset);
            }
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        }

        // 3. Composite SDF Liquid Glass onto egui's target framebuffer.
        gl.bind_framebuffer(glow::FRAMEBUFFER, painter.intermediate_fbo());
        gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
        gl.enable(glow::SCISSOR_TEST);
        gl.scissor(clip.left_px, clip.from_bottom_px, clip.width_px, clip.height_px);
        gl.color_mask(true, true, true, true);

        gl.enable(glow::BLEND);
        gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);
        gl.blend_func_separate(
            glow::ONE,
            glow::ONE_MINUS_SRC_ALPHA,
            glow::ONE_MINUS_DST_ALPHA,
            glow::ONE,
        );

        gl.use_program(Some(res.composite.program));
        gl.bind_texture(glow::TEXTURE_2D, Some(res.tex_a));

        if let Some(loc) = res.composite.u_tex.as_ref() {
            gl.uniform_1_i32(Some(loc), 0);
        }
        if let Some(loc) = res.composite.u_src_px.as_ref() {
            gl.uniform_4_f32(
                Some(loc),
                region.src_x0 as f32,
                region.src_y0 as f32,
                region.src_w as f32,
                region.src_h as f32,
            );
        }
        if let Some(loc) = res.composite.u_used_uv.as_ref() {
            gl.uniform_2_f32(Some(loc), bounds.used_uv[0], bounds.used_uv[1]);
        }
        if let Some(loc) = res.composite.u_uv_min.as_ref() {
            gl.uniform_2_f32(Some(loc), bounds.uv_min[0], bounds.uv_min[1]);
        }
        if let Some(loc) = res.composite.u_uv_max.as_ref() {
            gl.uniform_2_f32(Some(loc), bounds.uv_max[0], bounds.uv_max[1]);
        }
        if let Some(loc) = res.composite.u_rect_px.as_ref() {
            gl.uniform_4_f32(
                Some(loc),
                region.rect_px[0],
                region.rect_px[1],
                region.rect_px[2],
                region.rect_px[3],
            );
        }
        if let Some(loc) = res.composite.u_radius_px.as_ref() {
            gl.uniform_1_f32(Some(loc), radius_phys);
        }
        if let Some(loc) = res.composite.u_rim_px.as_ref() {
            gl.uniform_1_f32(Some(loc), rim_phys);
        }
        if let Some(loc) = res.composite.u_saturation.as_ref() {
            gl.uniform_1_f32(Some(loc), saturation.clamp(0.5, 2.5));
        }
        if let Some(loc) = res.composite.u_noise_strength.as_ref() {
            gl.uniform_1_f32(Some(loc), DEFAULT_GLASS_NOISE);
        }
        let tint_rgba = color_to_straight_rgba_f32(tint);
        if let Some(loc) = res.composite.u_tint.as_ref() {
            gl.uniform_4_f32(Some(loc), tint_rgba[0], tint_rgba[1], tint_rgba[2], tint_rgba[3]);
        }
        let rim_rgba = color_to_straight_rgba_f32(specular_rim);
        if let Some(loc) = res.composite.u_specular_rim.as_ref() {
            gl.uniform_4_f32(Some(loc), rim_rgba[0], rim_rgba[1], rim_rgba[2], rim_rgba[3]);
        }

        gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        gl.bind_texture(glow::TEXTURE_2D, None);
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
    }
}

/// Build the frosted backdrop `Shape`s (without emitting yet) so containers can place them
/// behind child widgets via `Painter::add(Shape::Noop)` + `Painter::set(...)`.
pub fn build_frosted_backdrop_shapes(
    ui: &Ui,
    rect: Rect,
    rounding: f32,
    tint: Color32,
    blur_px: f32,
    specular_rim: Color32,
    saturation: f32,
    on_opaque_canvas: bool,
) -> Vec<Shape> {
    if !rect.is_positive() || !ui.is_rect_visible(rect) {
        return Vec::new();
    }

    if !on_opaque_canvas || GL_INIT_FAILED.load(std::sync::atomic::Ordering::Relaxed) {
        let r_u8 = rounding.round().clamp(0.0, 255.0) as u8;
        let cr = CornerRadius::same(r_u8);
        let mut shapes = vec![Shape::rect_filled(rect, cr, tint)];
        if specular_rim.a() > 0 {
            let inset = (rounding * 0.35).clamp(2.0, (rect.width() * 0.25).max(2.0));
            let y = rect.min.y + 0.5;
            shapes.push(Shape::line_segment(
                [pos2(rect.min.x + inset, y), pos2(rect.max.x - inset, y)],
                Stroke::new(1.0, specular_rim),
            ));
        }
        return shapes;
    }

    let callback = egui_glow::CallbackFn::new(move |info, painter| {
        execute_blur_callback(
            info,
            painter,
            rect,
            rounding,
            blur_px,
            tint,
            specular_rim,
            saturation,
        );
    });

    vec![Shape::Callback(PaintCallback {
        rect,
        callback: Arc::new(callback),
    })]
}

/// Paint genuine GPU frosted glass (`backdrop-filter: blur(...) saturate(...)`) over `rect`.
/// Falls back cleanly to tinted vector painting when `!on_opaque_canvas` or if GL init fails.
pub fn paint_frosted_backdrop(
    ui: &Ui,
    rect: Rect,
    rounding: f32,
    tint: Color32,
    specular_rim: Color32,
    saturation: f32,
    on_opaque_canvas: bool,
) {
    paint_frosted_backdrop_ex(
        ui,
        rect,
        rounding,
        tint,
        24.0,
        specular_rim,
        saturation,
        on_opaque_canvas,
    );
}

/// Extended variant of [`paint_frosted_backdrop`] allowing custom blur radius (e.g. `18.0` for topbar).
pub fn paint_frosted_backdrop_ex(
    ui: &Ui,
    rect: Rect,
    rounding: f32,
    tint: Color32,
    blur_px: f32,
    specular_rim: Color32,
    saturation: f32,
    on_opaque_canvas: bool,
) {
    let shapes = build_frosted_backdrop_shapes(
        ui,
        rect,
        rounding,
        tint,
        blur_px,
        specular_rim,
        saturation,
        on_opaque_canvas,
    );
    if !shapes.is_empty() {
        let p = ui.painter();
        for shape in shapes {
            p.add(shape);
        }
    }
}

fn push_radial_bloom_mesh(
    ui: &Ui,
    center: Pos2,
    rx: f32,
    ry: f32,
    inner_rgb: (u8, u8, u8),
    inner_alpha: f32,
    mid_rgb: (u8, u8, u8),
    mid_alpha: f32,
) {
    if rx <= 1.0 || ry <= 1.0 {
        return;
    }

    const SEGMENTS: usize = 32;
    const RINGS: [f32; 4] = [0.25, 0.50, 0.76, 1.0];

    let mut mesh = Mesh::default();
    let c0 = Color32::from_rgba_unmultiplied(
        inner_rgb.0,
        inner_rgb.1,
        inner_rgb.2,
        (inner_alpha * 255.0).round().clamp(0.0, 255.0) as u8,
    );
    mesh.vertices.push(Vertex {
        pos: center,
        uv: egui::epaint::WHITE_UV,
        color: c0,
    });

    for (ring_idx, &t) in RINGS.iter().enumerate() {
        let col = if ring_idx == RINGS.len() - 1 {
            Color32::TRANSPARENT
        } else if t < 0.45 {
            let a = (inner_alpha * (1.0 - t * 0.7) * 255.0).round().clamp(0.0, 255.0) as u8;
            Color32::from_rgba_unmultiplied(inner_rgb.0, inner_rgb.1, inner_rgb.2, a)
        } else {
            let decay = ((1.0 - t) / 0.55).clamp(0.0, 1.0);
            let a = (mid_alpha * decay * decay * 255.0).round().clamp(0.0, 255.0) as u8;
            Color32::from_rgba_unmultiplied(mid_rgb.0, mid_rgb.1, mid_rgb.2, a)
        };

        for s in 0..SEGMENTS {
            let theta = (s as f32 / SEGMENTS as f32) * std::f32::consts::TAU;
            let pos = pos2(
                center.x + theta.cos() * rx * t,
                center.y + theta.sin() * ry * t,
            );
            mesh.vertices.push(Vertex {
                pos,
                uv: egui::epaint::WHITE_UV,
                color: col,
            });
        }
    }

    // Center fan -> ring 0
    for s in 0..SEGMENTS {
        let next = (s + 1) % SEGMENTS;
        mesh.indices.push(0);
        mesh.indices.push((1 + s) as u32);
        mesh.indices.push((1 + next) as u32);
    }

    // Concentric quads between ring r and r+1
    for r in 0..(RINGS.len() - 1) {
        let base_a = 1 + r * SEGMENTS;
        let base_b = 1 + (r + 1) * SEGMENTS;
        for s in 0..SEGMENTS {
            let next = (s + 1) % SEGMENTS;
            let a0 = (base_a + s) as u32;
            let a1 = (base_a + next) as u32;
            let b0 = (base_b + s) as u32;
            let b1 = (base_b + next) as u32;
            mesh.indices.extend_from_slice(&[a0, b0, b1, a0, b1, a1]);
        }
    }

    ui.painter().add(Shape::mesh(mesh));
}

/// Paint subtle monochrome neutral ambient radial depth on the canvas (zero saturated orange bloom).
pub fn paint_ambient_backdrop(ui: &Ui, rect: Rect, tokens: &ThemeTokens) {
    if !rect.is_positive() || !ui.is_rect_visible(rect) {
        return;
    }

    let w = rect.width();
    let h = rect.height();
    let is_dark = tokens.mode.is_dark();

    // 1. Top-Left Soft Neutral Lift (#2E2E34 -> #1C1C20 in Dark; #DCDCE1 -> #ECECEF in Light)
    push_radial_bloom_mesh(
        ui,
        pos2(rect.min.x + w * 0.16, rect.min.y + h * 0.14),
        w * 0.42,
        h * 0.44,
        if is_dark { (46, 46, 52) } else { (220, 220, 225) },
        if is_dark { 0.065 } else { 0.16 },
        if is_dark { (28, 28, 32) } else { (236, 236, 239) },
        if is_dark { 0.025 } else { 0.07 },
    );

    // 2. Top-Right Neutral Depth (#34343B -> #1C1C20 in Dark; #D1D1D6 -> #E5E5EA in Light)
    push_radial_bloom_mesh(
        ui,
        pos2(rect.max.x - w * 0.16, rect.min.y + h * 0.18),
        w * 0.40,
        h * 0.42,
        if is_dark { (52, 52, 59) } else { (209, 209, 214) },
        if is_dark { 0.075 } else { 0.16 },
        if is_dark { (28, 28, 32) } else { (229, 229, 234) },
        if is_dark { 0.03 } else { 0.07 },
    );

    // 3. Bottom-Left Charcoal/Alabaster Depth (#26262B -> #121215 in Dark; #E2E2E7 -> #F5F5F7 in Light)
    push_radial_bloom_mesh(
        ui,
        pos2(rect.min.x + w * 0.30, rect.max.y - h * 0.12),
        w * 0.42,
        h * 0.40,
        if is_dark { (38, 38, 43) } else { (226, 226, 231) },
        if is_dark { 0.055 } else { 0.14 },
        if is_dark { (18, 18, 21) } else { (245, 245, 247) },
        if is_dark { 0.02 } else { 0.06 },
    );
}

/// Paint subtle cover-extracted ambient glow behind the Detail Hero / Theater upper stage.
pub fn paint_cover_ambient_glow(
    ui: &Ui,
    rect: Rect,
    glow_color: Option<Color32>,
    tokens: &ThemeTokens,
) {
    let Some(c) = glow_color else {
        return;
    };
    if !rect.is_positive() || !ui.is_rect_visible(rect) {
        return;
    }

    let w = rect.width();
    let h = rect.height();
    let is_dark = tokens.mode.is_dark();
    let inner_rgb = (c.r(), c.g(), c.b());
    let mid_rgb = (
        ((c.r() as f32) * 0.72).round().clamp(0.0, 255.0) as u8,
        ((c.g() as f32) * 0.72).round().clamp(0.0, 255.0) as u8,
        ((c.b() as f32) * 0.72).round().clamp(0.0, 255.0) as u8,
    );

    push_radial_bloom_mesh(
        ui,
        pos2(rect.min.x + w * 0.34, rect.min.y + h * 0.28),
        w * 0.48,
        h * 0.46,
        inner_rgb,
        if is_dark { 0.095 } else { 0.065 },
        mid_rgb,
        if is_dark { 0.04 } else { 0.028 },
    );

    push_radial_bloom_mesh(
        ui,
        pos2(rect.min.x + w * 0.66, rect.min.y + h * 0.34),
        w * 0.48,
        h * 0.46,
        inner_rgb,
        if is_dark { 0.07 } else { 0.048 },
        mid_rgb,
        if is_dark { 0.03 } else { 0.02 },
    );
}

/// Release pooled GL textures, FBOs, shaders, VBO and VAO on application shutdown.
pub fn destroy_gl_resources(gl: Option<&glow::Context>) {
    BLIT_MODE.store(0, std::sync::atomic::Ordering::Relaxed);
    let Ok(mut guard) = GLASS_BLUR_RES.lock() else {
        return;
    };
    if let Some(res) = guard.take() {
        if let Some(gl) = gl {
            unsafe {
                res.destroy(gl);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemeMode;
    use egui::{vec2, Context};

    #[test]
    fn gl_blur_region_clamps_bottom_up_and_rejects_empty() {
        let screen = [1920, 1080];
        let clip = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));

        // Rect partially offscreen top-left at 1.5x DPI
        let rect = Rect::from_min_max(pos2(-20.0, -10.0), pos2(200.0, 80.0));
        let reg = compute_gl_blur_region(rect, clip, 1.5, screen, 30.0, 4096).unwrap();
        assert!(reg.src_x0 >= 0 && reg.src_y0 >= 0);
        assert!(reg.src_x0 + reg.src_w <= 1920);
        assert!(reg.src_y0 + reg.src_h <= 1080);
        assert!(reg.used_w >= 64 && reg.used_h >= 64);

        // Fully offscreen right -> None
        let off = Rect::from_min_size(pos2(2000.0, 100.0), vec2(100.0, 100.0));
        assert!(compute_gl_blur_region(off, clip, 1.0, screen, 12.0, 4096).is_none());

        // Zero-dimension rect or zero screen -> None
        let zero = Rect::from_min_size(pos2(10.0, 10.0), vec2(0.0, 50.0));
        assert!(compute_gl_blur_region(zero, clip, 1.0, screen, 12.0, 4096).is_none());
        assert!(compute_gl_blur_region(rect, clip, 1.0, [0, 720], 12.0, 4096).is_none());
    }

    #[test]
    fn uv_bounds_clamp_half_texel_inside_used_region() {
        let b = clamp_uv_bounds(128, 96, 256, 256);
        assert!((b.used_uv[0] - 0.5).abs() < 1e-6);
        assert!((b.used_uv[1] - 0.375).abs() < 1e-6);
        assert!(b.uv_min[0] > 0.0 && b.uv_min[0] < b.uv_max[0]);
        assert!(b.uv_max[0] < b.used_uv[0]);
        assert!(b.uv_max[1] < b.used_uv[1]);
    }

    #[test]
    fn src_tex_uv_bounds_stay_strictly_inside_1_to_1_capture_region() {
        let screen = [1920, 1080];
        let clip = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let rect = Rect::from_min_size(pos2(900.0, 220.0), vec2(372.0, 210.0));
        let reg = compute_gl_blur_region(rect, clip, 1.25, screen, 30.0, 4096).unwrap();

        // Pooled tex_src capacity larger than current src_w x src_h
        let src_tex_w = (reg.src_w + 180).max(64);
        let src_tex_h = (reg.src_h + 120).max(64);
        let src_bounds = clamp_uv_bounds(reg.src_w, reg.src_h, src_tex_w, src_tex_h);

        let expected_u = reg.src_w as f32 / src_tex_w as f32;
        let expected_v = reg.src_h as f32 / src_tex_h as f32;
        assert!((src_bounds.used_uv[0] - expected_u).abs() < 1e-6);
        assert!((src_bounds.used_uv[1] - expected_v).abs() < 1e-6);
        assert!(src_bounds.uv_min[0] >= 0.5 / src_tex_w as f32 - 1e-6);
        assert!(src_bounds.uv_min[1] >= 0.5 / src_tex_h as f32 - 1e-6);
        assert!(src_bounds.uv_max[0] <= expected_u - 0.5 / src_tex_w as f32 + 1e-6);
        assert!(src_bounds.uv_max[1] <= expected_v - 0.5 / src_tex_h as f32 + 1e-6);
        assert!(src_bounds.uv_min[0] < src_bounds.uv_max[0]);
        assert!(src_bounds.uv_min[1] < src_bounds.uv_max[1]);
    }

    #[test]
    fn headless_fallback_and_ambient_backdrop_do_not_panic() {
        let ctx = Context::default();
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let light = ThemeTokens::for_mode(ThemeMode::Light);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
            ..Default::default()
        };

        let mut out = ctx.run_ui(raw, |ui| {
            let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(320.0, 180.0));
            paint_ambient_backdrop(ui, rect, &dark);
            paint_ambient_backdrop(ui, rect, &light);
            paint_cover_ambient_glow(ui, rect, Some(Color32::from_rgb(112, 136, 168)), &dark);
            paint_cover_ambient_glow(ui, rect, None, &light);
            // Non-opaque fallback (pure vector shapes)
            paint_frosted_backdrop(
                ui,
                rect,
                16.0,
                dark.hero_glass_card_tint,
                dark.specular_rim,
                DEFAULT_GLASS_SATURATION,
                false,
            );
            // Opaque canvas path (emits PaintCallback without invoking GL in headless test)
            paint_frosted_backdrop(
                ui,
                rect,
                16.0,
                light.capsule_tint,
                light.specular_rim,
                DEFAULT_GLASS_SATURATION,
                true,
            );
        });
        out.textures_delta.clear();
        destroy_gl_resources(None);
    }

    #[test]
    fn ambient_meshes_and_color_uniforms_satisfy_premultiplied_and_unit_bounds() {
        fn inspect_shapes(shapes: &[egui::epaint::ClippedShape], mesh_count: &mut usize) {
            fn walk(shape: &Shape, mesh_count: &mut usize) {
                match shape {
                    Shape::Mesh(m) => {
                        *mesh_count += 1;
                        assert!(!m.vertices.is_empty(), "ambient mesh must contain vertices");
                        for v in &m.vertices {
                            assert!(
                                v.pos.x.is_finite() && v.pos.y.is_finite(),
                                "ambient vertex position must be finite: {:?}",
                                v.pos
                            );
                            let c = v.color;
                            assert!(
                                c.r() <= c.a() && c.g() <= c.a() && c.b() <= c.a(),
                                "ambient vertex color {:?} violates premultiplied Color32 invariant",
                                c
                            );
                        }
                    }
                    Shape::Vec(v) => {
                        for s in v {
                            walk(s, mesh_count);
                        }
                    }
                    _ => {}
                }
            }
            for cs in shapes {
                walk(&cs.shape, mesh_count);
            }
        }

        let ctx = Context::default();
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let tokens = ThemeTokens::for_mode(mode);
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                    ..Default::default()
                },
                |ui| {
                    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
                    paint_ambient_backdrop(ui, rect, &tokens);
                    paint_cover_ambient_glow(
                        ui,
                        rect,
                        Some(Color32::from_rgb(112, 136, 168)),
                        &tokens,
                    );
                },
            );
            out.textures_delta.clear();
            let mut mesh_count = 0usize;
            inspect_shapes(&out.shapes, &mut mesh_count);
            assert!(
                mesh_count >= 5,
                "{mode:?} ambient backdrop + cover glow must emit radial bloom meshes (got {mesh_count})"
            );

            // Verify ThemeTokens opaque & translucent invariants
            let opaque_fields = [
                ("canvas", tokens.canvas),
                ("surface_dim", tokens.surface_dim),
                ("surface_lowest", tokens.surface_lowest),
                ("rail_bg", tokens.rail_bg),
                ("surface", tokens.surface),
                ("surface_high", tokens.surface_high),
                ("surface_highest", tokens.surface_highest),
                ("surface_bright", tokens.surface_bright),
                ("well", tokens.well),
                ("active_card_bg", tokens.active_card_bg),
                ("lang_active_pill", tokens.lang_active_pill),
                ("border", tokens.border),
                ("border_strong", tokens.border_strong),
                ("text", tokens.text),
                ("muted", tokens.muted),
                ("tertiary", tokens.tertiary),
                ("primary", tokens.primary),
                ("primary_hover", tokens.primary_hover),
                ("on_primary", tokens.on_primary),
                ("secondary", tokens.secondary),
                ("success", tokens.success),
                ("warn", tokens.warn),
                ("danger", tokens.danger),
                ("danger_text", tokens.danger_text),
                ("poster_placeholder_top", tokens.poster_placeholder_top),
                ("poster_placeholder_bottom", tokens.poster_placeholder_bottom),
                ("tile_orange", tokens.tile_orange),
                ("tile_blue", tokens.tile_blue),
                ("tile_pink", tokens.tile_pink),
                ("tile_green", tokens.tile_green),
                ("tile_purple", tokens.tile_purple),
            ];
            for (name, c) in opaque_fields {
                assert_eq!(
                    c.a(),
                    255,
                    "{mode:?} ThemeTokens.{name} must be fully opaque (a == 255), got {:?}",
                    c
                );
            }

            let tint_fields = [
                ("glass", tokens.glass),
                ("glass_strong", tokens.glass_strong),
                ("glass_thin", tokens.glass_thin),
                ("sidebar_frosted_tint", tokens.sidebar_frosted_tint),
                ("topbar_frosted_tint", tokens.topbar_frosted_tint),
                ("capsule_tint", tokens.capsule_tint),
                ("hero_glass_card_tint", tokens.hero_glass_card_tint),
                ("hero_glass_pill_tint", tokens.hero_glass_pill_tint),
                ("hero_field_fill", tokens.hero_field_fill),
                ("hero_field_hover", tokens.hero_field_hover),
                ("glass_strong_tint", tokens.glass_strong_tint),
                ("hover_bg", tokens.hover_bg),
                ("active_bg", tokens.active_bg),
                ("specular_rim", tokens.specular_rim),
                ("shadow_color", tokens.shadow_color),
            ];
            for (name, c) in tint_fields {
                assert!(
                    c.r() <= c.a() && c.g() <= c.a() && c.b() <= c.a(),
                    "{mode:?} ThemeTokens.{name} {:?} must satisfy premultiplied bounds",
                    c
                );
            }
        }

        // Verify color_to_straight_rgba_f32 stays finite and in [0.0, 1.0]
        let samples = [
            Color32::TRANSPARENT,
            Color32::from_rgba_unmultiplied(255, 128, 64, 1),
            Color32::from_rgba_unmultiplied(200, 100, 40, 128),
            Color32::from_rgb(10, 10, 12),
            Color32::from_rgb(245, 245, 247),
        ];
        for c in samples {
            let rgba = color_to_straight_rgba_f32(c);
            for ch in rgba {
                assert!(
                    ch.is_finite() && (0.0..=1.0).contains(&ch),
                    "color_to_straight_rgba_f32({c:?}) emitted out-of-range channel {ch}"
                );
            }
        }
        assert_eq!(color_to_straight_rgba_f32(Color32::TRANSPARENT), [0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn liquid_glass_constants_and_composite_shader_invariants() {
        assert!(
            (1.25..=1.35).contains(&DEFAULT_GLASS_SATURATION),
            "DEFAULT_GLASS_SATURATION must be within 1.25..=1.35, got {DEFAULT_GLASS_SATURATION}"
        );
        assert!(
            (0.012..=0.018).contains(&DEFAULT_GLASS_NOISE),
            "DEFAULT_GLASS_NOISE must be within 1.2%..=1.8%, got {DEFAULT_GLASS_NOISE}"
        );
        assert!(
            COMPOSITE_FRAG_SRC.contains("u_noise_strength"),
            "COMPOSITE_FRAG_SRC must declare and apply u_noise_strength"
        );
        assert!(
            COMPOSITE_FRAG_SRC.contains("cov > 0.0"),
            "COMPOSITE_FRAG_SRC must gate anti-banding noise on cov > 0.0"
        );
        assert!(
            COMPOSITE_FRAG_SRC.contains("smoothstep(-2.0, 0.0, dist)")
                && COMPOSITE_FRAG_SRC.contains("0.22 * u_specular_rim.a")
                && COMPOSITE_FRAG_SRC.contains("top_fade * u_specular_rim.a"),
            "COMPOSITE_FRAG_SRC must include both top specular rim and full-perimeter inner glass refraction"
        );
    }
}

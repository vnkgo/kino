use crate::core::emby::{build_emby_auth_value, redact_sensitive, ExternalSubtitleSpec};
use crate::core::event_bus::{CoreEvent, CoreEventBus};
use crate::core::libmpv_sys::{
    self, mpv_event_end_file, mpv_event_property, mpv_handle, mpv_node, mpv_opengl_fbo,
    mpv_opengl_init_params, mpv_render_context, mpv_render_param, wgl_get_proc_address,
    LibmpvApi, OwnedMpvNode, MPV_END_FILE_REASON_EOF, MPV_END_FILE_REASON_ERROR,
    MPV_END_FILE_REASON_QUIT, MPV_END_FILE_REASON_REDIRECT, MPV_END_FILE_REASON_STOP,
    MPV_EVENT_END_FILE, MPV_EVENT_FILE_LOADED, MPV_EVENT_NONE, MPV_EVENT_PROPERTY_CHANGE,
    MPV_EVENT_SHUTDOWN, MPV_FORMAT_DOUBLE, MPV_FORMAT_FLAG, MPV_FORMAT_INT64, MPV_FORMAT_NODE,
    MPV_FORMAT_NODE_ARRAY, MPV_FORMAT_NONE, MPV_FORMAT_OSD_STRING, MPV_FORMAT_STRING,
    MPV_RENDER_API_TYPE_OPENGL, MPV_RENDER_PARAM_ADVANCED_CONTROL, MPV_RENDER_PARAM_API_TYPE,
    MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, MPV_RENDER_PARAM_FLIP_Y,
    MPV_RENDER_PARAM_INVALID, MPV_RENDER_PARAM_OPENGL_FBO,
    MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, MPV_RENDER_UPDATE_FRAME,
};
use crate::core::store::{ConfigStore, PlayerSettings, ServerProfile};
use crate::core::stream_proxy::{ProxyRegisterRequest, StreamProxyManager};
use crate::win32::video_host::{self, VideoHost};
use eframe::egui_glow::glow::{self, HasContext as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::ffi::{CStr, CString};
use std::fs;
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Mutex};
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

static PIPE_SEQ: AtomicU64 = AtomicU64::new(1);
static SESSION_SEQ: AtomicU64 = AtomicU64::new(1);
const MANAGED_CACHE_SUBDIR: &str = "nerv-mpv-cache";
const MANAGED_CACHE_MARKER: &str = ".nerv-cache";

const OBSERVED_PROPERTIES: [&str; 37] = [
    "pause",
    "time-pos",
    "duration",
    "volume",
    "mute",
    "speed",
    "sub-delay",
    "audio-delay",
    "demuxer-cache-duration",
    "cache-speed",
    "demuxer-cache-state",
    "paused-for-cache",
    "eof-reached",
    "hwdec-current",
    "video-codec",
    "audio-codec-name",
    "video-bitrate",
    "audio-bitrate",
    "frame-drop-count",
    "decoder-frame-drop-count",
    "estimated-vf-fps",
    "video-params",
    "audio-params",
    "track-list",
    "chapter-list",
    "ab-loop-a",
    "ab-loop-b",
    "sid",
    "sub-visibility",
    "sub-text",
    "secondary-sid",
    "secondary-sub-delay",
    "secondary-sub-pos",
    "secondary-sub-visibility",
    "secondary-sub-text",
    "secondary-sub-scale",
    "secondary-sub-ass-override",
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackSelectionSpec {
    pub mode: String, // "auto" | "none" | "embedded" | "external"
    #[serde(default)]
    pub emby_stream_index: Option<i64>,
    #[serde(default)]
    pub ordinal: Option<u32>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiskCacheStats {
    pub enabled: bool,
    pub cache_dir: String,
    pub used_bytes: u64,
    pub file_count: u64,
    pub max_mb: u32,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SecondarySubRequest {
    #[serde(default)]
    pub sid: Option<Value>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleStyleRequest {
    pub sub_font: String,
    #[serde(default)]
    pub sub_bold: bool,
    #[serde(default = "default_req_border_size")]
    pub sub_border_size: f64,
    #[serde(default = "default_req_shadow_offset")]
    pub sub_shadow_offset: f64,
    #[serde(default)]
    pub sub_ass_override: String,
}

fn default_req_border_size() -> f64 {
    2.4
}

fn default_req_shadow_offset() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedSubtitleStyle {
    pub resolved_font: String,
    pub effective_bold: bool,
    pub sub_border_size: f64,
    pub sub_shadow_offset: f64,
    pub sub_ass_override: String,
    pub applied_to_running_mpv: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MpvPlayRequest {
    pub url: String,
    pub title: String,
    pub start_seconds: f64,
    pub embedded: bool,
    #[serde(default)]
    pub loop_file: bool,
    #[serde(default)]
    pub external_subtitles: Vec<ExternalSubtitleSpec>,
    #[serde(default)]
    pub resolved_headers_stripped: bool,
    #[serde(default)]
    pub anime4k_preset: Option<String>,
    #[serde(default)]
    pub tone_mapping: Option<String>,
    #[serde(default)]
    pub aspect_mode: Option<String>,
    #[serde(default)]
    pub video_zoom: Option<f64>,
    #[serde(default)]
    pub video_rotate: Option<i32>,
    #[serde(default)]
    pub sub_font_size: Option<u32>,
    #[serde(default)]
    pub sub_pos: Option<u32>,
    #[serde(default)]
    pub sub_font: Option<String>,
    #[serde(default)]
    pub sub_bold: Option<bool>,
    #[serde(default)]
    pub sub_border_size: Option<f64>,
    #[serde(default)]
    pub sub_shadow_offset: Option<f64>,
    #[serde(default)]
    pub sub_ass_override: Option<String>,
    #[serde(default)]
    pub brightness: Option<i32>,
    #[serde(default)]
    pub contrast: Option<i32>,
    #[serde(default)]
    pub saturation: Option<i32>,
    #[serde(default)]
    pub gamma: Option<i32>,
    #[serde(default)]
    pub audio_selection: Option<TrackSelectionSpec>,
    #[serde(default)]
    pub primary_sub_selection: Option<TrackSelectionSpec>,
    #[serde(default)]
    pub secondary_sub_selection: Option<TrackSelectionSpec>,
    #[serde(default)]
    pub secondary_sub_pos: Option<u32>,
    #[serde(default)]
    pub secondary_sub_visibility: Option<bool>,
    #[serde(default)]
    pub secondary_sub_delay: Option<f64>,
    #[serde(default)]
    pub secondary_sub_font_size: Option<u32>,
    #[serde(default)]
    pub secondary_sub_ass_override: Option<String>,
    #[serde(default)]
    pub disk_cache_enabled: Option<bool>,
    #[serde(default)]
    pub disk_cache_dir: Option<String>,
    #[serde(default)]
    pub disk_cache_max_mb: Option<u32>,
    #[serde(default)]
    pub bluray_device: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MpvStateSnapshot {
    pub running: bool,
    pub embedded: bool,
    pub pause: bool,
    pub time_pos: f64,
    pub duration: f64,
    pub volume: f64,
    pub mute: bool,
    pub speed: f64,
    pub sub_delay: f64,
    pub audio_delay: f64,
    pub cache_duration: f64,
    pub cache_speed: f64,
    pub demuxer_cache_bytes: u64,
    pub buffering: bool,
    pub eof_reached: bool,
    pub hwdec_current: String,
    pub video_codec: String,
    pub video_width: i64,
    pub video_height: i64,
    pub video_fps: f64,
    pub video_bitrate: f64,
    pub video_primaries: String,
    pub video_gamma: String,
    pub audio_codec: String,
    pub audio_channels: String,
    pub audio_bitrate: f64,
    pub frame_drop_count: u64,
    pub decoder_frame_drop_count: u64,
    pub track_list: Vec<Value>,
    pub chapter_list: Vec<Value>,
    pub ab_loop_a: Option<f64>,
    pub ab_loop_b: Option<f64>,
    pub primary_sid: Option<i64>,
    pub sub_visibility: bool,
    pub sub_text: String,
    pub resolved_sub_font: String,
    pub sub_ass_override: String,
    pub secondary_sid: Option<i64>,
    pub secondary_sub_delay: f64,
    pub secondary_sub_pos: u32,
    pub secondary_sub_visibility: bool,
    pub secondary_sub_text: String,
    pub secondary_sub_scale: f64,
    pub secondary_sub_ass_override: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalPlayerRequest {
    pub player: String, // "potplayer" | "mpv" | "vlc"
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub start_seconds: f64,
    #[serde(default)]
    pub subtitle_url: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub custom_path: Option<String>,
}

pub type MpvEventCallback = Arc<dyn Fn(&str, Value) + Send + Sync>;

pub struct MpvLaunchContext {
    pub mpv_bin: PathBuf,
    pub shaders_dir: Option<PathBuf>,
    pub parent_hwnd: Option<isize>,
    pub video_hwnd: Option<isize>,
    pub headless: bool,
    pub event_bus: Option<CoreEventBus>,
    pub event_sink: Option<MpvEventCallback>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MpvBackendKind {
    InProcessLibmpv,
    #[default]
    ExternalMpv,
}

impl MpvBackendKind {
    pub fn as_label(self) -> &'static str {
        match self {
            Self::InProcessLibmpv => "libmpv-opengl",
            Self::ExternalMpv => "external-mpv",
        }
    }
}

struct SendMpvHandle(*mut mpv_handle);
unsafe impl Send for SendMpvHandle {}
unsafe impl Sync for SendMpvHandle {}

struct SendMpvRenderCtx(*mut mpv_render_context);
unsafe impl Send for SendMpvRenderCtx {}
unsafe impl Sync for SendMpvRenderCtx {}

struct SendVoidPtr(*mut c_void);
unsafe impl Send for SendVoidPtr {}
unsafe impl Sync for SendVoidPtr {}

struct PendingRenderInit {
    session_id: u64,
    api: Arc<LibmpvApi>,
    mpv: SendMpvHandle,
    stop_flag: Arc<AtomicBool>,
    event_thread: Option<std::thread::JoinHandle<()>>,
    cmd_thread: Option<std::thread::JoinHandle<()>>,
    ready_tx: std_mpsc::Sender<Result<(), String>>,
}

struct ActiveRenderSession {
    session_id: u64,
    api: Arc<LibmpvApi>,
    render_ctx: SendMpvRenderCtx,
    mpv: SendMpvHandle,
    cb_ctx_ptr: SendVoidPtr,
    stop_flag: Arc<AtomicBool>,
    event_thread: Option<std::thread::JoinHandle<()>>,
    cmd_thread: Option<std::thread::JoinHandle<()>>,
}

struct PendingRenderTeardown {
    _session_id: u64,
    api: Arc<LibmpvApi>,
    render_ctx: Option<SendMpvRenderCtx>,
    mpv: SendMpvHandle,
    cb_ctx_ptr: Option<SendVoidPtr>,
    stop_flag: Arc<AtomicBool>,
    event_thread: Option<std::thread::JoinHandle<()>>,
    cmd_thread: Option<std::thread::JoinHandle<()>>,
}

struct MpvVideoSurface {
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    w: i32,
    h: i32,
    has_rendered_frame: bool,
}

impl MpvVideoSurface {
    unsafe fn create(gl: &glow::Context, w: i32, h: i32) -> Result<Self, String> {
        let tex = gl
            .create_texture()
            .map_err(|e| format!("create_texture: {e}"))?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_S,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_T,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            w,
            h,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.bind_texture(glow::TEXTURE_2D, None);

        let fbo = gl
            .create_framebuffer()
            .map_err(|e| format!("create_framebuffer: {e}"))?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(tex),
            0,
        );
        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        if status != glow::FRAMEBUFFER_COMPLETE {
            gl.delete_framebuffer(fbo);
            gl.delete_texture(tex);
            return Err(format!("libmpv video FBO incomplete: 0x{status:X}"));
        }

        Ok(Self {
            fbo,
            tex,
            w,
            h,
            has_rendered_frame: false,
        })
    }

    unsafe fn ensure_size(&mut self, gl: &glow::Context, w: i32, h: i32) -> bool {
        if self.w == w && self.h == h {
            return false;
        }
        gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            w,
            h,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
        self.w = w;
        self.h = h;
        true
    }

    unsafe fn destroy(self, gl: &glow::Context) {
        gl.delete_framebuffer(self.fbo);
        gl.delete_texture(self.tex);
    }
}

#[derive(Default)]
struct RenderBridgeState {
    pending_init: Option<PendingRenderInit>,
    in_flight_init_session: Option<u64>,
    cancelled_inits: HashSet<u64>,
    active_session: Option<ActiveRenderSession>,
    pending_teardowns: VecDeque<PendingRenderTeardown>,
    surface: Option<MpvVideoSurface>,
}

pub struct MpvRenderBridge {
    inner: Mutex<RenderBridgeState>,
    egui_ctx: Mutex<Option<egui::Context>>,
    libmpv_active: AtomicBool,
}

impl Default for MpvRenderBridge {
    fn default() -> Self {
        Self {
            inner: Mutex::new(RenderBridgeState::default()),
            egui_ctx: Mutex::new(None),
            libmpv_active: AtomicBool::new(false),
        }
    }
}

unsafe extern "C" fn on_mpv_render_update(ctx_ptr: *mut c_void) {
    if ctx_ptr.is_null() {
        return;
    }
    let bridge = &*(ctx_ptr as *const MpvRenderBridge);
    if let Ok(guard) = bridge.egui_ctx.lock() {
        if let Some(ref ctx) = *guard {
            ctx.request_repaint();
        }
    }
}

struct SavedGlState {
    draw_fbo: Option<glow::NativeFramebuffer>,
    read_fbo: Option<glow::NativeFramebuffer>,
    viewport: [i32; 4],
    scissor_test: bool,
    scissor_box: [i32; 4],
    blend: bool,
    blend_src_rgb: i32,
    blend_dst_rgb: i32,
    blend_src_alpha: i32,
    blend_dst_alpha: i32,
    blend_eq_rgb: i32,
    blend_eq_alpha: i32,
    depth_test: bool,
    cull_face: bool,
    dither: bool,
    active_texture: u32,
    current_program: Option<glow::NativeProgram>,
    vertex_array_binding: Option<glow::NativeVertexArray>,
    array_buffer_binding: Option<glow::NativeBuffer>,
    texture_binding_2d: Option<glow::NativeTexture>,
    color_writemask: [bool; 4],
    unpack_alignment: i32,
}

impl SavedGlState {
    unsafe fn capture(gl: &glow::Context) -> Self {
        let mut viewport = [0i32; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
        let mut scissor_box = [0i32; 4];
        gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor_box);
        Self {
            draw_fbo: gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING),
            read_fbo: gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING),
            viewport,
            scissor_test: gl.is_enabled(glow::SCISSOR_TEST),
            scissor_box,
            blend: gl.is_enabled(glow::BLEND),
            blend_src_rgb: gl.get_parameter_i32(glow::BLEND_SRC_RGB),
            blend_dst_rgb: gl.get_parameter_i32(glow::BLEND_DST_RGB),
            blend_src_alpha: gl.get_parameter_i32(glow::BLEND_SRC_ALPHA),
            blend_dst_alpha: gl.get_parameter_i32(glow::BLEND_DST_ALPHA),
            blend_eq_rgb: gl.get_parameter_i32(glow::BLEND_EQUATION_RGB),
            blend_eq_alpha: gl.get_parameter_i32(glow::BLEND_EQUATION_ALPHA),
            depth_test: gl.is_enabled(glow::DEPTH_TEST),
            cull_face: gl.is_enabled(glow::CULL_FACE),
            dither: gl.is_enabled(glow::DITHER),
            active_texture: gl.get_parameter_i32(glow::ACTIVE_TEXTURE) as u32,
            current_program: gl.get_parameter_program(glow::CURRENT_PROGRAM),
            vertex_array_binding: gl.get_parameter_vertex_array(glow::VERTEX_ARRAY_BINDING),
            array_buffer_binding: gl.get_parameter_buffer(glow::ARRAY_BUFFER_BINDING),
            texture_binding_2d: gl.get_parameter_texture(glow::TEXTURE_BINDING_2D),
            color_writemask: gl.get_parameter_bool_array::<4>(glow::COLOR_WRITEMASK),
            unpack_alignment: gl.get_parameter_i32(glow::UNPACK_ALIGNMENT),
        }
    }

    unsafe fn restore(&self, gl: &glow::Context) {
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, self.draw_fbo);
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, self.read_fbo);
        gl.viewport(
            self.viewport[0],
            self.viewport[1],
            self.viewport[2],
            self.viewport[3],
        );
        if self.scissor_test {
            gl.enable(glow::SCISSOR_TEST);
        } else {
            gl.disable(glow::SCISSOR_TEST);
        }
        gl.scissor(
            self.scissor_box[0],
            self.scissor_box[1],
            self.scissor_box[2],
            self.scissor_box[3],
        );
        if self.blend {
            gl.enable(glow::BLEND);
        } else {
            gl.disable(glow::BLEND);
        }
        gl.blend_func_separate(
            self.blend_src_rgb as u32,
            self.blend_dst_rgb as u32,
            self.blend_src_alpha as u32,
            self.blend_dst_alpha as u32,
        );
        gl.blend_equation_separate(self.blend_eq_rgb as u32, self.blend_eq_alpha as u32);
        if self.depth_test {
            gl.enable(glow::DEPTH_TEST);
        } else {
            gl.disable(glow::DEPTH_TEST);
        }
        if self.cull_face {
            gl.enable(glow::CULL_FACE);
        } else {
            gl.disable(glow::CULL_FACE);
        }
        if self.dither {
            gl.enable(glow::DITHER);
        } else {
            gl.disable(glow::DITHER);
        }
        gl.active_texture(self.active_texture);
        gl.bind_texture(glow::TEXTURE_2D, self.texture_binding_2d);
        gl.use_program(self.current_program);
        gl.bind_vertex_array(self.vertex_array_binding);
        gl.bind_buffer(glow::ARRAY_BUFFER, self.array_buffer_binding);
        gl.color_mask(
            self.color_writemask[0],
            self.color_writemask[1],
            self.color_writemask[2],
            self.color_writemask[3],
        );
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, self.unpack_alignment);
    }
}

fn send_mpv_quit_async(api: &LibmpvApi, mpv: *mut mpv_handle) {
    if mpv.is_null() {
        return;
    }
    if let Ok(c_quit) = CString::new("quit") {
        let ptrs = [c_quit.as_ptr(), ptr::null()];
        unsafe {
            (api.mpv_command_async)(mpv, 0, ptrs.as_ptr());
        }
    }
}

fn execute_teardown_on_gl_thread(td: PendingRenderTeardown) {
    if let Some(rc) = td.render_ctx {
        unsafe {
            (td.api.mpv_render_context_set_update_callback)(rc.0, None, ptr::null_mut());
            (td.api.mpv_render_context_free)(rc.0);
        }
    }
    send_mpv_quit_async(&td.api, td.mpv.0);
    td.stop_flag.store(true, Ordering::SeqCst);
    if !td.mpv.0.is_null() {
        unsafe {
            (td.api.mpv_wakeup)(td.mpv.0);
        }
    }
    if let Some(h) = td.cmd_thread {
        let _ = h.join();
    }
    if let Some(h) = td.event_thread {
        let _ = h.join();
    }
    if !td.mpv.0.is_null() {
        unsafe {
            (td.api.mpv_terminate_destroy)(td.mpv.0);
        }
    }
    if let Some(cb_ptr) = td.cb_ctx_ptr {
        if !cb_ptr.0.is_null() {
            unsafe {
                drop(Arc::from_raw(cb_ptr.0 as *const MpvRenderBridge));
            }
        }
    }
    drop(td.api);
}

impl MpvRenderBridge {
    pub fn set_egui_ctx(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.egui_ctx.lock() {
            *guard = Some(ctx);
        }
    }

    fn wake_root_viewport(&self) {
        if let Ok(guard) = self.egui_ctx.lock() {
            if let Some(ref ctx) = *guard {
                ctx.send_viewport_cmd_to(
                    egui::ViewportId::ROOT,
                    egui::ViewportCommand::RequestPaintWhileHidden,
                );
                ctx.request_repaint();
            }
        }
    }

    fn is_session_active(&self, session_id: u64) -> bool {
        let Ok(guard) = self.inner.lock() else {
            return false;
        };
        guard
            .active_session
            .as_ref()
            .map(|s| s.session_id == session_id)
            .unwrap_or(false)
    }

    fn enqueue_teardown_by_session(self: &Arc<Self>, session_id: u64) {
        self.libmpv_active.store(false, Ordering::Release);

        let mut immediate_td: Option<PendingRenderTeardown> = None;
        let mut needs_gl_wake = false;
        {
            let Ok(mut guard) = self.inner.lock() else {
                return;
            };
            if guard
                .pending_init
                .as_ref()
                .map(|p| p.session_id == session_id)
                .unwrap_or(false)
            {
                if let Some(pi) = guard.pending_init.take() {
                    send_mpv_quit_async(&pi.api, pi.mpv.0);
                    pi.stop_flag.store(true, Ordering::SeqCst);
                    if !pi.mpv.0.is_null() {
                        unsafe {
                            (pi.api.mpv_wakeup)(pi.mpv.0);
                        }
                    }
                    let _ = pi.ready_tx.send(Err("libmpv 会话已取消".to_string()));
                    immediate_td = Some(PendingRenderTeardown {
                        _session_id: session_id,
                        api: pi.api,
                        render_ctx: None,
                        mpv: pi.mpv,
                        cb_ctx_ptr: None,
                        stop_flag: pi.stop_flag,
                        event_thread: pi.event_thread,
                        cmd_thread: pi.cmd_thread,
                    });
                }
            } else if guard.in_flight_init_session == Some(session_id) {
                guard.cancelled_inits.insert(session_id);
                needs_gl_wake = true;
            } else if guard
                .active_session
                .as_ref()
                .map(|s| s.session_id == session_id)
                .unwrap_or(false)
            {
                let active = guard.active_session.take().unwrap();
                send_mpv_quit_async(&active.api, active.mpv.0);
                active.stop_flag.store(true, Ordering::SeqCst);
                if !active.mpv.0.is_null() {
                    unsafe {
                        (active.api.mpv_wakeup)(active.mpv.0);
                    }
                }
                guard.pending_teardowns.push_back(PendingRenderTeardown {
                    _session_id: session_id,
                    api: active.api,
                    render_ctx: Some(active.render_ctx),
                    mpv: active.mpv,
                    cb_ctx_ptr: Some(active.cb_ctx_ptr),
                    stop_flag: active.stop_flag,
                    event_thread: active.event_thread,
                    cmd_thread: active.cmd_thread,
                });
                needs_gl_wake = true;
            }
        }

        if let Some(td) = immediate_td {
            execute_teardown_on_gl_thread(td);
        }
        if needs_gl_wake {
            self.wake_root_viewport();
        }
    }

    pub fn has_pending_render_work(&self) -> bool {
        let Ok(guard) = self.inner.lock() else {
            return false;
        };
        guard.pending_init.is_some() || !guard.pending_teardowns.is_empty()
    }

    pub fn is_inprocess_libmpv_active(&self) -> bool {
        self.libmpv_active.load(Ordering::Acquire)
    }

    pub fn can_use_inprocess_libmpv(&self) -> bool {
        libmpv_sys::has_libmpv_candidate()
    }

    pub fn backend_kind(&self) -> MpvBackendKind {
        if self.is_inprocess_libmpv_active() {
            MpvBackendKind::InProcessLibmpv
        } else {
            MpvBackendKind::ExternalMpv
        }
    }

    pub fn backend_label(&self) -> &'static str {
        self.backend_kind().as_label()
    }

    pub fn process_gl_render_work(self: &Arc<Self>, gl: &glow::Context, egui_ctx: &egui::Context) {
        self.set_egui_ctx(egui_ctx.clone());

        // 1. Drain all PendingRenderTeardown items first in strict GL teardown order.
        loop {
            let td = {
                let Ok(mut guard) = self.inner.lock() else {
                    break;
                };
                guard.pending_teardowns.pop_front()
            };
            let Some(td) = td else {
                break;
            };
            execute_teardown_on_gl_thread(td);
        }

        // 2. Take any PendingRenderInit to execute mpv_render_context_create on this GL thread.
        let init_opt = {
            let Ok(mut guard) = self.inner.lock() else {
                return;
            };
            let init = guard.pending_init.take();
            if let Some(ref i) = init {
                guard.in_flight_init_session = Some(i.session_id);
            }
            init
        };

        if let Some(init) = init_opt {
            let api = init.api;
            let mut render_ctx: *mut mpv_render_context = ptr::null_mut();
            let init_res: Result<(SendMpvRenderCtx, SendVoidPtr), String> = unsafe {
                let saved = SavedGlState::capture(gl);
                while gl.get_error() != glow::NO_ERROR {}

                let mut gl_init = mpv_opengl_init_params {
                    get_proc_address: Some(wgl_get_proc_address),
                    get_proc_address_ctx: api.opengl32_ctx_ptr(),
                };
                let mut adv_ctrl: c_int = 0;
                let mut params = [
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_API_TYPE,
                        data: MPV_RENDER_API_TYPE_OPENGL.as_ptr() as *mut c_void,
                    },
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                        data: &mut gl_init as *mut _ as *mut c_void,
                    },
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_ADVANCED_CONTROL,
                        data: &mut adv_ctrl as *mut _ as *mut c_void,
                    },
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_INVALID,
                        data: ptr::null_mut(),
                    },
                ];
                let rc = (api.mpv_render_context_create)(
                    &mut render_ctx,
                    init.mpv.0,
                    params.as_mut_ptr(),
                );
                saved.restore(gl);
                while gl.get_error() != glow::NO_ERROR {}

                if rc < 0 || render_ctx.is_null() {
                    Err(format!(
                        "mpv_render_context_create 失败: {}",
                        api.error_string(rc)
                    ))
                } else {
                    let cb_raw = Arc::into_raw(Arc::clone(self)) as *mut c_void;
                    (api.mpv_render_context_set_update_callback)(
                        render_ctx,
                        Some(on_mpv_render_update),
                        cb_raw,
                    );
                    Ok((SendMpvRenderCtx(render_ctx), SendVoidPtr(cb_raw)))
                }
            };

            let mut deferred_cancel_td: Option<PendingRenderTeardown> = None;
            {
                let Ok(mut guard) = self.inner.lock() else {
                    return;
                };
                guard.in_flight_init_session = None;
                let was_cancelled = guard.cancelled_inits.remove(&init.session_id);
                if was_cancelled {
                    match init_res {
                        Ok((rc, cb_ptr)) => {
                            deferred_cancel_td = Some(PendingRenderTeardown {
                                _session_id: init.session_id,
                                api: Arc::clone(&api),
                                render_ctx: Some(rc),
                                mpv: init.mpv,
                                cb_ctx_ptr: Some(cb_ptr),
                                stop_flag: init.stop_flag,
                                event_thread: init.event_thread,
                                cmd_thread: init.cmd_thread,
                            });
                        }
                        Err(_) => {
                            deferred_cancel_td = Some(PendingRenderTeardown {
                                _session_id: init.session_id,
                                api: Arc::clone(&api),
                                render_ctx: None,
                                mpv: init.mpv,
                                cb_ctx_ptr: None,
                                stop_flag: init.stop_flag,
                                event_thread: init.event_thread,
                                cmd_thread: init.cmd_thread,
                            });
                        }
                    }
                } else {
                    match init_res {
                        Ok((rc, cb_ptr)) => {
                            if let Some(prev) = guard.active_session.take() {
                                send_mpv_quit_async(&prev.api, prev.mpv.0);
                                prev.stop_flag.store(true, Ordering::SeqCst);
                                if !prev.mpv.0.is_null() {
                                    unsafe {
                                        (prev.api.mpv_wakeup)(prev.mpv.0);
                                    }
                                }
                                guard.pending_teardowns.push_back(PendingRenderTeardown {
                                    _session_id: prev.session_id,
                                    api: prev.api,
                                    render_ctx: Some(prev.render_ctx),
                                    mpv: prev.mpv,
                                    cb_ctx_ptr: Some(prev.cb_ctx_ptr),
                                    stop_flag: prev.stop_flag,
                                    event_thread: prev.event_thread,
                                    cmd_thread: prev.cmd_thread,
                                });
                            }
                            guard.active_session = Some(ActiveRenderSession {
                                session_id: init.session_id,
                                api,
                                render_ctx: rc,
                                mpv: init.mpv,
                                cb_ctx_ptr: cb_ptr,
                                stop_flag: init.stop_flag,
                                event_thread: init.event_thread,
                                cmd_thread: init.cmd_thread,
                            });
                            self.libmpv_active.store(true, Ordering::Release);
                            let _ = init.ready_tx.send(Ok(()));
                        }
                        Err(err) => {
                            deferred_cancel_td = Some(PendingRenderTeardown {
                                _session_id: init.session_id,
                                api: Arc::clone(&api),
                                render_ctx: None,
                                mpv: init.mpv,
                                cb_ctx_ptr: None,
                                stop_flag: init.stop_flag,
                                event_thread: init.event_thread,
                                cmd_thread: init.cmd_thread,
                            });
                            let _ = init.ready_tx.send(Err(err));
                        }
                    }
                }
            }
            if let Some(td) = deferred_cancel_td {
                execute_teardown_on_gl_thread(td);
            }
        }

        // 3. If no active session and no pending init remain, release MpvVideoSurface GL FBO/tex.
        let surface_to_drop = {
            let Ok(mut guard) = self.inner.lock() else {
                return;
            };
            if guard.active_session.is_none()
                && guard.pending_init.is_none()
                && guard.pending_teardowns.is_empty()
            {
                self.libmpv_active.store(false, Ordering::Release);
                guard.surface.take()
            } else {
                None
            }
        };
        if let Some(surf) = surface_to_drop {
            unsafe {
                surf.destroy(gl);
            }
        }
    }

    pub fn render_gl_frame(
        &self,
        gl: &glow::Context,
        rect_phys: [i32; 4],
        target_fbo: Option<glow::NativeFramebuffer>,
    ) {
        let dst_x0 = rect_phys[0];
        let dst_y0 = rect_phys[1];
        let phys_w = rect_phys[2];
        let phys_h = rect_phys[3];
        if phys_w <= 0 || phys_h <= 0 {
            return;
        }

        let Ok(mut guard) = self.inner.lock() else {
            return;
        };
        let RenderBridgeState {
            ref active_session,
            ref mut surface,
            ..
        } = *guard;
        let Some(ref session) = *active_session else {
            return;
        };

        unsafe {
            let resized = if let Some(ref mut surf) = *surface {
                surf.ensure_size(gl, phys_w, phys_h)
            } else {
                match MpvVideoSurface::create(gl, phys_w, phys_h) {
                    Ok(s) => {
                        *surface = Some(s);
                        true
                    }
                    Err(e) => {
                        eprintln!("[kino][mpv] create MpvVideoSurface failed: {e}");
                        gl.bind_framebuffer(glow::FRAMEBUFFER, target_fbo);
                        return;
                    }
                }
            };
            let Some(ref mut surf) = *surface else {
                gl.bind_framebuffer(glow::FRAMEBUFFER, target_fbo);
                return;
            };

            let flags = (session.api.mpv_render_context_update)(session.render_ctx.0);
            let should_render =
                (flags & MPV_RENDER_UPDATE_FRAME) != 0 || resized || !surf.has_rendered_frame;

            if should_render {
                let mut fbo_param = mpv_opengl_fbo {
                    fbo: surf.fbo.0.get() as c_int,
                    w: phys_w,
                    h: phys_h,
                    internal_format: glow::RGBA8 as c_int,
                };
                let mut flip_y: c_int = 1;
                let mut block_target_time: c_int = 0;
                let mut params = [
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_OPENGL_FBO,
                        data: &mut fbo_param as *mut _ as *mut c_void,
                    },
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_FLIP_Y,
                        data: &mut flip_y as *mut _ as *mut c_void,
                    },
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                        data: &mut block_target_time as *mut _ as *mut c_void,
                    },
                    mpv_render_param {
                        type_: MPV_RENDER_PARAM_INVALID,
                        data: ptr::null_mut(),
                    },
                ];
                let rc = (session.api.mpv_render_context_render)(
                    session.render_ctx.0,
                    params.as_mut_ptr(),
                );
                if rc >= 0 {
                    surf.has_rendered_frame = true;
                }
            }

            if surf.has_rendered_frame {
                // Fast zero-query blit: `egui_glow::Painter::paint_primitives` calls
                // `prepare_painting` right after this callback returns, so we avoid all
                // synchronous `glGet*` and `glGetError()` pipeline stalls on every frame.
                gl.disable(glow::SCISSOR_TEST);
                gl.color_mask(true, true, true, true);
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(surf.fbo));
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
                gl.blit_framebuffer(
                    0,
                    0,
                    phys_w,
                    phys_h,
                    dst_x0,
                    dst_y0,
                    dst_x0 + phys_w,
                    dst_y0 + phys_h,
                    glow::COLOR_BUFFER_BIT,
                    glow::NEAREST,
                );
            }

            // Restore only the non-`prepare_painting` GL state cleanly with zero `glGet*` queries.
            gl.bind_framebuffer(glow::FRAMEBUFFER, target_fbo);
            if should_render {
                (session.api.mpv_render_context_report_swap)(session.render_ctx.0);
                gl.bind_vertex_array(None);
                gl.bind_buffer(glow::ARRAY_BUFFER, None);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
                gl.enable(glow::DITHER);
            }
        }
    }

    pub fn destroy_gl_resources(&self, gl: &glow::Context) {
        self.libmpv_active.store(false, Ordering::Release);
        let (pending_init, queued_tds, surf) = {
            let Ok(mut guard) = self.inner.lock() else {
                return;
            };
            let pi = guard.pending_init.take();
            guard.cancelled_inits.clear();
            let active_td = guard.active_session.take().map(|s| PendingRenderTeardown {
                _session_id: s.session_id,
                api: s.api,
                render_ctx: Some(s.render_ctx),
                mpv: s.mpv,
                cb_ctx_ptr: Some(s.cb_ctx_ptr),
                stop_flag: s.stop_flag,
                event_thread: s.event_thread,
                cmd_thread: s.cmd_thread,
            });
            let mut tds: Vec<PendingRenderTeardown> = guard.pending_teardowns.drain(..).collect();
            if let Some(a) = active_td {
                tds.insert(0, a);
            }
            (pi, tds, guard.surface.take())
        };

        if let Some(init) = pending_init {
            let _ = init
                .ready_tx
                .send(Err("应用正在退出，中止 libmpv 初始化".to_string()));
            execute_teardown_on_gl_thread(PendingRenderTeardown {
                _session_id: init.session_id,
                api: init.api,
                render_ctx: None,
                mpv: init.mpv,
                cb_ctx_ptr: None,
                stop_flag: init.stop_flag,
                event_thread: init.event_thread,
                cmd_thread: init.cmd_thread,
            });
        }
        for td in queued_tds {
            execute_teardown_on_gl_thread(td);
        }
        if let Some(s) = surf {
            unsafe {
                s.destroy(gl);
            }
        }
    }
}

struct ActiveExternalMpv {
    child: Child,
    ipc_tx: mpsc::UnboundedSender<String>,
    video_host: Option<VideoHost>,
    explicit_video_hwnd: Option<isize>,
    #[cfg(windows)]
    _job_handle: isize,
}

struct ActiveLibmpv {
    session_id: u64,
    api: Arc<LibmpvApi>,
    mpv: SendMpvHandle,
    cmd_tx: std_mpsc::Sender<Value>,
}

enum ActiveBackend {
    External(ActiveExternalMpv),
    InProcess(ActiveLibmpv),
}

pub struct MpvEngine {
    active: Mutex<Option<ActiveBackend>>,
    state: Arc<Mutex<MpvStateSnapshot>>,
    launch_lock: tokio::sync::Mutex<()>,
    render_bridge: Arc<MpvRenderBridge>,
    active_session_id: Arc<AtomicU64>,
}

impl Default for MpvEngine {
    fn default() -> Self {
        Self {
            active: Mutex::new(None),
            state: Arc::new(Mutex::new(MpvStateSnapshot::default())),
            launch_lock: tokio::sync::Mutex::new(()),
            render_bridge: Arc::new(MpvRenderBridge::default()),
            active_session_id: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl Drop for MpvEngine {
    fn drop(&mut self) {
        self.stop_with_bus(None, None);
    }
}

#[cfg(windows)]
pub(crate) fn attach_kill_on_close_job(child: &Child) -> isize {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            CloseHandle(job);
            return 0;
        }
        let proc_handle = child.as_raw_handle() as *mut core::ffi::c_void;
        if AssignProcessToJobObject(job, proc_handle) == 0 {
            CloseHandle(job);
            return 0;
        }
        job as isize
    }
}

#[cfg(windows)]
pub(crate) fn close_job_handle(h: isize) {
    if h != 0 {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(h as *mut core::ffi::c_void);
        }
    }
}

fn normalize_shader_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

pub fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(windir) = std::env::var_os("WINDIR") {
        dirs.push(PathBuf::from(windir).join("Fonts"));
    } else {
        dirs.push(PathBuf::from(r"C:\Windows\Fonts"));
    }
    let c_win_fonts = PathBuf::from(r"C:\Windows\Fonts");
    if !dirs.iter().any(|d| d == &c_win_fonts) {
        dirs.push(c_win_fonts);
    }
    if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(
            PathBuf::from(local_appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Fonts"),
        );
    }
    dirs
}

fn sanitize_font_family_name(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control() && *c != ',' && *c != ';')
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn resolve_clean_sub_font_in_dirs(
    requested: &str,
    font_dirs: &[PathBuf],
) -> (String, Option<bool>) {
    let trimmed = sanitize_font_family_name(requested);
    let lower = trimmed.to_ascii_lowercase();

    if !trimmed.is_empty() && lower != "auto" {
        return match lower.as_str() {
            "microsoft yahei"
            | "microsoft yahei ui"
            | "microsoft yahei bold"
            | "msyh"
            | "微软雅黑" => ("Microsoft YaHei".to_string(), Some(true)),
            "simhei" | "黑体" => ("SimHei".to_string(), None),
            "stxihei" | "华文细黑" => ("STXihei".to_string(), None),
            "youyuan" | "幼圆" => ("YouYuan".to_string(), None),
            "kaiti" | "楷体" => ("KaiTi".to_string(), None),
            "misans medium" => ("MiSans Medium".to_string(), None),
            "misans demibold" => ("MiSans Demibold".to_string(), None),
            "misans" | "小米兰亭" => ("MiSans".to_string(), None),
            "noto sans sc medium" => ("Noto Sans SC Medium".to_string(), None),
            _ => (trimmed, None),
        };
    }

    let mut installed_lower: HashSet<String> = HashSet::new();
    for dir in font_dirs {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.path().is_file() {
                    if let Some(name) = entry.file_name().to_str() {
                        installed_lower.insert(name.to_ascii_lowercase());
                    }
                }
            }
        }
    }

    let has_any = |candidates: &[&str]| -> bool {
        candidates.iter().any(|c| {
            installed_lower.contains(&c.to_ascii_lowercase())
                || font_dirs.iter().any(|d| d.join(c).is_file())
        })
    };

    if has_any(&["MiSans-Medium.ttf", "MiSans-Medium.otf"]) {
        return ("MiSans Medium".to_string(), None);
    }

    if has_any(&["MiSans-Regular.ttf", "MiSans-Regular.otf"])
        && !has_any(&["MiSansVF.ttf", "MiSans-VF.ttf"])
    {
        return ("MiSans".to_string(), None);
    }

    if has_any(&[
        "Noto Sans SC Medium (TrueType).otf",
        "NotoSansSC-Medium.otf",
    ]) {
        return ("Noto Sans SC Medium".to_string(), None);
    }

    if has_any(&["Noto Sans SC (TrueType).otf", "NotoSansSC-Regular.otf"])
        && !has_any(&[
            "NotoSansSC-VF.ttf",
            "NotoSansCJKsc-VF.ttf",
            "NotoSansCJKsc-VF.otf",
        ])
    {
        return ("Noto Sans SC".to_string(), None);
    }

    if has_any(&[
        "SourceHanSansSC-Medium.otf",
        "SourceHanSansSC-Regular.otf",
        "Source Han Sans SC (TrueType).otf",
        "Source Han Sans SC Medium (TrueType).otf",
    ]) && !has_any(&["SourceHanSansSC-VF.otf", "SourceHanSansSC-VF.ttf"])
    {
        return ("Source Han Sans SC".to_string(), None);
    }

    if has_any(&["STXIHEI.TTF"]) {
        return ("STXihei".to_string(), None);
    }

    if has_any(&["SIMYOU.TTF"]) {
        return ("YouYuan".to_string(), None);
    }

    ("SimHei".to_string(), None)
}

pub fn resolve_clean_sub_font(requested: &str) -> (String, Option<bool>) {
    let dirs = system_font_dirs();
    resolve_clean_sub_font_in_dirs(requested, &dirs)
}

pub fn normalize_primary_sub_ass_override(raw: Option<&str>, fallback: &str) -> String {
    let normalize_one = |candidate: &str| -> Option<String> {
        let lower = candidate.trim().to_ascii_lowercase();
        match lower.as_str() {
            "no" | "clean_font" | "scale" | "force" | "strip" => Some(lower),
            "yes" => Some("scale".to_string()),
            _ => None,
        }
    };
    if let Some(r) = raw.and_then(normalize_one) {
        return r;
    }
    if let Some(f) = normalize_one(fallback) {
        return f;
    }
    "no".to_string()
}

pub fn build_primary_sub_ass_override_spec(
    normalized_mode: &str,
    resolved_font: &str,
    force_bold: Option<bool>,
) -> (String, Vec<String>) {
    if normalized_mode == "clean_font" {
        let mut overrides = vec![format!("Fontname={resolved_font}")];
        if force_bold == Some(true) || resolved_font.eq_ignore_ascii_case("Microsoft YaHei") {
            overrides.push("Bold=1".to_string());
        }
        ("scale".to_string(), overrides)
    } else {
        (normalized_mode.to_string(), Vec::new())
    }
}

pub fn build_subtitle_style_ipc_commands(
    resolved_font: &str,
    effective_bold: bool,
    border_size: f64,
    shadow_offset: f64,
    mpv_ass_override: &str,
    style_overrides: &[String],
) -> Vec<Value> {
    vec![
        json!({ "command": ["set_property", "sub-font", resolved_font] }),
        json!({ "command": ["set_property", "sub-bold", if effective_bold { "yes" } else { "no" }] }),
        json!({ "command": ["set_property", "sub-border-size", border_size] }),
        json!({ "command": ["set_property", "sub-shadow-offset", shadow_offset] }),
        json!({ "command": ["set_property", "sub-ass-override", mpv_ass_override] }),
        json!({ "command": ["set_property", "sub-ass-style-overrides", style_overrides] }),
    ]
}

pub fn normalize_secondary_sub_ass_override(raw: Option<&str>, fallback: &str) -> String {
    let normalize_one = |candidate: &str| -> Option<String> {
        let lower = candidate.trim().to_ascii_lowercase();
        match lower.as_str() {
            "strip" | "scale" | "force" | "yes" | "no" => Some(lower),
            _ => None,
        }
    };
    if let Some(r) = raw.and_then(normalize_one) {
        return r;
    }
    if let Some(f) = normalize_one(fallback) {
        return f;
    }
    "strip".to_string()
}

pub fn compute_secondary_sub_scale(sec_font_size: u32, primary_font_size: u32) -> f64 {
    let sec = sec_font_size.clamp(16, 120) as f64;
    let pri = primary_font_size.max(1) as f64;
    (sec / pri).clamp(0.3, 3.0)
}

fn normalize_track_path(raw: &str) -> String {
    let mut s = raw.trim().replace('\\', "/");
    if let Some(rest) = s.strip_prefix("file:///") {
        s = rest.to_string();
    } else if let Some(rest) = s.strip_prefix("file://") {
        s = rest.to_string();
    }
    #[cfg(windows)]
    {
        s.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        s
    }
}

pub fn resolve_managed_cache_dir(config_dir: &Path, configured_dir: &str) -> PathBuf {
    let base = if configured_dir.trim().is_empty() {
        config_dir.join("video_cache")
    } else {
        PathBuf::from(configured_dir.trim())
    };
    if base.file_name().and_then(|n| n.to_str()) == Some(MANAGED_CACHE_SUBDIR) {
        base
    } else {
        base.join(MANAGED_CACHE_SUBDIR)
    }
}

fn ensure_managed_cache_dir(managed_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(managed_dir).map_err(|e| format!("创建视频缓存目录失败: {e}"))?;
    let marker = managed_dir.join(MANAGED_CACHE_MARKER);
    if !marker.exists() {
        fs::write(&marker, b"nerv-cinema-managed-mpv-cache\n")
            .map_err(|e| format!("写入视频缓存标记失败: {e}"))?;
    }
    Ok(())
}

fn is_mpv_cache_file(path: &Path) -> bool {
    path.is_file()
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.starts_with("mpv-cache-"))
            .unwrap_or(false)
}

fn is_windows_locked_err(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(err.raw_os_error(), Some(5) | Some(32) | Some(33))
}

pub fn prune_disk_cache_to_quota(managed_dir: &Path, max_mb: u32) {
    if !managed_dir.is_dir() {
        return;
    }
    let max_bytes = (max_mb.clamp(256, 32768) as u64) * 1024 * 1024;
    let Ok(entries) = fs::read_dir(managed_dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_mpv_cache_file(&path) {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            let len = meta.len();
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            total = total.saturating_add(len);
            files.push((path, len, modified));
        }
    }
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(_, _, modified)| *modified);
    for (path, len, _) in files {
        if total <= max_bytes {
            break;
        }
        match fs::remove_file(&path) {
            Ok(()) => {
                total = total.saturating_sub(len);
            }
            Err(e) if is_windows_locked_err(&e) => continue,
            Err(_) => continue,
        }
    }
}

pub fn get_disk_cache_stats(config_dir: &Path, settings: &PlayerSettings) -> DiskCacheStats {
    let managed_dir = resolve_managed_cache_dir(config_dir, &settings.disk_cache_dir);
    let mut used_bytes = 0u64;
    let mut file_count = 0u64;
    if managed_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&managed_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !is_mpv_cache_file(&path) {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    used_bytes = used_bytes.saturating_add(meta.len());
                    file_count += 1;
                }
            }
        }
    }
    DiskCacheStats {
        enabled: settings.disk_cache_enabled,
        cache_dir: managed_dir.to_string_lossy().to_string(),
        used_bytes,
        file_count,
        max_mb: settings.disk_cache_max_mb.clamp(256, 32768),
    }
}

pub fn clear_disk_cache(
    config_dir: &Path,
    settings: &PlayerSettings,
) -> Result<DiskCacheStats, String> {
    let managed_dir = resolve_managed_cache_dir(config_dir, &settings.disk_cache_dir);
    if managed_dir.is_dir() {
        let entries =
            fs::read_dir(&managed_dir).map_err(|e| format!("读取视频缓存目录失败: {e}"))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_mpv_cache_file(&path) {
                continue;
            }
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if is_windows_locked_err(&e) => continue,
                Err(e) => return Err(format!("清理视频缓存文件失败: {e}")),
            }
        }
    }
    Ok(get_disk_cache_stats(config_dir, settings))
}

fn selections_match(a: &TrackSelectionSpec, b: &TrackSelectionSpec) -> bool {
    if a.mode != b.mode {
        return false;
    }
    match a.mode.as_str() {
        "embedded" => {
            if let (Some(oa), Some(ob)) = (a.ordinal, b.ordinal) {
                return oa == ob;
            }
            if let (Some(ia), Some(ib)) = (a.emby_stream_index, b.emby_stream_index) {
                return ia == ib;
            }
            false
        }
        "external" => {
            if let (Some(ua), Some(ub)) = (&a.url, &b.url) {
                return normalize_track_path(ua) == normalize_track_path(ub);
            }
            false
        }
        _ => false,
    }
}

pub fn active_primary_sub_id(track_list: &[Value]) -> Option<i64> {
    let selected_subs: Vec<&Value> = track_list
        .iter()
        .filter(|t| {
            t.get("type").and_then(|v| v.as_str()) == Some("sub")
                && t.get("selected").and_then(|v| v.as_bool()) == Some(true)
        })
        .collect();
    if let Some(primary) = selected_subs
        .iter()
        .find(|t| t.get("main-selection").and_then(|v| v.as_i64()) == Some(0))
    {
        return primary.get("id").and_then(|v| v.as_i64());
    }
    selected_subs
        .into_iter()
        .find(|t| t.get("main-selection").is_none())
        .and_then(|t| t.get("id").and_then(|v| v.as_i64()))
}

pub fn find_matching_sub_track_id(track_list: &[Value], spec: &TrackSelectionSpec) -> Option<i64> {
    let sub_tracks: Vec<&Value> = track_list
        .iter()
        .filter(|t| t.get("type").and_then(|v| v.as_str()) == Some("sub"))
        .collect();

    match spec.mode.as_str() {
        "external" => {
            if let Some(ref target_url) = spec.url {
                let norm_target = normalize_track_path(target_url);
                if !norm_target.is_empty() {
                    if let Some(found) = sub_tracks.iter().find(|t| {
                        t.get("external-filename")
                            .and_then(|v| v.as_str())
                            .map(|f| normalize_track_path(f) == norm_target)
                            .unwrap_or(false)
                    }) {
                        return found.get("id").and_then(|v| v.as_i64());
                    }
                }
            }
            let title_norm = spec.title.as_deref().map(|s| s.trim().to_ascii_lowercase());
            let lang_norm = spec
                .language
                .as_deref()
                .map(|s| s.trim().to_ascii_lowercase());
            sub_tracks
                .iter()
                .find(|t| {
                    let is_ext = t.get("external").and_then(|v| v.as_bool()).unwrap_or(false);
                    if !is_ext {
                        return false;
                    }
                    let t_title = t
                        .get("title")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_ascii_lowercase());
                    let t_lang = t
                        .get("lang")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_ascii_lowercase());
                    let title_ok = title_norm
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|tn| t_title.as_deref() == Some(tn))
                        .unwrap_or(true);
                    let lang_ok = lang_norm
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|ln| t_lang.as_deref() == Some(ln))
                        .unwrap_or(true);
                    title_ok && lang_ok
                })
                .and_then(|t| t.get("id").and_then(|v| v.as_i64()))
        }
        "embedded" => {
            let embedded: Vec<&&Value> = sub_tracks
                .iter()
                .filter(|t| !t.get("external").and_then(|v| v.as_bool()).unwrap_or(false))
                .collect();
            if let Some(ord) = spec.ordinal {
                if ord >= 1 {
                    if let Some(by_id) = embedded
                        .iter()
                        .find(|t| t.get("id").and_then(|v| v.as_i64()) == Some(ord as i64))
                    {
                        return by_id.get("id").and_then(|v| v.as_i64());
                    }
                    if let Some(by_idx) = embedded.get((ord - 1) as usize) {
                        return by_idx.get("id").and_then(|v| v.as_i64());
                    }
                }
            }
            let title_norm = spec.title.as_deref().map(|s| s.trim().to_ascii_lowercase());
            let lang_norm = spec
                .language
                .as_deref()
                .map(|s| s.trim().to_ascii_lowercase());
            embedded
                .iter()
                .find(|t| {
                    let t_title = t
                        .get("title")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_ascii_lowercase());
                    let t_lang = t
                        .get("lang")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_ascii_lowercase());
                    if let Some(ref tn) = title_norm {
                        if !tn.is_empty() && t_title.as_deref() == Some(tn.as_str()) {
                            return true;
                        }
                    }
                    if let Some(ref ln) = lang_norm {
                        if !ln.is_empty() && t_lang.as_deref() == Some(ln.as_str()) {
                            return true;
                        }
                    }
                    false
                })
                .and_then(|t| t.get("id").and_then(|v| v.as_i64()))
        }
        _ => None,
    }
}

pub fn resolve_pending_subs(
    track_list: &[Value],
    pending_primary: &mut Option<TrackSelectionSpec>,
    pending_secondary: &mut Option<TrackSelectionSpec>,
    resolved_primary_sid: &mut Option<i64>,
) -> Vec<Value> {
    let mut cmds = Vec::new();
    if let Some(spec) = pending_primary.clone() {
        if spec.mode == "none" {
            cmds.push(json!({ "command": ["set_property", "sid", "no"] }));
            *resolved_primary_sid = None;
            *pending_primary = None;
        } else if let Some(id) = find_matching_sub_track_id(track_list, &spec) {
            cmds.push(json!({ "command": ["set_property", "sid", id] }));
            *resolved_primary_sid = Some(id);
            *pending_primary = None;
        }
    }

    if pending_primary.is_none() {
        if let Some(spec) = pending_secondary.clone() {
            let active_primary = resolved_primary_sid.or_else(|| active_primary_sub_id(track_list));
            if spec.mode == "none" {
                cmds.push(json!({ "command": ["set_property", "secondary-sid", "no"] }));
                *pending_secondary = None;
            } else if let Some(id) = find_matching_sub_track_id(track_list, &spec) {
                if Some(id) == active_primary {
                    cmds.push(json!({ "command": ["set_property", "secondary-sid", "no"] }));
                } else {
                    cmds.push(json!({ "command": ["set_property", "secondary-sid", id] }));
                    cmds.push(json!({ "command": ["set_property", "secondary-sub-visibility", "yes"] }));
                }
                *pending_secondary = None;
            }
        }
    }
    cmds
}

pub fn shader_filenames_for_preset(preset: &str) -> &'static [&'static str] {
    match preset {
        "mode_a" => &[
            "Anime4K_Clamp_Highlights.glsl",
            "Anime4K_Restore_CNN_M.glsl",
            "Anime4K_Upscale_CNN_x2_M.glsl",
            "Anime4K_AutoDownscalePre_x2.glsl",
            "Anime4K_AutoDownscalePre_x4.glsl",
            "Anime4K_Upscale_CNN_x2_S.glsl",
        ],
        "mode_b" => &[
            "Anime4K_Clamp_Highlights.glsl",
            "Anime4K_Restore_CNN_Soft_M.glsl",
            "Anime4K_Upscale_CNN_x2_M.glsl",
            "Anime4K_AutoDownscalePre_x2.glsl",
            "Anime4K_AutoDownscalePre_x4.glsl",
            "Anime4K_Upscale_CNN_x2_S.glsl",
        ],
        "mode_c" => &[
            "Anime4K_Clamp_Highlights.glsl",
            "Anime4K_Upscale_Denoise_CNN_x2_M.glsl",
            "Anime4K_AutoDownscalePre_x2.glsl",
            "Anime4K_AutoDownscalePre_x4.glsl",
            "Anime4K_Upscale_CNN_x2_S.glsl",
        ],
        "mode_aa" => &[
            "Anime4K_Clamp_Highlights.glsl",
            "Anime4K_Restore_CNN_M.glsl",
            "Anime4K_Upscale_CNN_x2_M.glsl",
            "Anime4K_AutoDownscalePre_x2.glsl",
            "Anime4K_AutoDownscalePre_x4.glsl",
            "Anime4K_Restore_CNN_M.glsl",
            "Anime4K_Upscale_CNN_x2_S.glsl",
        ],
        "mode_bb" => &[
            "Anime4K_Clamp_Highlights.glsl",
            "Anime4K_Restore_CNN_Soft_M.glsl",
            "Anime4K_Upscale_CNN_x2_M.glsl",
            "Anime4K_AutoDownscalePre_x2.glsl",
            "Anime4K_AutoDownscalePre_x4.glsl",
            "Anime4K_Restore_CNN_Soft_M.glsl",
            "Anime4K_Upscale_CNN_x2_S.glsl",
        ],
        "mode_ca" => &[
            "Anime4K_Clamp_Highlights.glsl",
            "Anime4K_Upscale_Denoise_CNN_x2_M.glsl",
            "Anime4K_AutoDownscalePre_x2.glsl",
            "Anime4K_AutoDownscalePre_x4.glsl",
            "Anime4K_Restore_CNN_M.glsl",
            "Anime4K_Upscale_CNN_x2_S.glsl",
        ],
        "mode_a_hq" => &[
            "Anime4K_Clamp_Highlights.glsl",
            "Anime4K_Restore_CNN_VL.glsl",
            "Anime4K_Upscale_CNN_x2_VL.glsl",
            "Anime4K_AutoDownscalePre_x2.glsl",
            "Anime4K_AutoDownscalePre_x4.glsl",
            "Anime4K_Upscale_CNN_x2_M.glsl",
        ],
        "mode_b_hq" => &[
            "Anime4K_Clamp_Highlights.glsl",
            "Anime4K_Restore_CNN_Soft_VL.glsl",
            "Anime4K_Upscale_CNN_x2_VL.glsl",
            "Anime4K_AutoDownscalePre_x2.glsl",
            "Anime4K_AutoDownscalePre_x4.glsl",
            "Anime4K_Upscale_CNN_x2_M.glsl",
        ],
        "mode_c_hq" => &[
            "Anime4K_Clamp_Highlights.glsl",
            "Anime4K_Upscale_Denoise_CNN_x2_VL.glsl",
            "Anime4K_AutoDownscalePre_x2.glsl",
            "Anime4K_AutoDownscalePre_x4.glsl",
            "Anime4K_Upscale_CNN_x2_M.glsl",
        ],
        _ => &[],
    }
}

pub fn shader_paths_for_preset(shaders_dir: &Path, preset: &str) -> Result<Vec<String>, String> {
    let names = shader_filenames_for_preset(preset);
    if names.is_empty() {
        return Ok(vec![]);
    }
    let mut paths = Vec::with_capacity(names.len());
    for name in names {
        let p = shaders_dir.join(name);
        if !p.is_file() {
            return Err(format!("缺少 Anime4K 着色器文件: {name}"));
        }
        paths.push(normalize_shader_path(&p));
    }
    Ok(paths)
}

impl MpvEngine {
    pub fn find_mpv_binary() -> Result<PathBuf, String> {
        let mut candidates = Vec::new();
        if let Ok(exe_dir) = std::env::current_exe() {
            if let Some(parent) = exe_dir.parent() {
                candidates.push(parent.join("resources").join("mpv").join("mpv.exe"));
                candidates.push(parent.join("mpv.exe"));
                if let Some(p2) = parent.parent().and_then(|p| p.parent()) {
                    candidates.push(p2.join("resources").join("mpv").join("mpv.exe"));
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("resources").join("mpv").join("mpv.exe"));
            candidates.push(cwd.join("src-tauri").join("resources").join("mpv").join("mpv.exe"));
        }
        if let Some(manifest) = option_env!("CARGO_MANIFEST_DIR") {
            candidates.push(
                PathBuf::from(manifest)
                    .join("resources")
                    .join("mpv")
                    .join("mpv.exe"),
            );
        }
        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                candidates.push(dir.join("mpv.exe"));
            }
        }

        for p in &candidates {
            if p.is_file() {
                return Ok(p.clone());
            }
        }
        Err(format!(
            "未找到内置 mpv.exe（已检查 {} 个路径）",
            candidates.len()
        ))
    }

    pub fn find_shaders_dir() -> Option<PathBuf> {
        let mut candidates = Vec::new();
        if let Ok(exe_dir) = std::env::current_exe() {
            if let Some(parent) = exe_dir.parent() {
                candidates.push(parent.join("resources").join("mpv").join("shaders"));
                candidates.push(parent.join("shaders"));
                if let Some(p2) = parent.parent().and_then(|p| p.parent()) {
                    candidates.push(p2.join("resources").join("mpv").join("shaders"));
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("resources").join("mpv").join("shaders"));
            candidates.push(
                cwd.join("src-tauri")
                    .join("resources")
                    .join("mpv")
                    .join("shaders"),
            );
        }
        if let Some(manifest) = option_env!("CARGO_MANIFEST_DIR") {
            candidates.push(
                PathBuf::from(manifest)
                    .join("resources")
                    .join("mpv")
                    .join("shaders"),
            );
        }
        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                if dir.join("mpv.exe").is_file() {
                    candidates.push(dir.join("shaders"));
                }
            }
        }
        candidates.into_iter().find(|p| p.is_dir())
    }

    pub fn set_egui_ctx(&self, ctx: egui::Context) {
        self.render_bridge.set_egui_ctx(ctx);
    }

    pub fn render_bridge(&self) -> Arc<MpvRenderBridge> {
        Arc::clone(&self.render_bridge)
    }

    pub fn has_pending_render_work(&self) -> bool {
        self.render_bridge.has_pending_render_work()
    }

    pub fn is_inprocess_libmpv_active(&self) -> bool {
        self.render_bridge.is_inprocess_libmpv_active()
    }

    pub fn can_use_inprocess_libmpv(&self) -> bool {
        self.render_bridge.can_use_inprocess_libmpv()
    }

    pub fn backend_kind(&self) -> MpvBackendKind {
        self.render_bridge.backend_kind()
    }

    pub fn backend_label(&self) -> &'static str {
        self.render_bridge.backend_label()
    }

    pub fn process_gl_render_work(&self, gl: &glow::Context, egui_ctx: &egui::Context) {
        self.render_bridge.process_gl_render_work(gl, egui_ctx);
    }

    pub fn render_gl_frame(
        &self,
        gl: &glow::Context,
        rect_phys: [i32; 4],
        target_fbo: Option<glow::NativeFramebuffer>,
    ) {
        self.render_bridge
            .render_gl_frame(gl, rect_phys, target_fbo);
    }

    pub fn destroy_gl_resources(&self, gl: &glow::Context) {
        self.active_session_id.store(0, Ordering::SeqCst);
        let mut active_guard = self.active.lock().unwrap();
        if let Some(backend) = active_guard.take() {
            match backend {
                ActiveBackend::InProcess(inst) => {
                    send_mpv_quit_async(&inst.api, inst.mpv.0);
                    drop(inst);
                }
                ActiveBackend::External(mut inst) => {
                    let _ = inst.ipc_tx.send(r#"{"command":["quit"]}"#.to_string());
                    let _ = inst.child.kill();
                    let _ = inst.child.wait();
                    #[cfg(windows)]
                    close_job_handle(inst._job_handle);
                    drop(inst.video_host);
                }
            }
        }
        // Keep `self.active` locked across bridge teardown so a concurrent `stop_with_bus`
        // cannot observe `self.active == None` and race with `destroy_gl_resources`.
        self.render_bridge.destroy_gl_resources(gl);
        if let Ok(mut st) = self.state.lock() {
            *st = MpvStateSnapshot::default();
        }
    }

    pub fn active_video_hwnd(&self) -> Option<isize> {
        let guard = self.active.lock().ok()?;
        match guard.as_ref()? {
            ActiveBackend::External(inst) => inst
                .video_host
                .as_ref()
                .map(VideoHost::hwnd)
                .or(inst.explicit_video_hwnd),
            ActiveBackend::InProcess(_) => None,
        }
    }

    pub fn sync_video_host(&self) {
        if let Ok(guard) = self.active.lock() {
            if let Some(ActiveBackend::External(ref inst)) = *guard {
                if let Some(ref vh) = inst.video_host {
                    video_host::resize_to_parent(vh.main_hwnd(), vh.hwnd());
                }
            }
        }
    }

    pub fn stop(&self, event_bus: Option<&CoreEventBus>) {
        self.stop_with_bus(event_bus, None);
    }

    pub fn stop_with_bus(
        &self,
        event_bus: Option<&CoreEventBus>,
        event_sink: Option<&MpvEventCallback>,
    ) {
        self.active_session_id.store(0, Ordering::SeqCst);
        let mut active_guard = self.active.lock().unwrap();
        if let Some(backend) = active_guard.take() {
            match backend {
                ActiveBackend::External(mut inst) => {
                    drop(active_guard);
                    let _ = inst.ipc_tx.send(r#"{"command":["quit"]}"#.to_string());
                    let _ = inst.child.kill();
                    let _ = inst.child.wait();
                    #[cfg(windows)]
                    close_job_handle(inst._job_handle);
                    // Drop VideoHost AFTER mpv.exe exits so D3D11 swapchain releases cleanly
                    // before DestroyWindow(video_hwnd) and WS_CLIPCHILDREN restoration.
                    drop(inst.video_host);
                }
                ActiveBackend::InProcess(inst) => {
                    // Send `quit` directly via `mpv_command_async` BEFORE setting `stop_flag = true`
                    // so `cmd_thread` exiting early can never strand `mpv` playing.
                    send_mpv_quit_async(&inst.api, inst.mpv.0);
                    drop(inst.cmd_tx);
                    // Keep `self.active` locked across `enqueue_teardown_by_session` to serialize
                    // cleanly against `MpvEngine::destroy_gl_resources` (no lock-order inversion).
                    self.render_bridge
                        .enqueue_teardown_by_session(inst.session_id);
                    drop(active_guard);
                }
            }
        } else {
            drop(active_guard);
        }
        if let Ok(mut st) = self.state.lock() {
            *st = MpvStateSnapshot::default();
        }
        if let Some(bus) = event_bus {
            bus.emit(CoreEvent::MpvStopped);
        }
        if let Some(sink) = event_sink {
            sink("mpv://stopped", json!({ "ok": true }));
        }
    }

    fn dispatch_json_command(backend: &ActiveBackend, cmd_json: &Value) -> Result<(), String> {
        match backend {
            ActiveBackend::External(inst) => {
                let line = serde_json::to_string(cmd_json)
                    .map_err(|e| redact_sensitive(&format!("序列化指令失败: {e}")))?;
                inst.ipc_tx
                    .send(line)
                    .map_err(|_| "MPV IPC 通道已断开".to_string())
            }
            ActiveBackend::InProcess(inst) => inst
                .cmd_tx
                .send(cmd_json.clone())
                .map_err(|_| "libmpv 指令通道已断开".to_string()),
        }
    }

    pub fn send_raw_command(&self, cmd_json: Value) -> Result<(), String> {
        let guard = self
            .active
            .lock()
            .map_err(|_| "播放器状态锁异常".to_string())?;
        let Some(ref backend) = *guard else {
            return Err("播放器当前未在运行".to_string());
        };
        Self::dispatch_json_command(backend, &cmd_json)
    }

    pub fn get_state(&self) -> MpvStateSnapshot {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_anime4k(&self, preset: &str) -> Result<(), String> {
        let normalized = preset.trim();
        if normalized.is_empty() || normalized == "off" {
            return self.send_raw_command(json!({
                "command": ["change-list", "glsl-shaders", "clr", ""]
            }));
        }
        let dir = Self::find_shaders_dir()
            .ok_or_else(|| "未找到 Anime4K 着色器目录 resources/mpv/shaders".to_string())?;
        let paths = shader_paths_for_preset(&dir, normalized)?;
        if paths.is_empty() {
            return self.send_raw_command(json!({
                "command": ["change-list", "glsl-shaders", "clr", ""]
            }));
        }
        let sep = if cfg!(windows) { ";" } else { ":" };
        let joined = paths.join(sep);
        self.send_raw_command(json!({
            "command": ["change-list", "glsl-shaders", "set", joined]
        }))
    }

    pub fn screenshot(&self) -> Result<String, String> {
        let base_pics = dirs::picture_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join("Pictures")))
            .unwrap_or_else(|| PathBuf::from("."));
        let out_dir = base_pics.join("Kino");
        let filename = format!("kino-{}.png", chrono::Local::now().format("%Y%m%d-%H%M%S"));
        let full_path = out_dir.join(filename);
        self.screenshot_to_path(&full_path)
    }

    pub fn screenshot_to_path(&self, full_path: &Path) -> Result<String, String> {
        if let Some(parent) = full_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| format!("创建截图目录失败: {e}"))?;
            }
        }
        let path_str = normalize_shader_path(full_path);
        self.send_raw_command(json!({
            "command": ["screenshot-to-file", path_str, "subtitles"]
        }))?;
        Ok(full_path.to_string_lossy().to_string())
    }

    pub fn add_subtitle(&self, path: &str) -> Result<(), String> {
        let clean = path.trim();
        if clean.is_empty() {
            return Err("字幕路径不能为空".to_string());
        }
        self.send_raw_command(json!({
            "command": ["sub-add", clean, "select"]
        }))
    }

    pub async fn set_secondary_sub(&self, req: SecondarySubRequest) -> Result<(), String> {
        if let Some(ref raw_path) = req.path {
            let clean = raw_path.trim();
            if !clean.is_empty() {
                let norm_target = normalize_track_path(clean);
                let existing_ext_ids: HashSet<i64> = {
                    let st = self
                        .state
                        .lock()
                        .map_err(|_| "播放器状态锁异常".to_string())?;
                    if let Some(existing) = st.track_list.iter().find(|t| {
                        t.get("type").and_then(|v| v.as_str()) == Some("sub")
                            && t.get("external-filename")
                                .and_then(|v| v.as_str())
                                .map(|f| normalize_track_path(f) == norm_target)
                                .unwrap_or(false)
                    }) {
                        if let Some(id) = existing.get("id").and_then(|v| v.as_i64()) {
                            let primary_sid = active_primary_sub_id(&st.track_list).or(st.primary_sid);
                            if Some(id) == primary_sid {
                                return Err("次字幕不能与主字幕使用同一轨道".to_string());
                            }
                            drop(st);
                            self.send_raw_command(json!({
                                "command": ["set_property", "secondary-sid", id]
                            }))?;
                            let _ = self.send_raw_command(json!({
                                "command": ["set_property", "secondary-sub-visibility", true]
                            }));
                            if let Ok(mut st) = self.state.lock() {
                                st.secondary_sid = Some(id);
                                st.secondary_sub_visibility = true;
                            }
                            return Ok(());
                        }
                    }
                    st.track_list
                        .iter()
                        .filter(|t| {
                            t.get("type").and_then(|v| v.as_str()) == Some("sub")
                                && t.get("external").and_then(|v| v.as_bool()).unwrap_or(false)
                        })
                        .filter_map(|t| t.get("id").and_then(|v| v.as_i64()))
                        .collect()
                };

                self.send_raw_command(json!({
                    "command": ["sub-add", clean, "auto"]
                }))?;

                for _ in 0..60 {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    let matched = {
                        let st = self
                            .state
                            .lock()
                            .map_err(|_| "播放器状态锁异常".to_string())?;
                        let primary_sid = active_primary_sub_id(&st.track_list).or(st.primary_sid);
                        let by_filename = st.track_list.iter().find(|t| {
                            t.get("type").and_then(|v| v.as_str()) == Some("sub")
                                && t.get("external-filename")
                                    .and_then(|v| v.as_str())
                                    .map(|f| normalize_track_path(f) == norm_target)
                                    .unwrap_or(false)
                        });
                        let candidate = by_filename.or_else(|| {
                            st.track_list.iter().rev().find(|t| {
                                t.get("type").and_then(|v| v.as_str()) == Some("sub")
                                    && t.get("external").and_then(|v| v.as_bool()).unwrap_or(false)
                                    && t.get("id")
                                        .and_then(|v| v.as_i64())
                                        .map(|id| !existing_ext_ids.contains(&id))
                                        .unwrap_or(false)
                            })
                        });
                        candidate
                            .and_then(|t| t.get("id").and_then(|v| v.as_i64()))
                            .map(|id| (id, primary_sid))
                    };
                    if let Some((id, primary_sid)) = matched {
                        if Some(id) == primary_sid {
                            return Err("次字幕不能与主字幕使用同一轨道".to_string());
                        }
                        self.send_raw_command(json!({
                            "command": ["set_property", "secondary-sid", id]
                        }))?;
                        let _ = self.send_raw_command(json!({
                            "command": ["set_property", "secondary-sub-visibility", true]
                        }));
                        if let Ok(mut st) = self.state.lock() {
                            st.secondary_sid = Some(id);
                            st.secondary_sub_visibility = true;
                        }
                        return Ok(());
                    }
                }
                return Err("等待 MPV 加载次字幕轨道超时".to_string());
            }
        }

        if let Some(sid_val) = req.sid {
            if sid_val.as_str() == Some("no") || sid_val.is_null() || sid_val.as_bool() == Some(false) {
                self.send_raw_command(json!({
                    "command": ["set_property", "secondary-sid", "no"]
                }))?;
                if let Ok(mut st) = self.state.lock() {
                    st.secondary_sid = None;
                }
                return Ok(());
            }
            if let Some(id) = sid_val.as_i64() {
                let primary_sid = self
                    .state
                    .lock()
                    .ok()
                    .and_then(|st| active_primary_sub_id(&st.track_list).or(st.primary_sid));
                if Some(id) == primary_sid {
                    let _ = self.send_raw_command(json!({
                        "command": ["set_property", "secondary-sid", "no"]
                    }));
                    if let Ok(mut st) = self.state.lock() {
                        st.secondary_sid = None;
                    }
                    return Err("次字幕不能与主字幕使用同一轨道".to_string());
                }
                self.send_raw_command(json!({
                    "command": ["set_property", "secondary-sid", id]
                }))?;
                let _ = self.send_raw_command(json!({
                    "command": ["set_property", "secondary-sub-visibility", true]
                }));
                if let Ok(mut st) = self.state.lock() {
                    st.secondary_sid = Some(id);
                    st.secondary_sub_visibility = true;
                }
                return Ok(());
            }
        }

        Err("请提供有效的次字幕轨道 ID 或路径".to_string())
    }

    pub fn swap_subtitles(&self) -> Result<(), String> {
        let active_guard = self
            .active
            .lock()
            .map_err(|_| "播放器状态锁异常".to_string())?;
        let Some(ref backend) = *active_guard else {
            return Err("播放器当前未在运行".to_string());
        };
        let mut st = self
            .state
            .lock()
            .map_err(|_| "播放器状态锁异常".to_string())?;
        let old_pri = active_primary_sub_id(&st.track_list).or(st.primary_sid);
        let old_sec = st.secondary_sid;
        let (Some(pri_id), Some(sec_id)) = (old_pri, old_sec) else {
            return Err("请先同时启用主字幕与次字幕后再互换".to_string());
        };
        if pri_id == sec_id {
            return Err("主字幕与次字幕轨道相同，无法互换".to_string());
        }

        let cmds = [
            json!({ "command": ["set_property", "secondary-sid", "no"] }),
            json!({ "command": ["set_property", "sid", sec_id] }),
            json!({ "command": ["set_property", "secondary-sid", pri_id] }),
            json!({ "command": ["set_property", "secondary-sub-visibility", true] }),
        ];
        for cmd in &cmds {
            Self::dispatch_json_command(backend, cmd)?;
        }

        st.primary_sid = Some(sec_id);
        st.secondary_sid = Some(pri_id);
        st.secondary_sub_visibility = true;
        for track in &mut st.track_list {
            if track.get("type").and_then(|v| v.as_str()) == Some("sub") {
                if let Some(tid) = track.get("id").and_then(|v| v.as_i64()) {
                    if let Some(obj) = track.as_object_mut() {
                        if tid == sec_id {
                            obj.insert("selected".to_string(), json!(true));
                            obj.insert("main-selection".to_string(), json!(0));
                        } else if tid == pri_id {
                            obj.insert("selected".to_string(), json!(true));
                            obj.insert("main-selection".to_string(), json!(1));
                        } else {
                            obj.insert("selected".to_string(), json!(false));
                            obj.remove("main-selection");
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn set_secondary_sub_pos(&self, pos: u32) -> Result<(), String> {
        let clamped = pos.clamp(0, 100);
        self.send_raw_command(json!({
            "command": ["set_property", "secondary-sub-pos", clamped]
        }))?;
        if let Ok(mut st) = self.state.lock() {
            st.secondary_sub_pos = clamped;
        }
        Ok(())
    }

    pub fn set_secondary_sub_delay(&self, delay: f64) -> Result<(), String> {
        self.send_raw_command(json!({
            "command": ["set_property", "secondary-sub-delay", delay]
        }))?;
        if let Ok(mut st) = self.state.lock() {
            st.secondary_sub_delay = delay;
        }
        Ok(())
    }

    pub fn set_secondary_sub_visibility(&self, visible: bool) -> Result<(), String> {
        self.send_raw_command(json!({
            "command": ["set_property", "secondary-sub-visibility", visible]
        }))?;
        if let Ok(mut st) = self.state.lock() {
            st.secondary_sub_visibility = visible;
        }
        Ok(())
    }

    pub fn set_secondary_sub_scale(&self, scale: f64) -> Result<(), String> {
        let clamped = scale.clamp(0.3, 3.0);
        self.send_raw_command(json!({
            "command": ["set_property", "secondary-sub-scale", clamped]
        }))?;
        if let Ok(mut st) = self.state.lock() {
            st.secondary_sub_scale = clamped;
        }
        Ok(())
    }

    pub fn set_secondary_sub_ass_override(&self, mode: &str) -> Result<(), String> {
        let normalized = normalize_secondary_sub_ass_override(Some(mode), "strip");
        self.send_raw_command(json!({
            "command": ["set_property", "secondary-sub-ass-override", normalized]
        }))?;
        if let Ok(mut st) = self.state.lock() {
            st.secondary_sub_ass_override = normalized;
        }
        Ok(())
    }

    pub fn apply_subtitle_style(
        &self,
        req: &SubtitleStyleRequest,
    ) -> Result<ResolvedSubtitleStyle, String> {
        let (resolved_font, force_bold) = resolve_clean_sub_font(&req.sub_font);
        let effective_bold = force_bold.unwrap_or(req.sub_bold);
        let border_size = (req.sub_border_size.clamp(0.0, 6.0) * 100.0).round() / 100.0;
        let shadow_offset = (req.sub_shadow_offset.clamp(0.0, 4.0) * 100.0).round() / 100.0;
        let norm_mode =
            normalize_primary_sub_ass_override(Some(&req.sub_ass_override), "no");
        let (mpv_ass_override, style_overrides) =
            build_primary_sub_ass_override_spec(&norm_mode, &resolved_font, force_bold);

        let cmds = build_subtitle_style_ipc_commands(
            &resolved_font,
            effective_bold,
            border_size,
            shadow_offset,
            &mpv_ass_override,
            &style_overrides,
        );

        let applied = {
            let guard = self
                .active
                .lock()
                .map_err(|_| "播放器状态锁异常".to_string())?;
            if let Some(ref backend) = *guard {
                for cmd in &cmds {
                    Self::dispatch_json_command(backend, cmd)?;
                }
                true
            } else {
                false
            }
        };

        if applied {
            if let Ok(mut st) = self.state.lock() {
                st.resolved_sub_font = resolved_font.clone();
                st.sub_ass_override = norm_mode.clone();
            }
        }

        Ok(ResolvedSubtitleStyle {
            resolved_font,
            effective_bold,
            sub_border_size: border_size,
            sub_shadow_offset: shadow_offset,
            sub_ass_override: norm_mode,
            applied_to_running_mpv: applied,
        })
    }

    pub async fn play(
        &self,
        parent_hwnd: Option<isize>,
        event_bus: Option<CoreEventBus>,
        profile: Option<&ServerProfile>,
        settings: &PlayerSettings,
        req: MpvPlayRequest,
        stream_proxy: Option<&StreamProxyManager>,
    ) -> Result<(), String> {
        self.start_and_play_with_proxy(
            parent_hwnd,
            None,
            event_bus,
            profile,
            settings,
            req,
            stream_proxy,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start_and_play_with_proxy(
        &self,
        parent_hwnd: Option<isize>,
        video_hwnd: Option<isize>,
        event_bus: Option<CoreEventBus>,
        profile: Option<&ServerProfile>,
        settings: &PlayerSettings,
        mut req: MpvPlayRequest,
        stream_proxy: Option<&StreamProxyManager>,
    ) -> Result<(), String> {
        if let Some(sp) = stream_proxy {
            sp.stop_session().await;
        }

        let has_bluray_device = req
            .bluray_device
            .as_deref()
            .map(|d| !d.trim().is_empty())
            .unwrap_or(false);
        let lower_url = req.url.trim().to_ascii_lowercase();
        let is_http_stream =
            lower_url.starts_with("http://") || lower_url.starts_with("https://");

        if !has_bluray_device
            && !lower_url.starts_with("bd://")
            && is_http_stream
            && settings.multi_range_proxy_enabled
        {
            if let Some(sp) = stream_proxy {
                let mut all_subs = req.external_subtitles.clone();
                for maybe_spec in [&req.primary_sub_selection, &req.secondary_sub_selection] {
                    if let Some(spec) = maybe_spec {
                        if spec.mode == "external" {
                            if let Some(ref u) = spec.url {
                                let clean_u = u.trim();
                                if !clean_u.is_empty()
                                    && !all_subs.iter().any(|s| {
                                        normalize_track_path(&s.url) == normalize_track_path(clean_u)
                                    })
                                {
                                    all_subs.push(ExternalSubtitleSpec {
                                        index: spec
                                            .emby_stream_index
                                            .unwrap_or(9000 + all_subs.len() as i64),
                                        language: spec.language.clone().unwrap_or_default(),
                                        display_title: spec
                                            .title
                                            .clone()
                                            .unwrap_or_else(|| "外挂字幕".to_string()),
                                        codec: "srt".to_string(),
                                        url: clean_u.to_string(),
                                        is_default: false,
                                        is_forced: false,
                                    });
                                }
                            }
                        }
                    }
                }

                let emby_headers = if let Some(p) = profile {
                    let mut hdrs = vec![(
                        "X-Emby-Authorization".to_string(),
                        build_emby_auth_value(p),
                    )];
                    if !p.access_token.is_empty() {
                        hdrs.push(("X-Emby-Token".to_string(), p.access_token.clone()));
                    }
                    hdrs
                } else {
                    Vec::new()
                };

                let ua = profile
                    .map(|p| {
                        if p.user_agent.trim().is_empty() {
                            format!("{}/{}", p.client_name, p.client_version)
                        } else {
                            p.user_agent.trim().to_string()
                        }
                    })
                    .unwrap_or_else(|| "SenPlayer/5.5.0".to_string());

                let reg = sp
                    .register_session(ProxyRegisterRequest {
                        target_url: req.url.clone(),
                        origin_server_url: profile.map(|p| p.url.clone()),
                        resolved_headers_stripped: req.resolved_headers_stripped,
                        emby_headers,
                        user_agent: ua,
                        proxy_url: profile.map(|p| p.proxy_url.clone()).unwrap_or_default(),
                        allow_invalid_certs: profile.map(|p| p.allow_invalid_certs).unwrap_or(false),
                        requested_concurrency: settings.multi_range_concurrency.clamp(2, 4),
                        external_subtitles: all_subs.clone(),
                    })
                    .await?;

                let mut url_map: std::collections::HashMap<String, String> =
                    std::collections::HashMap::new();
                for (orig, proxied) in all_subs.iter().zip(reg.subtitle_urls.iter()) {
                    url_map.insert(normalize_track_path(&orig.url), proxied.clone());
                }
                for sub in &mut req.external_subtitles {
                    if let Some(proxied) = url_map.get(&normalize_track_path(&sub.url)) {
                        sub.url = proxied.clone();
                    }
                }
                for maybe_spec in [&mut req.primary_sub_selection, &mut req.secondary_sub_selection] {
                    if let Some(spec) = maybe_spec.as_mut() {
                        if spec.mode == "external" {
                            if let Some(ref mut u) = spec.url {
                                if let Some(proxied) = url_map.get(&normalize_track_path(u)) {
                                    *u = proxied.clone();
                                }
                            }
                        }
                    }
                }
                req.url = reg.stream_url;
            }
        }

        let mpv_bin = match Self::find_mpv_binary() {
            Ok(p) => p,
            Err(e) => {
                if req.embedded && self.can_use_inprocess_libmpv() {
                    PathBuf::new()
                } else {
                    return Err(e);
                }
            }
        };
        let shaders_dir = Self::find_shaders_dir();

        if req.embedded && parent_hwnd.is_none() && video_hwnd.is_none() {
            return Err("嵌入式播放缺少 Win32 主窗口或视频宿主句柄".to_string());
        }

        self.start_and_play_with_context(
            MpvLaunchContext {
                mpv_bin,
                shaders_dir,
                parent_hwnd,
                video_hwnd,
                headless: false,
                event_bus,
                event_sink: None,
            },
            profile,
            settings,
            req,
        )
        .await
    }

    fn build_prepared_options(
        shaders_dir: Option<&Path>,
        profile: Option<&ServerProfile>,
        settings: &PlayerSettings,
        req: &MpvPlayRequest,
    ) -> PreparedPlayOptions {
        let tone_mapping = req
            .tone_mapping
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if settings.tone_mapping.trim().is_empty() {
                    "bt.2446a"
                } else {
                    settings.tone_mapping.as_str()
                }
            });

        let brightness = req.brightness.unwrap_or(settings.brightness).clamp(-50, 50);
        let contrast = req.contrast.unwrap_or(settings.contrast).clamp(-50, 50);
        let saturation = req.saturation.unwrap_or(settings.saturation).clamp(-50, 50);
        let gamma = req.gamma.unwrap_or(settings.gamma).clamp(-50, 50);

        let aspect_mode = req
            .aspect_mode
            .as_deref()
            .unwrap_or(settings.aspect_mode.as_str());
        let (aspect_override, panscan) = match aspect_mode {
            "fill" => ("-1", "1.0"),
            "auto" | "" => ("-1", "0.0"),
            other => (other, "0.0"),
        };

        let video_zoom = req.video_zoom.unwrap_or(settings.video_zoom).clamp(-0.5, 1.5);
        let video_rotate = match req.video_rotate.unwrap_or(settings.video_rotate) {
            90 => 90,
            180 => 180,
            270 => 270,
            _ => 0,
        };
        let sub_font_size = req.sub_font_size.unwrap_or(settings.sub_font_size).clamp(24, 96);
        let sub_pos = req.sub_pos.unwrap_or(settings.sub_pos).clamp(50, 100);
        let requested_sub_font = req
            .sub_font
            .as_deref()
            .unwrap_or(settings.sub_font.as_str());
        let (resolved_sub_font, force_sub_bold) = resolve_clean_sub_font(requested_sub_font);
        let effective_sub_bold =
            force_sub_bold.unwrap_or_else(|| req.sub_bold.unwrap_or(settings.sub_bold));
        let sub_border_size = req
            .sub_border_size
            .unwrap_or(settings.sub_border_size)
            .clamp(0.0, 6.0);
        let sub_shadow_offset = req
            .sub_shadow_offset
            .unwrap_or(settings.sub_shadow_offset)
            .clamp(0.0, 4.0);
        let norm_sub_ass_override = normalize_primary_sub_ass_override(
            req.sub_ass_override.as_deref(),
            &settings.sub_ass_override,
        );
        let (mpv_sub_ass_override, sub_ass_style_overrides) = build_primary_sub_ass_override_spec(
            &norm_sub_ass_override,
            &resolved_sub_font,
            force_sub_bold,
        );
        let sec_sub_pos = req
            .secondary_sub_pos
            .unwrap_or(settings.secondary_sub_pos)
            .clamp(0, 100);
        let sec_sub_vis = req
            .secondary_sub_visibility
            .unwrap_or(settings.secondary_sub_enabled);
        let sec_sub_delay = req.secondary_sub_delay.unwrap_or(0.0);
        let sec_sub_font_size = req
            .secondary_sub_font_size
            .unwrap_or(settings.secondary_sub_font_size)
            .clamp(16, 120);
        let sec_sub_scale = compute_secondary_sub_scale(sec_sub_font_size, sub_font_size);
        let sec_sub_ass_override = normalize_secondary_sub_ass_override(
            req.secondary_sub_ass_override.as_deref(),
            &settings.secondary_sub_ass_override,
        );

        let disk_cache_enabled = req
            .disk_cache_enabled
            .unwrap_or(settings.disk_cache_enabled);
        let disk_cache_dir_raw = req
            .disk_cache_dir
            .as_deref()
            .unwrap_or(settings.disk_cache_dir.as_str());
        let disk_cache_max_mb = req
            .disk_cache_max_mb
            .unwrap_or(settings.disk_cache_max_mb)
            .clamp(256, 32768);

        let hwdec_val = if settings.hwdec.trim().is_empty() {
            "auto-safe"
        } else {
            settings.hwdec.trim()
        };

        let mut options: Vec<(String, String)> = Vec::new();
        if req.loop_file {
            options.push(("loop-file".into(), "inf".into()));
        }
        options.push(("hwdec".into(), hwdec_val.into()));
        options.push(("cache".into(), "yes".into()));

        if disk_cache_enabled {
            let config_dir = ConfigStore::resolve_config_dir();
            let managed_cache = resolve_managed_cache_dir(&config_dir, disk_cache_dir_raw);
            if ensure_managed_cache_dir(&managed_cache).is_ok() {
                prune_disk_cache_to_quota(&managed_cache, disk_cache_max_mb);
                options.push(("cache-on-disk".into(), "yes".into()));
                options.push((
                    "demuxer-cache-dir".into(),
                    normalize_shader_path(&managed_cache),
                ));
                options.push((
                    "demuxer-max-bytes".into(),
                    format!("{disk_cache_max_mb}MiB"),
                ));
            } else {
                options.push((
                    "demuxer-max-bytes".into(),
                    format!("{}MiB", settings.cache_mb.clamp(64, 1024)),
                ));
            }
        } else {
            options.push((
                "demuxer-max-bytes".into(),
                format!("{}MiB", settings.cache_mb.clamp(64, 1024)),
            ));
        }

        options.extend([
            ("demuxer-max-back-bytes".into(), "100MiB".into()),
            ("cache-secs".into(), "60".into()),
            ("sub-auto".into(), "fuzzy".into()),
            ("sub-ass".into(), "yes".into()),
            ("sub-ass-override".into(), mpv_sub_ass_override),
            ("blend-subtitles".into(), "no".into()),
            (
                "slang".into(),
                "chs,chi,zho,zh,zh-CN,zh-Hans,sc,cht,zh-TW,zh-Hant,tc,en,eng".into(),
            ),
            ("alang".into(), "jpn,ja,chi,zho,zh,eng,en".into()),
            ("screenshot-format".into(), "png".into()),
            ("tone-mapping".into(), tone_mapping.into()),
            ("hdr-compute-peak".into(), "yes".into()),
            ("brightness".into(), brightness.to_string()),
            ("contrast".into(), contrast.to_string()),
            ("saturation".into(), saturation.to_string()),
            ("gamma".into(), gamma.to_string()),
            ("video-aspect-override".into(), aspect_override.into()),
            ("panscan".into(), panscan.into()),
            ("video-zoom".into(), format!("{video_zoom:.3}")),
            ("video-rotate".into(), video_rotate.to_string()),
            ("sub-font".into(), resolved_sub_font.clone()),
            (
                "sub-bold".into(),
                if effective_sub_bold { "yes" } else { "no" }.into(),
            ),
            ("sub-border-size".into(), format!("{sub_border_size:.2}")),
            (
                "sub-shadow-offset".into(),
                format!("{sub_shadow_offset:.2}"),
            ),
            ("sub-font-size".into(), sub_font_size.to_string()),
            ("sub-pos".into(), sub_pos.to_string()),
            (
                "secondary-sub-ass-override".into(),
                sec_sub_ass_override.clone(),
            ),
            (
                "secondary-sub-scale".into(),
                format!("{sec_sub_scale:.3}"),
            ),
            ("secondary-sub-pos".into(), sec_sub_pos.to_string()),
            (
                "secondary-sub-visibility".into(),
                if sec_sub_vis { "yes" } else { "no" }.into(),
            ),
            (
                "secondary-sub-delay".into(),
                format!("{sec_sub_delay:.3}"),
            ),
            (
                "volume".into(),
                format!("{}", settings.default_volume.clamp(0.0, 150.0)),
            ),
            (
                "speed".into(),
                format!("{}", settings.default_speed.clamp(0.25, 4.0)),
            ),
            ("force-media-title".into(), req.title.clone()),
        ]);

        if let Some(ref audio_spec) = req.audio_selection {
            if audio_spec.mode == "embedded" {
                if let Some(ord) = audio_spec.ordinal {
                    if ord >= 1 {
                        options.push(("aid".into(), ord.to_string()));
                    }
                }
            }
        }
        if let Some(ref pri_spec) = req.primary_sub_selection {
            match pri_spec.mode.as_str() {
                "none" => options.push(("sid".into(), "no".into())),
                "embedded" => {
                    if let Some(ord) = pri_spec.ordinal {
                        if ord >= 1 {
                            options.push(("sid".into(), ord.to_string()));
                        }
                    }
                }
                _ => {}
            }
        }
        let sec_is_dup = match (&req.primary_sub_selection, &req.secondary_sub_selection) {
            (Some(p), Some(s)) => selections_match(p, s),
            _ => false,
        };
        if sec_is_dup {
            options.push(("secondary-sid".into(), "no".into()));
        } else if let Some(ref sec_spec) = req.secondary_sub_selection {
            if sec_spec.mode == "embedded" {
                if let Some(ord) = sec_spec.ordinal {
                    if ord >= 1 {
                        options.push(("secondary-sid".into(), ord.to_string()));
                    }
                } else {
                    options.push(("secondary-sid".into(), "no".into()));
                }
            } else {
                options.push(("secondary-sid".into(), "no".into()));
            }
        } else {
            options.push(("secondary-sid".into(), "no".into()));
        }

        let anime4k_preset = req
            .anime4k_preset
            .as_deref()
            .unwrap_or(settings.anime4k_preset.as_str());
        if !anime4k_preset.is_empty() && anime4k_preset != "off" {
            if let Some(dir) = shaders_dir {
                if let Ok(paths) = shader_paths_for_preset(dir, anime4k_preset) {
                    if !paths.is_empty() {
                        let sep = if cfg!(windows) { ";" } else { ":" };
                        options.push(("glsl-shaders".into(), paths.join(sep)));
                    }
                }
            }
        }

        if settings.hdr_passthrough {
            options.push(("target-colorspace-hint".into(), "yes".into()));
        }
        if settings.deband {
            options.push(("deband".into(), "yes".into()));
        }

        if let Some(ref bd_dev) = req.bluray_device {
            let trimmed = bd_dev.trim();
            if !trimmed.is_empty() {
                options.push(("bluray-device".into(), trimmed.into()));
            }
        }

        let is_local_stream_proxy =
            req.url.starts_with("http://127.0.0.1:") && req.url.contains("/stream/");
        let is_http_target = req.url.to_ascii_lowercase().starts_with("http://")
            || req.url.to_ascii_lowercase().starts_with("https://");

        if let Some(p) = profile {
            if !is_local_stream_proxy && is_http_target {
                let ua = if p.user_agent.trim().is_empty() {
                    format!("{}/{}", p.client_name, p.client_version)
                } else {
                    p.user_agent.trim().to_string()
                };
                options.push(("user-agent".into(), ua));

                if !req.resolved_headers_stripped {
                    let mut hdr_fields = Vec::new();
                    let auth = build_emby_auth_value(p);
                    hdr_fields.push(format!("X-Emby-Authorization: {auth}"));
                    if !p.access_token.is_empty() {
                        hdr_fields.push(format!("X-Emby-Token: {}", p.access_token));
                    }
                    if !hdr_fields.is_empty() {
                        options.push(("http-header-fields".into(), hdr_fields.join(",")));
                    }
                }
                if !p.proxy_url.trim().is_empty() {
                    options.push(("http-proxy".into(), p.proxy_url.trim().into()));
                }
                if p.allow_invalid_certs {
                    options.push(("tls-verify".into(), "no".into()));
                }
            }
        }

        if req.start_seconds > 1.0 {
            options.push(("start".into(), format!("{:.1}", req.start_seconds)));
        }

        let mut ext_subs = req.external_subtitles.clone();
        for maybe_spec in [&req.primary_sub_selection, &req.secondary_sub_selection] {
            if let Some(spec) = maybe_spec {
                if spec.mode == "external" {
                    if let Some(ref u) = spec.url {
                        let clean_u = u.trim();
                        if !clean_u.is_empty() {
                            let norm_u = normalize_track_path(clean_u);
                            if !ext_subs
                                .iter()
                                .any(|s| normalize_track_path(&s.url) == norm_u)
                            {
                                ext_subs.push(ExternalSubtitleSpec {
                                    index: spec
                                        .emby_stream_index
                                        .unwrap_or(9000 + ext_subs.len() as i64),
                                    language: spec.language.clone().unwrap_or_default(),
                                    display_title: spec
                                        .title
                                        .clone()
                                        .unwrap_or_else(|| "外挂字幕".to_string()),
                                    codec: "srt".to_string(),
                                    url: clean_u.to_string(),
                                    is_default: false,
                                    is_forced: false,
                                });
                            }
                        }
                    }
                }
            }
        }
        let pending_primary_sub = req
            .primary_sub_selection
            .clone()
            .filter(|s| s.mode != "auto");
        let pending_secondary_sub = if sec_is_dup {
            Some(TrackSelectionSpec {
                mode: "none".to_string(),
                ..Default::default()
            })
        } else {
            req.secondary_sub_selection
                .clone()
                .filter(|s| s.mode != "auto")
        };

        PreparedPlayOptions {
            options,
            sub_ass_style_overrides,
            resolved_sub_font,
            norm_sub_ass_override,
            sec_sub_pos,
            sec_sub_vis,
            sec_sub_delay,
            sec_sub_scale,
            sec_sub_ass_override,
            ext_subs,
            pending_primary_sub,
            pending_secondary_sub,
        }
    }

    pub async fn start_and_play_with_context(
        &self,
        ctx: MpvLaunchContext,
        profile: Option<&ServerProfile>,
        settings: &PlayerSettings,
        req: MpvPlayRequest,
    ) -> Result<(), String> {
        let _launch_guard = self.launch_lock.lock().await;
        self.stop_with_bus(ctx.event_bus.as_ref(), ctx.event_sink.as_ref());

        let prep = Self::build_prepared_options(
            ctx.shaders_dir.as_deref(),
            profile,
            settings,
            &req,
        );

        if req.embedded && !ctx.headless && self.can_use_inprocess_libmpv() {
            match self
                .start_inprocess_libmpv(&ctx, settings, &req, &prep)
                .await
            {
                Ok(()) => return Ok(()),
                Err(reason) => {
                    eprintln!("[kino][mpv] fallback to external mpv.exe: {reason}");
                }
            }
        }

        self.start_external_mpv(&ctx, settings, &req, prep).await
    }

    async fn start_inprocess_libmpv(
        &self,
        ctx: &MpvLaunchContext,
        settings: &PlayerSettings,
        req: &MpvPlayRequest,
        prep: &PreparedPlayOptions,
    ) -> Result<(), String> {
        let api = LibmpvApi::load()?;
        let mpv_ptr = unsafe { (api.mpv_create)() };
        if mpv_ptr.is_null() {
            return Err("mpv_create 返回空句柄".to_string());
        }
        let mpv = SendMpvHandle(mpv_ptr);

        let set_opt = |name: &str, val: &str| -> Result<(), String> {
            let c_name = CString::new(name).map_err(|e| e.to_string())?;
            let c_val = CString::new(val).map_err(|e| e.to_string())?;
            let rc = unsafe { (api.mpv_set_option_string)(mpv.0, c_name.as_ptr(), c_val.as_ptr()) };
            if rc < 0 {
                return Err(format!(
                    "mpv_set_option_string({name}) 失败: {}",
                    api.error_string(rc)
                ));
            }
            Ok(())
        };

        let pre_init = || -> Result<(), String> {
            set_opt("vo", "libmpv")?;
            set_opt("terminal", "no")?;
            set_opt("config", "no")?;
            set_opt("idle", "yes")?;
            set_opt("keep-open", "yes")?;
            set_opt("osc", "no")?;
            set_opt("osd-level", "0")?;
            set_opt("input-default-bindings", "no")?;
            set_opt("input-vo-keyboard", "no")?;
            set_opt("cursor-autohide", "no")?;
            set_opt("video-timing-offset", "0")?;
            for (k, v) in &prep.options {
                if let Err(e) = set_opt(k, v) {
                    if k == "hwdec" || k == "glsl-shaders" || k == "tone-mapping" {
                        eprintln!("[kino][mpv] non-fatal option warning: {e}");
                    } else {
                        return Err(e);
                    }
                }
            }
            if !prep.sub_ass_style_overrides.is_empty() {
                let c_name = CString::new("sub-ass-style-overrides").map_err(|e| e.to_string())?;
                let mut owned = OwnedMpvNode::from_string_array(&prep.sub_ass_style_overrides);
                let rc = unsafe {
                    (api.mpv_set_property)(
                        mpv.0,
                        c_name.as_ptr(),
                        MPV_FORMAT_NODE,
                        owned.as_node_mut_ptr() as *mut c_void,
                    )
                };
                if rc < 0 {
                    eprintln!(
                        "[kino][mpv] sub-ass-style-overrides pre-init warning: {}",
                        api.error_string(rc)
                    );
                }
            }
            let rc = unsafe { (api.mpv_initialize)(mpv.0) };
            if rc < 0 {
                return Err(format!("mpv_initialize 失败: {}", api.error_string(rc)));
            }
            Ok(())
        };

        if let Err(e) = pre_init() {
            unsafe {
                (api.mpv_terminate_destroy)(mpv.0);
            }
            return Err(e);
        }

        for (i, prop) in OBSERVED_PROPERTIES.iter().enumerate() {
            if let Ok(c_prop) = CString::new(*prop) {
                unsafe {
                    (api.mpv_observe_property)(
                        mpv.0,
                        (i + 1) as u64,
                        c_prop.as_ptr(),
                        MPV_FORMAT_NODE,
                    );
                }
            }
        }

        let session_id = SESSION_SEQ.fetch_add(1, Ordering::SeqCst);
        self.active_session_id.store(session_id, Ordering::SeqCst);
        let state_arc = self.state.clone();
        if let Ok(mut st) = state_arc.lock() {
            *st = MpvStateSnapshot {
                running: true,
                embedded: req.embedded,
                volume: settings.default_volume,
                speed: settings.default_speed,
                buffering: true,
                sub_visibility: true,
                resolved_sub_font: prep.resolved_sub_font.clone(),
                sub_ass_override: prep.norm_sub_ass_override.clone(),
                secondary_sub_pos: prep.sec_sub_pos,
                secondary_sub_visibility: prep.sec_sub_vis,
                secondary_sub_delay: prep.sec_sub_delay,
                secondary_sub_scale: prep.sec_sub_scale,
                secondary_sub_ass_override: prep.sec_sub_ass_override.clone(),
                ..MpvStateSnapshot::default()
            };
        }

        let stop_flag = Arc::new(AtomicBool::new(false));
        let (cmd_tx, cmd_rx) = std_mpsc::channel::<Value>();
        let cmd_api = Arc::clone(&api);
        let cmd_mpv = SendMpvHandle(mpv.0);
        let cmd_stop = Arc::clone(&stop_flag);
        let cmd_thread = std::thread::Builder::new()
            .name(format!("kino-libmpv-cmd-{session_id}"))
            .spawn(move || {
                let cmd_mpv = cmd_mpv;
                while !cmd_stop.load(Ordering::Acquire) {
                    match cmd_rx.recv_timeout(Duration::from_millis(250)) {
                        Ok(cmd_val) => {
                            execute_libmpv_json_command(&cmd_api, cmd_mpv.0, &cmd_val, &cmd_stop);
                        }
                        Err(std_mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std_mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .map_err(|e| {
                unsafe {
                    (api.mpv_terminate_destroy)(mpv.0);
                }
                format!("创建 libmpv 指令线程失败: {e}")
            })?;

        let ev_api = Arc::clone(&api);
        let ev_mpv = SendMpvHandle(mpv.0);
        let ev_stop = Arc::clone(&stop_flag);
        let ev_cmd_tx = cmd_tx.clone();
        let ev_state = self.state.clone();
        let ev_active_sid = Arc::clone(&self.active_session_id);
        let bus_clone = ctx.event_bus.clone();
        let sink_clone = ctx.event_sink.clone();
        let ext_subs = prep.ext_subs.clone();
        let mut pending_primary_sub = prep.pending_primary_sub.clone();
        let mut pending_secondary_sub = prep.pending_secondary_sub.clone();

        let event_thread = match std::thread::Builder::new()
            .name(format!("kino-libmpv-ev-{session_id}"))
            .spawn(move || {
                let ev_mpv = ev_mpv;
                let emit_sink = |ev: &str, payload: Value| {
                    if let Some(ref cb) = sink_clone {
                        cb(ev, payload);
                    }
                };
                let emit_bus = |ev: CoreEvent| {
                    if let Some(ref bus) = bus_clone {
                        bus.emit(ev);
                    }
                };
                let send_cmd = |cmd: Value| {
                    let _ = ev_cmd_tx.send(cmd);
                };

                let mut last_emit = std::time::Instant::now() - Duration::from_secs(1);
                let mut subs_loaded = false;
                let mut resolved_primary_sid: Option<i64> = None;
                let had_explicit_sub_sel =
                    pending_primary_sub.is_some() || pending_secondary_sub.is_some();

                while !ev_stop.load(Ordering::Acquire) {
                    let ev_ptr = unsafe { (ev_api.mpv_wait_event)(ev_mpv.0, 0.25) };
                    if ev_ptr.is_null() {
                        continue;
                    }
                    let ev = unsafe { &*ev_ptr };
                    if ev.event_id == MPV_EVENT_NONE {
                        continue;
                    }
                    let mut force_emit = false;
                    match ev.event_id {
                        MPV_EVENT_SHUTDOWN => break,
                        MPV_EVENT_PROPERTY_CHANGE => {
                            if !ev.data.is_null() {
                                let prop = unsafe { &*(ev.data as *const mpv_event_property) };
                                if !prop.name.is_null() {
                                    let name =
                                        unsafe { CStr::from_ptr(prop.name).to_string_lossy() };
                                    let data_val = unsafe { mpv_event_property_to_json(prop) };
                                    if apply_property_change_to_snapshot(
                                        &name,
                                        &data_val,
                                        &ev_state,
                                        &mut pending_primary_sub,
                                        &mut pending_secondary_sub,
                                        &mut resolved_primary_sid,
                                        &emit_bus,
                                        &emit_sink,
                                        &send_cmd,
                                    ) {
                                        force_emit = true;
                                    }
                                }
                            }
                        }
                        MPV_EVENT_FILE_LOADED => {
                            send_cmd(json!({ "command": ["set_property", "ab-loop-a", "no"] }));
                            send_cmd(json!({ "command": ["set_property", "ab-loop-b", "no"] }));
                            if let Ok(mut st) = ev_state.lock() {
                                st.buffering = false;
                                st.eof_reached = false;
                                st.ab_loop_a = None;
                                st.ab_loop_b = None;
                                let pending_cmds = resolve_pending_subs(
                                    &st.track_list,
                                    &mut pending_primary_sub,
                                    &mut pending_secondary_sub,
                                    &mut resolved_primary_sid,
                                );
                                for cmd in pending_cmds {
                                    send_cmd(cmd);
                                }
                            }
                            if !subs_loaded && !ext_subs.is_empty() {
                                subs_loaded = true;
                                for s in &ext_subs {
                                    let flags = if had_explicit_sub_sel {
                                        "auto"
                                    } else if s.is_default {
                                        "select"
                                    } else {
                                        "auto"
                                    };
                                    send_cmd(json!({
                                        "command": ["sub-add", s.url, flags, s.display_title, s.language]
                                    }));
                                }
                            }
                            force_emit = true;
                            emit_bus(CoreEvent::MpvLoaded);
                            emit_sink("mpv://loaded", json!({}));
                        }
                        MPV_EVENT_END_FILE => {
                            let (reason_str, file_err) = if !ev.data.is_null() {
                                let ef = unsafe { &*(ev.data as *const mpv_event_end_file) };
                                let r = match ef.reason {
                                    MPV_END_FILE_REASON_EOF => "eof",
                                    MPV_END_FILE_REASON_STOP => "stop",
                                    MPV_END_FILE_REASON_QUIT => "quit",
                                    MPV_END_FILE_REASON_ERROR => "error",
                                    MPV_END_FILE_REASON_REDIRECT => "redirect",
                                    _ => "",
                                };
                                let err_str = if ef.reason == MPV_END_FILE_REASON_ERROR {
                                    Some(ev_api.error_string(ef.error))
                                } else {
                                    None
                                };
                                (r, err_str)
                            } else {
                                ("", None)
                            };
                            emit_sink("mpv://end-file", json!({ "reason": reason_str }));
                            if let Some(raw_err) = file_err {
                                let clean_err = redact_sensitive(&raw_err);
                                emit_bus(CoreEvent::MpvError(clean_err.clone()));
                                emit_sink("mpv://error", json!({ "message": clean_err }));
                            }
                            force_emit = true;
                        }
                        _ => {}
                    }

                    if force_emit || last_emit.elapsed() >= Duration::from_millis(200) {
                        last_emit = std::time::Instant::now();
                        if ev_active_sid.load(Ordering::Acquire) == session_id {
                            if let Ok(st) = ev_state.lock() {
                                let snap = st.clone();
                                if sink_clone.is_some() {
                                    emit_sink("mpv://state", json!(&snap));
                                }
                                emit_bus(CoreEvent::MpvState(snap));
                            }
                        }
                    }
                }

                if !ev_stop.load(Ordering::Acquire)
                    && ev_active_sid.load(Ordering::Acquire) == session_id
                {
                    if let Ok(mut st) = ev_state.lock() {
                        st.running = false;
                    }
                    emit_bus(CoreEvent::MpvStopped);
                    emit_sink("mpv://stopped", json!({ "ok": true }));
                }
            }) {
            Ok(h) => h,
            Err(e) => {
                stop_flag.store(true, Ordering::SeqCst);
                let _ = cmd_thread.join();
                unsafe {
                    (api.mpv_terminate_destroy)(mpv.0);
                }
                return Err(format!("创建 libmpv 事件线程失败: {e}"));
            }
        };

        let (ready_tx, ready_rx) = std_mpsc::channel::<Result<(), String>>();
        {
            let mut guard = self
                .render_bridge
                .inner
                .lock()
                .map_err(|_| "RenderBridge 锁异常".to_string())?;
            guard.pending_init = Some(PendingRenderInit {
                session_id,
                api: Arc::clone(&api),
                mpv: SendMpvHandle(mpv.0),
                stop_flag: Arc::clone(&stop_flag),
                event_thread: Some(event_thread),
                cmd_thread: Some(cmd_thread),
                ready_tx,
            });
        }
        self.render_bridge.wake_root_viewport();

        let deadline = std::time::Instant::now() + Duration::from_millis(2500);
        let mut init_result: Result<(), String> =
            Err("等待 libmpv OpenGL RenderContext 初始化超时 (2.5s)".to_string());
        loop {
            let now = std::time::Instant::now();
            if now >= deadline {
                break;
            }
            let wait_slice = deadline
                .saturating_duration_since(now)
                .min(Duration::from_millis(120));
            match ready_rx.recv_timeout(wait_slice) {
                Ok(r) => {
                    init_result = r;
                    break;
                }
                Err(std_mpsc::RecvTimeoutError::Timeout) => {
                    self.render_bridge.wake_root_viewport();
                }
                Err(std_mpsc::RecvTimeoutError::Disconnected) => {
                    init_result = Err("libmpv RenderContext 初始化通道已断开".to_string());
                    break;
                }
            }
        }

        if let Err(err) = init_result {
            self.active_session_id.store(0, Ordering::SeqCst);
            drop(cmd_tx);
            self.render_bridge.enqueue_teardown_by_session(session_id);
            if let Ok(mut st) = self.state.lock() {
                *st = MpvStateSnapshot::default();
            }
            return Err(err);
        }

        {
            let mut guard = self
                .active
                .lock()
                .map_err(|_| "播放器状态锁异常".to_string())?;
            if !self.render_bridge.is_session_active(session_id) {
                self.active_session_id.store(0, Ordering::SeqCst);
                if let Ok(mut st) = self.state.lock() {
                    *st = MpvStateSnapshot::default();
                }
                return Err("libmpv 会话在启动完成前已被销毁".to_string());
            }
            *guard = Some(ActiveBackend::InProcess(ActiveLibmpv {
                session_id,
                api,
                mpv,
                cmd_tx: cmd_tx.clone(),
            }));
        }

        cmd_tx
            .send(json!({ "command": ["loadfile", req.url, "replace"] }))
            .map_err(|_| "发送 libmpv 播放指令失败".to_string())?;

        Ok(())
    }

    async fn start_external_mpv(
        &self,
        ctx: &MpvLaunchContext,
        settings: &PlayerSettings,
        req: &MpvPlayRequest,
        prep: PreparedPlayOptions,
    ) -> Result<(), String> {
        let mpv_bin = if ctx.mpv_bin.as_os_str().is_empty() {
            Self::find_mpv_binary()?
        } else {
            ctx.mpv_bin.clone()
        };

        let (owned_video_host, resolved_wid): (Option<VideoHost>, Option<isize>) =
            if req.embedded && !ctx.headless {
                if let Some(vh_hwnd) = ctx.video_hwnd.filter(|&h| h != 0) {
                    (None, Some(vh_hwnd))
                } else if let Some(main_hwnd) = ctx.parent_hwnd.filter(|&h| h != 0) {
                    let vh = VideoHost::create(main_hwnd)?;
                    let vh_hwnd = vh.hwnd();
                    (Some(vh), Some(vh_hwnd))
                } else {
                    return Err("嵌入式播放缺少有效 Win32 窗口句柄".to_string());
                }
            } else {
                (None, ctx.video_hwnd)
            };

        let seq = PIPE_SEQ.fetch_add(1, Ordering::Relaxed);
        let pipe_name = format!(r"\\.\pipe\nerv-emby-mpv-{}-{seq}", std::process::id());

        let mut args: Vec<String> = vec![
            "--no-config".into(),
            "--idle=yes".into(),
            "--keep-open=yes".into(),
        ];

        if ctx.headless {
            args.push("--vo=null".into());
            args.push("--ao=null".into());
            args.push("--force-window=no".into());
        } else {
            args.push("--force-window=yes".into());
            args.push("--vo=gpu-next,gpu,direct3d".into());
            args.push("--gpu-api=d3d11".into());
        }

        for (k, v) in &prep.options {
            args.push(format!("--{k}={v}"));
        }
        if !prep.sub_ass_style_overrides.is_empty() {
            args.push(format!(
                "--sub-ass-style-overrides={}",
                prep.sub_ass_style_overrides.join(",")
            ));
        }
        args.push(format!("--input-ipc-server={pipe_name}"));

        if req.embedded {
            if let Some(wid) = resolved_wid {
                args.push(format!("--wid={wid}"));
            }
            args.push("--osc=no".into());
            args.push("--osd-level=0".into());
            args.push("--input-default-bindings=no".into());
            args.push("--input-vo-keyboard=no".into());
            args.push("--cursor-autohide=no".into());
        } else if !ctx.headless {
            args.push("--osc=yes".into());
            args.push(format!("--title=Kino · {}", req.title));
        }

        let mut cmd = Command::new(&mpv_bin);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| redact_sensitive(&format!("启动内置 MPV 进程失败: {e}")))?;

        #[cfg(windows)]
        let job_handle = attach_kill_on_close_job(&child);

        #[cfg(windows)]
        let pipe_client = {
            use tokio::net::windows::named_pipe::ClientOptions;
            let mut connected = None;
            for _ in 0..80 {
                match ClientOptions::new().open(&pipe_name) {
                    Ok(c) => {
                        connected = Some(c);
                        break;
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(60)).await,
                }
            }
            match connected {
                Some(c) => c,
                None => {
                    let _ = child.kill();
                    let _ = child.wait();
                    close_job_handle(job_handle);
                    drop(owned_video_host);
                    return Err("连接内置 MPV IPC 管道超时".to_string());
                }
            }
        };

        let session_id = SESSION_SEQ.fetch_add(1, Ordering::SeqCst);
        self.active_session_id.store(session_id, Ordering::SeqCst);

        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let state_arc = self.state.clone();
        if let Ok(mut st) = state_arc.lock() {
            *st = MpvStateSnapshot {
                running: true,
                embedded: req.embedded,
                volume: settings.default_volume,
                speed: settings.default_speed,
                buffering: true,
                sub_visibility: true,
                resolved_sub_font: prep.resolved_sub_font,
                sub_ass_override: prep.norm_sub_ass_override,
                secondary_sub_pos: prep.sec_sub_pos,
                secondary_sub_visibility: prep.sec_sub_vis,
                secondary_sub_delay: prep.sec_sub_delay,
                secondary_sub_scale: prep.sec_sub_scale,
                secondary_sub_ass_override: prep.sec_sub_ass_override,
                ..MpvStateSnapshot::default()
            };
        }

        {
            let mut guard = self
                .active
                .lock()
                .map_err(|_| "播放器状态锁异常".to_string())?;
            *guard = Some(ActiveBackend::External(ActiveExternalMpv {
                child,
                ipc_tx: tx.clone(),
                video_host: owned_video_host,
                explicit_video_hwnd: ctx.video_hwnd,
                #[cfg(windows)]
                _job_handle: job_handle,
            }));
        }

        let bus_clone = ctx.event_bus.clone();
        let sink_clone = ctx.event_sink.clone();
        let ext_subs = prep.ext_subs;
        let mut pending_primary_sub = prep.pending_primary_sub;
        let mut pending_secondary_sub = prep.pending_secondary_sub;
        let active_sid_arc = Arc::clone(&self.active_session_id);

        #[cfg(windows)]
        {
            let (read_half, mut write_half) = tokio::io::split(pipe_client);

            tokio::spawn(async move {
                while let Some(mut line) = rx.recv().await {
                    if !line.ends_with('\n') {
                        line.push('\n');
                    }
                    if write_half.write_all(line.as_bytes()).await.is_err() {
                        break;
                    }
                    let _ = write_half.flush().await;
                }
            });

            let tx_for_events = tx.clone();
            tokio::spawn(async move {
                let emit_sink = |ev: &str, payload: Value| {
                    if let Some(ref cb) = sink_clone {
                        cb(ev, payload);
                    }
                };
                let emit_bus = |ev: CoreEvent| {
                    if let Some(ref bus) = bus_clone {
                        bus.emit(ev);
                    }
                };
                let send_cmd = |cmd: Value| {
                    let _ = tx_for_events.send(cmd.to_string());
                };

                let mut reader = BufReader::new(read_half);
                let mut line = String::new();
                let mut last_emit = std::time::Instant::now() - Duration::from_secs(1);
                let mut subs_loaded = false;
                let mut resolved_primary_sid: Option<i64> = None;
                let had_explicit_sub_sel =
                    pending_primary_sub.is_some() || pending_secondary_sub.is_some();

                loop {
                    line.clear();
                    match reader.read_line(&mut line).await {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let Ok(val) = serde_json::from_str::<Value>(line.trim()) else {
                                continue;
                            };
                            let ev = val.get("event").and_then(|v| v.as_str()).unwrap_or("");
                            let mut force_emit = false;

                            match ev {
                                "property-change" => {
                                    let name = val.get("name").and_then(|v| v.as_str()).unwrap_or("");
                                    let data = val.get("data").unwrap_or(&Value::Null);
                                    if apply_property_change_to_snapshot(
                                        name,
                                        data,
                                        &state_arc,
                                        &mut pending_primary_sub,
                                        &mut pending_secondary_sub,
                                        &mut resolved_primary_sid,
                                        &emit_bus,
                                        &emit_sink,
                                        &send_cmd,
                                    ) {
                                        force_emit = true;
                                    }
                                }
                                "file-loaded" => {
                                    let _ = tx_for_events.send(
                                        json!({ "command": ["set_property", "ab-loop-a", "no"] })
                                            .to_string(),
                                    );
                                    let _ = tx_for_events.send(
                                        json!({ "command": ["set_property", "ab-loop-b", "no"] })
                                            .to_string(),
                                    );
                                    if let Ok(mut st) = state_arc.lock() {
                                        st.buffering = false;
                                        st.eof_reached = false;
                                        st.ab_loop_a = None;
                                        st.ab_loop_b = None;
                                        let pending_cmds = resolve_pending_subs(
                                            &st.track_list,
                                            &mut pending_primary_sub,
                                            &mut pending_secondary_sub,
                                            &mut resolved_primary_sid,
                                        );
                                        for cmd in pending_cmds {
                                            let _ = tx_for_events.send(cmd.to_string());
                                        }
                                    }
                                    if !subs_loaded && !ext_subs.is_empty() {
                                        subs_loaded = true;
                                        for s in &ext_subs {
                                            let flags = if had_explicit_sub_sel {
                                                "auto"
                                            } else if s.is_default {
                                                "select"
                                            } else {
                                                "auto"
                                            };
                                            let cmd = json!({
                                                "command": ["sub-add", s.url, flags, s.display_title, s.language]
                                            });
                                            let _ = tx_for_events.send(cmd.to_string());
                                        }
                                    }
                                    force_emit = true;
                                    emit_bus(CoreEvent::MpvLoaded);
                                    emit_sink("mpv://loaded", json!({}));
                                }
                                "end-file" => {
                                    let reason =
                                        val.get("reason").and_then(|v| v.as_str()).unwrap_or("");
                                    emit_sink("mpv://end-file", json!({ "reason": reason }));
                                    if reason == "error" {
                                        let raw_err = val
                                            .get("file_error")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or(
                                                "MPV 加载流媒体失败，请检查线路/代理/客户端伪装",
                                            );
                                        let clean_err = redact_sensitive(raw_err);
                                        emit_bus(CoreEvent::MpvError(clean_err.clone()));
                                        emit_sink("mpv://error", json!({ "message": clean_err }));
                                    }
                                    force_emit = true;
                                }
                                _ => {}
                            }

                            if force_emit || last_emit.elapsed() >= Duration::from_millis(200) {
                                last_emit = std::time::Instant::now();
                                if active_sid_arc.load(Ordering::Acquire) == session_id {
                                    if let Ok(st) = state_arc.lock() {
                                        let snap = st.clone();
                                        if sink_clone.is_some() {
                                            emit_sink("mpv://state", json!(&snap));
                                        }
                                        emit_bus(CoreEvent::MpvState(snap));
                                    }
                                }
                            }
                        }
                    }
                }

                if active_sid_arc.load(Ordering::Acquire) == session_id {
                    if let Ok(mut st) = state_arc.lock() {
                        st.running = false;
                    }
                    emit_bus(CoreEvent::MpvStopped);
                    emit_sink("mpv://stopped", json!({ "ok": true }));
                }
            });
        }

        for (i, prop) in OBSERVED_PROPERTIES.iter().enumerate() {
            let cmd = json!({ "command": ["observe_property", (i + 1) as i64, prop] });
            let _ = tx.send(cmd.to_string());
        }

        let load_cmd = json!({ "command": ["loadfile", req.url, "replace"] });
        tx.send(load_cmd.to_string())
            .map_err(|_| "发送播放指令失败".to_string())?;

        Ok(())
    }
}

struct PreparedPlayOptions {
    options: Vec<(String, String)>,
    sub_ass_style_overrides: Vec<String>,
    resolved_sub_font: String,
    norm_sub_ass_override: String,
    sec_sub_pos: u32,
    sec_sub_vis: bool,
    sec_sub_delay: f64,
    sec_sub_scale: f64,
    sec_sub_ass_override: String,
    ext_subs: Vec<ExternalSubtitleSpec>,
    pending_primary_sub: Option<TrackSelectionSpec>,
    pending_secondary_sub: Option<TrackSelectionSpec>,
}

unsafe fn mpv_event_property_to_json(prop: &mpv_event_property) -> Value {
    if prop.data.is_null() {
        return Value::Null;
    }
    match prop.format {
        MPV_FORMAT_NONE => Value::Null,
        MPV_FORMAT_NODE => libmpv_sys::mpv_node_to_json(&*(prop.data as *const mpv_node)),
        MPV_FORMAT_FLAG => Value::Bool(*(prop.data as *const c_int) != 0),
        MPV_FORMAT_INT64 => Value::Number((*(prop.data as *const i64)).into()),
        MPV_FORMAT_DOUBLE => serde_json::Number::from_f64(*(prop.data as *const f64))
            .map(Value::Number)
            .unwrap_or(Value::Null),
        MPV_FORMAT_STRING | MPV_FORMAT_OSD_STRING => {
            let p = *(prop.data as *const *const c_char);
            if p.is_null() {
                Value::Null
            } else {
                Value::String(CStr::from_ptr(p).to_string_lossy().into_owned())
            }
        }
        _ => Value::Null,
    }
}

#[derive(Debug, Clone, PartialEq)]
enum LibmpvTranslatedCommand {
    Quit,
    ObserveProperty { id: u64, name: String },
    SetPropertyArray { name: String, value: Value },
    SetPropertyNode { name: String, value: Value },
    CommandNode { args: Value },
}

fn translate_json_command_for_libmpv(cmd_json: &Value) -> Option<LibmpvTranslatedCommand> {
    let args = cmd_json.get("command")?.as_array()?;
    let op = args.first()?.as_str()?;
    match op {
        "quit" => Some(LibmpvTranslatedCommand::Quit),
        "observe_property" => {
            let id = args.get(1)?.as_u64()?;
            let name = args.get(2)?.as_str()?.to_string();
            Some(LibmpvTranslatedCommand::ObserveProperty { id, name })
        }
        "set_property" => {
            let name = args.get(1)?.as_str()?.to_string();
            let value = args.get(2)?.clone();
            if value.is_array() {
                Some(LibmpvTranslatedCommand::SetPropertyArray { name, value })
            } else {
                Some(LibmpvTranslatedCommand::SetPropertyNode { name, value })
            }
        }
        _ => Some(LibmpvTranslatedCommand::CommandNode {
            args: Value::Array(args.clone()),
        }),
    }
}

fn execute_libmpv_json_command(
    api: &LibmpvApi,
    mpv: *mut mpv_handle,
    cmd_json: &Value,
    stop_flag: &AtomicBool,
) {
    if mpv.is_null() {
        return;
    }
    let Some(translated) = translate_json_command_for_libmpv(cmd_json) else {
        return;
    };
    match translated {
        LibmpvTranslatedCommand::Quit => {
            stop_flag.store(true, Ordering::SeqCst);
            if let Ok(c_quit) = CString::new("quit") {
                let ptrs = [c_quit.as_ptr(), std::ptr::null()];
                unsafe {
                    (api.mpv_command_async)(mpv, 0, ptrs.as_ptr());
                }
            }
        }
        LibmpvTranslatedCommand::ObserveProperty { id, name } => {
            if let Ok(c_name) = CString::new(name) {
                unsafe {
                    (api.mpv_observe_property)(mpv, id, c_name.as_ptr(), MPV_FORMAT_NODE);
                }
            }
        }
        LibmpvTranslatedCommand::SetPropertyArray { name, value } => {
            if let Ok(c_name) = CString::new(name) {
                let mut owned = OwnedMpvNode::from_json(&value);
                debug_assert_eq!(owned.as_node_ref().format, MPV_FORMAT_NODE_ARRAY);
                unsafe {
                    (api.mpv_set_property_async)(
                        mpv,
                        0,
                        c_name.as_ptr(),
                        MPV_FORMAT_NODE,
                        owned.as_node_mut_ptr() as *mut c_void,
                    );
                }
            }
        }
        LibmpvTranslatedCommand::SetPropertyNode { name, value } => {
            if let Ok(c_name) = CString::new(name) {
                let mut owned = OwnedMpvNode::from_json(&value);
                unsafe {
                    (api.mpv_set_property_async)(
                        mpv,
                        0,
                        c_name.as_ptr(),
                        MPV_FORMAT_NODE,
                        owned.as_node_mut_ptr() as *mut c_void,
                    );
                }
            }
        }
        LibmpvTranslatedCommand::CommandNode { args } => {
            let mut owned = OwnedMpvNode::from_json(&args);
            unsafe {
                (api.mpv_command_node_async)(mpv, 0, owned.as_node_mut_ptr());
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_property_change_to_snapshot(
    name: &str,
    data: &Value,
    state_arc: &Arc<Mutex<MpvStateSnapshot>>,
    pending_primary_sub: &mut Option<TrackSelectionSpec>,
    pending_secondary_sub: &mut Option<TrackSelectionSpec>,
    resolved_primary_sid: &mut Option<i64>,
    emit_bus: &dyn Fn(CoreEvent),
    emit_sink: &dyn Fn(&str, Value),
    send_cmd: &dyn Fn(Value),
) -> bool {
    let mut force_emit = false;
    let Ok(mut st) = state_arc.lock() else {
        return false;
    };
    let data_opt = (!data.is_null()).then_some(data);
    match name {
        "pause" => {
            st.pause = data_opt.and_then(|v| v.as_bool()).unwrap_or(false);
            force_emit = true;
        }
        "time-pos" => {
            if let Some(t) = data_opt.and_then(|v| v.as_f64()) {
                st.time_pos = t;
            }
        }
        "duration" => {
            if let Some(d) = data_opt.and_then(|v| v.as_f64()) {
                st.duration = d;
                force_emit = true;
            }
        }
        "volume" => {
            if let Some(v) = data_opt.and_then(|v| v.as_f64()) {
                st.volume = v;
                force_emit = true;
            }
        }
        "mute" => {
            st.mute = data_opt.and_then(|v| v.as_bool()).unwrap_or(false);
            force_emit = true;
        }
        "speed" => {
            if let Some(v) = data_opt.and_then(|v| v.as_f64()) {
                st.speed = v;
                force_emit = true;
            }
        }
        "sub-delay" => {
            if let Some(v) = data_opt.and_then(|v| v.as_f64()) {
                st.sub_delay = v;
                force_emit = true;
            }
        }
        "audio-delay" => {
            if let Some(v) = data_opt.and_then(|v| v.as_f64()) {
                st.audio_delay = v;
                force_emit = true;
            }
        }
        "demuxer-cache-duration" => {
            st.cache_duration = data_opt.and_then(|v| v.as_f64()).unwrap_or(0.0);
        }
        "cache-speed" => {
            st.cache_speed = data_opt.and_then(|v| v.as_f64()).unwrap_or(0.0);
        }
        "demuxer-cache-state" => {
            if let Some(obj) = data_opt.and_then(|v| v.as_object()) {
                let bytes = obj
                    .get("fw-bytes")
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_f64().map(|f| f.max(0.0) as u64))
                    })
                    .or_else(|| {
                        obj.get("total-bytes").and_then(|v| {
                            v.as_u64()
                                .or_else(|| v.as_f64().map(|f| f.max(0.0) as u64))
                        })
                    })
                    .unwrap_or(0);
                st.demuxer_cache_bytes = bytes;
            }
        }
        "paused-for-cache" => {
            st.buffering = data_opt.and_then(|v| v.as_bool()).unwrap_or(false);
            force_emit = true;
        }
        "eof-reached" => {
            st.eof_reached = data_opt.and_then(|v| v.as_bool()).unwrap_or(false);
            if st.eof_reached {
                force_emit = true;
                emit_bus(CoreEvent::MpvEof);
                emit_sink("mpv://eof", json!({}));
            }
        }
        "hwdec-current" => {
            st.hwdec_current = data_opt
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            force_emit = true;
        }
        "video-codec" => {
            st.video_codec = data_opt
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
        }
        "audio-codec-name" => {
            st.audio_codec = data_opt
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
        }
        "video-bitrate" => {
            st.video_bitrate = data_opt.and_then(|v| v.as_f64()).unwrap_or(0.0);
        }
        "audio-bitrate" => {
            st.audio_bitrate = data_opt.and_then(|v| v.as_f64()).unwrap_or(0.0);
        }
        "frame-drop-count" => {
            st.frame_drop_count = data_opt
                .and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_f64().map(|f| f.max(0.0) as u64))
                })
                .unwrap_or(0);
        }
        "decoder-frame-drop-count" => {
            st.decoder_frame_drop_count = data_opt
                .and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_f64().map(|f| f.max(0.0) as u64))
                })
                .unwrap_or(0);
        }
        "estimated-vf-fps" => {
            st.video_fps = data_opt.and_then(|v| v.as_f64()).unwrap_or(0.0);
        }
        "video-params" => {
            if let Some(obj) = data_opt.and_then(|v| v.as_object()) {
                st.video_width = obj.get("w").and_then(|v| v.as_i64()).unwrap_or(0);
                st.video_height = obj.get("h").and_then(|v| v.as_i64()).unwrap_or(0);
                st.video_primaries = obj
                    .get("primaries")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                st.video_gamma = obj
                    .get("gamma")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                force_emit = true;
            }
        }
        "audio-params" => {
            if let Some(obj) = data_opt.and_then(|v| v.as_object()) {
                st.audio_channels = obj
                    .get("channels")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
            }
        }
        "track-list" => {
            if let Some(arr) = data_opt.and_then(|v| v.as_array()) {
                st.track_list = arr.clone();
                st.primary_sid = active_primary_sub_id(&st.track_list);
                let pending_cmds = resolve_pending_subs(
                    &st.track_list,
                    pending_primary_sub,
                    pending_secondary_sub,
                    resolved_primary_sid,
                );
                for cmd in pending_cmds {
                    send_cmd(cmd);
                }
                force_emit = true;
            }
        }
        "chapter-list" => {
            if let Some(arr) = data_opt.and_then(|v| v.as_array()) {
                st.chapter_list = arr.clone();
                force_emit = true;
            }
        }
        "ab-loop-a" => {
            st.ab_loop_a = data_opt.and_then(|v| v.as_f64());
            force_emit = true;
        }
        "ab-loop-b" => {
            st.ab_loop_b = data_opt.and_then(|v| v.as_f64());
            force_emit = true;
        }
        "sid" => {
            st.primary_sid = data_opt.and_then(|v| v.as_i64());
            force_emit = true;
        }
        "sub-visibility" => {
            st.sub_visibility = data_opt.and_then(|v| v.as_bool()).unwrap_or(true);
            force_emit = true;
        }
        "sub-text" => {
            st.sub_text = data_opt
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
        }
        "secondary-sid" => {
            st.secondary_sid = data_opt.and_then(|v| v.as_i64());
            force_emit = true;
        }
        "secondary-sub-text" => {
            st.secondary_sub_text = data_opt
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
        }
        "secondary-sub-scale" => {
            if let Some(scale) = data_opt.and_then(|v| v.as_f64()) {
                st.secondary_sub_scale = scale;
                force_emit = true;
            }
        }
        "secondary-sub-ass-override" => {
            if let Some(mode) = data_opt.and_then(|v| v.as_str()) {
                st.secondary_sub_ass_override = mode.to_string();
                force_emit = true;
            }
        }
        "secondary-sub-delay" => {
            st.secondary_sub_delay = data_opt.and_then(|v| v.as_f64()).unwrap_or(0.0);
            force_emit = true;
        }
        "secondary-sub-pos" => {
            if let Some(pos) = data_opt.and_then(|v| v.as_f64()) {
                st.secondary_sub_pos = pos.round().clamp(0.0, 150.0) as u32;
                force_emit = true;
            }
        }
        "secondary-sub-visibility" => {
            st.secondary_sub_visibility = data_opt.and_then(|v| v.as_bool()).unwrap_or(false);
            force_emit = true;
        }
        _ => {}
    }
    force_emit
}

fn format_hhmmss(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn find_external_executable(
    custom: Option<&str>,
    candidates: &[&str],
    path_fallback: &str,
) -> Result<String, String> {
    if let Some(c) = custom {
        let trimmed = c.trim();
        if !trimmed.is_empty() {
            let p = Path::new(trimmed);
            if p.is_file() {
                return Ok(trimmed.to_string());
            }
            if !trimmed.contains('\\') && !trimmed.contains('/') {
                return Ok(trimmed.to_string());
            }
            return Err(format!("自定义播放器路径不存在: {trimmed}"));
        }
    }
    for cand in candidates {
        if Path::new(cand).is_file() {
            return Ok((*cand).to_string());
        }
    }
    Ok(path_fallback.to_string())
}

pub fn launch_external_player(req: ExternalPlayerRequest) -> Result<(), String> {
    let player_kind = req.player.trim().to_ascii_lowercase();
    let (exe, args): (String, Vec<String>) = match player_kind.as_str() {
        "potplayer" => {
            let exe = find_external_executable(
                req.custom_path.as_deref(),
                &[
                    r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
                    r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini.exe",
                    r"C:\Program Files (x86)\DAUM\PotPlayer\PotPlayerMini.exe",
                ],
                "PotPlayerMini64.exe",
            )?;
            let mut a = Vec::new();
            if req.start_seconds > 0.5 {
                a.push(format!("/seek={}", format_hhmmss(req.start_seconds)));
            }
            if let Some(ref sub) = req.subtitle_url {
                if !sub.trim().is_empty() {
                    a.push(format!("/sub={}", sub.trim()));
                }
            }
            if let Some(ref ua) = req.user_agent {
                if !ua.trim().is_empty() {
                    a.push(format!("/user_agent={}", ua.trim()));
                }
            }
            a.push(req.url.clone());
            (exe, a)
        }
        "mpv" => {
            let exe = find_external_executable(
                req.custom_path.as_deref(),
                &[r"C:\Program Files\mpv\mpv.exe", r"C:\mpv\mpv.exe"],
                "mpv.exe",
            )?;
            let mut a = Vec::new();
            if req.start_seconds > 0.5 {
                a.push(format!("--start={:.1}", req.start_seconds));
            }
            if !req.title.trim().is_empty() {
                a.push(format!("--force-media-title={}", req.title.trim()));
            }
            if let Some(ref sub) = req.subtitle_url {
                if !sub.trim().is_empty() {
                    a.push(format!("--sub-file={}", sub.trim()));
                }
            }
            if let Some(ref ua) = req.user_agent {
                if !ua.trim().is_empty() {
                    a.push(format!("--user-agent={}", ua.trim()));
                }
            }
            a.push(req.url.clone());
            (exe, a)
        }
        "vlc" => {
            let exe = find_external_executable(
                req.custom_path.as_deref(),
                &[
                    r"C:\Program Files\VideoLAN\VLC\vlc.exe",
                    r"C:\Program Files (x86)\VideoLAN\VLC\vlc.exe",
                ],
                "vlc.exe",
            )?;
            let mut a = Vec::new();
            if req.start_seconds > 0.5 {
                a.push(format!("--start-time={}", req.start_seconds.round() as u64));
            }
            if !req.title.trim().is_empty() {
                a.push(format!("--meta-title={}", req.title.trim()));
            }
            if let Some(ref sub) = req.subtitle_url {
                if !sub.trim().is_empty() {
                    a.push(format!("--sub-file={}", sub.trim()));
                }
            }
            if let Some(ref ua) = req.user_agent {
                if !ua.trim().is_empty() {
                    a.push(format!("--http-user-agent={}", ua.trim()));
                }
            }
            a.push(req.url.clone());
            (exe, a)
        }
        other => return Err(format!("不支持的外部播放器类型: {other}")),
    };

    let mut cmd = Command::new(&exe);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .map_err(|e| redact_sensitive(&format!("启动外部播放器 ({exe}) 失败: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaders_dir_and_all_presets_resolve_valid_files() {
        let dir = MpvEngine::find_shaders_dir().expect("shaders dir must exist in repo");
        for preset in [
            "mode_a",
            "mode_b",
            "mode_c",
            "mode_aa",
            "mode_bb",
            "mode_ca",
            "mode_a_hq",
            "mode_b_hq",
            "mode_c_hq",
        ] {
            let paths = shader_paths_for_preset(&dir, preset).expect(preset);
            assert!(!paths.is_empty());
            for p in paths {
                assert!(
                    !p.contains('\\'),
                    "shader path must use forward slashes: {p}"
                );
                assert!(Path::new(&p).is_file(), "missing shader: {p}");
            }
        }
        assert!(shader_paths_for_preset(&dir, "off").unwrap().is_empty());
    }

    #[tokio::test]
    async fn real_mpv_headless_ipc_smoke() {
        let mpv_bin = MpvEngine::find_mpv_binary().expect("bundled mpv.exe must exist");
        let shaders_dir = MpvEngine::find_shaders_dir();
        let (bus, mut rx) = CoreEventBus::new();
        let engine = MpvEngine::default();
        let settings = PlayerSettings::default();
        let req = MpvPlayRequest {
            url: "av://lavfi:testsrc=duration=2:size=320x240:rate=10".into(),
            title: "MPV IPC Smoke".into(),
            start_seconds: 0.0,
            embedded: false,
            loop_file: true,
            anime4k_preset: Some("mode_a".into()),
            ..Default::default()
        };
        engine
            .start_and_play_with_context(
                MpvLaunchContext {
                    mpv_bin,
                    shaders_dir,
                    parent_hwnd: None,
                    video_hwnd: None,
                    headless: true,
                    event_bus: Some(bus.clone()),
                    event_sink: None,
                },
                None,
                &settings,
                req,
            )
            .await
            .expect("start_and_play_with_context");

        tokio::time::sleep(Duration::from_millis(500)).await;
        engine.set_anime4k("mode_b").expect("set_anime4k mode_b");
        engine.set_anime4k("off").expect("set_anime4k off");
        engine.stop(Some(&bus));
        assert!(!engine.get_state().running);

        let mut saw_stopped = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, CoreEvent::MpvStopped) {
                saw_stopped = true;
            }
        }
        assert!(saw_stopped, "CoreEventBus must emit MpvStopped on stop");
    }

    #[test]
    fn managed_disk_cache_isolates_unrelated_files_and_prunes_only_mpv_cache() {
        let tmp = std::env::temp_dir().join(format!(
            "nerv_cache_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let user_base = tmp.join("user_folder");
        fs::create_dir_all(&user_base).unwrap();
        let unrelated = user_base.join("important_movie.mkv");
        fs::write(&unrelated, vec![1u8; 64]).unwrap();

        let managed = resolve_managed_cache_dir(&tmp, user_base.to_str().unwrap());
        assert_eq!(managed, user_base.join(MANAGED_CACHE_SUBDIR));
        ensure_managed_cache_dir(&managed).unwrap();
        assert!(managed.join(MANAGED_CACHE_MARKER).is_file());

        let non_cache_inside = managed.join("readme.txt");
        fs::write(&non_cache_inside, b"keep me").unwrap();
        let cache_file = managed.join("mpv-cache-0001");
        fs::write(&cache_file, vec![2u8; 1024]).unwrap();

        let settings = PlayerSettings {
            disk_cache_enabled: true,
            disk_cache_dir: user_base.to_string_lossy().to_string(),
            disk_cache_max_mb: 512,
            ..Default::default()
        };
        let stats = get_disk_cache_stats(&tmp, &settings);
        assert_eq!(stats.file_count, 1);
        assert_eq!(stats.used_bytes, 1024);

        let cleared = clear_disk_cache(&tmp, &settings).unwrap();
        assert_eq!(cleared.file_count, 0);
        assert_eq!(cleared.used_bytes, 0);
        assert!(
            unrelated.is_file(),
            "must never touch files outside managed subdir"
        );
        assert!(
            non_cache_inside.is_file(),
            "must never touch non-mpv-cache files"
        );
        assert!(managed.join(MANAGED_CACHE_MARKER).is_file());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn resolve_pending_subs_matches_external_filename_and_enforces_duplicate_guard() {
        let track_list = vec![
            json!({ "id": 1, "type": "sub", "title": "内嵌简中", "lang": "chi", "external": false }),
            json!({ "id": 2, "type": "sub", "title": "外挂英字", "lang": "eng", "external": true, "external-filename": "C:\\cache\\sub_en.srt" }),
        ];

        let mut p1 = Some(TrackSelectionSpec {
            mode: "embedded".into(),
            ordinal: Some(1),
            ..Default::default()
        });
        let mut p2 = Some(TrackSelectionSpec {
            mode: "external".into(),
            url: Some("C:/cache/sub_en.srt".into()),
            ..Default::default()
        });
        let mut resolved = None;
        let cmds = resolve_pending_subs(&track_list, &mut p1, &mut p2, &mut resolved);
        assert!(p1.is_none());
        assert!(p2.is_none());
        assert_eq!(resolved, Some(1));
        assert_eq!(cmds.len(), 3);
        assert_eq!(cmds[0]["command"], json!(["set_property", "sid", 1]));
        assert_eq!(
            cmds[1]["command"],
            json!(["set_property", "secondary-sid", 2])
        );
        assert_eq!(
            cmds[2]["command"],
            json!(["set_property", "secondary-sub-visibility", "yes"])
        );

        let mut dp1 = Some(TrackSelectionSpec {
            mode: "external".into(),
            url: Some("C:\\cache\\sub_en.srt".into()),
            ..Default::default()
        });
        let mut dp2 = Some(TrackSelectionSpec {
            mode: "external".into(),
            url: Some("C:/cache/sub_en.srt".into()),
            ..Default::default()
        });
        let mut d_resolved = None;
        let d_cmds = resolve_pending_subs(&track_list, &mut dp1, &mut dp2, &mut d_resolved);
        assert_eq!(d_cmds[0]["command"], json!(["set_property", "sid", 2]));
        assert_eq!(
            d_cmds[1]["command"],
            json!(["set_property", "secondary-sid", "no"])
        );
    }

    #[test]
    fn secondary_sub_scale_and_ass_override_normalization_work() {
        assert_eq!(normalize_secondary_sub_ass_override(None, ""), "strip");
        assert_eq!(
            normalize_secondary_sub_ass_override(Some("invalid"), "scale"),
            "scale"
        );
        assert_eq!(
            normalize_secondary_sub_ass_override(Some(" FORCE "), "strip"),
            "force"
        );
        assert_eq!(
            normalize_secondary_sub_ass_override(Some("no"), "strip"),
            "no"
        );

        let s1 = compute_secondary_sub_scale(46, 55);
        assert!((s1 - 46.0 / 55.0).abs() < 1e-6);
        assert_eq!(compute_secondary_sub_scale(46, 0), 3.0);
        assert_eq!(compute_secondary_sub_scale(16, 120), 0.3);
    }

    #[test]
    fn mpv_state_snapshot_serializes_all_telemetry_fields_camel_case() {
        let snap = MpvStateSnapshot {
            running: true,
            cache_speed: 1_250_000.0,
            demuxer_cache_bytes: 8_388_608,
            audio_bitrate: 320_000.0,
            frame_drop_count: 2,
            decoder_frame_drop_count: 1,
            primary_sid: Some(1),
            sub_visibility: true,
            sub_text: "Primary line".into(),
            secondary_sid: Some(2),
            secondary_sub_text: "Secondary line".into(),
            secondary_sub_scale: 0.836,
            secondary_sub_ass_override: "strip".into(),
            ..Default::default()
        };
        let v = serde_json::to_value(&snap).unwrap();
        assert_eq!(v["cacheSpeed"], 1_250_000.0);
        assert_eq!(v["demuxerCacheBytes"], 8_388_608);
        assert_eq!(v["audioBitrate"], 320_000.0);
        assert_eq!(v["frameDropCount"], 2);
        assert_eq!(v["decoderFrameDropCount"], 1);
        assert_eq!(v["primarySid"], 1);
        assert_eq!(v["subVisibility"], true);
        assert_eq!(v["subText"], "Primary line");
        assert_eq!(v["secondarySid"], 2);
        assert_eq!(v["secondarySubText"], "Secondary line");
        assert_eq!(v["secondarySubScale"], 0.836);
        assert_eq!(v["secondarySubAssOverride"], "strip");
    }

    #[test]
    fn swap_subtitles_sends_atomic_ipc_sequence_and_validates_state() {
        let engine = MpvEngine::default();
        assert!(engine.swap_subtitles().is_err());

        let dummy_child = Command::new("cmd")
            .args(["/C", "exit 0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn dummy cmd");
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        {
            let mut active = engine.active.lock().unwrap();
            *active = Some(ActiveBackend::External(ActiveExternalMpv {
                child: dummy_child,
                ipc_tx: tx,
                video_host: None,
                explicit_video_hwnd: None,
                #[cfg(windows)]
                _job_handle: 0,
            }));
        }

        {
            let mut st = engine.state.lock().unwrap();
            st.running = true;
            st.primary_sid = Some(1);
            st.secondary_sid = None;
            st.track_list = vec![
                json!({ "id": 1, "type": "sub", "selected": true }),
                json!({ "id": 2, "type": "sub", "selected": false }),
            ];
        }
        assert!(engine.swap_subtitles().is_err());

        {
            let mut st = engine.state.lock().unwrap();
            st.secondary_sid = Some(2);
            st.secondary_sub_visibility = false;
        }
        engine.swap_subtitles().expect("swap_subtitles");

        let mut cmds = Vec::new();
        while let Ok(line) = rx.try_recv() {
            cmds.push(serde_json::from_str::<Value>(&line).unwrap());
        }
        assert_eq!(cmds.len(), 4);
        assert_eq!(
            cmds[0]["command"],
            json!(["set_property", "secondary-sid", "no"])
        );
        assert_eq!(cmds[1]["command"], json!(["set_property", "sid", 2]));
        assert_eq!(
            cmds[2]["command"],
            json!(["set_property", "secondary-sid", 1])
        );
        assert_eq!(
            cmds[3]["command"],
            json!(["set_property", "secondary-sub-visibility", true])
        );

        let snap = engine.get_state();
        assert_eq!(snap.primary_sid, Some(2));
        assert_eq!(snap.secondary_sid, Some(1));
        assert!(snap.secondary_sub_visibility);
        assert_eq!(active_primary_sub_id(&snap.track_list), Some(2));

        let inst_opt = engine.active.lock().unwrap().take();
        if let Some(ActiveBackend::External(mut inst)) = inst_opt {
            let _ = inst.child.wait();
        }
    }

    #[test]
    fn backend_kind_labels_and_translate_json_command_for_libmpv_work() {
        assert_eq!(MpvBackendKind::InProcessLibmpv.as_label(), "libmpv-opengl");
        assert_eq!(MpvBackendKind::ExternalMpv.as_label(), "external-mpv");

        let engine = MpvEngine::default();
        assert_eq!(engine.backend_kind(), MpvBackendKind::ExternalMpv);
        assert_eq!(engine.backend_label(), "external-mpv");
        assert!(!engine.is_inprocess_libmpv_active());
        assert!(!engine.has_pending_render_work());

        assert_eq!(
            translate_json_command_for_libmpv(&json!({ "command": ["quit"] })),
            Some(LibmpvTranslatedCommand::Quit)
        );
        assert_eq!(
            translate_json_command_for_libmpv(&json!({
                "command": ["observe_property", 4, "volume"]
            })),
            Some(LibmpvTranslatedCommand::ObserveProperty {
                id: 4,
                name: "volume".into()
            })
        );
        assert_eq!(
            translate_json_command_for_libmpv(&json!({
                "command": ["set_property", "sub-ass-style-overrides", ["Fontname=SimHei", "Bold=1"]]
            })),
            Some(LibmpvTranslatedCommand::SetPropertyArray {
                name: "sub-ass-style-overrides".into(),
                value: json!(["Fontname=SimHei", "Bold=1"])
            })
        );
        assert_eq!(
            translate_json_command_for_libmpv(&json!({
                "command": ["set_property", "pause", true]
            })),
            Some(LibmpvTranslatedCommand::SetPropertyNode {
                name: "pause".into(),
                value: json!(true)
            })
        );
        assert_eq!(
            translate_json_command_for_libmpv(&json!({
                "command": ["change-list", "glsl-shaders", "set", "C:/a.glsl;C:/b.glsl"]
            })),
            Some(LibmpvTranslatedCommand::CommandNode {
                args: json!(["change-list", "glsl-shaders", "set", "C:/a.glsl;C:/b.glsl"])
            })
        );
    }

    #[test]
    fn apply_property_change_to_snapshot_maps_telemetry_and_tracks() {
        let state = Arc::new(Mutex::new(MpvStateSnapshot::default()));
        let mut p1 = None;
        let mut p2 = None;
        let mut resolved = None;
        let emit_bus = |_ev: CoreEvent| {};
        let emit_sink = |_name: &str, _val: Value| {};
        let send_cmd = |_cmd: Value| {};

        assert!(apply_property_change_to_snapshot(
            "hwdec-current",
            &json!("d3d11va"),
            &state,
            &mut p1,
            &mut p2,
            &mut resolved,
            &emit_bus,
            &emit_sink,
            &send_cmd,
        ));
        assert!(apply_property_change_to_snapshot(
            "video-params",
            &json!({ "w": 1920, "h": 1080, "primaries": "bt.709", "gamma": "bt.1886" }),
            &state,
            &mut p1,
            &mut p2,
            &mut resolved,
            &emit_bus,
            &emit_sink,
            &send_cmd,
        ));
        assert!(!apply_property_change_to_snapshot(
            "cache-speed",
            &json!(2_048_000.0),
            &state,
            &mut p1,
            &mut p2,
            &mut resolved,
            &emit_bus,
            &emit_sink,
            &send_cmd,
        ));
        assert!(!apply_property_change_to_snapshot(
            "demuxer-cache-state",
            &json!({ "fw-bytes": 16_777_216 }),
            &state,
            &mut p1,
            &mut p2,
            &mut resolved,
            &emit_bus,
            &emit_sink,
            &send_cmd,
        ));

        let snap = state.lock().unwrap().clone();
        assert_eq!(snap.hwdec_current, "d3d11va");
        assert_eq!(snap.video_width, 1920);
        assert_eq!(snap.video_height, 1080);
        assert_eq!(snap.video_primaries, "bt.709");
        assert_eq!(snap.video_gamma, "bt.1886");
        assert_eq!(snap.cache_speed, 2_048_000.0);
        assert_eq!(snap.demuxer_cache_bytes, 16_777_216);
    }

    #[test]
    fn inprocess_command_channel_receives_swap_and_style_commands_without_blocking() {
        let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("mpv")
            .join("libmpv-2.dll");
        if !bundled.is_file() {
            return;
        }
        let api = LibmpvApi::load_from_candidates(&[bundled]).unwrap();
        let engine = MpvEngine::default();
        let (cmd_tx, cmd_rx) = std_mpsc::channel::<Value>();
        {
            let mut active = engine.active.lock().unwrap();
            *active = Some(ActiveBackend::InProcess(ActiveLibmpv {
                session_id: 99,
                api,
                mpv: SendMpvHandle(ptr::null_mut()),
                cmd_tx,
            }));
        }
        {
            let mut st = engine.state.lock().unwrap();
            st.running = true;
            st.primary_sid = Some(1);
            st.secondary_sid = Some(2);
            st.track_list = vec![
                json!({ "id": 1, "type": "sub", "selected": true }),
                json!({ "id": 2, "type": "sub", "selected": false }),
            ];
        }

        engine.swap_subtitles().expect("swap_subtitles on inprocess");
        let style = engine
            .apply_subtitle_style(&SubtitleStyleRequest {
                sub_font: "SimHei".into(),
                sub_bold: false,
                sub_border_size: 2.4,
                sub_shadow_offset: 1.0,
                sub_ass_override: "clean_font".into(),
            })
            .expect("apply_subtitle_style on inprocess");
        assert!(style.applied_to_running_mpv);

        let mut received = Vec::new();
        while let Ok(v) = cmd_rx.try_recv() {
            received.push(v);
        }
        assert_eq!(received.len(), 10);
        assert_eq!(
            received[9]["command"],
            json!([
                "set_property",
                "sub-ass-style-overrides",
                ["Fontname=SimHei"]
            ])
        );

        let _ = engine.active.lock().unwrap().take();
    }

    #[test]
    fn real_libmpv_node_array_sub_ass_style_overrides_and_pending_work() {
        let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("mpv")
            .join("libmpv-2.dll");
        if !bundled.is_file() {
            return;
        }
        let api = LibmpvApi::load_from_candidates(&[bundled]).unwrap();
        let mpv = unsafe { (api.mpv_create)() };
        assert!(!mpv.is_null());
        unsafe {
            let vo = CString::new("vo").unwrap();
            let null_val = CString::new("null").unwrap();
            assert_eq!(
                (api.mpv_set_option_string)(mpv, vo.as_ptr(), null_val.as_ptr()),
                0
            );
            assert_eq!((api.mpv_initialize)(mpv), 0);

            let prop = CString::new("sub-ass-style-overrides").unwrap();
            let mut owned = OwnedMpvNode::from_string_array(&[
                "Fontname=Noto Sans SC Medium".to_string(),
                "Bold=1".to_string(),
            ]);
            assert_eq!(owned.as_node_ref().format, MPV_FORMAT_NODE_ARRAY);
            let rc = (api.mpv_set_property)(
                mpv,
                prop.as_ptr(),
                MPV_FORMAT_NODE,
                owned.as_node_mut_ptr() as *mut c_void,
            );
            assert_eq!(
                rc,
                0,
                "mpv_set_property(MPV_FORMAT_NODE -> MPV_FORMAT_NODE_ARRAY) failed: {}",
                api.error_string(rc)
            );

            let read_back = (api.mpv_get_property_string)(mpv, prop.as_ptr());
            assert!(!read_back.is_null());
            let read_str = CStr::from_ptr(read_back).to_string_lossy().into_owned();
            (api.mpv_free)(read_back as *mut c_void);
            assert!(read_str.contains("Fontname=Noto Sans SC Medium"));
            assert!(read_str.contains("Bold=1"));

            (api.mpv_terminate_destroy)(mpv);
        }

        let engine = MpvEngine::default();
        assert!(!engine.has_pending_render_work());
        let (tx, _rx) = std_mpsc::channel();
        {
            let mut guard = engine.render_bridge.inner.lock().unwrap();
            guard.pending_init = Some(PendingRenderInit {
                session_id: 777,
                api: Arc::clone(&api),
                mpv: SendMpvHandle(ptr::null_mut()),
                stop_flag: Arc::new(AtomicBool::new(false)),
                event_thread: None,
                cmd_thread: None,
                ready_tx: tx,
            });
        }
        assert!(engine.has_pending_render_work());
        {
            let mut guard = engine.render_bridge.inner.lock().unwrap();
            guard.pending_init.take();
        }
        assert!(!engine.has_pending_render_work());
    }

    #[test]
    fn lifecycle_teardown_is_idempotent_and_joins_bridge_owned_threads_before_destroy() {
        let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("mpv")
            .join("libmpv-2.dll");
        if !bundled.is_file() {
            return;
        }
        let api = LibmpvApi::load_from_candidates(&[bundled]).unwrap();
        let mpv = unsafe { (api.mpv_create)() };
        assert!(!mpv.is_null());
        unsafe {
            let vo = CString::new("vo").unwrap();
            let null_val = CString::new("null").unwrap();
            assert_eq!(
                (api.mpv_set_option_string)(mpv, vo.as_ptr(), null_val.as_ptr()),
                0
            );
            assert_eq!((api.mpv_initialize)(mpv), 0);
        }

        let engine = MpvEngine::default();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let ev_stopped = Arc::new(AtomicBool::new(false));
        let cmd_stopped = Arc::new(AtomicBool::new(false));

        let ev_flag = Arc::clone(&stop_flag);
        let ev_done = Arc::clone(&ev_stopped);
        let ev_api = Arc::clone(&api);
        let ev_mpv = SendMpvHandle(mpv);
        let event_thread = std::thread::spawn(move || {
            let ev_mpv = ev_mpv;
            while !ev_flag.load(Ordering::Acquire) {
                let ev_ptr = unsafe { (ev_api.mpv_wait_event)(ev_mpv.0, 0.25) };
                if !ev_ptr.is_null() {
                    let ev = unsafe { &*ev_ptr };
                    if ev.event_id == MPV_EVENT_SHUTDOWN {
                        break;
                    }
                }
            }
            ev_done.store(true, Ordering::Release);
        });

        let (cmd_tx, cmd_rx) = std_mpsc::channel::<Value>();
        let cmd_flag = Arc::clone(&stop_flag);
        let cmd_done = Arc::clone(&cmd_stopped);
        let cmd_thread = std::thread::spawn(move || {
            while !cmd_flag.load(Ordering::Acquire) {
                match cmd_rx.recv_timeout(Duration::from_millis(20)) {
                    Ok(_) => {}
                    Err(std_mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(std_mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            cmd_done.store(true, Ordering::Release);
        });

        let (ready_tx, ready_rx) = std_mpsc::channel();
        let sid = 8888;
        {
            let mut guard = engine.render_bridge.inner.lock().unwrap();
            guard.pending_init = Some(PendingRenderInit {
                session_id: sid,
                api: Arc::clone(&api),
                mpv: SendMpvHandle(mpv),
                stop_flag: Arc::clone(&stop_flag),
                event_thread: Some(event_thread),
                cmd_thread: Some(cmd_thread),
                ready_tx,
            });
        }
        {
            let mut active = engine.active.lock().unwrap();
            *active = Some(ActiveBackend::InProcess(ActiveLibmpv {
                session_id: sid,
                api,
                mpv: SendMpvHandle(mpv),
                cmd_tx,
            }));
        }

        // 1. First stop_with_bus sends direct `quit`, tears down pending_init, and joins both threads
        engine.stop_with_bus(None, None);
        assert!(ev_stopped.load(Ordering::Acquire));
        assert!(cmd_stopped.load(Ordering::Acquire));
        assert!(matches!(ready_rx.try_recv(), Ok(Err(_))));
        assert!(!engine.has_pending_render_work());

        // 2. Second enqueue_teardown_by_session for the same sid must be a safe no-op (zero double-destroy)
        engine.render_bridge.enqueue_teardown_by_session(sid);
        assert!(!engine.render_bridge.is_session_active(sid));
    }

    #[test]
    fn resolve_clean_sub_font_priority_and_vf_collision_guard() {
        let tmp = std::env::temp_dir().join(format!(
            "nerv_font_resolve_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&tmp).unwrap();

        assert_eq!(
            resolve_clean_sub_font_in_dirs("auto", std::slice::from_ref(&tmp)),
            ("SimHei".to_string(), None)
        );
        assert_eq!(
            resolve_clean_sub_font_in_dirs("", std::slice::from_ref(&tmp)),
            ("SimHei".to_string(), None)
        );

        fs::write(tmp.join("NotoSansSC-VF.ttf"), b"vf").unwrap();
        assert_eq!(
            resolve_clean_sub_font_in_dirs("auto", std::slice::from_ref(&tmp)),
            ("SimHei".to_string(), None)
        );

        fs::write(tmp.join("Noto Sans SC (TrueType).otf"), b"static-reg").unwrap();
        fs::write(tmp.join("SIMYOU.TTF"), b"youyuan").unwrap();
        assert_eq!(
            resolve_clean_sub_font_in_dirs("auto", std::slice::from_ref(&tmp)),
            ("YouYuan".to_string(), None)
        );

        fs::write(tmp.join("STXIHEI.TTF"), b"stxihei").unwrap();
        assert_eq!(
            resolve_clean_sub_font_in_dirs("auto", std::slice::from_ref(&tmp)),
            ("STXihei".to_string(), None)
        );

        fs::remove_file(tmp.join("NotoSansSC-VF.ttf")).unwrap();
        assert_eq!(
            resolve_clean_sub_font_in_dirs("auto", std::slice::from_ref(&tmp)),
            ("Noto Sans SC".to_string(), None)
        );

        fs::write(tmp.join("NotoSansSC-VF.ttf"), b"vf").unwrap();
        fs::write(
            tmp.join("Noto Sans SC Medium (TrueType).otf"),
            b"static-med",
        )
        .unwrap();
        assert_eq!(
            resolve_clean_sub_font_in_dirs("auto", std::slice::from_ref(&tmp)),
            ("Noto Sans SC Medium".to_string(), None)
        );

        fs::write(tmp.join("MiSans-Medium.ttf"), b"misans-med").unwrap();
        assert_eq!(
            resolve_clean_sub_font_in_dirs("auto", std::slice::from_ref(&tmp)),
            ("MiSans Medium".to_string(), None)
        );
        assert_eq!(
            resolve_clean_sub_font_in_dirs("MiSans Medium", std::slice::from_ref(&tmp)),
            ("MiSans Medium".to_string(), None)
        );

        assert_eq!(
            resolve_clean_sub_font_in_dirs("Microsoft YaHei", std::slice::from_ref(&tmp)),
            ("Microsoft YaHei".to_string(), Some(true))
        );
        assert_eq!(
            resolve_clean_sub_font_in_dirs("微软雅黑", std::slice::from_ref(&tmp)),
            ("Microsoft YaHei".to_string(), Some(true))
        );
        assert_eq!(
            resolve_clean_sub_font_in_dirs("KaiTi", std::slice::from_ref(&tmp)),
            ("KaiTi".to_string(), None)
        );

        let (host_font, host_bold) = resolve_clean_sub_font("auto");
        let allowed = [
            "MiSans Medium",
            "MiSans",
            "Noto Sans SC Medium",
            "Noto Sans SC",
            "Source Han Sans SC",
            "STXihei",
            "YouYuan",
            "SimHei",
        ];
        assert!(
            allowed.contains(&host_font.as_str()),
            "unexpected host auto sub font: {host_font}"
        );
        assert_eq!(host_bold, None);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn primary_sub_ass_override_and_ipc_command_mapping() {
        assert_eq!(normalize_primary_sub_ass_override(None, ""), "no");
        assert_eq!(
            normalize_primary_sub_ass_override(Some("clean_font"), "no"),
            "clean_font"
        );
        assert_eq!(
            normalize_primary_sub_ass_override(Some(" FORCE "), "no"),
            "force"
        );
        assert_eq!(
            normalize_primary_sub_ass_override(Some("yes"), "no"),
            "scale"
        );
        assert_eq!(
            normalize_primary_sub_ass_override(Some("bogus"), "clean_font"),
            "clean_font"
        );

        let (ov1, styles1) =
            build_primary_sub_ass_override_spec("clean_font", "Noto Sans SC Medium", None);
        assert_eq!(ov1, "scale");
        assert_eq!(styles1, vec!["Fontname=Noto Sans SC Medium".to_string()]);
        let cmds1 = build_subtitle_style_ipc_commands(
            "Noto Sans SC Medium",
            false,
            2.4,
            1.0,
            &ov1,
            &styles1,
        );
        assert_eq!(cmds1.len(), 6);
        assert_eq!(
            cmds1[0]["command"],
            json!(["set_property", "sub-font", "Noto Sans SC Medium"])
        );
        assert_eq!(cmds1[1]["command"], json!(["set_property", "sub-bold", "no"]));
        assert_eq!(
            cmds1[4]["command"],
            json!(["set_property", "sub-ass-override", "scale"])
        );
        assert_eq!(
            cmds1[5]["command"],
            json!([
                "set_property",
                "sub-ass-style-overrides",
                ["Fontname=Noto Sans SC Medium"]
            ])
        );

        let (ov2, styles2) =
            build_primary_sub_ass_override_spec("clean_font", "Microsoft YaHei", Some(true));
        assert_eq!(ov2, "scale");
        assert_eq!(
            styles2,
            vec![
                "Fontname=Microsoft YaHei".to_string(),
                "Bold=1".to_string()
            ]
        );

        let (ov3, styles3) = build_primary_sub_ass_override_spec("no", "SimHei", None);
        assert_eq!(ov3, "no");
        assert!(styles3.is_empty());
        let cmds3 = build_subtitle_style_ipc_commands("SimHei", false, 2.4, 1.0, &ov3, &styles3);
        assert_eq!(
            cmds3[5]["command"],
            json!(["set_property", "sub-ass-style-overrides", []])
        );

        let engine = MpvEngine::default();
        let idle_res = engine
            .apply_subtitle_style(&SubtitleStyleRequest {
                sub_font: "Microsoft YaHei".into(),
                sub_bold: false,
                sub_border_size: 8.5,
                sub_shadow_offset: -1.0,
                sub_ass_override: "clean_font".into(),
            })
            .expect("idle apply_subtitle_style");
        assert_eq!(idle_res.resolved_font, "Microsoft YaHei");
        assert!(idle_res.effective_bold);
        assert_eq!(idle_res.sub_border_size, 6.0);
        assert_eq!(idle_res.sub_shadow_offset, 0.0);
        assert_eq!(idle_res.sub_ass_override, "clean_font");
        assert!(!idle_res.applied_to_running_mpv);
    }

    #[tokio::test]
    async fn real_mpv_headless_subtitle_style_ipc_roundtrip() {
        let mpv_bin = MpvEngine::find_mpv_binary().expect("bundled mpv.exe must exist");
        let shaders_dir = MpvEngine::find_shaders_dir();
        let engine = MpvEngine::default();
        let settings = PlayerSettings::default();
        let req = MpvPlayRequest {
            url: "av://lavfi:testsrc=duration=2:size=320x240:rate=10".into(),
            title: "MPV Subtitle Style IPC Smoke".into(),
            start_seconds: 0.0,
            embedded: false,
            sub_font: Some("auto".into()),
            sub_ass_override: Some("clean_font".into()),
            ..Default::default()
        };
        engine
            .start_and_play_with_context(
                MpvLaunchContext {
                    mpv_bin,
                    shaders_dir,
                    parent_hwnd: None,
                    video_hwnd: None,
                    headless: true,
                    event_bus: None,
                    event_sink: None,
                },
                None,
                &settings,
                req,
            )
            .await
            .expect("start_and_play_with_context");

        tokio::time::sleep(Duration::from_millis(350)).await;
        let snap0 = engine.get_state();
        assert!(!snap0.resolved_sub_font.is_empty());
        assert_eq!(snap0.sub_ass_override, "clean_font");

        let res1 = engine
            .apply_subtitle_style(&SubtitleStyleRequest {
                sub_font: "SimHei".into(),
                sub_bold: true,
                sub_border_size: 2.8,
                sub_shadow_offset: 1.2,
                sub_ass_override: "no".into(),
            })
            .expect("live apply_subtitle_style SimHei");
        assert!(res1.applied_to_running_mpv);
        assert_eq!(res1.resolved_font, "SimHei");
        assert_eq!(engine.get_state().resolved_sub_font, "SimHei");
        assert_eq!(engine.get_state().sub_ass_override, "no");

        engine.stop(None);
    }
}

#![allow(non_camel_case_types, non_snake_case, dead_code)]

use serde_json::{Map, Number, Value};
use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int, c_ulong, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Arc;

pub const MPV_FORMAT_NONE: c_int = 0;
pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_OSD_STRING: c_int = 2;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;
pub const MPV_FORMAT_NODE: c_int = 6;
pub const MPV_FORMAT_NODE_ARRAY: c_int = 7;
pub const MPV_FORMAT_NODE_MAP: c_int = 8;
pub const MPV_FORMAT_BYTE_ARRAY: c_int = 9;

pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_LOG_MESSAGE: c_int = 2;
pub const MPV_EVENT_GET_PROPERTY_REPLY: c_int = 3;
pub const MPV_EVENT_SET_PROPERTY_REPLY: c_int = 4;
pub const MPV_EVENT_COMMAND_REPLY: c_int = 5;
pub const MPV_EVENT_START_FILE: c_int = 6;
pub const MPV_EVENT_END_FILE: c_int = 7;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_IDLE: c_int = 11;
pub const MPV_EVENT_TICK: c_int = 14;
pub const MPV_EVENT_CLIENT_MESSAGE: c_int = 16;
pub const MPV_EVENT_VIDEO_RECONFIG: c_int = 17;
pub const MPV_EVENT_AUDIO_RECONFIG: c_int = 18;
pub const MPV_EVENT_SEEK: c_int = 20;
pub const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;
pub const MPV_EVENT_QUEUE_OVERFLOW: c_int = 24;
pub const MPV_EVENT_HOOK: c_int = 25;

pub const MPV_END_FILE_REASON_EOF: c_int = 0;
pub const MPV_END_FILE_REASON_STOP: c_int = 2;
pub const MPV_END_FILE_REASON_QUIT: c_int = 3;
pub const MPV_END_FILE_REASON_ERROR: c_int = 4;
pub const MPV_END_FILE_REASON_REDIRECT: c_int = 5;

pub const MPV_RENDER_PARAM_INVALID: c_int = 0;
pub const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;
pub const MPV_RENDER_PARAM_DEPTH: c_int = 5;
pub const MPV_RENDER_PARAM_ICC_PROFILE: c_int = 6;
pub const MPV_RENDER_PARAM_AMBIENT_LIGHT: c_int = 7;
pub const MPV_RENDER_PARAM_X11_DISPLAY: c_int = 8;
pub const MPV_RENDER_PARAM_WL_DISPLAY: c_int = 9;
pub const MPV_RENDER_PARAM_ADVANCED_CONTROL: c_int = 10;
pub const MPV_RENDER_PARAM_NEXT_FRAME_INFO: c_int = 11;
pub const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
pub const MPV_RENDER_PARAM_SKIP_RENDERING: c_int = 13;
pub const MPV_RENDER_PARAM_RENDERER: c_int = 23;

pub const MPV_RENDER_UPDATE_FRAME: u64 = 1;
pub const MPV_RENDER_API_TYPE_OPENGL: &[u8] = b"opengl\0";
pub const MPV_CLIENT_API_MIN_MAJOR: c_ulong = 2 << 16;

#[repr(C)]
pub struct mpv_handle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct mpv_render_context {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_byte_array {
    pub data: *mut c_void,
    pub size: usize,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub union mpv_node_union {
    pub string: *mut c_char,
    pub flag: c_int,
    pub int64: i64,
    pub double_: c_double,
    pub list: *mut mpv_node_list,
    pub ba: *mut mpv_byte_array,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_node {
    pub u: mpv_node_union,
    pub format: c_int,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_node_list {
    pub num: c_int,
    pub values: *mut mpv_node,
    pub keys: *mut *mut c_char,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_event_property {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_event_end_file {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_event_log_message {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
    pub log_level: c_int,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_render_param {
    pub type_: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_opengl_init_params {
    pub get_proc_address:
        Option<unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_opengl_fbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

pub fn is_external_mpv_forced() -> bool {
    std::env::var("KINO_FORCE_EXTERNAL_MPV")
        .ok()
        .map(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

pub fn find_libmpv_candidates_with(
    exe_dir: Option<&Path>,
    cwd: Option<&Path>,
    manifest_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push_unique = |p: PathBuf| {
        if seen.insert(p.clone()) {
            out.push(p);
        }
    };

    if let Some(dir) = exe_dir {
        push_unique(dir.join("libmpv-2.dll"));
        push_unique(dir.join("mpv").join("libmpv-2.dll"));
        push_unique(dir.join("resources").join("mpv").join("libmpv-2.dll"));
    }

    if let Some(dir) = manifest_dir {
        push_unique(dir.join("resources").join("mpv").join("libmpv-2.dll"));
    }
    if let Some(dir) = cwd {
        push_unique(dir.join("resources").join("mpv").join("libmpv-2.dll"));
    }
    if let Some(dir) = exe_dir {
        if let Some(p2) = dir.parent().and_then(|p| p.parent()) {
            push_unique(p2.join("resources").join("mpv").join("libmpv-2.dll"));
        }
    }

    out
}

pub fn find_libmpv_candidates() -> Vec<PathBuf> {
    let exe_path = std::env::current_exe().ok();
    let exe_dir = exe_path.as_deref().and_then(|p| p.parent());
    let cwd = std::env::current_dir().ok();
    let manifest = option_env!("CARGO_MANIFEST_DIR").map(Path::new);
    find_libmpv_candidates_with(exe_dir, cwd.as_deref(), manifest)
}

pub fn has_libmpv_candidate() -> bool {
    !is_external_mpv_forced() && find_libmpv_candidates().into_iter().any(|p| p.is_file())
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn path_to_wide_null(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
pub unsafe extern "C" fn wgl_get_proc_address(
    ctx: *mut c_void,
    name: *const c_char,
) -> *mut c_void {
    use windows_sys::Win32::Graphics::OpenGL::wglGetProcAddress;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

    if name.is_null() {
        return ptr::null_mut();
    }

    let proc_opt = wglGetProcAddress(name as *const u8);
    let ptr_val = match proc_opt {
        Some(f) => f as *mut c_void,
        None => ptr::null_mut(),
    };
    let addr = ptr_val as usize;
    if addr > 3 && (ptr_val as isize) != -1 {
        return ptr_val;
    }

    let opengl_mod = if !ctx.is_null() {
        ctx
    } else {
        let wide = to_wide_null("opengl32.dll");
        GetModuleHandleW(wide.as_ptr())
    };
    if opengl_mod.is_null() {
        return ptr::null_mut();
    }
    match GetProcAddress(opengl_mod, name as *const u8) {
        Some(f) => f as *mut c_void,
        None => ptr::null_mut(),
    }
}

#[cfg(not(windows))]
pub unsafe extern "C" fn wgl_get_proc_address(
    _ctx: *mut c_void,
    _name: *const c_char,
) -> *mut c_void {
    ptr::null_mut()
}

pub struct LibmpvApi {
    #[cfg(windows)]
    module_handle: *mut c_void,
    #[cfg(windows)]
    opengl32_handle: *mut c_void,
    #[cfg(windows)]
    owns_opengl32: bool,
    loaded_path: PathBuf,

    pub mpv_client_api_version: unsafe extern "C" fn() -> c_ulong,
    pub mpv_error_string: unsafe extern "C" fn(error: c_int) -> *const c_char,
    pub mpv_free: unsafe extern "C" fn(data: *mut c_void),
    pub mpv_create: unsafe extern "C" fn() -> *mut mpv_handle,
    pub mpv_initialize: unsafe extern "C" fn(ctx: *mut mpv_handle) -> c_int,
    pub mpv_destroy: unsafe extern "C" fn(ctx: *mut mpv_handle),
    pub mpv_terminate_destroy: unsafe extern "C" fn(ctx: *mut mpv_handle),
    pub mpv_set_option_string:
        unsafe extern "C" fn(ctx: *mut mpv_handle, name: *const c_char, data: *const c_char) -> c_int,
    pub mpv_command:
        unsafe extern "C" fn(ctx: *mut mpv_handle, args: *const *const c_char) -> c_int,
    pub mpv_command_async: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        reply_userdata: u64,
        args: *const *const c_char,
    ) -> c_int,
    pub mpv_command_node: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        args: *mut mpv_node,
        result: *mut mpv_node,
    ) -> c_int,
    pub mpv_command_node_async: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        reply_userdata: u64,
        args: *mut mpv_node,
    ) -> c_int,
    pub mpv_set_property: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int,
    pub mpv_set_property_string:
        unsafe extern "C" fn(ctx: *mut mpv_handle, name: *const c_char, data: *const c_char) -> c_int,
    pub mpv_set_property_async: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        reply_userdata: u64,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int,
    pub mpv_get_property: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int,
    pub mpv_get_property_string:
        unsafe extern "C" fn(ctx: *mut mpv_handle, name: *const c_char) -> *mut c_char,
    pub mpv_observe_property: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        reply_userdata: u64,
        name: *const c_char,
        format: c_int,
    ) -> c_int,
    pub mpv_unobserve_property:
        unsafe extern "C" fn(ctx: *mut mpv_handle, registered_reply_userdata: u64) -> c_int,
    pub mpv_wait_event:
        unsafe extern "C" fn(ctx: *mut mpv_handle, timeout: c_double) -> *mut mpv_event,
    pub mpv_wakeup: unsafe extern "C" fn(ctx: *mut mpv_handle),
    pub mpv_set_wakeup_callback: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        cb: Option<unsafe extern "C" fn(*mut c_void)>,
        d: *mut c_void,
    ),
    pub mpv_free_node_contents: unsafe extern "C" fn(node: *mut mpv_node),
    pub mpv_request_log_messages:
        unsafe extern "C" fn(ctx: *mut mpv_handle, min_level: *const c_char) -> c_int,

    pub mpv_render_context_create: unsafe extern "C" fn(
        res: *mut *mut mpv_render_context,
        mpv: *mut mpv_handle,
        params: *mut mpv_render_param,
    ) -> c_int,
    pub mpv_render_context_set_parameter:
        unsafe extern "C" fn(ctx: *mut mpv_render_context, param: mpv_render_param) -> c_int,
    pub mpv_render_context_get_info:
        unsafe extern "C" fn(ctx: *mut mpv_render_context, param: mpv_render_param) -> c_int,
    pub mpv_render_context_set_update_callback: unsafe extern "C" fn(
        ctx: *mut mpv_render_context,
        callback: Option<unsafe extern "C" fn(*mut c_void)>,
        callback_ctx: *mut c_void,
    ),
    pub mpv_render_context_update: unsafe extern "C" fn(ctx: *mut mpv_render_context) -> u64,
    pub mpv_render_context_render: unsafe extern "C" fn(
        ctx: *mut mpv_render_context,
        params: *mut mpv_render_param,
    ) -> c_int,
    pub mpv_render_context_report_swap: unsafe extern "C" fn(ctx: *mut mpv_render_context),
    pub mpv_render_context_free: unsafe extern "C" fn(ctx: *mut mpv_render_context),
}

// SAFETY: libmpv function pointers and HMODULEs are process-global immutable handles once loaded.
unsafe impl Send for LibmpvApi {}
unsafe impl Sync for LibmpvApi {}

impl Drop for LibmpvApi {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::FreeLibrary;
            if self.owns_opengl32 && !self.opengl32_handle.is_null() {
                let _ = FreeLibrary(self.opengl32_handle);
                self.opengl32_handle = ptr::null_mut();
            }
            if !self.module_handle.is_null() {
                let _ = FreeLibrary(self.module_handle);
                self.module_handle = ptr::null_mut();
            }
        }
    }
}

#[cfg(windows)]
unsafe fn resolve_symbol<T>(module: *mut c_void, sym: &[u8]) -> Result<T, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    debug_assert!(sym.ends_with(&[0]));
    let proc_opt = GetProcAddress(module, sym.as_ptr());
    let Some(f) = proc_opt else {
        let name = std::str::from_utf8(&sym[..sym.len().saturating_sub(1)]).unwrap_or("unknown");
        return Err(format!("libmpv-2.dll 缺少导出符号: {name}"));
    };
    Ok(std::mem::transmute_copy(&f))
}

impl LibmpvApi {
    pub fn loaded_path(&self) -> &Path {
        &self.loaded_path
    }

    pub fn opengl32_ctx_ptr(&self) -> *mut c_void {
        #[cfg(windows)]
        {
            self.opengl32_handle
        }
        #[cfg(not(windows))]
        {
            ptr::null_mut()
        }
    }

    pub fn load() -> Result<Arc<Self>, String> {
        if is_external_mpv_forced() {
            return Err("KINO_FORCE_EXTERNAL_MPV 已强制禁用同进程 libmpv".to_string());
        }
        let candidates = find_libmpv_candidates();
        Self::load_from_candidates(&candidates)
    }

    pub fn load_from_candidates(candidates: &[PathBuf]) -> Result<Arc<Self>, String> {
        #[cfg(not(windows))]
        {
            let _ = candidates;
            return Err("仅支持在 Windows 上动态加载 libmpv-2.dll".to_string());
        }

        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::FreeLibrary;
            use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

            let mut tried = Vec::new();
            let mut last_err = None;

            for cand in candidates {
                if !cand.is_file() {
                    tried.push(cand.display().to_string());
                    continue;
                }
                let wide = path_to_wide_null(cand);
                let module = unsafe { LoadLibraryW(wide.as_ptr()) };
                if module.is_null() {
                    let err_code = std::io::Error::last_os_error();
                    last_err = Some(format!("LoadLibraryW({}) 失败: {err_code}", cand.display()));
                    continue;
                }

                let init_res = unsafe { Self::bind_loaded_module(module, cand.clone()) };
                match init_res {
                    Ok(api) => {
                        let version = unsafe { (api.mpv_client_api_version)() };
                        if version < MPV_CLIENT_API_MIN_MAJOR {
                            let ver_major = version >> 16;
                            let ver_minor = version & 0xFFFF;
                            drop(api);
                            return Err(format!(
                                "libmpv ABI 版本过低: {ver_major}.{ver_minor} (需要 >= 2.0)"
                            ));
                        }
                        return Ok(Arc::new(api));
                    }
                    Err(e) => {
                        unsafe {
                            let _ = FreeLibrary(module);
                        }
                        last_err = Some(e);
                    }
                }
            }

            if let Some(err) = last_err {
                return Err(err);
            }
            Err(format!(
                "未找到可用的 libmpv-2.dll（已检查 {} 个路径）",
                tried.len()
            ))
        }
    }

    #[cfg(windows)]
    unsafe fn bind_loaded_module(module: *mut c_void, path: PathBuf) -> Result<Self, String> {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};

        let ogl_name = to_wide_null("opengl32.dll");
        let existing_ogl = GetModuleHandleW(ogl_name.as_ptr());
        let (opengl32_handle, owns_opengl32) = if !existing_ogl.is_null() {
            (existing_ogl, false)
        } else {
            let loaded_ogl = LoadLibraryW(ogl_name.as_ptr());
            (loaded_ogl, !loaded_ogl.is_null())
        };

        Ok(Self {
            module_handle: module,
            opengl32_handle,
            owns_opengl32,
            loaded_path: path,
            mpv_client_api_version: resolve_symbol(module, b"mpv_client_api_version\0")?,
            mpv_error_string: resolve_symbol(module, b"mpv_error_string\0")?,
            mpv_free: resolve_symbol(module, b"mpv_free\0")?,
            mpv_create: resolve_symbol(module, b"mpv_create\0")?,
            mpv_initialize: resolve_symbol(module, b"mpv_initialize\0")?,
            mpv_destroy: resolve_symbol(module, b"mpv_destroy\0")?,
            mpv_terminate_destroy: resolve_symbol(module, b"mpv_terminate_destroy\0")?,
            mpv_set_option_string: resolve_symbol(module, b"mpv_set_option_string\0")?,
            mpv_command: resolve_symbol(module, b"mpv_command\0")?,
            mpv_command_async: resolve_symbol(module, b"mpv_command_async\0")?,
            mpv_command_node: resolve_symbol(module, b"mpv_command_node\0")?,
            mpv_command_node_async: resolve_symbol(module, b"mpv_command_node_async\0")?,
            mpv_set_property: resolve_symbol(module, b"mpv_set_property\0")?,
            mpv_set_property_string: resolve_symbol(module, b"mpv_set_property_string\0")?,
            mpv_set_property_async: resolve_symbol(module, b"mpv_set_property_async\0")?,
            mpv_get_property: resolve_symbol(module, b"mpv_get_property\0")?,
            mpv_get_property_string: resolve_symbol(module, b"mpv_get_property_string\0")?,
            mpv_observe_property: resolve_symbol(module, b"mpv_observe_property\0")?,
            mpv_unobserve_property: resolve_symbol(module, b"mpv_unobserve_property\0")?,
            mpv_wait_event: resolve_symbol(module, b"mpv_wait_event\0")?,
            mpv_wakeup: resolve_symbol(module, b"mpv_wakeup\0")?,
            mpv_set_wakeup_callback: resolve_symbol(module, b"mpv_set_wakeup_callback\0")?,
            mpv_free_node_contents: resolve_symbol(module, b"mpv_free_node_contents\0")?,
            mpv_request_log_messages: resolve_symbol(module, b"mpv_request_log_messages\0")?,
            mpv_render_context_create: resolve_symbol(module, b"mpv_render_context_create\0")?,
            mpv_render_context_set_parameter: resolve_symbol(
                module,
                b"mpv_render_context_set_parameter\0",
            )?,
            mpv_render_context_get_info: resolve_symbol(module, b"mpv_render_context_get_info\0")?,
            mpv_render_context_set_update_callback: resolve_symbol(
                module,
                b"mpv_render_context_set_update_callback\0",
            )?,
            mpv_render_context_update: resolve_symbol(module, b"mpv_render_context_update\0")?,
            mpv_render_context_render: resolve_symbol(module, b"mpv_render_context_render\0")?,
            mpv_render_context_report_swap: resolve_symbol(
                module,
                b"mpv_render_context_report_swap\0",
            )?,
            mpv_render_context_free: resolve_symbol(module, b"mpv_render_context_free\0")?,
        })
    }

    pub fn error_string(&self, err: c_int) -> String {
        unsafe {
            let p = (self.mpv_error_string)(err);
            if p.is_null() {
                format!("mpv error {err}")
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
    }
}

pub struct OwnedMpvNode {
    node: mpv_node,
    raw_strings: Vec<*mut c_char>,
    child_arrays: Vec<Box<[mpv_node]>>,
    key_arrays: Vec<Box<[*mut c_char]>>,
    lists: Vec<Box<mpv_node_list>>,
    byte_arrays: Vec<Box<[u8]>>,
    byte_array_structs: Vec<Box<mpv_byte_array>>,
}

impl Drop for OwnedMpvNode {
    fn drop(&mut self) {
        self.lists.clear();
        self.child_arrays.clear();
        self.key_arrays.clear();
        self.byte_array_structs.clear();
        self.byte_arrays.clear();
        for p in self.raw_strings.drain(..) {
            if !p.is_null() {
                unsafe {
                    drop(CString::from_raw(p));
                }
            }
        }
    }
}

impl OwnedMpvNode {
    fn new_empty() -> Self {
        Self {
            node: mpv_node {
                u: mpv_node_union { int64: 0 },
                format: MPV_FORMAT_NONE,
            },
            raw_strings: Vec::new(),
            child_arrays: Vec::new(),
            key_arrays: Vec::new(),
            lists: Vec::new(),
            byte_arrays: Vec::new(),
            byte_array_structs: Vec::new(),
        }
    }

    fn alloc_cstr(&mut self, s: &str) -> *mut c_char {
        let clean: String = s.chars().map(|c| if c == '\0' { ' ' } else { c }).collect();
        let cstr = CString::new(clean).unwrap_or_else(|_| CString::new("").unwrap());
        let ptr = cstr.into_raw();
        self.raw_strings.push(ptr);
        ptr
    }

    fn build_value(&mut self, val: &Value) -> mpv_node {
        match val {
            Value::Null => mpv_node {
                u: mpv_node_union { int64: 0 },
                format: MPV_FORMAT_NONE,
            },
            Value::Bool(b) => mpv_node {
                u: mpv_node_union {
                    flag: if *b { 1 } else { 0 },
                },
                format: MPV_FORMAT_FLAG,
            },
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    mpv_node {
                        u: mpv_node_union { int64: i },
                        format: MPV_FORMAT_INT64,
                    }
                } else if let Some(u) = n.as_u64() {
                    if let Ok(i) = i64::try_from(u) {
                        mpv_node {
                            u: mpv_node_union { int64: i },
                            format: MPV_FORMAT_INT64,
                        }
                    } else {
                        mpv_node {
                            u: mpv_node_union { double_: u as f64 },
                            format: MPV_FORMAT_DOUBLE,
                        }
                    }
                } else {
                    mpv_node {
                        u: mpv_node_union {
                            double_: n.as_f64().unwrap_or(0.0),
                        },
                        format: MPV_FORMAT_DOUBLE,
                    }
                }
            }
            Value::String(s) => {
                let ptr = self.alloc_cstr(s);
                mpv_node {
                    u: mpv_node_union { string: ptr },
                    format: MPV_FORMAT_STRING,
                }
            }
            Value::Array(arr) => {
                let mut children = Vec::with_capacity(arr.len());
                for item in arr {
                    children.push(self.build_value(item));
                }
                let mut boxed_children = children.into_boxed_slice();
                let values_ptr = if boxed_children.is_empty() {
                    ptr::null_mut()
                } else {
                    boxed_children.as_mut_ptr()
                };
                let num = boxed_children.len() as c_int;
                self.child_arrays.push(boxed_children);

                let mut list = Box::new(mpv_node_list {
                    num,
                    values: values_ptr,
                    keys: ptr::null_mut(),
                });
                let list_ptr: *mut mpv_node_list = &mut *list;
                self.lists.push(list);
                mpv_node {
                    u: mpv_node_union { list: list_ptr },
                    format: MPV_FORMAT_NODE_ARRAY,
                }
            }
            Value::Object(map) => {
                let mut children = Vec::with_capacity(map.len());
                let mut keys = Vec::with_capacity(map.len());
                for (k, v) in map {
                    keys.push(self.alloc_cstr(k));
                    children.push(self.build_value(v));
                }
                let mut boxed_children = children.into_boxed_slice();
                let mut boxed_keys = keys.into_boxed_slice();
                let values_ptr = if boxed_children.is_empty() {
                    ptr::null_mut()
                } else {
                    boxed_children.as_mut_ptr()
                };
                let keys_ptr = if boxed_keys.is_empty() {
                    ptr::null_mut()
                } else {
                    boxed_keys.as_mut_ptr()
                };
                let num = boxed_children.len() as c_int;
                self.child_arrays.push(boxed_children);
                self.key_arrays.push(boxed_keys);

                let mut list = Box::new(mpv_node_list {
                    num,
                    values: values_ptr,
                    keys: keys_ptr,
                });
                let list_ptr: *mut mpv_node_list = &mut *list;
                self.lists.push(list);
                mpv_node {
                    u: mpv_node_union { list: list_ptr },
                    format: MPV_FORMAT_NODE_MAP,
                }
            }
        }
    }

    pub fn from_json(val: &Value) -> Self {
        let mut owned = Self::new_empty();
        owned.node = owned.build_value(val);
        owned
    }

    pub fn from_string_array(items: &[String]) -> Self {
        let arr: Vec<Value> = items.iter().map(|s| Value::String(s.clone())).collect();
        Self::from_json(&Value::Array(arr))
    }

    pub fn as_node_mut_ptr(&mut self) -> *mut mpv_node {
        &mut self.node
    }

    pub fn as_node_ref(&self) -> &mpv_node {
        &self.node
    }

    pub fn as_list_mut_ptr(&mut self) -> Option<*mut mpv_node_list> {
        if self.node.format == MPV_FORMAT_NODE_ARRAY || self.node.format == MPV_FORMAT_NODE_MAP {
            unsafe { Some(self.node.u.list) }
        } else {
            None
        }
    }
}

/// Convert a C `mpv_node` returned by `mpv_get_property` / `MPV_EVENT_PROPERTY_CHANGE` to `serde_json::Value`.
///
/// # Safety
/// `node` and all nested `mpv_node_list` / C string pointers must be valid for the duration of this call.
pub unsafe fn mpv_node_to_json(node: &mpv_node) -> Value {
    match node.format {
        MPV_FORMAT_NONE => Value::Null,
        MPV_FORMAT_STRING | MPV_FORMAT_OSD_STRING => {
            let p = node.u.string;
            if p.is_null() {
                Value::Null
            } else {
                Value::String(CStr::from_ptr(p).to_string_lossy().into_owned())
            }
        }
        MPV_FORMAT_FLAG => Value::Bool(node.u.flag != 0),
        MPV_FORMAT_INT64 => Value::Number(Number::from(node.u.int64)),
        MPV_FORMAT_DOUBLE => Number::from_f64(node.u.double_)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        MPV_FORMAT_NODE_ARRAY => {
            let list_ptr = node.u.list;
            if list_ptr.is_null() {
                return Value::Array(Vec::new());
            }
            let list = &*list_ptr;
            let count = list.num.max(0) as usize;
            let mut out = Vec::with_capacity(count);
            if !list.values.is_null() {
                for i in 0..count {
                    out.push(mpv_node_to_json(&*list.values.add(i)));
                }
            }
            Value::Array(out)
        }
        MPV_FORMAT_NODE_MAP => {
            let list_ptr = node.u.list;
            if list_ptr.is_null() {
                return Value::Object(Map::new());
            }
            let list = &*list_ptr;
            let count = list.num.max(0) as usize;
            let mut map = Map::with_capacity(count);
            if !list.values.is_null() && !list.keys.is_null() {
                for i in 0..count {
                    let k_ptr = *list.keys.add(i);
                    let key = if k_ptr.is_null() {
                        String::new()
                    } else {
                        CStr::from_ptr(k_ptr).to_string_lossy().into_owned()
                    };
                    let val = mpv_node_to_json(&*list.values.add(i));
                    map.insert(key, val);
                }
            }
            Value::Object(map)
        }
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn libmpv_c_abi_layouts_and_constants_match_mpv_v042() {
        assert_eq!(std::mem::size_of::<mpv_render_param>(), 16);
        assert_eq!(std::mem::size_of::<mpv_opengl_init_params>(), 16);
        assert_eq!(std::mem::size_of::<mpv_opengl_fbo>(), 16);
        assert_eq!(std::mem::size_of::<mpv_node>(), 16);
        assert_eq!(std::mem::size_of::<mpv_node_list>(), 24);
        assert_eq!(std::mem::size_of::<mpv_event>(), 24);
        assert_eq!(std::mem::size_of::<mpv_event_property>(), 24);
        assert_eq!(std::mem::size_of::<mpv_event_end_file>(), 32);

        assert_eq!(MPV_FORMAT_NONE, 0);
        assert_eq!(MPV_FORMAT_STRING, 1);
        assert_eq!(MPV_FORMAT_FLAG, 3);
        assert_eq!(MPV_FORMAT_INT64, 4);
        assert_eq!(MPV_FORMAT_DOUBLE, 5);
        assert_eq!(MPV_FORMAT_NODE, 6);
        assert_eq!(MPV_FORMAT_NODE_ARRAY, 7);
        assert_eq!(MPV_FORMAT_NODE_MAP, 8);

        assert_eq!(MPV_EVENT_SHUTDOWN, 1);
        assert_eq!(MPV_EVENT_END_FILE, 7);
        assert_eq!(MPV_EVENT_FILE_LOADED, 8);
        assert_eq!(MPV_EVENT_PROPERTY_CHANGE, 22);
        assert_eq!(MPV_END_FILE_REASON_ERROR, 4);

        assert_eq!(MPV_RENDER_PARAM_INVALID, 0);
        assert_eq!(MPV_RENDER_PARAM_API_TYPE, 1);
        assert_eq!(MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, 2);
        assert_eq!(MPV_RENDER_PARAM_OPENGL_FBO, 3);
        assert_eq!(MPV_RENDER_PARAM_FLIP_Y, 4);
        assert_eq!(MPV_RENDER_PARAM_ADVANCED_CONTROL, 10);
        assert_eq!(MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, 12);
        assert_eq!(MPV_RENDER_UPDATE_FRAME, 1);
        assert_eq!(MPV_RENDER_API_TYPE_OPENGL, b"opengl\0");
    }

    #[test]
    fn find_libmpv_candidates_follows_exact_4_step_priority_order() {
        let exe = PathBuf::from(r"C:\Apps\Kino");
        let cwd = PathBuf::from(r"D:\Work");
        let manifest = PathBuf::from(r"E:\Repo\kino");
        let cands = find_libmpv_candidates_with(Some(&exe), Some(&cwd), Some(&manifest));
        assert!(cands.len() >= 4);
        assert_eq!(cands[0], exe.join("libmpv-2.dll"));
        assert_eq!(cands[1], exe.join("mpv").join("libmpv-2.dll"));
        assert_eq!(
            cands[2],
            exe.join("resources").join("mpv").join("libmpv-2.dll")
        );
        assert_eq!(
            cands[3],
            manifest.join("resources").join("mpv").join("libmpv-2.dll")
        );
        assert_eq!(
            cands[4],
            cwd.join("resources").join("mpv").join("libmpv-2.dll")
        );
    }

    #[test]
    fn missing_libmpv_candidate_returns_err_and_force_env_bypasses() {
        let empty = vec![PathBuf::from(r"Z:\nonexistent\libmpv-2.dll")];
        let err = LibmpvApi::load_from_candidates(&empty)
            .err()
            .expect("missing DLL must return Err");
        assert!(err.contains("libmpv-2.dll"));

        static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _g = ENV_LOCK.lock().unwrap();
        let prev = std::env::var_os("KINO_FORCE_EXTERNAL_MPV");
        std::env::set_var("KINO_FORCE_EXTERNAL_MPV", "1");
        assert!(is_external_mpv_forced());
        assert!(!has_libmpv_candidate());
        let bypass_err = LibmpvApi::load()
            .err()
            .expect("KINO_FORCE_EXTERNAL_MPV=1 must bypass libmpv");
        assert!(bypass_err.contains("KINO_FORCE_EXTERNAL_MPV"));
        if let Some(p) = prev {
            std::env::set_var("KINO_FORCE_EXTERNAL_MPV", p);
        } else {
            std::env::remove_var("KINO_FORCE_EXTERNAL_MPV");
        }
    }

    #[test]
    fn owned_mpv_node_roundtrips_arrays_maps_and_sub_ass_overrides() {
        let overrides = vec![
            "Fontname=Noto Sans SC Medium".to_string(),
            "Bold=1".to_string(),
        ];
        let arr_node = OwnedMpvNode::from_string_array(&overrides);
        let parsed = unsafe { mpv_node_to_json(arr_node.as_node_ref()) };
        assert_eq!(
            parsed,
            json!(["Fontname=Noto Sans SC Medium", "Bold=1"])
        );

        let complex = json!({
            "cmd": ["change-list", "glsl-shaders", "set", "C:/a.glsl;C:/b.glsl"],
            "w": 1920,
            "fps": 23.976,
            "pause": false,
            "empty": null
        });
        let complex_node = OwnedMpvNode::from_json(&complex);
        let roundtrip = unsafe { mpv_node_to_json(complex_node.as_node_ref()) };
        assert_eq!(roundtrip["cmd"], complex["cmd"]);
        assert_eq!(roundtrip["w"], 1920);
        assert!((roundtrip["fps"].as_f64().unwrap() - 23.976).abs() < 1e-6);
        assert_eq!(roundtrip["pause"], false);
        assert_eq!(roundtrip["empty"], Value::Null);
    }

    #[test]
    fn real_bundled_libmpv_loads_and_verifies_api_version() {
        let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("mpv")
            .join("libmpv-2.dll");
        if bundled.is_file() {
            let api = LibmpvApi::load_from_candidates(&[bundled])
                .expect("bundled libmpv-2.dll should load cleanly");
            let ver = unsafe { (api.mpv_client_api_version)() };
            assert!(ver >= MPV_CLIENT_API_MIN_MAJOR, "ABI version too old: 0x{ver:x}");
        }
    }
}

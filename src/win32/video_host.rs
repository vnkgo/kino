#[cfg(windows)]
mod imp {
    use crate::win32::window_chrome;
    use std::sync::{mpsc, Mutex, Once, OnceLock};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
        GetMessageW, GetParent, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId,
        IsWindow, PeekMessageW, PostThreadMessageW, RegisterClassExW, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, TranslateMessage, GWLP_HINSTANCE, GWL_STYLE, HTTRANSPARENT, MSG,
        SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SW_HIDE, SW_SHOWNA, WM_APP, WM_NCHITTEST, WM_QUIT, WNDCLASSEXW, WS_CHILD,
        WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_NOPARENTNOTIFY, WS_VISIBLE,
    };

    const WM_CREATE_HOST: u32 = WM_APP + 0x41;
    const WM_DESTROY_HOST: u32 = WM_APP + 0x42;

    static REGISTER_CLASS: Once = Once::new();
    static PUMP_THREAD_ID: OnceLock<Mutex<Option<u32>>> = OnceLock::new();

    struct CreateHostReq {
        parent_hwnd: isize,
        reply: mpsc::Sender<Result<isize, String>>,
    }

    struct DestroyHostReq {
        video_hwnd: isize,
        reply: mpsc::Sender<()>,
    }

    fn ensure_class_registered(hinst: HINSTANCE) {
        REGISTER_CLASS.call_once(|| unsafe {
            let class_name: Vec<u16> = "NervVideoHost\0".encode_utf16().collect();
            let brush = GetStockObject(BLACK_BRUSH) as HBRUSH;
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(video_host_wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: brush,
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            RegisterClassExW(&wc);
        });
    }

    unsafe extern "system" fn video_host_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_NCHITTEST {
            let parent = GetParent(hwnd);
            if !parent.is_null() {
                let parent_i = parent as isize;
                if !window_chrome::is_fullscreen_or_maximized(parent_i) {
                    let x = (lparam as u32 & 0xFFFF) as i16 as i32;
                    let y = ((lparam as u32 >> 16) & 0xFFFF) as i16 as i32;
                    let mut rect = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    if GetWindowRect(parent, &mut rect) != 0 {
                        let border =
                            ((6.0 * window_chrome::dpi_scale_for_hwnd(parent_i)).round() as i32)
                                .max(4);
                        if x < rect.left + border
                            || x >= rect.right - border
                            || y < rect.top + border
                            || y >= rect.bottom - border
                        {
                            return HTTRANSPARENT as LRESULT;
                        }
                    }
                }
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    fn create_child_on_current_thread(parent_hwnd: isize) -> Result<isize, String> {
        unsafe {
            let h_parent = parent_hwnd as HWND;
            let hinst = GetWindowLongPtrW(h_parent, GWLP_HINSTANCE) as HINSTANCE;
            ensure_class_registered(hinst);

            let mut client = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let _ = GetClientRect(h_parent, &mut client);
            let w = (client.right - client.left).max(1);
            let h = (client.bottom - client.top).max(1);

            let class_name: Vec<u16> = "NervVideoHost\0".encode_utf16().collect();
            let title: Vec<u16> = "\0".encode_utf16().collect();
            let hwnd = CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                0,
                0,
                w,
                h,
                h_parent,
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Err("创建 Win32 视频宿主子窗口失败".to_string());
            }
            Ok(hwnd as isize)
        }
    }

    fn pump_thread_slot() -> &'static Mutex<Option<u32>> {
        PUMP_THREAD_ID.get_or_init(|| Mutex::new(None))
    }

    fn get_or_spawn_pump_thread() -> u32 {
        let mut guard = pump_thread_slot().lock().unwrap();
        if let Some(tid) = *guard {
            return tid;
        }
        let (tx, rx) = mpsc::channel::<u32>();
        std::thread::Builder::new()
            .name("nerv-win32-video-host".to_string())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                let mut msg: MSG = std::mem::zeroed();
                let _ = PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, 0);
                let _ = tx.send(tid);
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    if msg.hwnd.is_null() && msg.message == WM_CREATE_HOST {
                        let req = Box::from_raw(msg.lParam as *mut CreateHostReq);
                        let res = create_child_on_current_thread(req.parent_hwnd);
                        let _ = req.reply.send(res);
                        continue;
                    }
                    if msg.hwnd.is_null() && msg.message == WM_DESTROY_HOST {
                        let req = Box::from_raw(msg.lParam as *mut DestroyHostReq);
                        if req.video_hwnd != 0 && IsWindow(req.video_hwnd as HWND) != 0 {
                            let _ = DestroyWindow(req.video_hwnd as HWND);
                        }
                        let _ = req.reply.send(());
                        continue;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if let Ok(mut slot) = pump_thread_slot().lock() {
                    if *slot == Some(tid) {
                        *slot = None;
                    }
                }
            })
            .expect("spawn win32 video host thread");
        let tid = rx.recv().expect("win32 video host thread id");
        *guard = Some(tid);
        tid
    }

    pub struct VideoHost {
        main_hwnd: isize,
        video_hwnd: isize,
        added_clip_children: bool,
        owning_tid: u32,
    }

    impl VideoHost {
        pub fn create(main_hwnd: isize) -> Result<Self, String> {
            if main_hwnd == 0 {
                return Err("无效的主窗口句柄".to_string());
            }

            let added_clip_children = unsafe {
                let h_main = main_hwnd as HWND;
                let style = GetWindowLongPtrW(h_main, GWL_STYLE) as u32;
                if (style & WS_CLIPCHILDREN) == 0 {
                    SetWindowLongPtrW(h_main, GWL_STYLE, (style | WS_CLIPCHILDREN) as isize);
                    let _ = SetWindowPos(
                        h_main,
                        std::ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                    true
                } else {
                    false
                }
            };

            let parent_tid = unsafe { GetWindowThreadProcessId(main_hwnd as HWND, std::ptr::null_mut()) };
            let cur_tid = unsafe { GetCurrentThreadId() };

            let (video_hwnd, owning_tid) = if parent_tid == cur_tid {
                (create_child_on_current_thread(main_hwnd)?, cur_tid)
            } else {
                let pump_tid = get_or_spawn_pump_thread();
                let (reply_tx, reply_rx) = mpsc::channel();
                let req = Box::into_raw(Box::new(CreateHostReq {
                    parent_hwnd: main_hwnd,
                    reply: reply_tx,
                }));
                let posted = unsafe {
                    PostThreadMessageW(pump_tid, WM_CREATE_HOST, 0, req as LPARAM)
                };
                if posted == 0 {
                    unsafe { drop(Box::from_raw(req)) };
                    if added_clip_children {
                        restore_clip_children(main_hwnd);
                    }
                    return Err("向 Win32 视频宿主线程投递创建消息失败".to_string());
                }
                match reply_rx.recv() {
                    Ok(Ok(vh)) => (vh, pump_tid),
                    Ok(Err(e)) => {
                        if added_clip_children {
                            restore_clip_children(main_hwnd);
                        }
                        return Err(e);
                    }
                    Err(_) => {
                        if added_clip_children {
                            restore_clip_children(main_hwnd);
                        }
                        return Err("等待 Win32 视频宿主窗口创建失败".to_string());
                    }
                }
            };

            window_chrome::register_video_hwnd(main_hwnd, video_hwnd);
            resize_to_parent(main_hwnd, video_hwnd);

            Ok(Self {
                main_hwnd,
                video_hwnd,
                added_clip_children,
                owning_tid,
            })
        }

        pub fn hwnd(&self) -> isize {
            self.video_hwnd
        }

        pub fn main_hwnd(&self) -> isize {
            self.main_hwnd
        }
    }

    fn restore_clip_children(main_hwnd: isize) {
        if main_hwnd == 0 {
            return;
        }
        unsafe {
            let h_main = main_hwnd as HWND;
            let style = GetWindowLongPtrW(h_main, GWL_STYLE) as u32;
            if (style & WS_CLIPCHILDREN) != 0 {
                SetWindowLongPtrW(h_main, GWL_STYLE, (style & !WS_CLIPCHILDREN) as isize);
                let _ = SetWindowPos(
                    h_main,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }

    impl Drop for VideoHost {
        fn drop(&mut self) {
            window_chrome::register_video_hwnd(self.main_hwnd, 0);
            let main_alive = self.main_hwnd != 0 && unsafe { IsWindow(self.main_hwnd as HWND) != 0 };
            if self.video_hwnd != 0 {
                let cur_tid = unsafe { GetCurrentThreadId() };
                let video_alive = unsafe { IsWindow(self.video_hwnd as HWND) != 0 };
                if !main_alive {
                    // Main window is already gone (app shutdown). Never block on cross-thread
                    // SendMessage/recv; ask pump thread to destroy & quit cleanly if still alive.
                    if cur_tid == self.owning_tid {
                        if video_alive {
                            unsafe {
                                let _ = DestroyWindow(self.video_hwnd as HWND);
                            }
                        }
                    } else {
                        if let Ok(mut slot) = pump_thread_slot().lock() {
                            if *slot == Some(self.owning_tid) {
                                *slot = None;
                            }
                        }
                        if video_alive {
                            let (reply_tx, _reply_rx) = mpsc::channel();
                            let req = Box::into_raw(Box::new(DestroyHostReq {
                                video_hwnd: self.video_hwnd,
                                reply: reply_tx,
                            }));
                            let posted = unsafe {
                                PostThreadMessageW(
                                    self.owning_tid,
                                    WM_DESTROY_HOST,
                                    0,
                                    req as LPARAM,
                                )
                            };
                            if posted == 0 {
                                unsafe { drop(Box::from_raw(req)) };
                            }
                        }
                        unsafe {
                            let _ = PostThreadMessageW(self.owning_tid, WM_QUIT, 0, 0);
                        }
                    }
                } else if cur_tid == self.owning_tid {
                    if video_alive {
                        unsafe {
                            let _ = DestroyWindow(self.video_hwnd as HWND);
                        }
                    }
                } else if video_alive {
                    let (reply_tx, reply_rx) = mpsc::channel();
                    let req = Box::into_raw(Box::new(DestroyHostReq {
                        video_hwnd: self.video_hwnd,
                        reply: reply_tx,
                    }));
                    let posted = unsafe {
                        PostThreadMessageW(self.owning_tid, WM_DESTROY_HOST, 0, req as LPARAM)
                    };
                    if posted == 0 {
                        unsafe {
                            drop(Box::from_raw(req));
                            let _ = DestroyWindow(self.video_hwnd as HWND);
                        }
                    } else if reply_rx.recv_timeout(Duration::from_millis(200)).is_err() {
                        if let Ok(mut slot) = pump_thread_slot().lock() {
                            if *slot == Some(self.owning_tid) {
                                *slot = None;
                            }
                        }
                        unsafe {
                            let _ = PostThreadMessageW(self.owning_tid, WM_QUIT, 0, 0);
                        }
                    }
                }
                self.video_hwnd = 0;
            }
            if self.added_clip_children && main_alive {
                restore_clip_children(self.main_hwnd);
            }
        }
    }

    pub fn resize_to_parent(main_hwnd: isize, video_hwnd: isize) {
        if main_hwnd == 0 || video_hwnd == 0 {
            return;
        }
        unsafe {
            let mut client = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetClientRect(main_hwnd as HWND, &mut client) == 0 {
                return;
            }
            let w = (client.right - client.left).max(1);
            let h = (client.bottom - client.top).max(1);
            let _ = SetWindowPos(
                video_hwnd as HWND,
                std::ptr::null_mut(),
                0,
                0,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS,
            );
        }
    }

    pub fn set_visible(video_hwnd: isize, visible: bool) {
        if video_hwnd == 0 {
            return;
        }
        unsafe {
            let _ = ShowWindow(
                video_hwnd as HWND,
                if visible { SW_SHOWNA } else { SW_HIDE },
            );
        }
    }
}

#[cfg(windows)]
pub use imp::{resize_to_parent, set_visible, VideoHost};

#[cfg(not(windows))]
pub struct VideoHost;

#[cfg(not(windows))]
impl VideoHost {
    pub fn create(_main_hwnd: isize) -> Result<Self, String> {
        Err("仅支持 Windows Win32 视频宿主".to_string())
    }
    pub fn hwnd(&self) -> isize {
        0
    }
    pub fn main_hwnd(&self) -> isize {
        0
    }
}

#[cfg(not(windows))]
pub fn resize_to_parent(_main_hwnd: isize, _video_hwnd: isize) {}

#[cfg(not(windows))]
pub fn set_visible(_video_hwnd: isize, _visible: bool) {}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::win32::window_chrome;
    use std::ptr;
    use std::sync::Once;
    use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, RegisterClassExW,
        SendMessageW, GWL_EXSTYLE, GWL_STYLE, WM_NCHITTEST, WNDCLASSEXW, WS_CLIPCHILDREN,
        WS_EX_NOPARENTNOTIFY, WS_OVERLAPPEDWINDOW,
    };

    static TEST_HOST_CLASS_ONCE: Once = Once::new();

    unsafe extern "system" fn dummy_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wp, lp)
    }

    fn ensure_test_parent_class(class_name: &[u16], hinst: HINSTANCE) {
        TEST_HOST_CLASS_ONCE.call_once(|| unsafe {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(dummy_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: ptr::null_mut(),
                hCursor: ptr::null_mut(),
                hbrBackground: ptr::null_mut(),
                lpszMenuName: ptr::null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: ptr::null_mut(),
            };
            RegisterClassExW(&wc);
        });
    }

    #[test]
    fn video_host_lifecycle_toggles_ws_clipchildren_cleanly() {
        let class_name: Vec<u16> = "NervTestVideoParent\0".encode_utf16().collect();
        unsafe {
            let hinst: HINSTANCE = ptr::null_mut();
            ensure_test_parent_class(&class_name, hinst);

            let main_hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                50,
                50,
                640,
                360,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            assert!(!main_hwnd.is_null());
            let main_i = main_hwnd as isize;
            window_chrome::install_chrome(main_i).unwrap();

            let style_before = GetWindowLongPtrW(main_hwnd, GWL_STYLE) as u32;
            assert_eq!(style_before & WS_CLIPCHILDREN, 0);

            {
                let vh = VideoHost::create(main_i).expect("create VideoHost");
                assert_ne!(vh.hwnd(), 0);
                let ex = GetWindowLongPtrW(vh.hwnd() as HWND, GWL_EXSTYLE) as u32;
                assert_ne!(
                    ex & WS_EX_NOPARENTNOTIFY,
                    0,
                    "video_hwnd must have WS_EX_NOPARENTNOTIFY"
                );
                let style_active = GetWindowLongPtrW(main_hwnd, GWL_STYLE) as u32;
                assert_ne!(style_active & WS_CLIPCHILDREN, 0);
                let prect = window_chrome::get_window_rect(main_i);
                let lp_edge = ((prect[1] + 2) << 16) | ((prect[0] + 2) & 0xFFFF);
                assert_eq!(
                    SendMessageW(vh.hwnd() as HWND, WM_NCHITTEST, 0, lp_edge as LPARAM),
                    -1,
                    "video_hwnd outer border must return HTTRANSPARENT"
                );
                let vrect = window_chrome::get_window_rect(vh.hwnd());
                assert!(vrect[2] > 0 && vrect[3] > 0);
                set_visible(vh.hwnd(), false);
                set_visible(vh.hwnd(), true);
                resize_to_parent(main_i, vh.hwnd());
            }

            let style_after = GetWindowLongPtrW(main_hwnd, GWL_STYLE) as u32;
            assert_eq!(
                style_after & WS_CLIPCHILDREN,
                0,
                "WS_CLIPCHILDREN must be restored on VideoHost drop"
            );
            DestroyWindow(main_hwnd);
        }
    }

    #[test]
    fn video_host_drop_after_parent_destroy_does_not_deadlock() {
        let class_name: Vec<u16> = "NervTestVideoParent\0".encode_utf16().collect();
        unsafe {
            let hinst: HINSTANCE = ptr::null_mut();
            ensure_test_parent_class(&class_name, hinst);
            let main_hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                50,
                50,
                640,
                360,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            assert!(!main_hwnd.is_null());
            let vh = VideoHost::create(main_hwnd as isize).expect("create VideoHost");
            DestroyWindow(main_hwnd);
            drop(vh);
        }
    }
}

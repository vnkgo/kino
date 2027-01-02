use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowPlacement,
        GetWindowRect, IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW,
        SetForegroundWindow, SetWindowLongPtrW, SetWindowPlacement, SetWindowPos, ShowWindow,
        GWL_EXSTYLE, GWL_STYLE, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT,
        HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, MINMAXINFO,
        NCCALCSIZE_PARAMS, SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE,
        SW_RESTORE, SW_SHOWNA, WINDOWPLACEMENT, WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_LBUTTONUP,
        WM_MOVE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_SIZE,
        WM_WINDOWPOSCHANGED, WS_CAPTION, WS_EX_TOPMOST, WS_MAXIMIZE, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_THICKFRAME,
    };

    const SUBCLASS_ID: usize = 0x4E45_5256; // "NERV"

    pub struct ChromeState {
        pub video_hwnd: AtomicIsize,
        pub overlay_hwnd: AtomicIsize,
        pub is_fullscreen: AtomicBool,
        pub is_pip: AtomicBool,
        pub is_topmost: AtomicBool,
        pub dragging_from_overlay: AtomicBool,
        saved_placement: Mutex<Option<WINDOWPLACEMENT>>,
        saved_pip_rect: Mutex<Option<RECT>>,
        saved_pip_was_topmost: AtomicBool,
    }

    impl ChromeState {
        fn new() -> Self {
            Self {
                video_hwnd: AtomicIsize::new(0),
                overlay_hwnd: AtomicIsize::new(0),
                is_fullscreen: AtomicBool::new(false),
                is_pip: AtomicBool::new(false),
                is_topmost: AtomicBool::new(false),
                dragging_from_overlay: AtomicBool::new(false),
                saved_placement: Mutex::new(None),
                saved_pip_rect: Mutex::new(None),
                saved_pip_was_topmost: AtomicBool::new(false),
            }
        }
    }

    static STATES: OnceLock<Mutex<HashMap<isize, Arc<ChromeState>>>> = OnceLock::new();

    fn states_map() -> &'static Mutex<HashMap<isize, Arc<ChromeState>>> {
        STATES.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub fn dpi_scale_for_hwnd(hwnd: isize) -> f32 {
        unsafe {
            let dpi = GetDpiForWindow(hwnd as HWND);
            if dpi == 0 {
                1.0
            } else {
                dpi as f32 / 96.0
            }
        }
    }

    pub fn is_fullscreen_or_maximized(hwnd: isize) -> bool {
        unsafe {
            if IsZoomed(hwnd as HWND) != 0 {
                return true;
            }
        }
        if let Ok(map) = states_map().lock() {
            if let Some(st) = map.get(&hwnd) {
                return st.is_fullscreen.load(Ordering::Relaxed);
            }
        }
        false
    }

    fn apply_rounded_corners(hwnd: HWND, round: bool) {
        unsafe {
            let pref = if round { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                &pref as *const _ as *const _,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }

    #[repr(C)]
    struct ChildResizeTarget {
        w: i32,
        h: i32,
    }

    unsafe extern "system" fn sync_video_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let target = &*(lparam as *const ChildResizeTarget);
        let mut cr = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetClientRect(hwnd, &mut cr) != 0 {
            let cw = cr.right - cr.left;
            let ch = cr.bottom - cr.top;
            if cw != target.w || ch != target.h {
                let _ = SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    target.w,
                    target.h,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS,
                );
            }
        }
        1
    }

    pub fn get_client_screen_rect(hwnd: isize) -> Option<[i32; 4]> {
        if hwnd == 0 {
            return None;
        }
        unsafe {
            let h = hwnd as HWND;
            if IsWindow(h) == 0 || IsIconic(h) != 0 || IsWindowVisible(h) == 0 {
                return None;
            }
            let mut client = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetClientRect(h, &mut client) == 0 {
                return None;
            }
            let w = client.right - client.left;
            let h_px = client.bottom - client.top;
            if w <= 0 || h_px <= 0 {
                return None;
            }
            let mut top_left = POINT { x: 0, y: 0 };
            if ClientToScreen(h, &mut top_left) == 0 {
                return None;
            }
            Some([top_left.x, top_left.y, w, h_px])
        }
    }

    pub fn sync_children(main_hwnd: isize, video_hwnd: isize, overlay_hwnd: isize) {
        if main_hwnd == 0 {
            return;
        }
        unsafe {
            let h_main = main_hwnd as HWND;
            if IsWindow(h_main) == 0 {
                return;
            }
            let minimized = IsIconic(h_main) != 0;

            let mut client = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetClientRect(h_main, &mut client) == 0 {
                return;
            }
            let w = (client.right - client.left).max(0);
            let h = (client.bottom - client.top).max(0);
            let mut top_left = POINT { x: 0, y: 0 };
            let have_origin = ClientToScreen(h_main, &mut top_left) != 0;

            if video_hwnd != 0 && IsWindow(video_hwnd as HWND) != 0 {
                let h_vid = video_hwnd as HWND;
                if minimized || w == 0 || h == 0 {
                    if IsWindowVisible(h_vid) != 0 {
                        let _ = ShowWindow(h_vid, SW_HIDE);
                    }
                } else {
                    if IsWindowVisible(h_vid) == 0 {
                        let _ = ShowWindow(h_vid, SW_SHOWNA);
                    }
                    let mut vwr = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    let needs_resize = if GetWindowRect(h_vid, &mut vwr) != 0 && have_origin {
                        vwr.left != top_left.x
                            || vwr.top != top_left.y
                            || (vwr.right - vwr.left) != w
                            || (vwr.bottom - vwr.top) != h
                    } else {
                        true
                    };
                    if needs_resize {
                        let _ = SetWindowPos(
                            h_vid,
                            std::ptr::null_mut(),
                            0,
                            0,
                            w,
                            h,
                            SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS,
                        );
                    }
                    // Also keep mpv's own inner child window aligned if it lagged behind video_hwnd.
                    let target = ChildResizeTarget { w, h };
                    let _ = EnumChildWindows(
                        h_vid,
                        Some(sync_video_child_proc),
                        &target as *const ChildResizeTarget as LPARAM,
                    );
                }
            }

            if overlay_hwnd != 0 && IsWindow(overlay_hwnd as HWND) != 0 {
                let h_ov = overlay_hwnd as HWND;
                if minimized || w == 0 || h == 0 {
                    if IsWindowVisible(h_ov) != 0 {
                        let _ = ShowWindow(h_ov, SW_HIDE);
                    }
                } else if have_origin {
                    if IsWindowVisible(h_ov) == 0 {
                        let _ = ShowWindow(h_ov, SW_SHOWNA);
                    }
                    let mut owr = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    let needs_sync = if GetWindowRect(h_ov, &mut owr) != 0 {
                        owr.left != top_left.x
                            || owr.top != top_left.y
                            || (owr.right - owr.left) != w
                            || (owr.bottom - owr.top) != h
                    } else {
                        true
                    };
                    if needs_sync {
                        let _ = SetWindowPos(
                            h_ov,
                            std::ptr::null_mut(),
                            top_left.x,
                            top_left.y,
                            w,
                            h,
                            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                        );
                    }
                }
            }
        }
    }

    unsafe extern "system" fn chrome_subclass_proc(
        hwnd: HWND,
        umsg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        uidsubclass: usize,
        dwrefdata: usize,
    ) -> LRESULT {
        let state_ptr = dwrefdata as *mut ChromeState;
        if state_ptr.is_null() {
            return DefSubclassProc(hwnd, umsg, wparam, lparam);
        }
        let state = &*state_ptr;
        let main_isize = hwnd as isize;

        match umsg {
            WM_NCCALCSIZE => {
                if wparam != 0 && lparam != 0 {
                    let params = &mut *(lparam as *mut NCCALCSIZE_PARAMS);
                    let is_fs = state.is_fullscreen.load(Ordering::Relaxed);
                    if !is_fs && IsZoomed(hwnd) != 0 {
                        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                        let mut mi: MONITORINFO = std::mem::zeroed();
                        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                        if GetMonitorInfoW(hmon, &mut mi) != 0 {
                            params.rgrc[0] = mi.rcWork;
                        }
                    }
                    return 0;
                }
                DefSubclassProc(hwnd, umsg, wparam, lparam)
            }
            WM_GETMINMAXINFO => {
                let res = DefSubclassProc(hwnd, umsg, wparam, lparam);
                if !state.is_fullscreen.load(Ordering::Relaxed) && lparam != 0 {
                    let mmi = &mut *(lparam as *mut MINMAXINFO);
                    let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut mi: MONITORINFO = std::mem::zeroed();
                    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                    if GetMonitorInfoW(hmon, &mut mi) != 0 {
                        mmi.ptMaxPosition.x = mi.rcWork.left - mi.rcMonitor.left;
                        mmi.ptMaxPosition.y = mi.rcWork.top - mi.rcMonitor.top;
                        mmi.ptMaxSize.x = mi.rcWork.right - mi.rcWork.left;
                        mmi.ptMaxSize.y = mi.rcWork.bottom - mi.rcWork.top;
                    }
                    if state.is_pip.load(Ordering::Relaxed) {
                        let scale = dpi_scale_for_hwnd(main_isize);
                        mmi.ptMinTrackSize.x = (320.0 * scale).round() as i32;
                        mmi.ptMinTrackSize.y = (180.0 * scale).round() as i32;
                    }
                }
                res
            }
            WM_NCHITTEST => {
                if IsZoomed(hwnd) != 0 || state.is_fullscreen.load(Ordering::Relaxed) {
                    return HTCLIENT as LRESULT;
                }
                let x = (lparam as u32 & 0xFFFF) as i16 as i32;
                let y = ((lparam as u32 >> 16) & 0xFFFF) as i16 as i32;
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(hwnd, &mut rect) == 0 {
                    return DefSubclassProc(hwnd, umsg, wparam, lparam);
                }
                let border = ((6.0 * dpi_scale_for_hwnd(main_isize)).round() as i32).max(4);
                let left = x >= rect.left && x < rect.left + border;
                let right = x < rect.right && x >= rect.right - border;
                let top = y >= rect.top && y < rect.top + border;
                let bottom = y < rect.bottom && y >= rect.bottom - border;

                let hit = match (left, right, top, bottom) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, _, _, _) => HTLEFT,
                    (_, true, _, _) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (_, _, _, true) => HTBOTTOM,
                    _ => HTCLIENT,
                };
                hit as LRESULT
            }
            WM_WINDOWPOSCHANGED | WM_SIZE | WM_MOVE => {
                let res = DefSubclassProc(hwnd, umsg, wparam, lparam);
                let vid = state.video_hwnd.load(Ordering::Relaxed);
                let ov = state.overlay_hwnd.load(Ordering::Relaxed);
                if vid != 0 || ov != 0 {
                    sync_children(main_isize, vid, ov);
                }
                res
            }
            WM_EXITSIZEMOVE => {
                let res = DefSubclassProc(hwnd, umsg, wparam, lparam);
                if state.dragging_from_overlay.swap(false, Ordering::AcqRel) {
                    let ov = state.overlay_hwnd.load(Ordering::Acquire);
                    if ov != 0 && IsWindow(ov as HWND) != 0 {
                        let _ = PostMessageW(ov as HWND, WM_LBUTTONUP, 0, 0);
                    }
                }
                res
            }
            WM_NCDESTROY => {
                if let Ok(mut map) = states_map().lock() {
                    map.remove(&main_isize);
                }
                let _ = RemoveWindowSubclass(hwnd, Some(chrome_subclass_proc), uidsubclass);
                let res = DefSubclassProc(hwnd, umsg, wparam, lparam);
                drop(Arc::from_raw(state_ptr));
                res
            }
            _ => DefSubclassProc(hwnd, umsg, wparam, lparam),
        }
    }

    pub fn install_chrome(hwnd: isize) -> Result<(), String> {
        if hwnd == 0 {
            return Err("无效的窗口句柄".to_string());
        }
        {
            let map = states_map().lock().map_err(|_| "窗口状态锁异常".to_string())?;
            if map.contains_key(&hwnd) {
                return Ok(());
            }
        }
        unsafe {
            let h = hwnd as HWND;
            let cur_style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
            let new_style = (cur_style & !WS_CAPTION) | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX;
            if new_style != cur_style {
                SetWindowLongPtrW(h, GWL_STYLE, new_style as isize);
                let _ = SetWindowPos(
                    h,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
            apply_rounded_corners(h, true);

            let arc_state = Arc::new(ChromeState::new());
            let raw_ptr = Arc::into_raw(arc_state.clone());
            if SetWindowSubclass(h, Some(chrome_subclass_proc), SUBCLASS_ID, raw_ptr as usize) == 0 {
                drop(Arc::from_raw(raw_ptr));
                return Err("安装主窗口 Win32 Subclass 失败".to_string());
            }
            if let Ok(mut map) = states_map().lock() {
                map.insert(hwnd, arc_state);
            }
        }
        Ok(())
    }

    pub fn register_video_hwnd(main_hwnd: isize, video_hwnd: isize) {
        if let Ok(map) = states_map().lock() {
            if let Some(st) = map.get(&main_hwnd) {
                st.video_hwnd.store(video_hwnd, Ordering::Release);
            }
        }
    }

    pub fn unregister_video_hwnd(main_hwnd: isize, expected_video_hwnd: isize) {
        if expected_video_hwnd == 0 {
            return;
        }
        if let Ok(map) = states_map().lock() {
            if let Some(st) = map.get(&main_hwnd) {
                let _ = st.video_hwnd.compare_exchange(
                    expected_video_hwnd,
                    0,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }
        }
    }

    pub fn ensure_theater_sync(main_hwnd: isize, video_hwnd: isize, overlay_hwnd: isize) {
        if main_hwnd == 0 {
            return;
        }
        let (eff_vid, eff_ov) = if let Ok(map) = states_map().lock() {
            if let Some(st) = map.get(&main_hwnd) {
                if video_hwnd != 0 {
                    st.video_hwnd.store(video_hwnd, Ordering::Release);
                }
                if overlay_hwnd != 0 {
                    st.overlay_hwnd.store(overlay_hwnd, Ordering::Release);
                }
                (
                    if video_hwnd != 0 {
                        video_hwnd
                    } else {
                        st.video_hwnd.load(Ordering::Acquire)
                    },
                    if overlay_hwnd != 0 {
                        overlay_hwnd
                    } else {
                        st.overlay_hwnd.load(Ordering::Acquire)
                    },
                )
            } else {
                (video_hwnd, overlay_hwnd)
            }
        } else {
            (video_hwnd, overlay_hwnd)
        };
        if eff_vid != 0 || eff_ov != 0 {
            sync_children(main_hwnd, eff_vid, eff_ov);
        }
    }

    pub fn register_overlay_hwnd(main_hwnd: isize, overlay_hwnd: isize) {
        if let Ok(map) = states_map().lock() {
            if let Some(st) = map.get(&main_hwnd) {
                st.overlay_hwnd.store(overlay_hwnd, Ordering::Relaxed);
                let vid = st.video_hwnd.load(Ordering::Relaxed);
                if overlay_hwnd != 0 {
                    sync_children(main_hwnd, vid, overlay_hwnd);
                }
            }
        }
    }

    pub fn minimize(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        unsafe {
            let _ = ShowWindow(hwnd as HWND, SW_MINIMIZE);
        }
    }

    pub fn start_window_drag(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        if let Ok(map) = states_map().lock() {
            if let Some(st) = map.get(&hwnd) {
                if st.is_fullscreen.load(Ordering::Acquire) {
                    return;
                }
                if st.overlay_hwnd.load(Ordering::Acquire) != 0 {
                    st.dragging_from_overlay.store(true, Ordering::Release);
                }
            }
        }
        unsafe {
            let h = hwnd as HWND;
            if IsWindow(h) == 0 {
                return;
            }
            let mut pt = POINT { x: 0, y: 0 };
            let _ = GetCursorPos(&mut pt);
            let lparam = (((pt.y as i16 as u16 as u32) << 16)
                | (pt.x as i16 as u16 as u32)) as isize;
            let _ = ReleaseCapture();
            let _ = PostMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, lparam);
        }
    }

    pub fn is_maximized(hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        unsafe { IsZoomed(hwnd as HWND) != 0 }
    }

    pub fn toggle_maximize(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        unsafe {
            let h = hwnd as HWND;
            if IsZoomed(h) != 0 {
                let _ = ShowWindow(h, SW_RESTORE);
            } else {
                let _ = ShowWindow(h, SW_MAXIMIZE);
            }
        }
    }

    pub fn set_fullscreen(hwnd: isize, enable: bool) {
        if hwnd == 0 {
            return;
        }
        let state_arc = states_map().lock().ok().and_then(|m| m.get(&hwnd).cloned());
        unsafe {
            let h = hwnd as HWND;
            if enable {
                if let Some(ref st) = state_arc {
                    if st.is_fullscreen.swap(true, Ordering::Relaxed) {
                        return;
                    }
                    let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
                    wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
                    if GetWindowPlacement(h, &mut wp) != 0 {
                        if let Ok(mut g) = st.saved_placement.lock() {
                            *g = Some(wp);
                        }
                    }
                }
                let hmon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
                let mut mi: MONITORINFO = std::mem::zeroed();
                mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(hmon, &mut mi) != 0 {
                    let cur_style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
                    SetWindowLongPtrW(
                        h,
                        GWL_STYLE,
                        (cur_style & !(WS_THICKFRAME | WS_MAXIMIZE)) as isize,
                    );
                    apply_rounded_corners(h, false);
                    let _ = SetWindowPos(
                        h,
                        std::ptr::null_mut(),
                        mi.rcMonitor.left,
                        mi.rcMonitor.top,
                        mi.rcMonitor.right - mi.rcMonitor.left,
                        mi.rcMonitor.bottom - mi.rcMonitor.top,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
                if let Some(ref st) = state_arc {
                    let vid = st.video_hwnd.load(Ordering::Acquire);
                    let ov = st.overlay_hwnd.load(Ordering::Acquire);
                    if vid != 0 || ov != 0 {
                        sync_children(hwnd, vid, ov);
                    }
                }
            } else {
                let cur_style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
                SetWindowLongPtrW(
                    h,
                    GWL_STYLE,
                    ((cur_style & !WS_CAPTION) | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX)
                        as isize,
                );
                apply_rounded_corners(h, true);
                if let Some(ref st) = state_arc {
                    st.is_fullscreen.store(false, Ordering::Relaxed);
                    let wp_opt = st.saved_placement.lock().ok().and_then(|mut g| g.take());
                    if let Some(wp) = wp_opt {
                        let _ = SetWindowPlacement(h, &wp);
                    }
                }
                let _ = SetWindowPos(
                    h,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                if let Some(ref st) = state_arc {
                    let vid = st.video_hwnd.load(Ordering::Acquire);
                    let ov = st.overlay_hwnd.load(Ordering::Acquire);
                    if vid != 0 || ov != 0 {
                        sync_children(hwnd, vid, ov);
                    }
                }
            }
        }
    }

    pub fn set_always_on_top(hwnd: isize, enable: bool) {
        if hwnd == 0 {
            return;
        }
        if let Ok(map) = states_map().lock() {
            if let Some(st) = map.get(&hwnd) {
                st.is_topmost.store(enable, Ordering::Relaxed);
            }
        }
        unsafe {
            let insert_after = if enable { HWND_TOPMOST } else { HWND_NOTOPMOST };
            let _ = SetWindowPos(
                hwnd as HWND,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub fn set_pip(hwnd: isize, enable: bool) {
        if hwnd == 0 {
            return;
        }
        let state_arc = states_map().lock().ok().and_then(|m| m.get(&hwnd).cloned());
        unsafe {
            let h = hwnd as HWND;
            if enable {
                if IsZoomed(h) != 0 {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let mut prev_rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                let got_rect = GetWindowRect(h, &mut prev_rect) != 0;
                let was_topmost = (GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST) != 0;
                if let Some(ref st) = state_arc {
                    if st.is_pip.swap(true, Ordering::Relaxed) {
                        return;
                    }
                    st.is_fullscreen.store(false, Ordering::Relaxed);
                    st.saved_pip_was_topmost
                        .store(was_topmost, Ordering::Relaxed);
                    if got_rect {
                        if let Ok(mut g) = st.saved_pip_rect.lock() {
                            *g = Some(prev_rect);
                        }
                    }
                }
                let scale = dpi_scale_for_hwnd(hwnd);
                let pip_w = (440.0 * scale).round() as i32;
                let pip_h = (248.0 * scale).round() as i32;
                let hmon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
                let mut mi: MONITORINFO = std::mem::zeroed();
                mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                let (x, y) = if GetMonitorInfoW(hmon, &mut mi) != 0 {
                    let margin = (24.0 * scale).round() as i32;
                    (
                        (mi.rcWork.right - pip_w - margin).max(mi.rcWork.left),
                        (mi.rcWork.bottom - pip_h - margin).max(mi.rcWork.top),
                    )
                } else {
                    (prev_rect.left, prev_rect.top)
                };
                let _ = SetWindowPos(h, HWND_TOPMOST, x, y, pip_w, pip_h, SWP_NOACTIVATE);
            } else if let Some(ref st) = state_arc {
                if !st.is_pip.swap(false, Ordering::Relaxed) {
                    return;
                }
                let was_topmost = st.saved_pip_was_topmost.load(Ordering::Relaxed);
                let insert_after = if was_topmost {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                if let Some(r) = st.saved_pip_rect.lock().ok().and_then(|mut g| g.take()) {
                    let _ = SetWindowPos(
                        h,
                        insert_after,
                        r.left,
                        r.top,
                        (r.right - r.left).max(320),
                        (r.bottom - r.top).max(180),
                        SWP_NOACTIVATE,
                    );
                } else {
                    let _ = SetWindowPos(
                        h,
                        insert_after,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }

    pub fn focus_window(hwnd: isize) {
        if hwnd != 0 {
            unsafe {
                let _ = SetForegroundWindow(hwnd as HWND);
            }
        }
    }

    /// Returns `[x, y, width, height]` in screen pixels.
    pub fn get_window_rect(hwnd: isize) -> [i32; 4] {
        if hwnd == 0 {
            return [0, 0, 0, 0];
        }
        unsafe {
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd as HWND, &mut r) == 0 {
                return [0, 0, 0, 0];
            }
            [
                r.left,
                r.top,
                (r.right - r.left).max(0),
                (r.bottom - r.top).max(0),
            ]
        }
    }
}

pub fn extract_hwnd(source: &impl HasWindowHandle) -> Option<isize> {
    let wh = source.window_handle().ok()?;
    match wh.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

pub fn install_chrome(hwnd: isize) -> Result<(), String> {
    #[cfg(windows)]
    {
        imp::install_chrome(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        Ok(())
    }
}

pub fn dpi_scale_for_hwnd(hwnd: isize) -> f32 {
    #[cfg(windows)]
    {
        imp::dpi_scale_for_hwnd(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        1.0
    }
}

pub fn is_fullscreen_or_maximized(hwnd: isize) -> bool {
    #[cfg(windows)]
    {
        imp::is_fullscreen_or_maximized(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

pub fn register_video_hwnd(main_hwnd: isize, video_hwnd: isize) {
    #[cfg(windows)]
    imp::register_video_hwnd(main_hwnd, video_hwnd);
    #[cfg(not(windows))]
    let _ = (main_hwnd, video_hwnd);
}

pub fn unregister_video_hwnd(main_hwnd: isize, expected_video_hwnd: isize) {
    #[cfg(windows)]
    imp::unregister_video_hwnd(main_hwnd, expected_video_hwnd);
    #[cfg(not(windows))]
    let _ = (main_hwnd, expected_video_hwnd);
}

pub fn ensure_theater_sync(main_hwnd: isize, video_hwnd: isize, overlay_hwnd: isize) {
    #[cfg(windows)]
    imp::ensure_theater_sync(main_hwnd, video_hwnd, overlay_hwnd);
    #[cfg(not(windows))]
    let _ = (main_hwnd, video_hwnd, overlay_hwnd);
}

pub fn start_window_drag(hwnd: isize) {
    #[cfg(windows)]
    imp::start_window_drag(hwnd);
    #[cfg(not(windows))]
    let _ = hwnd;
}

pub fn get_client_screen_rect(hwnd: isize) -> Option<[i32; 4]> {
    #[cfg(windows)]
    {
        imp::get_client_screen_rect(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        None
    }
}

pub fn register_overlay_hwnd(main_hwnd: isize, overlay_hwnd: isize) {
    #[cfg(windows)]
    imp::register_overlay_hwnd(main_hwnd, overlay_hwnd);
    #[cfg(not(windows))]
    let _ = (main_hwnd, overlay_hwnd);
}

pub fn sync_children(main_hwnd: isize, video_hwnd: isize, overlay_hwnd: isize) {
    #[cfg(windows)]
    imp::sync_children(main_hwnd, video_hwnd, overlay_hwnd);
    #[cfg(not(windows))]
    let _ = (main_hwnd, video_hwnd, overlay_hwnd);
}

pub fn minimize(hwnd: isize) {
    #[cfg(windows)]
    imp::minimize(hwnd);
    #[cfg(not(windows))]
    let _ = hwnd;
}

pub fn toggle_maximize(hwnd: isize) {
    #[cfg(windows)]
    imp::toggle_maximize(hwnd);
    #[cfg(not(windows))]
    let _ = hwnd;
}

pub fn is_maximized(hwnd: isize) -> bool {
    #[cfg(windows)]
    {
        imp::is_maximized(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

pub fn set_fullscreen(hwnd: isize, enable: bool) {
    #[cfg(windows)]
    imp::set_fullscreen(hwnd, enable);
    #[cfg(not(windows))]
    let _ = (hwnd, enable);
}

pub fn set_always_on_top(hwnd: isize, enable: bool) {
    #[cfg(windows)]
    imp::set_always_on_top(hwnd, enable);
    #[cfg(not(windows))]
    let _ = (hwnd, enable);
}

pub fn set_pip(hwnd: isize, enable: bool) {
    #[cfg(windows)]
    imp::set_pip(hwnd, enable);
    #[cfg(not(windows))]
    let _ = (hwnd, enable);
}

pub fn focus_window(hwnd: isize) {
    #[cfg(windows)]
    imp::focus_window(hwnd);
    #[cfg(not(windows))]
    let _ = hwnd;
}

pub fn get_window_rect(hwnd: isize) -> [i32; 4] {
    #[cfg(windows)]
    {
        imp::get_window_rect(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        [0, 0, 0, 0]
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::ptr;
    use std::sync::Once;
    use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, SendMessageW,
        MINMAXINFO, WM_GETMINMAXINFO, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
    };

    static TEST_CLASS_ONCE: Once = Once::new();

    unsafe extern "system" fn dummy_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        if msg == WM_GETMINMAXINFO && lp != 0 {
            let mmi = &mut *(lp as *mut MINMAXINFO);
            // Simulate winit's 960x620 min_inner_size constraint
            mmi.ptMinTrackSize.x = 960;
            mmi.ptMinTrackSize.y = 620;
            return 0;
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }

    #[test]
    fn install_chrome_and_window_rect_roundtrip() {
        let class_name: Vec<u16> = "NervTestChromeHost\0".encode_utf16().collect();
        unsafe {
            let hinst: HINSTANCE = ptr::null_mut();
            TEST_CLASS_ONCE.call_once(|| {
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

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                100,
                120,
                1000,
                700,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            assert!(!hwnd.is_null());
            let hi = hwnd as isize;
            install_chrome(hi).expect("install_chrome");
            let rect = get_window_rect(hi);
            assert_eq!(rect[2], 1000);
            assert_eq!(rect[3], 700);
            assert!(!is_maximized(hi));
            set_always_on_top(hi, true);
            set_always_on_top(hi, false);
            set_pip(hi, true);
            let scale = dpi_scale_for_hwnd(hi);
            let mut mmi: MINMAXINFO = std::mem::zeroed();
            SendMessageW(hwnd, WM_GETMINMAXINFO, 0, &mut mmi as *mut _ as LPARAM);
            assert_eq!(mmi.ptMinTrackSize.x, (320.0 * scale).round() as i32);
            assert_eq!(mmi.ptMinTrackSize.y, (180.0 * scale).round() as i32);
            let pip_rect = get_window_rect(hi);
            assert_eq!(pip_rect[2], (440.0 * scale).round() as i32);
            assert_eq!(pip_rect[3], (248.0 * scale).round() as i32);
            set_pip(hi, false);
            let restored = get_window_rect(hi);
            assert_eq!(restored[2], 1000);
            assert_eq!(restored[3], 700);
            DestroyWindow(hwnd);
        }
    }

    #[test]
    fn unregister_video_hwnd_preserves_newer_handle_and_ensure_sync_heals_drift() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER, WS_CHILD, WS_VISIBLE,
        };
        let class_name: Vec<u16> = "NervTestChromeHost\0".encode_utf16().collect();
        unsafe {
            let hinst: HINSTANCE = ptr::null_mut();
            TEST_CLASS_ONCE.call_once(|| {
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

            let main_hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                10,
                10,
                960,
                620,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            assert!(!main_hwnd.is_null());
            let main_i = main_hwnd as isize;
            install_chrome(main_i).expect("install_chrome");

            let vid_a = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                400,
                300,
                main_hwnd,
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            let vid_b = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                400,
                300,
                main_hwnd,
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            assert!(!vid_a.is_null() && !vid_b.is_null());

            register_video_hwnd(main_i, vid_a as isize);
            register_video_hwnd(main_i, vid_b as isize);
            // Stale unregister for vid_a must NOT zero out vid_b.
            unregister_video_hwnd(main_i, vid_a as isize);

            // Resize main window within 1024x768 CI virtual display bounds; vid_b must follow.
            let _ = SetWindowPos(
                main_hwnd,
                ptr::null_mut(),
                10,
                10,
                1010,
                660,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
            let r_main = get_window_rect(main_i);
            let r_vid_b = get_window_rect(vid_b as isize);
            assert_eq!(r_vid_b[2], r_main[2]);
            assert_eq!(r_vid_b[3], r_main[3]);

            // Manually shrink vid_b to simulate drift and verify ensure_theater_sync heals it.
            let _ = SetWindowPos(
                vid_b,
                ptr::null_mut(),
                0,
                0,
                500,
                300,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
            ensure_theater_sync(main_i, vid_b as isize, 0);
            let healed = get_window_rect(vid_b as isize);
            assert_eq!(healed[2], r_main[2]);
            assert_eq!(healed[3], r_main[3]);

            unregister_video_hwnd(main_i, vid_b as isize);
            DestroyWindow(vid_b);
            DestroyWindow(vid_a);
            DestroyWindow(main_hwnd);
        }
    }
}

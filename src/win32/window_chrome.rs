use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowLongPtrW, GetWindowPlacement, GetWindowRect, IsIconic, IsZoomed,
        SetForegroundWindow, SetWindowLongPtrW, SetWindowPlacement, SetWindowPos, ShowWindow,
        GWL_EXSTYLE, GWL_STYLE, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HTRIGHT,
        HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, MINMAXINFO, NCCALCSIZE_PARAMS,
        SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
        SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNA,
        WINDOWPLACEMENT, WM_GETMINMAXINFO, WM_MOVE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST,
        WM_SIZE, WM_WINDOWPOSCHANGED, WS_CAPTION, WS_EX_TOPMOST, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
        WS_THICKFRAME,
    };

    const SUBCLASS_ID: usize = 0x4E45_5256; // "NERV"

    pub struct ChromeState {
        pub video_hwnd: AtomicIsize,
        pub overlay_hwnd: AtomicIsize,
        pub is_fullscreen: AtomicBool,
        pub is_pip: AtomicBool,
        pub is_topmost: AtomicBool,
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

    pub fn sync_children(main_hwnd: isize, video_hwnd: isize, overlay_hwnd: isize) {
        if main_hwnd == 0 {
            return;
        }
        unsafe {
            let h_main = main_hwnd as HWND;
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

            if video_hwnd != 0 {
                let h_vid = video_hwnd as HWND;
                if minimized || w == 0 || h == 0 {
                    let _ = ShowWindow(h_vid, SW_HIDE);
                } else {
                    let _ = ShowWindow(h_vid, SW_SHOWNA);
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
            }

            if overlay_hwnd != 0 {
                let h_ov = overlay_hwnd as HWND;
                if minimized || w == 0 || h == 0 {
                    let _ = ShowWindow(h_ov, SW_HIDE);
                } else {
                    let mut top_left = POINT { x: 0, y: 0 };
                    if ClientToScreen(h_main, &mut top_left) != 0 {
                        let _ = ShowWindow(h_ov, SW_SHOWNA);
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
                st.video_hwnd.store(video_hwnd, Ordering::Relaxed);
            }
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
        if hwnd != 0 {
            unsafe {
                let _ = ShowWindow(hwnd as HWND, SW_MINIMIZE);
            }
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
                    SetWindowLongPtrW(h, GWL_STYLE, (cur_style & !WS_THICKFRAME) as isize);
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
}

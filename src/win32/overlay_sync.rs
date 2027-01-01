#[cfg(windows)]
mod imp {
    use crate::win32::window_chrome;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmEnableBlurBehindWindow, DwmIsCompositionEnabled, DWM_BB_BLURREGION, DWM_BB_ENABLE,
        DWM_BLURBEHIND,
    };
    use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, PostMessageW, SetWindowLongPtrW, GWLP_HWNDPARENT, HTTRANSPARENT,
        SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, SWP_NOMOVE, SWP_NOSIZE, WINDOWPOS, WM_NCDESTROY,
        WM_NCHITTEST, WM_SYSCOMMAND, WM_WINDOWPOSCHANGING,
    };

    const OVERLAY_SUBCLASS_ID: usize = 0x4E4F_564C; // "NOVL"

    struct OverlayState {
        main_hwnd: isize,
    }

    static BOUND_OVERLAYS: OnceLock<Mutex<HashMap<isize, Arc<OverlayState>>>> = OnceLock::new();

    fn bound_map() -> &'static Mutex<HashMap<isize, Arc<OverlayState>>> {
        BOUND_OVERLAYS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    unsafe extern "system" fn overlay_subclass_proc(
        hwnd: HWND,
        umsg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        uidsubclass: usize,
        dwrefdata: usize,
    ) -> LRESULT {
        let state_ptr = dwrefdata as *mut OverlayState;
        if state_ptr.is_null() {
            return DefSubclassProc(hwnd, umsg, wparam, lparam);
        }
        let state = &*state_ptr;

        match umsg {
            WM_NCHITTEST => {
                if !window_chrome::is_fullscreen_or_maximized(state.main_hwnd) {
                    let x = (lparam as u32 & 0xFFFF) as i16 as i32;
                    let y = ((lparam as u32 >> 16) & 0xFFFF) as i16 as i32;
                    let mut rect = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    if GetWindowRect(state.main_hwnd as HWND, &mut rect) != 0 {
                        let border =
                            ((6.0 * window_chrome::dpi_scale_for_hwnd(state.main_hwnd)).round()
                                as i32)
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
                DefSubclassProc(hwnd, umsg, wparam, lparam)
            }
            WM_SYSCOMMAND => {
                let cmd = (wparam & 0xFFF0) as u32;
                if cmd == SC_MAXIMIZE || cmd == SC_RESTORE || cmd == SC_MINIMIZE {
                    // Forward maximize/restore/minimize (e.g. Win+Up, Snap) to main_hwnd so
                    // overlay_hwnd never expands or shrinks independently of video_hwnd.
                    let _ = PostMessageW(state.main_hwnd as HWND, WM_SYSCOMMAND, wparam, lparam);
                    return 0;
                }
                DefSubclassProc(hwnd, umsg, wparam, lparam)
            }
            WM_WINDOWPOSCHANGING => {
                if lparam != 0 {
                    if let Some([mx, my, mw, mh]) =
                        window_chrome::get_client_screen_rect(state.main_hwnd)
                    {
                        let wp = &mut *(lparam as *mut WINDOWPOS);
                        let moving = (wp.flags & SWP_NOMOVE) == 0;
                        let sizing = (wp.flags & SWP_NOSIZE) == 0;
                        if (moving && (wp.x != mx || wp.y != my))
                            || (sizing && (wp.cx != mw || wp.cy != mh))
                        {
                            wp.x = mx;
                            wp.y = my;
                            wp.cx = mw;
                            wp.cy = mh;
                            wp.flags &= !(SWP_NOMOVE | SWP_NOSIZE);
                        }
                    }
                }
                DefSubclassProc(hwnd, umsg, wparam, lparam)
            }
            WM_NCDESTROY => {
                let ov_i = hwnd as isize;
                if let Ok(mut m) = bound_map().lock() {
                    m.remove(&ov_i);
                }
                let removed = RemoveWindowSubclass(hwnd, Some(overlay_subclass_proc), uidsubclass);
                let res = DefSubclassProc(hwnd, umsg, wparam, lparam);
                if removed != 0 {
                    drop(Arc::from_raw(state_ptr));
                }
                res
            }
            _ => DefSubclassProc(hwnd, umsg, wparam, lparam),
        }
    }

    pub fn check_transparency_support(is_gl_rgba: bool) -> bool {
        if !is_gl_rgba {
            return false;
        }
        unsafe {
            let mut enabled: i32 = 0;
            let hr = DwmIsCompositionEnabled(&mut enabled);
            hr >= 0 && enabled != 0
        }
    }

    pub fn bind_overlay(main_hwnd: isize, overlay_hwnd: isize) -> Result<(), String> {
        if main_hwnd == 0 || overlay_hwnd == 0 {
            return Err("无效的叠加层或主窗口句柄".to_string());
        }

        {
            let existing_main = bound_map()
                .lock()
                .ok()
                .and_then(|m| m.get(&overlay_hwnd).map(|st| st.main_hwnd));
            if let Some(prev_main) = existing_main {
                if prev_main == main_hwnd {
                    window_chrome::register_overlay_hwnd(main_hwnd, overlay_hwnd);
                    return Ok(());
                }
                unbind_overlay(prev_main, overlay_hwnd);
            }
        }

        if !check_transparency_support(true) {
            return Err("DWM 透明合成不可用，需回退至独立播放器窗口模式".to_string());
        }

        unsafe {
            let h_ov = overlay_hwnd as HWND;
            SetWindowLongPtrW(h_ov, GWLP_HWNDPARENT, main_hwnd);

            // Empty HRGN with DwmEnableBlurBehindWindow lets alpha=0 pixels pass 100% of
            // underlying D3D11 video_hwnd pixels cleanly without blur.
            let region = CreateRectRgn(0, 0, -1, -1);
            let bb = DWM_BLURBEHIND {
                dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                fEnable: 1,
                hRgnBlur: region,
                fTransitionOnMaximized: 0,
            };
            let hr = DwmEnableBlurBehindWindow(h_ov, &bb);
            if !region.is_null() {
                let _ = DeleteObject(region);
            }

            if hr < 0 {
                SetWindowLongPtrW(h_ov, GWLP_HWNDPARENT, 0);
                return Err(format!(
                    "DwmEnableBlurBehindWindow 失败 (hr=0x{:08X})，需回退至独立窗口模式",
                    hr as u32
                ));
            }

            let state_arc = Arc::new(OverlayState { main_hwnd });
            let raw_ptr = Arc::into_raw(state_arc.clone());
            if SetWindowSubclass(
                h_ov,
                Some(overlay_subclass_proc),
                OVERLAY_SUBCLASS_ID,
                raw_ptr as usize,
            ) == 0
            {
                drop(Arc::from_raw(raw_ptr));
                SetWindowLongPtrW(h_ov, GWLP_HWNDPARENT, 0);
                return Err("安装透明叠加层 Win32 Subclass 失败".to_string());
            }

            if let Ok(mut m) = bound_map().lock() {
                m.insert(overlay_hwnd, state_arc);
            }
        }

        window_chrome::register_overlay_hwnd(main_hwnd, overlay_hwnd);
        Ok(())
    }

    pub fn unbind_overlay(main_hwnd: isize, overlay_hwnd: isize) {
        window_chrome::register_overlay_hwnd(main_hwnd, 0);
        if overlay_hwnd != 0 {
            let removed_arc = bound_map().lock().ok().and_then(|mut m| m.remove(&overlay_hwnd));
            unsafe {
                if RemoveWindowSubclass(
                    overlay_hwnd as HWND,
                    Some(overlay_subclass_proc),
                    OVERLAY_SUBCLASS_ID,
                ) != 0
                {
                    if let Some(ref st) = removed_arc {
                        let ptr = Arc::as_ptr(st);
                        drop(Arc::from_raw(ptr));
                    }
                }
            }
        }
    }

    pub fn sync_overlay_to_main(main_hwnd: isize, overlay_hwnd: isize) {
        window_chrome::sync_children(main_hwnd, 0, overlay_hwnd);
    }
}

#[cfg(windows)]
pub use imp::{bind_overlay, check_transparency_support, sync_overlay_to_main, unbind_overlay};

#[cfg(not(windows))]
pub fn check_transparency_support(_is_gl_rgba: bool) -> bool {
    false
}

#[cfg(not(windows))]
pub fn bind_overlay(_main_hwnd: isize, _overlay_hwnd: isize) -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
pub fn unbind_overlay(_main_hwnd: isize, _overlay_hwnd: isize) {}

#[cfg(not(windows))]
pub fn sync_overlay_to_main(_main_hwnd: isize, _overlay_hwnd: isize) {}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::win32::window_chrome;
    use std::ptr;
    use std::sync::Once;
    use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, SendMessageW,
        WM_NCHITTEST, WNDCLASSEXW, WS_OVERLAPPEDWINDOW, WS_POPUP,
    };

    static TEST_OVL_CLASS_ONCE: Once = Once::new();

    unsafe extern "system" fn dummy_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wp, lp)
    }

    #[test]
    fn overlay_bind_and_nchittest_border_passthrough() {
        let class_name: Vec<u16> = "NervTestOvlHost\0".encode_utf16().collect();
        unsafe {
            let hinst: HINSTANCE = ptr::null_mut();
            TEST_OVL_CLASS_ONCE.call_once(|| {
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
                100,
                100,
                800,
                600,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            let ovl_hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_POPUP,
                100,
                100,
                800,
                600,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            assert!(!main_hwnd.is_null() && !ovl_hwnd.is_null());

            let main_i = main_hwnd as isize;
            let ovl_i = ovl_hwnd as isize;
            window_chrome::install_chrome(main_i).unwrap();
            bind_overlay(main_i, ovl_i).expect("bind_overlay");

            let rect = window_chrome::get_window_rect(main_i);
            // Outer edge coordinate inside main_hwnd resize border -> HTTRANSPARENT (-1)
            let lp_edge = ((rect[1] + 2) << 16) | ((rect[0] + 2) & 0xFFFF);
            let hit_edge = SendMessageW(ovl_hwnd, WM_NCHITTEST, 0, lp_edge as LPARAM);
            assert_eq!(hit_edge, -1, "overlay border must return HTTRANSPARENT");

            // Center coordinate -> NOT HTTRANSPARENT
            let lp_center = ((rect[1] + 300) << 16) | ((rect[0] + 400) & 0xFFFF);
            let hit_center = SendMessageW(ovl_hwnd, WM_NCHITTEST, 0, lp_center as LPARAM);
            assert_ne!(hit_center, -1);

            unbind_overlay(main_i, ovl_i);
            DestroyWindow(ovl_hwnd);
            DestroyWindow(main_hwnd);
        }
    }

    #[test]
    fn overlay_independent_resize_clamped_to_main_client_rect() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOWNA,
        };
        let class_name: Vec<u16> = "NervTestOvlHost\0".encode_utf16().collect();
        unsafe {
            let hinst: HINSTANCE = ptr::null_mut();
            TEST_OVL_CLASS_ONCE.call_once(|| {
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
                120,
                120,
                800,
                600,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            let ovl_hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_POPUP,
                120,
                120,
                800,
                600,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            assert!(!main_hwnd.is_null() && !ovl_hwnd.is_null());

            let main_i = main_hwnd as isize;
            let ovl_i = ovl_hwnd as isize;
            window_chrome::install_chrome(main_i).unwrap();
            let _ = ShowWindow(main_hwnd, SW_SHOWNA);
            bind_overlay(main_i, ovl_i).expect("bind_overlay");

            let expected = window_chrome::get_client_screen_rect(main_i).expect("main client rect");
            // Attempt to expand overlay_hwnd independently (e.g. Win+Up / stray Snap)
            let _ = SetWindowPos(
                ovl_hwnd,
                ptr::null_mut(),
                0,
                0,
                1920,
                1080,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
            let actual = window_chrome::get_window_rect(ovl_i);
            assert_eq!(actual, expected, "overlay_hwnd must stay locked to main_hwnd client rect");

            unbind_overlay(main_i, ovl_i);
            DestroyWindow(ovl_hwnd);
            DestroyWindow(main_hwnd);
        }
    }
}

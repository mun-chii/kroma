#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};
    use std::thread;

    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const WM_COMMAND: u32 = 0x0111;
    const WM_APP_TRAY: u32 = 0x8001;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;

    const NIM_ADD: u32 = 0x00000000;
    const NIM_DELETE: u32 = 0x00000002;
    const NIF_MESSAGE: u32 = 0x00000001;
    const NIF_ICON: u32 = 0x00000002;
    const NIF_TIP: u32 = 0x00000004;

    const IDI_APPLICATION: *const u16 = 32512 as *const u16;
    const IMAGE_ICON: u32 = 1;
    const LR_LOADFROMFILE: u32 = 0x0010;
    const LR_DEFAULTSIZE: u32 = 0x0040;
    const MF_STRING: u32 = 0x00000000;
    const MF_SEPARATOR: u32 = 0x00000800;
    const TPM_BOTTOMALIGN: u32 = 0x0020;
    const TPM_LEFTALIGN: u32 = 0x0000;
    const TPM_NONOTIFY: u32 = 0x0080;
    const TPM_RETURNCMD: u32 = 0x0100;

    const SW_HIDE: i32 = 0;
    const SW_RESTORE: i32 = 9;
    const SW_SHOW: i32 = 5;

    const CMD_OPEN: usize = 1001;
    const CMD_QUIT: usize = 1002;

    #[repr(C)]
    struct POINT {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct MSG {
        hwnd: *mut c_void,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: POINT,
    }

    #[repr(C)]
    struct WNDCLASSW {
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: *mut c_void,
        h_icon: *mut c_void,
        h_cursor: *mut c_void,
        hbr_background: *mut c_void,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct NOTIFYICONDATAW {
        cb_size: u32,
        hwnd: *mut c_void,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: *mut c_void,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: [u8; 16],
        h_balloon_icon: *mut c_void,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClassW(lp_wnd_class: *const WNDCLASSW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            hwnd_parent: *mut c_void,
            h_menu: *mut c_void,
            h_instance: *mut c_void,
            lp_param: *mut c_void,
        ) -> *mut c_void;
        fn DefWindowProcW(hwnd: *mut c_void, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn GetMessageW(
            lp_msg: *mut MSG,
            hwnd: *mut c_void,
            w_msg_filter_min: u32,
            w_msg_filter_max: u32,
        ) -> i32;
        fn TranslateMessage(lp_msg: *const MSG) -> i32;
        fn DispatchMessageW(lp_msg: *const MSG) -> isize;
        fn PostQuitMessage(n_exit_code: i32);
        fn LoadIconW(h_instance: *mut c_void, lp_icon_name: *const u16) -> *mut c_void;
        fn LoadImageW(
            h_inst: *mut c_void,
            name: *const u16,
            r#type: u32,
            cx: i32,
            cy: i32,
            fu_load: u32,
        ) -> *mut c_void;
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> *mut c_void;
        fn ShowWindow(hwnd: *mut c_void, n_cmd_show: i32) -> i32;
        fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
        fn SendMessageW(hwnd: *mut c_void, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn CreatePopupMenu() -> *mut c_void;
        fn AppendMenuW(
            h_menu: *mut c_void,
            u_flags: u32,
            u_id_new_item: usize,
            lp_new_item: *const u16,
        ) -> i32;
        fn TrackPopupMenu(
            h_menu: *mut c_void,
            u_flags: u32,
            x: i32,
            y: i32,
            n_reserved: i32,
            hwnd: *mut c_void,
            prc_rect: *const c_void,
        ) -> i32;
        fn DestroyMenu(h_menu: *mut c_void) -> i32;
        fn GetCursorPos(lp_point: *mut POINT) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *mut NOTIFYICONDATAW) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn find_app_window() -> *mut c_void {
        let title = wide("kroma");
        unsafe { FindWindowW(null(), title.as_ptr()) }
    }

    pub fn show_app_window() {
        let hwnd = find_app_window();
        if !hwnd.is_null() {
            unsafe {
                ShowWindow(hwnd, SW_SHOW);
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
    }

    pub fn hide_app_window() -> bool {
        let hwnd = find_app_window();
        if !hwnd.is_null() {
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            return true;
        }
        false
    }

    unsafe fn remove_tray_icon(hwnd: *mut c_void) {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cb_size = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hwnd = hwnd;
        nid.u_id = 1;
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &mut nid);
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: *mut c_void,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match msg {
            WM_APP_TRAY => {
                let ev = (l_param & 0xFFFF) as u32;
                if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                    show_app_window();
                } else if ev == WM_RBUTTONUP {
                    unsafe {
                        let menu = CreatePopupMenu();
                        if !menu.is_null() {
                            let open_label = wide("Open kroma");
                            let quit_label = wide("Quit");
                            AppendMenuW(menu, MF_STRING, CMD_OPEN, open_label.as_ptr());
                            AppendMenuW(menu, MF_SEPARATOR, 0, null());
                            AppendMenuW(menu, MF_STRING, CMD_QUIT, quit_label.as_ptr());

                            let mut pt = POINT { x: 0, y: 0 };
                            GetCursorPos(&mut pt);
                            SetForegroundWindow(hwnd);
                            let cmd = TrackPopupMenu(
                                menu,
                                TPM_BOTTOMALIGN | TPM_LEFTALIGN | TPM_NONOTIFY | TPM_RETURNCMD,
                                pt.x,
                                pt.y,
                                0,
                                hwnd,
                                null(),
                            );
                            DestroyMenu(menu);
                            if cmd == CMD_OPEN as i32 {
                                show_app_window();
                            } else if cmd == CMD_QUIT as i32 {
                                remove_tray_icon(hwnd);
                                std::process::exit(0);
                            }
                        }
                    }
                }
                0
            }
            WM_COMMAND => {
                if w_param == CMD_OPEN {
                    show_app_window();
                } else if w_param == CMD_QUIT {
                    unsafe {
                        remove_tray_icon(hwnd);
                    }
                    std::process::exit(0);
                }
                0
            }
            WM_CLOSE | WM_DESTROY => {
                unsafe {
                    remove_tray_icon(hwnd);
                    PostQuitMessage(0);
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) },
        }
    }

    pub fn spawn() {
        thread::Builder::new()
            .name("kroma-tray".into())
            .spawn(|| unsafe {
                let h_instance = GetModuleHandleW(null());
                let class_name = wide("KromaTrayWindowClass");
                let wc = WNDCLASSW {
                    style: 0,
                    lpfn_wnd_proc: Some(wnd_proc),
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance,
                    h_icon: null_mut(),
                    h_cursor: null_mut(),
                    hbr_background: null_mut(),
                    lpsz_menu_name: null(),
                    lpsz_class_name: class_name.as_ptr(),
                };
                RegisterClassW(&wc);

                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    class_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    h_instance,
                    null_mut(),
                );
                if hwnd.is_null() {
                    return;
                }

                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cb_size = size_of::<NOTIFYICONDATAW>() as u32;
                nid.hwnd = hwnd;
                nid.u_id = 1;
                nid.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                nid.u_callback_message = WM_APP_TRAY;
                let ico_path = std::env::current_exe()
                    .ok()
                    .and_then(|e| e.parent().map(|p| p.join("assets/kroma.ico")))
                    .filter(|p| p.is_file())
                    .or_else(|| {
                        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                            .join("assets/kroma.ico");
                        p.is_file().then_some(p)
                    });
                let custom_icon = ico_path
                    .map(|p| {
                        let wp = wide(&p.to_string_lossy());
                        LoadImageW(null_mut(), wp.as_ptr(), IMAGE_ICON, 0, 0, LR_LOADFROMFILE | LR_DEFAULTSIZE)
                    })
                    .filter(|h| !h.is_null());
                let h_icon = custom_icon.unwrap_or_else(|| LoadIconW(null_mut(), IDI_APPLICATION));
                nid.h_icon = h_icon;
                for (i, ch) in "kroma".encode_utf16().enumerate() {
                    if i >= 127 {
                        break;
                    }
                    nid.sz_tip[i] = ch;
                }
                let added = Shell_NotifyIconW(NIM_ADD, &mut nid);
                if added == 0 {
                    crate::dlog!(
                        "[kroma-tray] Shell_NotifyIconW(NIM_ADD) failed, err={}, size={}",
                        GetLastError(),
                        nid.cb_size
                    );
                } else {
                    crate::dlog!("[kroma-tray] tray icon added (size={})", nid.cb_size);
                }

                // Назначаем ту же иконку главному окну kroma (заголовок, панель задач, Alt+Tab)
                let icon_addr = h_icon as usize;
                thread::spawn(move || {
                    for _ in 0..40 {
                        let app_hwnd = find_app_window();
                        if !app_hwnd.is_null() {
                            SendMessageW(app_hwnd, WM_SETICON, ICON_SMALL, icon_addr as isize);
                            SendMessageW(app_hwnd, WM_SETICON, ICON_BIG, icon_addr as isize);
                            break;
                        }
                        thread::sleep(std::time::Duration::from_millis(50));
                    }
                });

                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .ok();
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    pub fn spawn() {}
    pub fn hide_app_window() -> bool {
        false
    }
}

pub fn spawn() {
    imp::spawn();
}

pub fn hide_app_window() -> bool {
    imp::hide_app_window()
}

use crate::actions::{post_action, AppAction};
use crate::config::{GlassOverride, GlassStyle};
use std::cell::RefCell;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, DEFAULT_GUI_FONT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{TBM_SETPOS, TBM_SETRANGE, TBS_AUTOTICKS};
const TBM_GETPOS: u32 = 0x0400;
use windows::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, LoadCursorW, RegisterClassW,
    SendMessageW, SetWindowLongPtrW, SetWindowTextW, ShowWindow, CW_USEDEFAULT, GWLP_USERDATA,
    HMENU, IDC_ARROW, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_HSCROLL, WM_SETFONT,
    WNDCLASSW, WS_CAPTION, WS_CHILD, WS_EX_DLGMODALFRAME, WS_POPUP, WS_SYSMENU, WS_TABSTOP,
    WS_VISIBLE,
};

const ID_BLUR: isize = 201;
const ID_TINT_OPACITY: isize = 202;
const ID_BORDER_OPACITY: isize = 203;
const ID_CORNER_RADIUS: isize = 204;
const ID_SNAP_GRID: isize = 205;
const ID_PICK_COLOR: isize = 210;
const ID_RESET: isize = 211;
const ID_CLOSE: isize = 212;

struct GlobalSettingsState {
    glass: GlassStyle,
    snap_grid: i32,
    blur_slider: HWND,
    tint_slider: HWND,
    border_slider: HWND,
    radius_slider: HWND,
    snap_slider: HWND,
    blur_val: HWND,
    tint_val: HWND,
    border_val: HWND,
    radius_val: HWND,
    snap_val: HWND,
    custom_colors: [COLORREF; 16],
}

fn set_label(hwnd: HWND, text: &str) {
    let h = HSTRING::from(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(h.as_ptr()));
    }
}

fn sync_global_labels(st: &GlobalSettingsState) {
    set_label(st.blur_val, &format!("{} px", st.glass.blur_radius.round() as i32));
    set_label(st.tint_val, &format!("{}%", (st.glass.tint_opacity * 100.0).round() as i32));
    set_label(st.border_val, &format!("{}%", (st.glass.border_opacity * 100.0).round() as i32));
    set_label(st.radius_val, &format!("{} px", st.glass.corner_radius.round() as i32));
    set_label(st.snap_val, &format!("{} px", st.snap_grid));
}

unsafe extern "system" fn global_settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<GlobalSettingsState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;

    match msg {
        WM_HSCROLL => {
            let mut st = cell.borrow_mut();
            st.glass.blur_radius =
                SendMessageW(st.blur_slider, TBM_GETPOS, WPARAM(0), LPARAM(0)).0 as f32;
            st.glass.tint_opacity =
                SendMessageW(st.tint_slider, TBM_GETPOS, WPARAM(0), LPARAM(0)).0 as f32 / 100.0;
            st.glass.border_opacity =
                SendMessageW(st.border_slider, TBM_GETPOS, WPARAM(0), LPARAM(0)).0 as f32 / 100.0;
            st.glass.corner_radius =
                SendMessageW(st.radius_slider, TBM_GETPOS, WPARAM(0), LPARAM(0)).0 as f32;
            st.snap_grid =
                (SendMessageW(st.snap_slider, TBM_GETPOS, WPARAM(0), LPARAM(0)).0 as i32).max(1);
            sync_global_labels(&st);
            post_action(AppAction::ApplyGlobalStyle {
                glass: st.glass,
                snap_grid: st.snap_grid,
            });
            return LRESULT(0);
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as isize;
            if id == ID_PICK_COLOR {
                let (initial, mut custom) = {
                    let st = cell.borrow();
                    let [r, g, b] = st.glass.tint_color;
                    (
                        COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16)),
                        st.custom_colors,
                    )
                };
                let mut cc = CHOOSECOLORW {
                    lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
                    hwndOwner: hwnd,
                    rgbResult: initial,
                    lpCustColors: custom.as_mut_ptr(),
                    Flags: CC_FULLOPEN | CC_RGBINIT,
                    ..Default::default()
                };
                if ChooseColorW(&mut cc).as_bool() {
                    let mut st = cell.borrow_mut();
                    let c = cc.rgbResult.0;
                    st.glass.tint_color = [(c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8];
                    st.custom_colors = custom;
                    post_action(AppAction::ApplyGlobalStyle {
                        glass: st.glass,
                        snap_grid: st.snap_grid,
                    });
                }
                return LRESULT(0);
            }
            if id == ID_RESET {
                let mut st = cell.borrow_mut();
                st.glass = GlassStyle::default();
                st.snap_grid = 16;
                SendMessageW(st.blur_slider, TBM_SETPOS, WPARAM(1), LPARAM(st.glass.blur_radius as isize));
                SendMessageW(st.tint_slider, TBM_SETPOS, WPARAM(1), LPARAM((st.glass.tint_opacity * 100.0) as isize));
                SendMessageW(st.border_slider, TBM_SETPOS, WPARAM(1), LPARAM((st.glass.border_opacity * 100.0) as isize));
                SendMessageW(st.radius_slider, TBM_SETPOS, WPARAM(1), LPARAM(st.glass.corner_radius as isize));
                SendMessageW(st.snap_slider, TBM_SETPOS, WPARAM(1), LPARAM(st.snap_grid as isize));
                sync_global_labels(&st);
                post_action(AppAction::ApplyGlobalStyle {
                    glass: st.glass,
                    snap_grid: st.snap_grid,
                });
                return LRESULT(0);
            }
            if id == ID_CLOSE {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = Box::from_raw(ptr);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn create_slider_row(
    parent: HWND,
    hinst: windows::Win32::Foundation::HMODULE,
    font: windows::Win32::Graphics::Gdi::HGDIOBJ,
    y: i32,
    label: &str,
    id: isize,
    min: i32,
    max: i32,
    pos: i32,
) -> (HWND, HWND) {
    let h_lbl = HSTRING::from(label);
    let lbl = CreateWindowExW(
        Default::default(),
        w!("STATIC"),
        PCWSTR(h_lbl.as_ptr()),
        WS_CHILD | WS_VISIBLE,
        18,
        y + 4,
        118,
        20,
        parent,
        None,
        hinst,
        None,
    )
    .unwrap_or_default();
    SendMessageW(lbl, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

    let slider = CreateWindowExW(
        Default::default(),
        w!("msctls_trackbar32"),
        w!(""),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(TBS_AUTOTICKS),
        140,
        y,
        175,
        28,
        parent,
        HMENU(id as _),
        hinst,
        None,
    )
    .unwrap_or_default();
    let range = ((max as u32) << 16) | (min as u32 & 0xFFFF);
    SendMessageW(slider, TBM_SETRANGE, WPARAM(1), LPARAM(range as isize));
    SendMessageW(slider, TBM_SETPOS, WPARAM(1), LPARAM(pos as isize));

    let val = CreateWindowExW(
        Default::default(),
        w!("STATIC"),
        w!(""),
        WS_CHILD | WS_VISIBLE,
        322,
        y + 4,
        56,
        20,
        parent,
        None,
        hinst,
        None,
    )
    .unwrap_or_default();
    SendMessageW(val, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

    (slider, val)
}

pub fn open_global_settings_window(glass: GlassStyle, snap_grid: i32) {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("GlassFoldersSettingsWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(global_settings_wndproc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                (windows::Win32::Graphics::Gdi::COLOR_WINDOW.0 + 1) as _,
            ),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            class_name,
            w!("Glass Folders — Appearance Settings"),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            404,
            308,
            None,
            None,
            hinst,
            None,
        ) else {
            return;
        };

        let font = GetStockObject(DEFAULT_GUI_FONT);
        let (blur_slider, blur_val) = create_slider_row(
            hwnd,
            hinst,
            font,
            18,
            "Blur Radius:",
            ID_BLUR,
            0,
            60,
            glass.blur_radius.round() as i32,
        );
        let (tint_slider, tint_val) = create_slider_row(
            hwnd,
            hinst,
            font,
            56,
            "Tint Opacity:",
            ID_TINT_OPACITY,
            5,
            90,
            (glass.tint_opacity * 100.0).round() as i32,
        );
        let (border_slider, border_val) = create_slider_row(
            hwnd,
            hinst,
            font,
            94,
            "Border Highlight:",
            ID_BORDER_OPACITY,
            0,
            80,
            (glass.border_opacity * 100.0).round() as i32,
        );
        let (radius_slider, radius_val) = create_slider_row(
            hwnd,
            hinst,
            font,
            132,
            "Corner Radius:",
            ID_CORNER_RADIUS,
            6,
            48,
            glass.corner_radius.round() as i32,
        );
        let (snap_slider, snap_val) = create_slider_row(
            hwnd,
            hinst,
            font,
            170,
            "Snap Grid:",
            ID_SNAP_GRID,
            1,
            48,
            snap_grid,
        );

        let color_btn = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("Tint Color…"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            18,
            218,
            106,
            30,
            hwnd,
            HMENU(ID_PICK_COLOR as _),
            hinst,
            None,
        )
        .unwrap_or_default();
        SendMessageW(color_btn, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let reset_btn = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("Reset Defaults"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            136,
            218,
            116,
            30,
            hwnd,
            HMENU(ID_RESET as _),
            hinst,
            None,
        )
        .unwrap_or_default();
        SendMessageW(reset_btn, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let close_btn = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("Done"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            290,
            218,
            88,
            30,
            hwnd,
            HMENU(ID_CLOSE as _),
            hinst,
            None,
        )
        .unwrap_or_default();
        SendMessageW(close_btn, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let state = Box::new(RefCell::new(GlobalSettingsState {
            glass,
            snap_grid,
            blur_slider,
            tint_slider,
            border_slider,
            radius_slider,
            snap_slider,
            blur_val,
            tint_val,
            border_val,
            radius_val,
            snap_val,
            custom_colors: [COLORREF(0); 16],
        }));
        sync_global_labels(&state.borrow());
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
}

struct OverrideState {
    folder_id: String,
    tint_color: [u8; 3],
    tint_opacity: f32,
    tint_slider: HWND,
    tint_val: HWND,
    custom_colors: [COLORREF; 16],
}

unsafe extern "system" fn override_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<OverrideState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;

    match msg {
        WM_HSCROLL => {
            let mut st = cell.borrow_mut();
            st.tint_opacity =
                SendMessageW(st.tint_slider, TBM_GETPOS, WPARAM(0), LPARAM(0)).0 as f32 / 100.0;
            set_label(
                st.tint_val,
                &format!("{}%", (st.tint_opacity * 100.0).round() as i32),
            );
            post_action(AppAction::ApplyFolderOverride {
                folder_id: st.folder_id.clone(),
                style_override: Some(GlassOverride {
                    tint_color: Some(st.tint_color),
                    tint_opacity: Some(st.tint_opacity),
                }),
            });
            return LRESULT(0);
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as isize;
            if id == ID_PICK_COLOR {
                let (initial, mut custom) = {
                    let st = cell.borrow();
                    let [r, g, b] = st.tint_color;
                    (
                        COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16)),
                        st.custom_colors,
                    )
                };
                let mut cc = CHOOSECOLORW {
                    lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
                    hwndOwner: hwnd,
                    rgbResult: initial,
                    lpCustColors: custom.as_mut_ptr(),
                    Flags: CC_FULLOPEN | CC_RGBINIT,
                    ..Default::default()
                };
                if ChooseColorW(&mut cc).as_bool() {
                    let mut st = cell.borrow_mut();
                    let c = cc.rgbResult.0;
                    st.tint_color = [(c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8];
                    st.custom_colors = custom;
                    post_action(AppAction::ApplyFolderOverride {
                        folder_id: st.folder_id.clone(),
                        style_override: Some(GlassOverride {
                            tint_color: Some(st.tint_color),
                            tint_opacity: Some(st.tint_opacity),
                        }),
                    });
                }
                return LRESULT(0);
            }
            if id == ID_RESET {
                let fid = cell.borrow().folder_id.clone();
                post_action(AppAction::ApplyFolderOverride {
                    folder_id: fid,
                    style_override: None,
                });
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            if id == ID_CLOSE {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = Box::from_raw(ptr);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn open_folder_override_window(
    folder_id: String,
    folder_title: &str,
    effective: GlassStyle,
) {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("GlassFoldersOverrideWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(override_wndproc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                (windows::Win32::Graphics::Gdi::COLOR_WINDOW.0 + 1) as _,
            ),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let title = HSTRING::from(format!("Folder Glass Override — {}", folder_title));
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            class_name,
            PCWSTR(title.as_ptr()),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            404,
            162,
            None,
            None,
            hinst,
            None,
        ) else {
            return;
        };

        let font = GetStockObject(DEFAULT_GUI_FONT);
        let (tint_slider, tint_val) = create_slider_row(
            hwnd,
            hinst,
            font,
            20,
            "Tint Opacity:",
            ID_TINT_OPACITY,
            5,
            90,
            (effective.tint_opacity * 100.0).round() as i32,
        );
        set_label(
            tint_val,
            &format!("{}%", (effective.tint_opacity * 100.0).round() as i32),
        );

        let color_btn = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("Pick Tint Color…"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            18,
            72,
            116,
            30,
            hwnd,
            HMENU(ID_PICK_COLOR as _),
            hinst,
            None,
        )
        .unwrap_or_default();
        SendMessageW(color_btn, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let reset_btn = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("Use Global"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            144,
            72,
            106,
            30,
            hwnd,
            HMENU(ID_RESET as _),
            hinst,
            None,
        )
        .unwrap_or_default();
        SendMessageW(reset_btn, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let close_btn = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("Done"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            290,
            72,
            88,
            30,
            hwnd,
            HMENU(ID_CLOSE as _),
            hinst,
            None,
        )
        .unwrap_or_default();
        SendMessageW(close_btn, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let state = Box::new(RefCell::new(OverrideState {
            folder_id,
            tint_color: effective.tint_color,
            tint_opacity: effective.tint_opacity,
            tint_slider,
            tint_val,
            custom_colors: [COLORREF(0); 16],
        }));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
}

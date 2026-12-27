use std::cell::RefCell;
use std::path::PathBuf;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, DEFAULT_GUI_FONT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FileOpenDialog, IEnumShellItems, IFileOpenDialog,
    IShellItem, SHGetKnownFolderItem, FOS_FILEMUSTEXIST, FOS_NODEREFERENCELINKS, KF_FLAG_DEFAULT,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, IsWindow, LoadCursorW,
    PostQuitMessage, RegisterClassW, SendMessageW, SetWindowLongPtrW, ShowWindow, TranslateMessage,
    CW_USEDEFAULT, EN_CHANGE, ES_AUTOHSCROLL, GWLP_USERDATA, IDC_ARROW, LBN_DBLCLK, LBS_NOTIFY,
    LB_ADDSTRING, LB_GETCURSEL, LB_GETITEMDATA, LB_RESETCONTENT, LB_SETCURSEL, LB_SETITEMDATA, MSG,
    SW_SHOW, WM_CLOSE, WM_COMMAND, WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD,
    WS_EX_DLGMODALFRAME, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

#[derive(Debug, Clone)]
pub struct InstalledApp {
    pub name: String,
    pub aumid: String,
}

/// Enumerates all Start Menu and Microsoft Store / UWP apps via FOLDERID_AppsFolder.
pub fn enumerate_installed_apps() -> Vec<InstalledApp> {
    let mut apps = Vec::new();
    unsafe {
        let Ok(folder): windows::core::Result<IShellItem> =
            SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
        else {
            return apps;
        };
        let Ok(enumerator): windows::core::Result<IEnumShellItems> =
            folder.BindToHandler(None, &BHID_EnumItems)
        else {
            return apps;
        };

        loop {
            let mut items: [Option<IShellItem>; 1] = [None];
            let mut fetched = 0u32;
            if enumerator.Next(&mut items, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            if let Some(item) = &items[0] {
                let name = item
                    .GetDisplayName(SIGDN_NORMALDISPLAY)
                    .ok()
                    .and_then(|p| p.to_string().ok())
                    .unwrap_or_default();
                let aumid = item
                    .GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)
                    .ok()
                    .and_then(|p| p.to_string().ok())
                    .unwrap_or_default();
                if !name.is_empty() && !aumid.is_empty() {
                    apps.push(InstalledApp { name, aumid });
                }
            }
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps.dedup_by(|a, b| a.aumid.eq_ignore_ascii_case(&b.aumid));
    apps
}

/// Opens the modern Windows File Picker to select an .exe, .lnk, or any file.
pub fn pick_file_dialog(owner: HWND) -> Option<PathBuf> {
    pick_source(owner, false, w!("Add App or File to Glass Folder"))
}
pub fn pick_source(owner: HWND, directory: bool, title: PCWSTR) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut opts = dialog.GetOptions().ok()?;
        // Keep .lnk shortcuts as .lnk instead of dereferencing so custom args/icons are preserved
        opts = opts | FOS_FILEMUSTEXIST | FOS_NODEREFERENCELINKS;
        if directory {
            opts |= windows::Win32::UI::Shell::FOS_PICKFOLDERS;
        }
        let _ = dialog.SetOptions(opts);
        let _ = dialog.SetTitle(title);
        if dialog.Show(owner).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let path_pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = path_pwstr.to_string();
        windows::Win32::System::Com::CoTaskMemFree(Some(path_pwstr.0.cast()));
        let path_str = path_str.ok()?;
        Some(PathBuf::from(path_str))
    }
}

const ID_SEARCH: isize = 101;
const ID_LIST: isize = 102;
const ID_OK: isize = 103;
const ID_CANCEL: isize = 104;

struct PickerState {
    all_apps: Vec<InstalledApp>,
    search_hwnd: HWND,
    list_hwnd: HWND,
    selected: Option<InstalledApp>,
    done: bool,
}

fn populate_list(state: &PickerState, query: &str) {
    let q = query.trim().to_lowercase();
    unsafe {
        SendMessageW(state.list_hwnd, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
        for (idx, app) in state.all_apps.iter().enumerate() {
            if !q.is_empty() && !app.name.to_lowercase().contains(&q) {
                continue;
            }
            let h = HSTRING::from(app.name.as_str());
            let pos = SendMessageW(
                state.list_hwnd,
                LB_ADDSTRING,
                WPARAM(0),
                LPARAM(h.as_ptr() as isize),
            )
            .0;
            if pos >= 0 {
                SendMessageW(
                    state.list_hwnd,
                    LB_SETITEMDATA,
                    WPARAM(pos as usize),
                    LPARAM(idx as isize),
                );
            }
        }
        SendMessageW(state.list_hwnd, LB_SETCURSEL, WPARAM(0), LPARAM(0));
    }
}

fn read_hwnd_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

unsafe extern "system" fn picker_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<PickerState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state_cell = &*ptr;

    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as isize;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if id == ID_SEARCH && code == EN_CHANGE {
                let state = state_cell.borrow();
                let q = read_hwnd_text(state.search_hwnd);
                populate_list(&state, &q);
                return LRESULT(0);
            }
            if id == ID_OK || (id == ID_LIST && code == LBN_DBLCLK) {
                let mut state = state_cell.borrow_mut();
                let sel = SendMessageW(state.list_hwnd, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                if sel >= 0 {
                    let app_idx = SendMessageW(
                        state.list_hwnd,
                        LB_GETITEMDATA,
                        WPARAM(sel as usize),
                        LPARAM(0),
                    )
                    .0 as usize;
                    if let Some(app) = state.all_apps.get(app_idx) {
                        state.selected = Some(app.clone());
                    }
                }
                state.done = true;
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            if id == ID_CANCEL {
                state_cell.borrow_mut().done = true;
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            state_cell.borrow_mut().done = true;
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Opens a searchable modal Installed Apps picker (Start Menu + Microsoft Store/UWP).
pub fn show_app_picker(owner: HWND) -> Option<InstalledApp> {
    pick_apps(owner, enumerate_installed_apps(), false)
}
pub fn pick_apps(owner: HWND, apps: Vec<InstalledApp>, search: bool) -> Option<InstalledApp> {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("GlassFoldersAppPicker");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(picker_wndproc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                (windows::Win32::Graphics::Gdi::COLOR_WINDOW.0 + 1) as _,
            ),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let (x, y) = center_on_owner(owner, 420, 480);
        let hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            class_name,
            if search {
                w!("Search Glass Folders")
            } else {
                w!("Add Installed App")
            },
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            x,
            y,
            420,
            480,
            owner,
            None,
            hinst,
            None,
        )
        .ok()?;

        let font = GetStockObject(DEFAULT_GUI_FONT);
        let search_hwnd = CreateWindowExW(
            Default::default(),
            w!("EDIT"),
            w!(""),
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | WS_TABSTOP
                | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            16,
            14,
            372,
            26,
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::HMENU(ID_SEARCH as _),
            hinst,
            None,
        )
        .ok()?;
        SendMessageW(search_hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let list_hwnd = CreateWindowExW(
            Default::default(),
            w!("LISTBOX"),
            w!(""),
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | WS_VSCROLL
                | WS_TABSTOP
                | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE((LBS_NOTIFY) as u32),
            16,
            48,
            372,
            340,
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::HMENU(ID_LIST as _),
            hinst,
            None,
        )
        .ok()?;
        SendMessageW(list_hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let ok_btn = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            if search { w!("Open") } else { w!("Add App") },
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            210,
            398,
            86,
            30,
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::HMENU(ID_OK as _),
            hinst,
            None,
        )
        .ok()?;
        SendMessageW(ok_btn, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let cancel_btn = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("Cancel"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            302,
            398,
            86,
            30,
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::HMENU(ID_CANCEL as _),
            hinst,
            None,
        )
        .ok()?;
        SendMessageW(cancel_btn, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let state = Box::new(RefCell::new(PickerState {
            all_apps: apps,
            search_hwnd,
            list_hwnd,
            selected: None,
            done: false,
        }));
        populate_list(&state.borrow(), "");
        let state_ptr = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

        if !owner.is_invalid() {
            let _ = EnableWindow(owner, false);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetFocus(search_hwnd);

        let mut msg = MSG::default();
        while IsWindow(hwnd).as_bool() && !(*state_ptr).borrow().done {
            if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                PostQuitMessage(0);
                break;
            }
            if msg.message == 0x100 && (msg.hwnd == search_hwnd || msg.hwnd == list_hwnd) {
                match msg.wParam.0 {
                    13 | 27 => {
                        SendMessageW(
                            hwnd,
                            WM_COMMAND,
                            WPARAM(if msg.wParam.0 == 13 { ID_OK } else { ID_CANCEL } as usize),
                            LPARAM(0),
                        );
                        continue;
                    }
                    38 | 40 if msg.hwnd == search_hwnd => {
                        SendMessageW(list_hwnd, msg.message, msg.wParam, msg.lParam);
                        continue;
                    }
                    _ => {}
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !owner.is_invalid() {
            let _ = EnableWindow(owner, true);
        }

        let boxed = Box::from_raw(state_ptr);
        let result = boxed.into_inner().selected;
        result
    }
}

struct RenameState {
    edit_hwnd: HWND,
    result: Option<String>,
    done: bool,
}

unsafe extern "system" fn rename_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<RenameState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state_cell = &*ptr;
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as isize;
            if id == ID_OK {
                let mut st = state_cell.borrow_mut();
                let text = read_hwnd_text(st.edit_hwnd).trim().to_string();
                if !text.is_empty() {
                    st.result = Some(text);
                }
                st.done = true;
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            if id == ID_CANCEL {
                state_cell.borrow_mut().done = true;
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            state_cell.borrow_mut().done = true;
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Simple modal dialog to rename a folder.
pub fn prompt_rename_dialog(owner: HWND, current_title: &str) -> Option<String> {
    prompt_name(owner, current_title, false)
}
pub fn prompt_name(owner: HWND, current_title: &str, workspace: bool) -> Option<String> {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("GlassFoldersRenameDialog");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(rename_wndproc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                (windows::Win32::Graphics::Gdi::COLOR_WINDOW.0 + 1) as _,
            ),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let (x, y) = center_on_owner(owner, 340, 145);
        let hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            class_name,
            if workspace {
                w!("New workspace")
            } else {
                w!("Rename Folder")
            },
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            x,
            y,
            340,
            145,
            owner,
            None,
            hinst,
            None,
        )
        .ok()?;

        let font = GetStockObject(DEFAULT_GUI_FONT);
        let h_title = HSTRING::from(current_title);
        let edit_hwnd = CreateWindowExW(
            Default::default(),
            w!("EDIT"),
            PCWSTR(h_title.as_ptr()),
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | WS_TABSTOP
                | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            16,
            18,
            292,
            26,
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::HMENU(ID_SEARCH as _),
            hinst,
            None,
        )
        .ok()?;
        SendMessageW(edit_hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let ok_btn = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            if workspace {
                w!("Create")
            } else {
                w!("Rename")
            },
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            132,
            60,
            84,
            28,
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::HMENU(ID_OK as _),
            hinst,
            None,
        )
        .ok()?;
        SendMessageW(ok_btn, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let cancel_btn = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("Cancel"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            224,
            60,
            84,
            28,
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::HMENU(ID_CANCEL as _),
            hinst,
            None,
        )
        .ok()?;
        SendMessageW(cancel_btn, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));

        let state = Box::new(RefCell::new(RenameState {
            edit_hwnd,
            result: None,
            done: false,
        }));
        let state_ptr = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

        if !owner.is_invalid() {
            let _ = EnableWindow(owner, false);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetFocus(edit_hwnd);

        let mut msg = MSG::default();
        while IsWindow(hwnd).as_bool() && !(*state_ptr).borrow().done {
            if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                PostQuitMessage(0);
                break;
            }
            if msg.message == 0x100 && msg.hwnd == edit_hwnd && matches!(msg.wParam.0, 13 | 27) {
                SendMessageW(
                    hwnd,
                    WM_COMMAND,
                    WPARAM(if msg.wParam.0 == 13 { ID_OK } else { ID_CANCEL } as usize),
                    LPARAM(0),
                );
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !owner.is_invalid() {
            let _ = EnableWindow(owner, true);
        }
        let boxed = Box::from_raw(state_ptr);
        boxed.into_inner().result
    }
}

fn center_on_owner(_owner: HWND, w: i32, h: i32) -> (i32, i32) {
    unsafe {
        let mut pt = windows::Win32::Foundation::POINT::default();
        if windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt).is_ok() {
            let area = crate::desktop::work_area_for_point(pt.x, pt.y);
            return (
                (area.left + area.right - w) / 2,
                (area.top + area.bottom - h) / 2,
            );
        }
    }
    (CW_USEDEFAULT, CW_USEDEFAULT)
}

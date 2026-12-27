#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod app_picker;
mod config;
mod desktop;
mod folder_window;
mod glass;
mod icons;
mod popup_window;
mod renderer;
mod settings_window;
mod tray;
mod wallpaper;

use actions::{drain_actions, post_action, set_controller_hwnd, AppAction, WM_APP_ACTION};
use app_picker::{pick_file_dialog, prompt_rename_dialog, show_app_picker};
use config::{load_or_init, save_to_path, AppConfig, CardScale, FolderConfig, FolderItem, GridLayout};
use folder_window::FolderWindow;
use glass::GraphicsContext;
use popup_window::PopupWindow;
use settings_window::{open_folder_override_window, open_global_settings_window};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use tray::{
    is_startup_enabled, set_startup_enabled, TrayIcon, TRAY_EXIT, TRAY_LOCK, TRAY_NEW_2X2,
    TRAY_NEW_2X4, TRAY_NEW_3X3, TRAY_OPEN_CONFIG, TRAY_SCALE_LARGE, TRAY_SCALE_MEDIUM,
    TRAY_SCALE_SMALL, TRAY_SETTINGS, TRAY_STARTUP, WM_TRAY_ICON,
};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::{InitCommonControlsEx, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostQuitMessage,
    RegisterClassW, TranslateMessage, MSG, SW_SHOWNORMAL, WM_DISPLAYCHANGE, WM_LBUTTONUP,
    WM_RBUTTONUP, WM_SETTINGCHANGE, WNDCLASSW,
};

struct AppController {
    gfx: Rc<GraphicsContext>,
    config: AppConfig,
    config_path: PathBuf,
    controller_hwnd: HWND,
    tray: Option<TrayIcon>,
    folders: HashMap<String, FolderWindow>,
    popup: Option<PopupWindow>,
}

thread_local! {
    static APP: RefCell<Option<AppController>> = const { RefCell::new(None) };
}

impl AppController {
    fn save(&self) {
        let _ = save_to_path(&self.config, &self.config_path);
    }

    fn other_folders_for(&self, exclude_id: &str) -> Vec<(String, String)> {
        self.config
            .folders
            .iter()
            .filter(|f| f.id != exclude_id)
            .map(|f| (f.id.clone(), f.title.clone()))
            .collect()
    }

    fn spawn_all_folders(&mut self) {
        let configs = self.config.folders.clone();
        for fc in configs {
            let others = self.other_folders_for(&fc.id);
            if let Some(win) = FolderWindow::create(
                Rc::clone(&self.gfx),
                fc.clone(),
                others,
                self.config.scale,
                self.config.snap_grid,
                self.config.lock_positions,
                self.config.glass,
            ) {
                self.folders.insert(fc.id, win);
            }
        }
    }

    fn sync_all_windows(&mut self) {
        for fc in &self.config.folders {
            let others = self.other_folders_for(&fc.id);
            if let Some(win) = self.folders.get(&fc.id) {
                win.sync(
                    fc.clone(),
                    others.clone(),
                    self.config.scale,
                    self.config.snap_grid,
                    self.config.lock_positions,
                    self.config.glass,
                );
            }
            if let Some(ref popup) = self.popup {
                if popup.folder_id == fc.id {
                    let effective = self.config.glass.with_override(fc.style_override.as_ref());
                    popup.update(fc.clone(), others, effective);
                }
            }
        }
    }

    fn handle_action(&mut self, action: AppAction) {
        match action {
            AppAction::OpenPopup(fid) => {
                if let Some(old) = self.popup.take() {
                    let same = old.folder_id == fid;
                    if same {
                        old.start_close();
                        self.popup = Some(old);
                        return;
                    }
                    old.close();
                }
                if let Some(fc) = self.config.folders.iter().find(|f| f.id == fid).cloned() {
                    let center = self
                        .folders
                        .get(&fid)
                        .map(|w| {
                            let rc = w.rect();
                            ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2)
                        })
                        .unwrap_or((240, 240));
                    let others = self.other_folders_for(&fid);
                    let effective = self.config.glass.with_override(fc.style_override.as_ref());
                    self.popup = PopupWindow::open(
                        Rc::clone(&self.gfx),
                        fc,
                        others,
                        effective,
                        center.0,
                        center.1,
                    );
                }
            }
            AppAction::ClosePopup => {
                if let Some(ref popup) = self.popup {
                    popup.start_close();
                }
            }
            AppAction::DestroyPopupNow => {
                if let Some(old) = self.popup.take() {
                    old.close();
                }
            }
            AppAction::AddPaths { folder_id, paths } => {
                if let Some(fc) = self.config.folders.iter_mut().find(|f| f.id == folder_id) {
                    for p in paths {
                        fc.items.push(FolderItem::from_path(p));
                    }
                    self.save();
                    self.sync_all_windows();
                }
            }
            AppAction::PromptAddApp(folder_id) => {
                let owner = self
                    .popup
                    .as_ref()
                    .map(|p| p.hwnd)
                    .unwrap_or(self.controller_hwnd);
                if let Some(app) = show_app_picker(owner) {
                    if let Some(fc) = self.config.folders.iter_mut().find(|f| f.id == folder_id) {
                        fc.items.push(FolderItem::from_aumid(app.name, app.aumid));
                        self.save();
                        self.sync_all_windows();
                    }
                }
            }
            AppAction::PromptAddFile(folder_id) => {
                let owner = self
                    .popup
                    .as_ref()
                    .map(|p| p.hwnd)
                    .unwrap_or(self.controller_hwnd);
                if let Some(path) = pick_file_dialog(owner) {
                    if let Some(fc) = self.config.folders.iter_mut().find(|f| f.id == folder_id) {
                        fc.items.push(FolderItem::from_path(path));
                        self.save();
                        self.sync_all_windows();
                    }
                }
            }
            AppAction::PromptRename(folder_id) => {
                let current = self
                    .config
                    .folders
                    .iter()
                    .find(|f| f.id == folder_id)
                    .map(|f| f.title.clone());
                if let Some(cur) = current {
                    if let Some(new_name) = prompt_rename_dialog(self.controller_hwnd, &cur) {
                        if let Some(fc) = self.config.folders.iter_mut().find(|f| f.id == folder_id)
                        {
                            fc.title = new_name;
                            self.save();
                            self.sync_all_windows();
                        }
                    }
                }
            }
            AppAction::SetFolderGrid { folder_id, grid } => {
                if let Some(fc) = self.config.folders.iter_mut().find(|f| f.id == folder_id) {
                    fc.grid = grid;
                    fc.custom_size = None;
                    self.save();
                    self.sync_all_windows();
                }
            }
            AppAction::RemoveItem {
                folder_id,
                item_index,
            } => {
                if let Some(fc) = self.config.folders.iter_mut().find(|f| f.id == folder_id) {
                    if item_index < fc.items.len() {
                        fc.items.remove(item_index);
                        self.save();
                        self.sync_all_windows();
                    }
                }
            }
            AppAction::MoveItemToFolder {
                from_folder,
                item_index,
                to_folder,
            } => {
                let removed = self
                    .config
                    .folders
                    .iter_mut()
                    .find(|f| f.id == from_folder)
                    .and_then(|f| {
                        if item_index < f.items.len() {
                            Some(f.items.remove(item_index))
                        } else {
                            None
                        }
                    });
                if let Some(item) = removed {
                    if let Some(dst) = self.config.folders.iter_mut().find(|f| f.id == to_folder) {
                        dst.items.push(item);
                    }
                    self.save();
                    self.sync_all_windows();
                }
            }
            AppAction::ReorderItem {
                folder_id,
                from_index,
                to_index,
            } => {
                if let Some(fc) = self.config.folders.iter_mut().find(|f| f.id == folder_id) {
                    if from_index < fc.items.len() && to_index < fc.items.len() {
                        let item = fc.items.remove(from_index);
                        fc.items.insert(to_index, item);
                        self.save();
                        self.sync_all_windows();
                    }
                }
            }
            AppAction::MoveFolder { folder_id, x, y } => {
                if let Some(fc) = self.config.folders.iter_mut().find(|f| f.id == folder_id) {
                    fc.x = x;
                    fc.y = y;
                    self.save();
                }
            }
            AppAction::ResizeFolder {
                folder_id,
                custom_size,
                grid,
            } => {
                if let Some(fc) = self.config.folders.iter_mut().find(|f| f.id == folder_id) {
                    fc.custom_size = custom_size;
                    fc.grid = grid;
                    self.save();
                    self.sync_all_windows();
                }
            }
            AppAction::NewFolder(grid) => {
                let offset = (self.config.folders.len() as i32) * 32;
                let fc = FolderConfig::new(
                    format!("Folder {}", self.config.folders.len() + 1),
                    96 + offset,
                    96 + offset,
                    grid,
                );
                let id = fc.id.clone();
                self.config.folders.push(fc.clone());
                self.save();
                let others = self.other_folders_for(&id);
                if let Some(win) = FolderWindow::create(
                    Rc::clone(&self.gfx),
                    fc,
                    others,
                    self.config.scale,
                    self.config.snap_grid,
                    self.config.lock_positions,
                    self.config.glass,
                ) {
                    self.folders.insert(id, win);
                }
                self.sync_all_windows();
            }
            AppAction::DeleteFolder(folder_id) => {
                if let Some(ref p) = self.popup {
                    if p.folder_id == folder_id {
                        if let Some(old) = self.popup.take() {
                            old.close();
                        }
                    }
                }
                if let Some(win) = self.folders.remove(&folder_id) {
                    win.destroy();
                }
                self.config.folders.retain(|f| f.id != folder_id);
                self.save();
                self.sync_all_windows();
            }
            AppAction::SetScale(scale) => {
                self.config.scale = scale;
                self.save();
                self.sync_all_windows();
            }
            AppAction::ToggleLock => {
                self.config.lock_positions = !self.config.lock_positions;
                self.save();
                self.sync_all_windows();
            }
            AppAction::ToggleStartup => {
                let enabled = is_startup_enabled();
                set_startup_enabled(!enabled);
            }
            AppAction::OpenGlobalSettings => {
                open_global_settings_window(self.config.glass, self.config.snap_grid);
            }
            AppAction::OpenFolderOverrideSettings(folder_id) => {
                if let Some(fc) = self.config.folders.iter().find(|f| f.id == folder_id) {
                    let effective = self.config.glass.with_override(fc.style_override.as_ref());
                    open_folder_override_window(folder_id, &fc.title, effective);
                }
            }
            AppAction::ApplyGlobalStyle { glass, snap_grid } => {
                self.config.glass = glass;
                self.config.snap_grid = snap_grid;
                self.save();
                self.sync_all_windows();
            }
            AppAction::ApplyFolderOverride {
                folder_id,
                style_override,
            } => {
                if let Some(fc) = self.config.folders.iter_mut().find(|f| f.id == folder_id) {
                    fc.style_override = style_override;
                    self.save();
                    self.sync_all_windows();
                }
            }
            AppAction::OpenConfigFile => {
                let h = HSTRING::from(self.config_path.to_string_lossy().as_ref());
                unsafe {
                    let _ = ShellExecuteW(
                        None,
                        w!("open"),
                        PCWSTR(h.as_ptr()),
                        None,
                        None,
                        SW_SHOWNORMAL,
                    );
                }
            }
            AppAction::Quit => {
                if let Some(old) = self.popup.take() {
                    old.close();
                }
                for (_, win) in self.folders.drain() {
                    win.destroy();
                }
                self.tray.take();
                unsafe { PostQuitMessage(0) };
            }
        }
    }
}

unsafe extern "system" fn controller_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_ACTION => {
            let actions = drain_actions();
            for act in actions {
                // Take controller out temporarily? No — modal dialogs like PromptAddApp pump messages,
                // so we use try_borrow_mut or process modals safely by taking APP out and putting back!
                let maybe_app = APP.with(|cell| cell.borrow_mut().take());
                if let Some(mut app) = maybe_app {
                    app.handle_action(act);
                    APP.with(|cell| *cell.borrow_mut() = Some(app));
                }
            }
            return LRESULT(0);
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            APP.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(ref mut app) = *borrow {
                        app.gfx.reload_wallpaper();
                        app.sync_all_windows();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_TRAY_ICON => {
            let event = (lparam.0 & 0xFFFF) as u32;
            if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                let cmd = APP.with(|cell| {
                    let borrow = cell.borrow();
                    if let Some(ref app) = *borrow {
                        if let Some(ref tray) = app.tray {
                            return tray.show_menu(app.config.lock_positions, app.config.scale);
                        }
                    }
                    0
                });
                match cmd {
                    TRAY_NEW_2X2 => post_action(AppAction::NewFolder(GridLayout::TWO_BY_TWO)),
                    TRAY_NEW_3X3 => post_action(AppAction::NewFolder(GridLayout::THREE_BY_THREE)),
                    TRAY_NEW_2X4 => post_action(AppAction::NewFolder(GridLayout::TWO_BY_FOUR)),
                    TRAY_SCALE_SMALL => post_action(AppAction::SetScale(CardScale::Small)),
                    TRAY_SCALE_MEDIUM => post_action(AppAction::SetScale(CardScale::Medium)),
                    TRAY_SCALE_LARGE => post_action(AppAction::SetScale(CardScale::Large)),
                    TRAY_SETTINGS => post_action(AppAction::OpenGlobalSettings),
                    TRAY_LOCK => post_action(AppAction::ToggleLock),
                    TRAY_STARTUP => post_action(AppAction::ToggleStartup),
                    TRAY_OPEN_CONFIG => post_action(AppAction::OpenConfigFile),
                    TRAY_EXIT => post_action(AppAction::Quit),
                    _ => {}
                }
            }
            return LRESULT(0);
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    unsafe {
        // Single-instance check
        let _mutex = CreateMutexW(None, true, w!("Global\\GlassFoldersSingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);

        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("GlassFoldersController");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(controller_wndproc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let Ok(controller_hwnd) = CreateWindowExW(
            Default::default(),
            class_name,
            w!("GlassFoldersController"),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        ) else {
            return;
        };
        set_controller_hwnd(controller_hwnd);

        let Ok(gfx) = GraphicsContext::new() else {
            return;
        };
        let gfx = Rc::new(gfx);

        let (config, config_path) = load_or_init();
        let tray = TrayIcon::new(controller_hwnd);

        let mut controller = AppController {
            gfx,
            config,
            config_path,
            controller_hwnd,
            tray,
            folders: HashMap::new(),
            popup: None,
        };
        controller.spawn_all_folders();

        APP.with(|cell| *cell.borrow_mut() = Some(controller));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        APP.with(|cell| {
            let _ = cell.borrow_mut().take();
        });
    }
}

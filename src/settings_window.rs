use crate::actions::{post_action, AppAction};
use crate::config::{GlassOverride, GlassStyle};
use crate::desktop::RectF;
use crate::glass::{GlassSurface, GraphicsContext};
use crate::renderer::*;
use std::{cell::RefCell, rc::Rc};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::UI::{
    Controls::Dialogs::*,
    Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
    WindowsAndMessaging::*,
};

const WIDTH: f32 = 444.0;
const ROWS: [(&str, i32, i32, &str); 5] = [
    ("Blur", 0, 60, "px"),
    ("Tint", 5, 90, "%"),
    ("Highlight", 0, 80, "%"),
    ("Corners", 6, 48, "px"),
    ("Snap grid", 1, 48, "px"),
];
fn preset(id: usize) -> GlassStyle {
    let mut s = GlassStyle::default();
    match id {
        0 => {
            s.tint_color = [27, 51, 73];
            s.tint_opacity = 0.12;
            s.blur_radius = 7.0;
            s.border_opacity = 0.56;
        }
        1 => {
            s.tint_color = [44, 59, 80];
            s.tint_opacity = 0.32;
            s.blur_radius = 32.0;
        }
        2 => {
            s.tint_color = [14, 16, 25];
            s.tint_opacity = 0.68;
            s.blur_radius = 24.0;
            s.border_opacity = 0.24;
        }
        _ => {}
    }
    s
}
struct Panel {
    gfx: Rc<GraphicsContext>,
    surface: GlassSurface,
    dpi: f32,
    glass: GlassStyle,
    snap: i32,
    folder: Option<String>,
    title: String,
    drag: Option<usize>,
    focus: usize,
}
impl Panel {
    fn height(&self) -> f32 {
        if self.folder.is_some() {
            204.0
        } else {
            392.0
        }
    }
    fn rows(&self) -> std::ops::Range<usize> {
        if self.folder.is_some() {
            1..2
        } else {
            0..5
        }
    }
    fn y(&self, i: usize) -> f32 {
        if self.folder.is_some() {
            88.0
        } else {
            132.0 + 36.0 * i as f32
        }
    }
    fn values(&self) -> [i32; 5] {
        let s = self.glass;
        [
            s.blur_radius.round() as i32,
            (100.0 * s.tint_opacity).round() as i32,
            (100.0 * s.border_opacity).round() as i32,
            s.corner_radius.round() as i32,
            self.snap,
        ]
    }
    fn update(&mut self, i: usize, v: i32) {
        let v = v.clamp(ROWS[i].1, ROWS[i].2);
        match i {
            0 => self.glass.blur_radius = v as f32,
            1 => self.glass.tint_opacity = v as f32 / 100.0,
            2 => self.glass.border_opacity = v as f32 / 100.0,
            3 => self.glass.corner_radius = v as f32,
            _ => self.snap = v,
        }
        self.apply();
    }
    fn apply(&self) {
        if let Some(id) = &self.folder {
            post_action(AppAction::ApplyFolderOverride {
                folder_id: id.clone(),
                style_override: Some(GlassOverride {
                    tint_color: Some(self.glass.tint_color),
                    tint_opacity: Some(self.glass.tint_opacity),
                }),
            })
        } else {
            post_action(AppAction::ApplyGlobalStyle {
                glass: self.glass,
                snap_grid: self.snap,
            })
        }
        self.draw();
    }
    fn draw(&self) {
        unsafe {
            let ctx = &self.surface.d2d_ctx;
            let h = self.height();
            ctx.BeginDraw();
            ctx.Clear(Some(&color(0.0, 0.0, 0.0, 0.0)));
            let backdrop = BackdropContext {
                d2d_factory: &self.gfx.d2d_factory,
                blurred_wallpaper: None,
                monitor_rect: RECT::default(),
                downscale: 1.0,
                window_pos_px: (0, 0),
                dpi_scale: self.dpi,
            };
            draw_frosted_glass_card(
                ctx,
                &backdrop,
                WIDTH,
                h,
                24.0,
                GlassStyle {
                    tint_color: [13, 21, 34],
                    tint_opacity: 0.88,
                    ..Default::default()
                },
                false,
            );
            let rect = |x, y, w, h| RectF { x, y, w, h };
            let pill = |r: RectF, radius, c| {
                if let Ok(b) = ctx.CreateSolidColorBrush(&c, None) {
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: to_d2d_rect(r),
                            radiusX: radius,
                            radiusY: radius,
                        },
                        &b,
                    );
                }
            };
            let text = |s: &str, r: RectF, size, center| {
                if let Some(fmt) = make_text_format(
                    &self.gfx.dwrite_factory,
                    size,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    if center {
                        DWRITE_TEXT_ALIGNMENT_CENTER
                    } else {
                        DWRITE_TEXT_ALIGNMENT_LEADING
                    },
                ) {
                    draw_shadowed_text(ctx, &fmt, s, r, color(1.0, 1.0, 1.0, 0.98));
                }
            };
            let button = |name: &str, x, y, selected| {
                let r = rect(x, y, 124.0, 36.0);
                pill(
                    r,
                    12.0,
                    if selected {
                        color(0.12, 0.46, 0.79, 0.93)
                    } else {
                        color(1.0, 1.0, 1.0, 0.115)
                    },
                );
                text(name, r, 13.0, true);
            };
            text(&self.title, rect(26.0, 14.0, 390.0, 36.0), 21.0, false);
            if self.folder.is_none() {
                for (i, label) in ["Crystal", "Frosted", "Smoky"].iter().enumerate() {
                    button(
                        label,
                        24.0 + i as f32 * 136.0,
                        64.0,
                        self.glass == preset(i),
                    );
                }
            }
            let accent = color(0.45, 0.82, 1.0, 1.0);
            for i in self.rows() {
                let (label, min, max, unit) = ROWS[i];
                let y = self.y(i);
                let v = self.values()[i];
                text(label, rect(26.0, y - 15.0, 96.0, 30.0), 13.0, false);
                let progress = 220.0 * ((v - min) as f32 / (max - min) as f32).clamp(0.0, 1.0);
                pill(
                    rect(126.0, y - 2.0, 220.0, 4.0),
                    2.0,
                    color(1.0, 1.0, 1.0, 0.24),
                );
                pill(rect(126.0, y - 2.0, progress, 4.0), 2.0, accent);
                if i == self.focus {
                    pill(
                        rect(115.0 + progress, y - 11.0, 22.0, 22.0),
                        11.0,
                        color(0.45, 0.82, 1.0, 0.26),
                    );
                }
                pill(rect(119.0 + progress, y - 7.0, 14.0, 14.0), 7.0, accent);
                text(
                    &format!("{v} {unit}"),
                    rect(358.0, y - 15.0, 68.0, 30.0),
                    13.0,
                    true,
                );
            }
            button("Tint color", 24.0, h - 60.0, false);
            let [r, g, b] = self.glass.tint_color;
            pill(
                rect(33.0, h - 49.0, 14.0, 14.0),
                7.0,
                color(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0),
            );
            button(
                if self.folder.is_some() {
                    "Use global"
                } else {
                    "Reset"
                },
                160.0,
                h - 60.0,
                false,
            );
            button("Done", 296.0, h - 60.0, true);
            let _ = ctx.EndDraw(None, None);
            self.surface.present();
        }
    }
}
unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<Panel>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, w, l);
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        drop(Box::from_raw(ptr));
        return DefWindowProcW(hwnd, msg, w, l);
    }
    let Ok(mut p) = (*ptr).try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, w, l);
    };
    let x = (l.0 as i16) as f32 / p.dpi;
    let y = ((l.0 >> 16) as i16) as f32 / p.dpi;
    match msg {
        WM_KEYDOWN => {
            let i = p.focus;
            let v = p.values()[i];
            match w.0 {
                13 | 27 => {
                    drop(p);
                    let _ = DestroyWindow(hwnd);
                }
                37 => p.update(i, v - 1),
                39 => p.update(i, v + 1),
                38 | 40 | 9 => {
                    if p.folder.is_none() {
                        p.focus = (i + if w.0 == 38 { 4 } else { 1 }) % 5;
                        p.draw();
                    }
                }
                _ => {}
            }
        }
        WM_LBUTTONDOWN | WM_MOUSEMOVE => {
            if msg == WM_LBUTTONDOWN {
                if y < 54.0 {
                    drop(p);
                    return SendMessageW(
                        hwnd,
                        WM_NCLBUTTONDOWN,
                        WPARAM(HTCAPTION as usize),
                        LPARAM(0),
                    );
                }
                if let Some(i) = p
                    .rows()
                    .find(|&i| (y - p.y(i)).abs() < 16.0 && (112.0..360.0).contains(&x))
                {
                    p.focus = i;
                    p.drag = Some(i);
                    SetCapture(hwnd);
                }
                if let Some(i) = (0..3).find(|i| {
                    (24.0 + 136.0 * (*i as f32)..148.0 + 136.0 * (*i as f32)).contains(&x)
                }) {
                    if p.folder.is_none() && (64.0..100.0).contains(&y) {
                        p.glass = preset(i);
                        p.apply();
                    }
                    if (p.height() - 60.0..p.height() - 24.0).contains(&y) {
                        match i {
                            0 => {
                                let [r, g, b] = p.glass.tint_color;
                                let mut colors = [COLORREF(0); 16];
                                let mut cc = CHOOSECOLORW {
                                    lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
                                    hwndOwner: hwnd,
                                    rgbResult: COLORREF(u32::from_le_bytes([r, g, b, 0])),
                                    lpCustColors: colors.as_mut_ptr(),
                                    Flags: CC_FULLOPEN | CC_RGBINIT,
                                    ..Default::default()
                                };
                                drop(p);
                                if ChooseColorW(&mut cc).as_bool() && IsWindow(hwnd).as_bool() {
                                    let mut p = (*ptr).borrow_mut();
                                    let [r, g, b, _] = cc.rgbResult.0.to_le_bytes();
                                    p.glass.tint_color = [r, g, b];
                                    p.apply();
                                }
                                return LRESULT(0);
                            }
                            1 if p.folder.is_none() => {
                                p.glass = GlassStyle::default();
                                p.snap = 16;
                                p.apply();
                            }
                            _ => {
                                if i == 1 {
                                    post_action(AppAction::ApplyFolderOverride {
                                        folder_id: p.folder.clone().unwrap(),
                                        style_override: None,
                                    });
                                }
                                drop(p);
                                let _ = DestroyWindow(hwnd);
                                return LRESULT(0);
                            }
                        }
                    }
                }
            }
            if let Some(i) = p.drag {
                let (_, min, max, _) = ROWS[i];
                let v = min
                    + (((x - 126.0) / 220.0).clamp(0.0, 1.0) * (max - min) as f32).round() as i32;
                if v != p.values()[i] {
                    p.update(i, v)
                } else if msg == WM_LBUTTONDOWN {
                    p.draw()
                }
            }
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            p.drag = None;
            drop(p);
            if msg == WM_LBUTTONUP {
                let _ = ReleaseCapture();
            }
        }
        _ => {
            drop(p);
            return DefWindowProcW(hwnd, msg, w, l);
        }
    }
    LRESULT(0)
}
pub fn show(
    gfx: Rc<GraphicsContext>,
    glass: GlassStyle,
    snap: i32,
    folder: Option<String>,
    title: String,
) {
    unsafe {
        let class = w!("GlassFoldersAppearance");
        let hinst =
            windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(panel_proc),
            hInstance: hinst.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        });
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let area = crate::desktop::work_area_for_point(pt.x, pt.y);
        let cx = (area.left + area.right) / 2;
        let cy = (area.top + area.bottom) / 2;
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW,
            class,
            w!("Glass Folders Appearance"),
            WS_POPUP,
            cx,
            cy,
            1,
            1,
            None,
            None,
            hinst,
            None,
        ) else {
            return;
        };
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let width = (WIDTH * dpi).round() as i32;
        let height = (if folder.is_some() { 204.0 } else { 392.0 } * dpi).round() as i32;
        let _ = SetWindowPos(
            hwnd,
            HWND_TOP,
            cx - width / 2,
            cy - height / 2,
            width,
            height,
            SWP_NOACTIVATE,
        );
        let Ok(surface) = GlassSurface::new(&gfx, hwnd, dpi) else {
            let _ = DestroyWindow(hwnd);
            return;
        };
        let focus = if folder.is_some() { 1 } else { 0 };
        let p = Panel {
            gfx,
            surface,
            glass,
            snap,
            folder,
            title,
            dpi,
            focus,
            drag: None,
        };
        p.draw();
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            Box::into_raw(Box::new(RefCell::new(p))) as isize,
        );
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

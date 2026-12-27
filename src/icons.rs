use crate::config::FolderItemTarget;
use std::collections::HashMap;
use std::os::windows::ffi::OsStrExt;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap1, ID2D1DeviceContext, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::UI::Shell::{
    FOLDERID_AppsFolder, IShellItemImageFactory, SHCreateItemFromParsingName,
    SHCreateItemInKnownFolder, KNOWN_FOLDER_FLAG, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};

pub struct IconCache {
    entries: HashMap<FolderItemTarget, Option<ID2D1Bitmap1>>,
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    pub fn get_or_load(
        &mut self,
        ctx: &ID2D1DeviceContext,
        target: &FolderItemTarget,
    ) -> Option<ID2D1Bitmap1> {
        if let Some(existing) = self.entries.get(target) {
            return existing.clone();
        }
        let loaded = extract_icon_bitmap(ctx, target, 128);
        self.entries.insert(target.clone(), loaded.clone());
        loaded
    }
}

fn extract_icon_bitmap(
    ctx: &ID2D1DeviceContext,
    target: &FolderItemTarget,
    size: i32,
) -> Option<ID2D1Bitmap1> {
    unsafe {
        let factory: IShellItemImageFactory = match target {
            FolderItemTarget::FilePath(path) => {
                let wide: Vec<u16> = path
                    .as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?
            }
            FolderItemTarget::AppUserModelId(aumid) => {
                let h = HSTRING::from(aumid.as_str());
                SHCreateItemInKnownFolder(
                    &FOLDERID_AppsFolder,
                    KNOWN_FOLDER_FLAG(0),
                    PCWSTR(h.as_ptr()),
                )
                .ok()?
            }
        };

        let hbitmap = factory
            .GetImage(
                SIZE { cx: size, cy: size },
                SIIGBF_BIGGERSIZEOK | SIIGBF_ICONONLY,
            )
            .or_else(|_| factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_BIGGERSIZEOK))
            .ok()?;

        let result = hbitmap_to_d2d_bitmap(ctx, hbitmap);
        let _ = DeleteObject(hbitmap);
        result
    }
}

unsafe fn hbitmap_to_d2d_bitmap(
    ctx: &ID2D1DeviceContext,
    hbitmap: HBITMAP,
) -> Option<ID2D1Bitmap1> {
    let mut bmp = BITMAP::default();
    if GetObjectW(
        hbitmap,
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bmp as *mut _ as *mut _),
    ) == 0
    {
        return None;
    }

    let width = bmp.bmWidth.max(1) as u32;
    let height = bmp.bmHeight.unsigned_abs().max(1);

    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32), // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let hdc = CreateCompatibleDC(None);
    let rows = GetDIBits(
        hdc,
        hbitmap,
        0,
        height,
        Some(pixels.as_mut_ptr() as *mut _),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    let _ = DeleteDC(hdc);
    if rows == 0 {
        return None;
    }

    // Premultiply alpha for Direct2D (Shell icons sometimes have straight alpha;
    // if all alpha bytes are 0 on an opaque legacy icon, treat alpha as 255).
    let has_any_alpha = pixels.chunks_exact(4).any(|p| p[3] != 0);
    if !has_any_alpha {
        for px in pixels.chunks_exact_mut(4) {
            if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                px[3] = 255;
            }
        }
    } else {
        for px in pixels.chunks_exact_mut(4) {
            let a = px[3] as u32;
            if a < 255 {
                px[0] = ((px[0] as u32 * a) / 255) as u8;
                px[1] = ((px[1] as u32 * a) / 255) as u8;
                px[2] = ((px[2] as u32 * a) / 255) as u8;
            }
        }
    }

    // Trim transparent shell padding and center on a square without stretching.
    let (pixels, width, height) = normalize_icon(pixels, width, height);
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: std::mem::ManuallyDrop::new(None),
    };

    ctx.CreateBitmap(
        D2D_SIZE_U { width, height },
        Some(pixels.as_ptr() as *const _),
        width * 4,
        &props,
    )
    .ok()
}

/// Launches either a filesystem item (.exe, .lnk, .url, file, folder) or a UWP/Store AUMID.
pub fn launch_target(target: &FolderItemTarget) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    unsafe {
        let open = windows::core::w!("open");
        match target {
            FolderItemTarget::FilePath(path) => {
                let wide: Vec<u16> = path
                    .as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let _ = ShellExecuteW(None, open, PCWSTR(wide.as_ptr()), None, None, SW_SHOWNORMAL);
            }
            FolderItemTarget::AppUserModelId(aumid) => {
                let shell_path = format!(r"shell:AppsFolder\{}", aumid);
                let h = HSTRING::from(shell_path);
                let _ = ShellExecuteW(None, open, PCWSTR(h.as_ptr()), None, None, SW_SHOWNORMAL);
            }
        }
    }
}

/// Opens Explorer and selects the file (for FilePath targets).
pub fn open_file_location(target: &FolderItemTarget) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    if let FolderItemTarget::FilePath(path) = target {
        let args = format!("/select,\"{}\"", path.display());
        let h_args = HSTRING::from(args);
        unsafe {
            let _ = ShellExecuteW(
                None,
                windows::core::w!("open"),
                windows::core::w!("explorer.exe"),
                PCWSTR(h_args.as_ptr()),
                None,
                SW_SHOWNORMAL,
            );
        }
    }
}

fn normalize_icon(pixels: Vec<u8>, w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for (idx, p) in pixels.chunks_exact(4).enumerate() {
        if p[3] < 12 {
            continue;
        }
        let (x, y) = (idx as u32 % w, idx as u32 / w);
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + 1);
        bottom = bottom.max(y + 1);
    }
    if left >= right || top >= bottom {
        return (pixels, w, h);
    }
    let side = (right - left).max(bottom - top);
    if w == side && h == side {
        return (pixels, w, h);
    }
    let mut out = vec![0; (side * side * 4) as usize];
    for y in top..bottom {
        let src = ((y * w + left) * 4) as usize;
        let dst = (((y - top + (side - (bottom - top)) / 2) * side + (side - (right - left)) / 2)
            * 4) as usize;
        let n = ((right - left) * 4) as usize;
        out[dst..dst + n].copy_from_slice(&pixels[src..src + n]);
    }
    (out, side, side)
}
#[test]
fn icon_padding() {
    let mut p = vec![0; 64];
    p[23] = 255;
    p[27] = 255;
    let (out, w, h) = normalize_icon(p, 4, 4);
    assert_eq!((w, h), (2, 2));
    assert_eq!(out[3], 255);
    assert_eq!(out[7], 255);
}

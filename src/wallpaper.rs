use std::path::PathBuf;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap1, ID2D1DeviceContext, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

pub struct WallpaperPixels {
    pub monitor_rect: RECT,
    pub width: u32,
    pub height: u32,
    pub downscale: f32,
    pub pbgra: Vec<u8>,
}

/// Loads and aspect-fills the current desktop wallpaper for the monitor containing (x, y)
/// at half resolution (fast GPU blur & 4× lower RAM) into a 32-bit premultiplied BGRA buffer.
pub fn load_wallpaper_for_point(x: i32, y: i32) -> Option<WallpaperPixels> {
    let monitor_rect = monitor_rect_for_point(x, y);
    let mon_w = (monitor_rect.right - monitor_rect.left).max(1) as u32;
    let mon_h = (monitor_rect.bottom - monitor_rect.top).max(1) as u32;

    let downscale = 0.5_f32;
    let target_w = ((mon_w as f32 * downscale).round() as u32).max(1);
    let target_h = ((mon_h as f32 * downscale).round() as u32).max(1);

    let path = resolve_wallpaper_path(x, y)?;
    let (pbgra, width, height) = decode_and_fill_wallpaper(&path, target_w, target_h)?;
    Some(WallpaperPixels {
        monitor_rect,
        width,
        height,
        downscale,
        pbgra,
    })
}

pub fn create_d2d_wallpaper_bitmap(
    ctx: &ID2D1DeviceContext,
    wp: &WallpaperPixels,
) -> Option<ID2D1Bitmap1> {
    unsafe {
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
            D2D_SIZE_U {
                width: wp.width,
                height: wp.height,
            },
            Some(wp.pbgra.as_ptr() as *const _),
            wp.width * 4,
            &props,
        )
        .ok()
    }
}

pub fn monitor_rect_for_point(x: i32, y: i32) -> RECT {
    unsafe {
        let mon = MonitorFromPoint(
            windows::Win32::Foundation::POINT { x, y },
            MONITOR_DEFAULTTONEAREST,
        );
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            info.rcMonitor
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            }
        }
    }
}

fn resolve_wallpaper_path(x: i32, y: i32) -> Option<PathBuf> {
    // 1. Try IDesktopWallpaper per-monitor (works for multi-monitor & Windows Spotlight)
    unsafe {
        if let Ok(dw) =
            CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_INPROC_SERVER)
        {
            if let Ok(count) = dw.GetMonitorDevicePathCount() {
                for i in 0..count {
                    if let Ok(id) = dw.GetMonitorDevicePathAt(i) {
                        if let Ok(rc) = dw.GetMonitorRECT(PCWSTR(id.0)) {
                            if x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom {
                                if let Ok(wp) = dw.GetWallpaper(PCWSTR(id.0)) {
                                    if let Ok(s) = wp.to_string() {
                                        let p = PathBuf::from(s);
                                        if p.exists() {
                                            return Some(p);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Ok(wp) = dw.GetWallpaper(PCWSTR::null()) {
                if let Ok(s) = wp.to_string() {
                    let p = PathBuf::from(s);
                    if p.exists() {
                        return Some(p);
                    }
                }
            }
        }
    }

    // 2. Fallback: SystemParametersInfoW(SPI_GETDESKWALLPAPER)
    unsafe {
        let mut buf = [0u16; 512];
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            if len > 0 {
                let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }

    // 3. Fallback: Windows TranscodedWallpaper
    if let Some(cfg) = dirs::config_dir() {
        let transcoded = cfg
            .join("Microsoft")
            .join("Windows")
            .join("Themes")
            .join("TranscodedWallpaper");
        if transcoded.exists() {
            return Some(transcoded);
        }
    }

    None
}

fn decode_and_fill_wallpaper(
    path: &PathBuf,
    target_w: u32,
    target_h: u32,
) -> Option<(Vec<u8>, u32, u32)> {
    use std::os::windows::ffi::OsStrExt;
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;

        let mut src_w = 0u32;
        let mut src_h = 0u32;
        frame.GetSize(&mut src_w, &mut src_h).ok()?;
        if src_w == 0 || src_h == 0 {
            return None;
        }

        // Aspect-fill (Windows default "Fill" wallpaper mode)
        let scale_x = target_w as f64 / src_w as f64;
        let scale_y = target_h as f64 / src_h as f64;
        let scale = scale_x.max(scale_y);
        let scaled_w = (src_w as f64 * scale).round().max(target_w as f64) as u32;
        let scaled_h = (src_h as f64 * scale).round().max(target_h as f64) as u32;

        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, scaled_w, scaled_h, WICBitmapInterpolationModeFant)
            .ok()?;

        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let crop_x = ((scaled_w - target_w) / 2) as i32;
        let crop_y = ((scaled_h - target_h) / 2) as i32;
        let clip_rect = windows::Win32::Graphics::Imaging::WICRect {
            X: crop_x,
            Y: crop_y,
            Width: target_w as i32,
            Height: target_h as i32,
        };

        let stride = target_w * 4;
        let mut buf = vec![0u8; (stride * target_h) as usize];
        converter.CopyPixels(&clip_rect, stride, &mut buf).ok()?;

        let _ = PWSTR::null();
        Some((buf, target_w, target_h))
    }
}

impl WallpaperPixels {
    pub fn luminance(&self, rc: RECT) -> f32 {
        let mut sum = 0.0;
        for row in 0..5 {
            for col in 0..7 {
                let x = (((rc.left + (rc.right - rc.left) * (2 * col + 1) / 14
                    - self.monitor_rect.left) as f32
                    * self.downscale)
                    .max(0.0) as u32)
                    .min(self.width - 1);
                let y = (((rc.top + (rc.bottom - rc.top) * (2 * row + 1) / 10
                    - self.monitor_rect.top) as f32
                    * self.downscale)
                    .max(0.0) as u32)
                    .min(self.height - 1);
                let i = ((y * self.width + x) * 4) as usize;
                sum += self.pbgra[i] as f32 * 0.072
                    + self.pbgra[i + 1] as f32 * 0.715
                    + self.pbgra[i + 2] as f32 * 0.213;
            }
        }
        sum / (35.0 * 255.0)
    }
}

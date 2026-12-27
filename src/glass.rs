use crate::wallpaper::{load_wallpaper_for_point, WallpaperPixels};
use std::cell::RefCell;
use windows::core::{h, Interface, Result};
use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Foundation::TimeSpan;
use windows::System::DispatcherQueueController;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
    DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{Compositor, ContainerVisual, SpriteVisual};

pub struct GraphicsContext {
    pub d3d_device: ID3D11Device,
    pub dxgi_factory: IDXGIFactory2,
    pub d2d_factory: ID2D1Factory1,
    pub d2d_device: ID2D1Device,
    pub dwrite_factory: IDWriteFactory,
    pub compositor: Compositor,
    _dispatcher_queue: DispatcherQueueController,
    wallpaper_cache: RefCell<std::collections::HashMap<(i32, i32), Option<WallpaperPixels>>>,
    wallpaper_gen: RefCell<u64>,
}

impl GraphicsContext {
    pub fn new() -> Result<Self> {
        unsafe {
            let options = DispatcherQueueOptions {
                dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            };
            let dispatcher_queue = CreateDispatcherQueueController(options)?;

            let mut d3d_device = None;
            let feature_levels = [D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                None,
            )?;
            let d3d_device = d3d_device.unwrap();
            let dxgi_device: IDXGIDevice = d3d_device.cast()?;
            let dxgi_factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;

            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let compositor = Compositor::new()?;

            let initial_wp = Default::default();

            Ok(Self {
                d3d_device,
                dxgi_factory,
                d2d_factory,
                d2d_device,
                dwrite_factory,
                compositor,
                _dispatcher_queue: dispatcher_queue,
                wallpaper_cache: RefCell::new(initial_wp),
                wallpaper_gen: RefCell::new(1),
            })
        }
    }

    pub fn reload_wallpaper(&self) {
        self.wallpaper_cache.borrow_mut().clear();
        *self.wallpaper_gen.borrow_mut() += 1;
    }

    pub fn wallpaper_gen(&self) -> u64 {
        *self.wallpaper_gen.borrow()
    }

    pub fn with_wallpaper<F, R>(&self, mon: windows::Win32::Foundation::RECT, f: F) -> Option<R>
    where
        F: FnOnce(&WallpaperPixels) -> R,
    {
        self.wallpaper_cache
            .borrow_mut()
            .entry((mon.left, mon.top))
            .or_insert_with(|| load_wallpaper_for_point(mon.left, mon.top))
            .as_ref()
            .map(f)
    }
}

pub struct GlassSurface {
    compositor: Compositor,
    _target: DesktopWindowTarget,
    _root: ContainerVisual,
    content_visual: SpriteVisual,
    swap_chain: IDXGISwapChain1,
    pub d2d_ctx: ID2D1DeviceContext,
    width_px: u32,
    height_px: u32,
}

impl GlassSurface {
    pub fn new(gfx: &GraphicsContext, hwnd: HWND, dpi_scale: f32) -> Result<Self> {
        unsafe {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let width_px = (rc.right - rc.left).max(1) as u32;
            let height_px = (rc.bottom - rc.top).max(1) as u32;

            let desktop_interop: ICompositorDesktopInterop = gfx.compositor.cast()?;
            let target = desktop_interop.CreateDesktopWindowTarget(hwnd, false)?;
            let root = gfx.compositor.CreateContainerVisual()?;
            root.SetSize(Vector2::new(width_px as f32, height_px as f32))?;
            target.SetRoot(&root)?;

            let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width_px,
                Height: height_px,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            let swap_chain =
                gfx.dxgi_factory
                    .CreateSwapChainForComposition(&gfx.d3d_device, &sc_desc, None)?;

            let comp_interop: ICompositorInterop = gfx.compositor.cast()?;
            let comp_surface = comp_interop.CreateCompositionSurfaceForSwapChain(&swap_chain)?;
            let surface_brush = gfx
                .compositor
                .CreateSurfaceBrushWithSurface(&comp_surface)?;

            let content_visual = gfx.compositor.CreateSpriteVisual()?;
            content_visual.SetSize(Vector2::new(width_px as f32, height_px as f32))?;
            content_visual.SetBrush(&surface_brush)?;

            root.Children()?.InsertAtTop(&content_visual)?;

            let d2d_ctx = gfx
                .d2d_device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            bind_swapchain_target(&d2d_ctx, &swap_chain, dpi_scale)?;

            Ok(Self {
                compositor: gfx.compositor.clone(),
                _target: target,
                _root: root,
                content_visual,
                swap_chain,
                d2d_ctx,
                width_px,
                height_px,
            })
        }
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32, dpi_scale: f32) -> Result<()> {
        let width_px = width_px.max(1);
        let height_px = height_px.max(1);
        if width_px != self.width_px || height_px != self.height_px {
            unsafe {
                self.d2d_ctx.SetTarget(None);
                self.swap_chain.ResizeBuffers(
                    2,
                    width_px,
                    height_px,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
                bind_swapchain_target(&self.d2d_ctx, &self.swap_chain, dpi_scale)?;
            }
            self.width_px = width_px;
            self.height_px = height_px;
        }
        let _ = self
            ._root
            .SetSize(Vector2::new(width_px as f32, height_px as f32));
        let _ = self
            .content_visual
            .SetSize(Vector2::new(width_px as f32, height_px as f32));
        Ok(())
    }

    pub fn fade(&self, opacity: f32) {
        if let Ok(anim) = self.compositor.CreateScalarKeyFrameAnimation() {
            let _ = anim.InsertKeyFrame(1.0, opacity);
            let _ = anim.SetDuration(windows::Foundation::TimeSpan { Duration: 2200000 });
            let _ = self.content_visual.StartAnimation(h!("Opacity"), &anim);
        }
    }
    pub fn present(&self) {
        unsafe {
            let _ = self.swap_chain.Present(1, DXGI_PRESENT(0));
        }
    }

    /// Runs a native DWM GPU-composited spring open transition (60/120/144/240 FPS)
    /// directly on the Windows.UI.Composition visual without CPU redraws.
    pub fn animate_popup_open(&self, origin_dx_px: f32, origin_dy_px: f32) {
        let cx = self.width_px as f32 * 0.5;
        let cy = self.height_px as f32 * 0.5;
        let _ = self
            .content_visual
            .SetCenterPoint(Vector3::new(cx, cy, 0.0));

        // Springy cubic-bezier overshoot for scale & glide, crisp ease-out for opacity
        if let (Ok(spring_ease), Ok(fade_ease)) = (
            self.compositor
                .CreateCubicBezierEasingFunction(Vector2::new(0.22, 1.16), Vector2::new(0.36, 1.0)),
            self.compositor
                .CreateCubicBezierEasingFunction(Vector2::new(0.0, 0.0), Vector2::new(0.25, 1.0)),
        ) {
            let dur_open = TimeSpan {
                Duration: 260 * 10_000, // 260ms
            };
            let dur_fade = TimeSpan {
                Duration: 180 * 10_000, // 180ms
            };

            if let Ok(scale_anim) = self.compositor.CreateVector3KeyFrameAnimation() {
                let _ = scale_anim.InsertKeyFrame(0.0, Vector3::new(0.55, 0.55, 1.0));
                let _ = scale_anim.InsertKeyFrameWithEasingFunction(
                    1.0,
                    Vector3::new(1.0, 1.0, 1.0),
                    &spring_ease,
                );
                let _ = scale_anim.SetDuration(dur_open);
                let _ = self.content_visual.StartAnimation(h!("Scale"), &scale_anim);
            }

            if let Ok(offset_anim) = self.compositor.CreateVector3KeyFrameAnimation() {
                let _ =
                    offset_anim.InsertKeyFrame(0.0, Vector3::new(origin_dx_px, origin_dy_px, 0.0));
                let _ = offset_anim.InsertKeyFrameWithEasingFunction(
                    1.0,
                    Vector3::new(0.0, 0.0, 0.0),
                    &spring_ease,
                );
                let _ = offset_anim.SetDuration(dur_open);
                let _ = self
                    .content_visual
                    .StartAnimation(h!("Offset"), &offset_anim);
            }

            if let Ok(op_anim) = self.compositor.CreateScalarKeyFrameAnimation() {
                let _ = op_anim.InsertKeyFrame(0.0, 0.0);
                let _ = op_anim.InsertKeyFrameWithEasingFunction(1.0, 1.0, &fade_ease);
                let _ = op_anim.SetDuration(dur_fade);
                let _ = self.content_visual.StartAnimation(h!("Opacity"), &op_anim);
            }
        }
    }

    /// Runs a native DWM GPU-composited shrink-back & fade-out close transition.
    pub fn animate_popup_close(&self, origin_dx_px: f32, origin_dy_px: f32) {
        let cx = self.width_px as f32 * 0.5;
        let cy = self.height_px as f32 * 0.5;
        let _ = self
            .content_visual
            .SetCenterPoint(Vector3::new(cx, cy, 0.0));

        if let Ok(ease) = self
            .compositor
            .CreateCubicBezierEasingFunction(Vector2::new(0.4, 0.0), Vector2::new(0.85, 1.0))
        {
            let dur = TimeSpan {
                Duration: 165 * 10_000, // 165ms
            };

            if let Ok(scale_anim) = self.compositor.CreateVector3KeyFrameAnimation() {
                let _ = scale_anim.InsertKeyFrameWithEasingFunction(
                    1.0,
                    Vector3::new(0.62, 0.62, 1.0),
                    &ease,
                );
                let _ = scale_anim.SetDuration(dur);
                let _ = self.content_visual.StartAnimation(h!("Scale"), &scale_anim);
            }

            if let Ok(offset_anim) = self.compositor.CreateVector3KeyFrameAnimation() {
                let _ = offset_anim.InsertKeyFrameWithEasingFunction(
                    1.0,
                    Vector3::new(origin_dx_px * 0.7, origin_dy_px * 0.7, 0.0),
                    &ease,
                );
                let _ = offset_anim.SetDuration(dur);
                let _ = self
                    .content_visual
                    .StartAnimation(h!("Offset"), &offset_anim);
            }

            if let Ok(op_anim) = self.compositor.CreateScalarKeyFrameAnimation() {
                let _ = op_anim.InsertKeyFrameWithEasingFunction(1.0, 0.0, &ease);
                let _ = op_anim.SetDuration(dur);
                let _ = self.content_visual.StartAnimation(h!("Opacity"), &op_anim);
            }
        }
    }
}

unsafe fn bind_swapchain_target(
    d2d_ctx: &ID2D1DeviceContext,
    swap_chain: &IDXGISwapChain1,
    dpi_scale: f32,
) -> Result<()> {
    let surface: IDXGISurface = swap_chain.GetBuffer(0)?;
    let dpi = 96.0 * dpi_scale;
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: dpi,
        dpiY: dpi,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        colorContext: std::mem::ManuallyDrop::new(None),
    };
    let bitmap: ID2D1Bitmap1 = d2d_ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
    d2d_ctx.SetTarget(&bitmap);
    d2d_ctx.SetDpi(dpi, dpi);
    Ok(())
}

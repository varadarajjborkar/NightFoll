//! screen_capture and system_screenshot.
//!
//! Primary path: Windows.Graphics.Capture (hardware accelerated content,
//! occluded windows, no cursor). Fallback: GDI (`BitBlt` for the screen,
//! `PrintWindow` with PW_RENDERFULLCONTENT for a window). `NF_CAPTURE=gdi` or
//! `NF_CAPTURE=wgc` forces one path, which the latency bench uses.

use super::wm;
use crate::image::{screenshot_name, Bgra};
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{arg_i64, arg_str, Args};
use std::time::{Duration, Instant};
use windows::core::{factory, Interface};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowRect, IsIconic, IsWindow};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    Screen,
    Window,
}

struct Shot {
    pub image: Bgra,
    /// top-left of the image in virtual-screen pixels
    pub origin: (i32, i32),
    pub method: &'static str,
    pub title: String,
}

fn forced_method() -> Option<&'static str> {
    match std::env::var("NF_CAPTURE").ok().as_deref() {
        Some("gdi") => Some("gdi"),
        Some("wgc") => Some("wgc"),
        _ => None,
    }
}

// ---------------------------------------------------------------- targets

enum Source {
    Monitor { hmon: isize, rect: RECT },
    Window { hwnd: isize, title: String },
}

fn primary_monitor() -> Result<Source, ToolError> {
    let mons = wm::monitors();
    let (h, r, _) = mons
        .first()
        .copied()
        .ok_or_else(|| ToolError::failed("no display found"))?;
    Ok(Source::Monitor { hmon: h, rect: r })
}

fn front_window() -> Option<Source> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() || !IsWindow(Some(hwnd)).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let title = wm::foreground_window().map(|w| w.title).unwrap_or_default();
        if title.is_empty() {
            // the shell (desktop, taskbar) is not a window worth capturing
            return None;
        }
        Some(Source::Window { hwnd: hwnd.0 as isize, title })
    }
}

fn resolve(target: Target) -> Result<Source, ToolError> {
    match target {
        Target::Screen => primary_monitor(),
        Target::Window => match front_window() {
            Some(s) => Ok(s),
            None => primary_monitor(),
        },
    }
}

// ---------------------------------------------------------------- WGC

fn d3d_device() -> Result<(ID3D11Device, ID3D11DeviceContext, IDirect3DDevice), ToolError> {
    let mut dev: Option<ID3D11Device> = None;
    let mut ctx: Option<ID3D11DeviceContext> = None;
    let mut last = None;
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let r = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )
        };
        match r {
            Ok(()) => {
                last = None;
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    if let Some(e) = last {
        return Err(e.into());
    }
    let dev = dev.ok_or_else(|| ToolError::failed("no D3D11 device"))?;
    let ctx = ctx.ok_or_else(|| ToolError::failed("no D3D11 context"))?;
    let dxgi: IDXGIDevice = dev.cast()?;
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? };
    let d3d: IDirect3DDevice = inspectable.cast()?;
    Ok((dev, ctx, d3d))
}

fn wgc_item(src: &Source) -> Result<GraphicsCaptureItem, ToolError> {
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    unsafe {
        Ok(match src {
            Source::Monitor { hmon, .. } => interop.CreateForMonitor(HMONITOR(*hmon as *mut _))?,
            Source::Window { hwnd, .. } => interop.CreateForWindow(HWND(*hwnd as *mut _))?,
        })
    }
}

fn capture_wgc(src: &Source) -> Result<Bgra, ToolError> {
    if !GraphicsCaptureSession_supported() {
        return Err(ToolError::unsupported("Windows.Graphics.Capture is not supported here"));
    }
    let (dev, ctx, d3d) = d3d_device()?;
    let item = wgc_item(src)?;
    let size = item.Size()?;
    if size.Width <= 0 || size.Height <= 0 {
        return Err(ToolError::failed("capture item has no size"));
    }
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &d3d,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        1,
        size,
    )?;
    let session = pool.CreateCaptureSession(&item)?;
    let _ = session.SetIsCursorCaptureEnabled(false);
    // no yellow border where the OS allows it (Windows 11 22H2 and later)
    let _ = session.SetIsBorderRequired(false);
    session.StartCapture()?;
    let started = Instant::now();
    let frame = loop {
        match pool.TryGetNextFrame() {
            Ok(f) => break Ok(f),
            Err(_) if started.elapsed() > Duration::from_millis(1500) => {
                break Err(ToolError::timeout("no frame from Windows.Graphics.Capture within 1.5 s"))
            }
            Err(_) => std::thread::sleep(Duration::from_millis(4)),
        }
    };
    let result = frame.and_then(|frame| {
        let content = frame.ContentSize()?;
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        let tex: ID3D11Texture2D = unsafe { access.GetInterface()? };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { tex.GetDesc(&mut desc) };
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        desc.MiscFlags = 0;
        let mut staging: Option<ID3D11Texture2D> = None;
        unsafe { dev.CreateTexture2D(&desc, None, Some(&mut staging))? };
        let staging = staging.ok_or_else(|| ToolError::failed("no staging texture"))?;
        unsafe {
            ctx.CopyResource(&staging, &tex);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let (w, h) = (desc.Width as usize, desc.Height as usize);
            let mut data = Vec::with_capacity(w * h * 4);
            for row in 0..h {
                let p = (map.pData as *const u8).add(row * map.RowPitch as usize);
                data.extend_from_slice(std::slice::from_raw_parts(p, w * 4));
            }
            ctx.Unmap(&staging, 0);
            let img = Bgra::new(desc.Width, desc.Height, data);
            let (cw, ch) = (content.Width.max(1) as u32, content.Height.max(1) as u32);
            Ok::<Bgra, ToolError>(if cw < img.width || ch < img.height { img.crop(0, 0, cw, ch) } else { img })
        }
    });
    let _ = session.Close();
    let _ = pool.Close();
    result
}

#[allow(non_snake_case)]
fn GraphicsCaptureSession_supported() -> bool {
    windows::Graphics::Capture::GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

// ---------------------------------------------------------------- GDI

struct Dc(HDC);
impl Drop for Dc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}

fn dib_pixels(mem: HDC, bmp: HBITMAP, w: i32, h: i32) -> Result<Vec<u8>, ToolError> {
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = 0; // BI_RGB
    let mut data = vec![0u8; w as usize * h as usize * 4];
    let got = unsafe { GetDIBits(mem, bmp, 0, h as u32, Some(data.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS) };
    if got == 0 {
        return Err(ToolError::failed("GetDIBits failed"));
    }
    for px in data.chunks_exact_mut(4) {
        px[3] = 255;
    }
    Ok(data)
}

fn capture_gdi(src: &Source) -> Result<(Bgra, (i32, i32)), ToolError> {
    unsafe {
        match src {
            Source::Monitor { rect, .. } => {
                let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
                let screen = GetDC(None);
                let mem = Dc(CreateCompatibleDC(Some(screen)));
                let bmp = CreateCompatibleBitmap(screen, w, h);
                let old = SelectObject(mem.0, bmp.into());
                let ok = BitBlt(mem.0, 0, 0, w, h, Some(screen), rect.left, rect.top, SRCCOPY | CAPTUREBLT);
                let pixels = if ok.is_ok() { dib_pixels(mem.0, bmp, w, h) } else { Err(ToolError::failed("BitBlt failed")) };
                SelectObject(mem.0, old);
                let _ = DeleteObject(bmp.into());
                ReleaseDC(None, screen);
                Ok((Bgra::new(w as u32, h as u32, pixels?), (rect.left, rect.top)))
            }
            Source::Window { hwnd, .. } => {
                let hwnd = HWND(*hwnd as *mut _);
                let mut wr = RECT::default();
                GetWindowRect(hwnd, &mut wr)?;
                let (w, h) = (wr.right - wr.left, wr.bottom - wr.top);
                if w <= 0 || h <= 0 {
                    return Err(ToolError::failed("window has no size"));
                }
                let screen = GetDC(None);
                let mem = Dc(CreateCompatibleDC(Some(screen)));
                let bmp = CreateCompatibleBitmap(screen, w, h);
                let old = SelectObject(mem.0, bmp.into());
                // PW_RENDERFULLCONTENT (2) includes DirectComposition content
                let ok = PrintWindow(hwnd, mem.0, PRINT_WINDOW_FLAGS(2));
                let pixels = if ok.as_bool() { dib_pixels(mem.0, bmp, w, h) } else { Err(ToolError::failed("PrintWindow failed")) };
                SelectObject(mem.0, old);
                let _ = DeleteObject(bmp.into());
                ReleaseDC(None, screen);
                let img = Bgra::new(w as u32, h as u32, pixels?);
                // trim the invisible resize border so the image matches the visible window
                let mut ext = RECT::default();
                let have = DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    &mut ext as *mut _ as *mut _,
                    std::mem::size_of::<RECT>() as u32,
                )
                .is_ok();
                if have && ext.right > ext.left {
                    let img = img.crop(ext.left - wr.left, ext.top - wr.top, (ext.right - ext.left) as u32, (ext.bottom - ext.top) as u32);
                    Ok((img, (ext.left, ext.top)))
                } else {
                    Ok((img, (wr.left, wr.top)))
                }
            }
        }
    }
}

// ---------------------------------------------------------------- shared

fn grab(target: Target) -> Result<Shot, ToolError> {
    let src = resolve(target)?;
    let (title, origin_hint) = match &src {
        Source::Window { title, .. } => (title.clone(), None),
        Source::Monitor { rect, .. } => (String::new(), Some((rect.left, rect.top))),
    };
    let force = forced_method();
    let mut wgc_err = None;
    if force != Some("gdi") {
        match capture_wgc(&src) {
            Ok(img) if !img.looks_blank() || force == Some("wgc") => {
                let origin = match &src {
                    Source::Monitor { rect, .. } => (rect.left, rect.top),
                    Source::Window { hwnd, .. } => window_origin(*hwnd),
                };
                return Ok(Shot { image: img, origin, method: "wgc", title });
            }
            Ok(_) => wgc_err = Some("Windows.Graphics.Capture returned a black frame".to_string()),
            Err(e) => {
                if force == Some("wgc") {
                    return Err(e);
                }
                wgc_err = Some(e.message);
            }
        }
    }
    match capture_gdi(&src) {
        Ok((img, origin)) => Ok(Shot { image: img, origin, method: "gdi", title }),
        Err(e) => {
            let _ = origin_hint;
            Err(match wgc_err {
                Some(w) => ToolError::failed(format!("capture failed ({w}; GDI: {})", e.message)),
                None => e,
            })
        }
    }
}

fn window_origin(hwnd: isize) -> (i32, i32) {
    let h = HWND(hwnd as *mut _);
    unsafe {
        let mut ext = RECT::default();
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut ext as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32).is_ok() {
            return (ext.left, ext.top);
        }
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        (r.left, r.top)
    }
}

fn parse_target(a: &Args, default: Target) -> Result<Target, ToolError> {
    match arg_str(a, "target") {
        None => Ok(default),
        Some("screen") => Ok(Target::Screen),
        Some("window") => Ok(Target::Window),
        Some(o) => Err(ToolError::failed(format!("unknown target '{o}', use screen or window"))),
    }
}

pub fn screen_capture(a: &Args) -> ToolResult {
    let target = parse_target(a, Target::Window)?;
    let max_side = arg_i64(a, "max_side").unwrap_or(1280).clamp(64, 8192) as u32;
    let shot = grab(target)?;
    let (full_w, full_h) = (shot.image.width, shot.image.height);
    let img = shot.image.fit(max_side);
    let scale = full_w as f64 / img.width as f64;
    let png = img.to_png().map_err(ToolError::failed)?;
    let what = if shot.title.is_empty() { "screen".to_string() } else { format!("window '{}'", shot.title) };
    let mut out = Out::new(format!("Captured the {what} at {}x{}.", img.width, img.height))
        .with("width", img.width)
        .with("height", img.height)
        .with("screen_width", full_w)
        .with("screen_height", full_h)
        .with("scale", (scale * 1000.0).round() / 1000.0)
        .with("origin_x", shot.origin.0)
        .with("origin_y", shot.origin.1)
        .with("screen_per_pixel", (scale * 1000.0).round() / 1000.0)
        .with("method", shot.method)
        .with("bytes", png.len());
    if !shot.title.is_empty() {
        out = out.with("window_title", shot.title);
    }
    Ok(out.image(png))
}

fn screenshots_dir() -> std::path::PathBuf {
    let profile = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\".into());
    let base = std::env::var_os("OneDrive")
        .map(std::path::PathBuf::from)
        .filter(|p| p.join("Pictures").join("Screenshots").is_dir())
        .map(|p| p.join("Pictures"))
        .unwrap_or_else(|| profile.join("Pictures"));
    base.join("Screenshots")
}

pub fn system_screenshot(a: &Args) -> ToolResult {
    let target = parse_target(a, Target::Screen)?;
    let shot = grab(target)?;
    let png = shot.image.to_png().map_err(ToolError::failed)?;
    let dir = screenshots_dir();
    std::fs::create_dir_all(&dir).map_err(|e| ToolError::failed(format!("cannot create {}: {e}", dir.display())))?;
    let t = unsafe { GetLocalTime() };
    let mut path = dir.join(screenshot_name(t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond));
    let mut n = 1;
    while path.exists() {
        n += 1;
        path = dir.join(format!("{} ({n}).png", screenshot_name(t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond).trim_end_matches(".png")));
    }
    std::fs::write(&path, &png).map_err(|e| ToolError::failed(format!("cannot write {}: {e}", path.display())))?;
    Ok(Out::new(format!("Saved a screenshot to {}.", path.display()))
        .with("path", path.display().to_string())
        .with("width", shot.image.width)
        .with("height", shot.image.height)
        .with("method", shot.method))
}

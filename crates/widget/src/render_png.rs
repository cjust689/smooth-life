//! Headless offscreen PNG renderer (`smooth-life-widget --render <view> <out.png> [light] [scale=1.5]`)
//! using Windows Imaging Component (WIC) + Direct2D with strictly synthetic demo data.

use crate::render::{paint_panel, panel_size, TextEngine};
use crate::state::{DataProblem, RectF, Tab, WidgetState};
use crate::winutil::wide;
use smooth_life_core::compat::{CompatPolicy, SemVer, SmoothCompat, WidgetSettings};
use smooth_life_core::date::Date;
use smooth_life_core::life::demo_data;
use smooth_life_core::posts::demo_posts;
use smooth_life_core::theme::{Palette, Rgba};
use std::path::Path;
use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA,
    IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows_numerics::Vector2;

pub fn render_to_png(view: &str, out_path: &Path, light: bool, scale: f32) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let scale = scale.clamp(1.0, 3.0);
    let now = Date::new(2026, 12, 30).at(16 * 60 + 29);
    let mut settings = WidgetSettings::default();
    let palette = if light {
        Palette::build(false, Rgba::rgb(0x2563EB), 0.82, 100.0, String::new(), true)
    } else {
        Palette::build(true, Rgba::rgb(0xFB923C), 0.76, 100.0, String::new(), true)
    };
    let compat = match view {
        "paused" => {
            settings.compat_policy = CompatPolicy::StrictPause;
            SmoothCompat::UntestedNewer {
                version: SemVer::new(0, 8, 0),
            }
        }
        "compat" => SmoothCompat::UntestedNewer {
            version: SemVer::new(0, 8, 0),
        },
        _ => SmoothCompat::Compatible {
            version: SemVer::new(0, 7, 1),
        },
    };
    let mut life = demo_data(now);
    if matches!(
        view,
        "posts" | "posts-failed" | "drafts" | "today-posts" | "settings-posts"
    ) {
        demo_posts(&mut life, now, view == "posts-failed");
    }
    let mut st = WidgetState::new(life, settings, palette, compat, true, now);
    st.show_drafts = view == "drafts";
    st.data_problem = match view {
        "unreadable" => Some(DataProblem::Unreadable),
        "not-saved" => Some(DataProblem::NotSaved),
        _ => None,
    };
    st.tab = match view {
        "tasks" => Tab::Tasks,
        "followups" => Tab::FollowUps,
        "posts" | "posts-failed" | "drafts" => Tab::Posts,
        "settings" | "settings-posts" => Tab::Settings,
        _ => Tab::Today,
    };

    let (pw, ph) = panel_size(&st);
    let margin = 36.0;
    let total_w = pw + margin * 2.0;
    let total_h = ph + margin * 2.0;
    let px_w = (total_w * scale).round() as u32;
    let px_h = (total_h * scale).round() as u32;

    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = wic.CreateBitmap(
            px_w,
            px_h,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapCacheOnLoad,
        )?;
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0 * scale,
            dpiY: 96.0 * scale,
            ..Default::default()
        };
        let rt = d2d.CreateWicBitmapRenderTarget(&bitmap, &props)?;
        let text = TextEngine::new()?;

        rt.BeginDraw();
        // Soft modern desktop wallpaper backdrop gradient for clean README showcase.
        let stops = if light {
            [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: 0.25,
                        g: 0.34,
                        b: 0.56,
                        a: 1.0,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.55,
                    color: D2D1_COLOR_F {
                        r: 0.42,
                        g: 0.36,
                        b: 0.55,
                        a: 1.0,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: 0.68,
                        g: 0.42,
                        b: 0.54,
                        a: 1.0,
                    },
                },
            ]
        } else {
            [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: 0.14,
                        g: 0.19,
                        b: 0.33,
                        a: 1.0,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.55,
                    color: D2D1_COLOR_F {
                        r: 0.22,
                        g: 0.16,
                        b: 0.28,
                        a: 1.0,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: 0.34,
                        g: 0.17,
                        b: 0.24,
                        a: 1.0,
                    },
                },
            ]
        };
        let stop_col = rt.CreateGradientStopCollection(
            &stops,
            windows::Win32::Graphics::Direct2D::D2D1_GAMMA_2_2,
            windows::Win32::Graphics::Direct2D::D2D1_EXTEND_MODE_CLAMP,
        )?;
        let grad_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: 0.0, Y: 0.0 },
            endPoint: Vector2 {
                X: total_w,
                Y: total_h,
            },
        };
        let bg_brush = rt.CreateLinearGradientBrush(&grad_props, None, &stop_col)?;
        rt.FillRectangle(
            &windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: total_w,
                bottom: total_h,
            },
            &bg_brush,
        );

        // Soft multi-pass drop shadow behind the glass card.
        let panel_r = RectF::new(margin, margin, pw, ph);
        for step in 0..6 {
            let expand = (6 - step) as f32 * 3.0;
            let sh_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.045,
                },
                None,
            )?;
            let rr = D2D1_ROUNDED_RECT {
                rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                    left: panel_r.x - expand * 0.6,
                    top: panel_r.y + 4.0 - expand * 0.3,
                    right: panel_r.right() + expand * 0.6,
                    bottom: panel_r.bottom() + 6.0 + expand * 0.8,
                },
                radiusX: st.palette.corner_radius + expand * 0.4,
                radiusY: st.palette.corner_radius + expand * 0.4,
            };
            rt.FillRoundedRectangle(&rr, &sh_brush);
        }

        let _ = paint_panel(&rt, &text, &st, panel_r, true);
        rt.EndDraw(None, None)?;

        let stream = wic.CreateStream()?;
        let wpath = wide(&out_path.to_string_lossy());
        stream.InitializeFromFilename(PCWSTR(wpath.as_ptr()), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut bag = None;
        encoder.CreateNewFrame(&mut frame, &mut bag)?;
        let frame = frame.unwrap();
        frame.Initialize(bag.as_ref())?;
        frame.SetSize(px_w, px_h)?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WriteSource(&bitmap, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
    }
    Ok(())
}

use std::ptr::null;

use windows::Win32::{
    Foundation::E_INVALIDARG,
    Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory,
            WICBitmapCacheOnLoad,
        },
    },
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
};
use windows::core::{Result, w};
use windows_numerics::Vector2;

use crate::{
    Bitmap,
    editor::Tool,
    model::{Kind, Mark, Point},
};

const BORDER: f32 = 1.25;

pub struct Renderer {
    wic: IWICImagingFactory,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
}

impl Renderer {
    pub fn new() -> Result<Self> {
        unsafe {
            Ok(Self {
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
                d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                dwrite: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
            })
        }
    }

    fn target(&self, bitmap: &IWICBitmap) -> Result<ID2D1RenderTarget> {
        unsafe {
            self.d2d.CreateWicBitmapRenderTarget(
                bitmap,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                },
            )
        }
    }

    pub fn tool_icon(&self, tool: Tool, scale: f32, fg: u32, bg: u32) -> Result<Bitmap> {
        let center = (13.0 * scale).round();
        let size = 2 * center as u32;
        let p = |x: f32, y: f32| Vector2 {
            X: center + x * scale,
            Y: center + y * scale,
        };
        let width = 2.0 * scale;
        let mut pixels = vec![0; (size * size * 4) as usize];
        unsafe {
            let bitmap = self.wic.CreateBitmap(
                size,
                size,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )?;
            let target = self.target(&bitmap)?;
            let ink = target.CreateSolidColorBrush(&color(fg), None)?;
            let stroke = self.d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    ..Default::default()
                },
                None,
            )?;
            let line = |a, b| target.DrawLine(a, b, &ink, width, &stroke);
            target.BeginDraw();
            target.Clear(Some(&color(bg)));
            match tool {
                Tool::Arrow | Tool::Line => {
                    line(p(-8., 8.), p(8., -8.));
                    if tool == Tool::Arrow {
                        line(p(-2., -8.), p(8., -8.));
                        line(p(8., -8.), p(8., 2.));
                    }
                }
                Tool::Select => {
                    let points = [
                        p(-6., -10.),
                        p(-5., 8.),
                        p(-1., 3.),
                        p(4., 10.),
                        p(7., 8.),
                        p(2., 1.),
                        p(9., 0.),
                        p(-6., -10.),
                    ];
                    for pair in points.windows(2) {
                        line(pair[0], pair[1]);
                    }
                }
                Tool::Rect => target.DrawRectangle(
                    &D2D_RECT_F {
                        left: center - 10. * scale,
                        top: center - 7. * scale,
                        right: center + 10. * scale,
                        bottom: center + 7. * scale,
                    },
                    &ink,
                    width,
                    &stroke,
                ),
                Tool::Oval => target.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: p(0., 0.),
                        radiusX: 10. * scale,
                        radiusY: 8. * scale,
                    },
                    &ink,
                    width,
                    &stroke,
                ),
                Tool::Text => unreachable!(),
            }
            target.EndDraw(None, None)?;
            bitmap.CopyPixels(null(), size * 4, &mut pixels)?;
        }
        Ok(Bitmap {
            width: size,
            height: size,
            pixels,
        })
    }

    pub fn draw<'a>(
        &self,
        base: &Bitmap,
        marks: impl IntoIterator<Item = &'a Mark>,
        out: &mut Bitmap,
    ) -> Result<()> {
        let stride = base.width.checked_mul(4).ok_or(E_INVALIDARG)?;
        let len = stride.checked_mul(base.height).ok_or(E_INVALIDARG)? as usize;
        if len == 0 || len != base.pixels.len() {
            return Err(E_INVALIDARG.into());
        }

        let mut marks = marks.into_iter().peekable();
        if marks.peek().is_none() {
            out.pixels.resize(len, 0);
            out.pixels.copy_from_slice(&base.pixels);
        } else {
            unsafe {
                let bitmap = self.wic.CreateBitmapFromMemory(
                    base.width,
                    base.height,
                    &GUID_WICPixelFormat32bppPBGRA,
                    stride,
                    &base.pixels,
                )?;
                let target = self.target(&bitmap)?;
                target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                let ink = target.CreateSolidColorBrush(&color(0), None)?;
                let white = target.CreateSolidColorBrush(&color(0xffffff), None)?;
                let dark = target.CreateSolidColorBrush(&color(0x20212b), None)?;

                target.BeginDraw();
                let paint =
                    marks.try_for_each(|mark| self.draw_mark(&target, mark, &ink, &white, &dark));
                let done = target.EndDraw(None, None);
                paint?;
                done?;

                out.pixels.resize(len, 0);
                bitmap.CopyPixels(null(), stride, &mut out.pixels)?;
            }
        }

        out.width = base.width;
        out.height = base.height;
        Ok(())
    }

    pub fn text_size(&self, text: &str, width: f32) -> Result<(f32, f32)> {
        let layout = self.text_layout(text, width)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics)? };
        Ok((
            metrics.widthIncludingTrailingWhitespace.ceil(),
            metrics.height.ceil(),
        ))
    }

    fn text_layout(&self, text: &str, width: f32) -> Result<IDWriteTextLayout> {
        let utf16: Vec<_> = text.encode_utf16().collect();
        unsafe {
            let format = self.dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None::<&IDWriteFontCollection>,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                16.0 + 2.0 * width,
                w!("ko-KR"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            self.dwrite.CreateTextLayout(&utf16, &format, 0.0, 0.0)
        }
    }

    fn draw_mark(
        &self,
        target: &ID2D1RenderTarget,
        mark: &Mark,
        ink: &ID2D1SolidColorBrush,
        white: &ID2D1SolidColorBrush,
        dark: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        let paint = color(mark.color);
        let lightness = 0.213 * paint.r + 0.715 * paint.g + 0.072 * paint.b;
        let edge = if lightness > 0.55 { dark } else { white };
        let a = vector(mark.a);
        let b = vector(mark.b);
        let width = mark.width;
        let outlined = width + BORDER * 2.0;
        let stroke = None::<&ID2D1StrokeStyle>;
        let rect = D2D_RECT_F {
            left: a.X.min(b.X),
            top: a.Y.min(b.Y),
            right: a.X.max(b.X),
            bottom: a.Y.max(b.Y),
        };

        unsafe {
            ink.SetColor(&paint);
            match &mark.kind {
                Kind::Line => {
                    target.DrawLine(a, b, edge, outlined, stroke);
                    target.DrawLine(a, b, ink, width, stroke);
                }
                Kind::Rectangle => {
                    target.DrawRectangle(&rect, edge, outlined, stroke);
                    target.DrawRectangle(&rect, ink, width, stroke);
                }
                Kind::Ellipse => {
                    let ellipse = D2D1_ELLIPSE {
                        point: (a + b) * 0.5,
                        radiusX: (rect.right - rect.left) * 0.5,
                        radiusY: (rect.bottom - rect.top) * 0.5,
                    };
                    target.DrawEllipse(&ellipse, edge, outlined, stroke);
                    target.DrawEllipse(&ellipse, ink, width, stroke);
                }
                Kind::Arrow => {
                    let [left, right] = mark.arrow_head().map(vector);
                    let spread = (left.X - right.X).hypot(left.Y - right.Y);
                    if spread <= f32::EPSILON {
                        return Ok(());
                    }

                    let center = (left + right) * 0.5;
                    let path = self.d2d.CreatePathGeometry()?;
                    let sink = path.Open()?;
                    if (center.X - a.X).hypot(center.Y - a.Y) < 0.5 {
                        sink.BeginFigure(left, D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddLines(&[b, right]);
                    } else {
                        let side = (left - right) * (width * 0.5 / spread);
                        sink.BeginFigure(a + side, D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddLines(&[center + side, left, b, right, center - side, a - side]);
                    }
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;

                    target.DrawGeometry(&path, white, BORDER * 2.0, stroke);
                    target.FillGeometry(&path, ink, None::<&ID2D1Brush>);
                }
                Kind::Text(text) => {
                    if text.is_empty() {
                        return Ok(());
                    }
                    let layout = self.text_layout(text, width)?;
                    for (x, y) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                        target.DrawTextLayout(
                            a + Vector2 { X: x, Y: y },
                            &layout,
                            edge,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                    target.DrawTextLayout(a, &layout, ink, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
            }
        }
        Ok(())
    }
}

fn vector(point: Point) -> Vector2 {
    Vector2 {
        X: point.x,
        Y: point.y,
    }
}

fn color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xff) as f32 / 255.0,
        g: ((rgb >> 8) & 0xff) as f32 / 255.0,
        b: (rgb & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    #[test]
    fn draws_an_arrow_and_korean_text_on_an_opaque_copy() {
        let base = Bitmap {
            width: 128,
            height: 96,
            pixels: [20, 30, 40, 255].repeat(128 * 96),
        };
        let mut out = Bitmap {
            width: 0,
            height: 0,
            pixels: Vec::new(),
        };
        let marks = [
            Mark {
                a: Point { x: 8.0, y: 16.0 },
                b: Point { x: 100.0, y: 16.0 },
                kind: Kind::Arrow,
                color: 0xe53449,
                width: 6.0,
            },
            Mark {
                a: Point { x: 8.0, y: 48.0 },
                b: Point { x: 100.0, y: 84.0 },
                kind: Kind::Text("한글".into()),
                color: 0x28b14a,
                width: 4.0,
            },
        ];

        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        let (text_width, text_height) = {
            let renderer = Renderer::new().unwrap();
            renderer.draw(&base, &marks, &mut out).unwrap();
            renderer.text_size("한글", 4.0).unwrap()
        };
        unsafe { CoUninitialize() };

        let stem = (16 * 128 + 32) * 4;
        assert_eq!((out.width, out.height), (128, 96));
        assert_eq!(&out.pixels[stem..stem + 4], &[0x49, 0x34, 0xe5, 255]);
        assert_eq!(&base.pixels[stem..stem + 4], &[20, 30, 40, 255]);
        assert_eq!(&out.pixels[..4], &base.pixels[..4]);
        assert!(
            out.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
        assert!(text_width > 20.0 && text_height > 16.0);
        assert!(
            out.pixels[48 * 128 * 4..]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| { pixel[1] > 120 && pixel[0] < 100 && pixel[2] < 100 })
        );
    }
}

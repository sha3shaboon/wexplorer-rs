//! Native rendering: one shared D3D11 device per UI thread, and a
//! DirectComposition swapchain surface per window drawn with Direct2D and
//! DirectWrite.
//!
//! All drawing is in device-independent pixels; each surface carries its
//! window's DPI, so content is crisp on every monitor. Surfaces use
//! premultiplied alpha, so windows can be translucent or rounded without
//! layered-window tricks, and nothing is redrawn unless a window asks.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use windows::core::{Interface, Result, BOOL, PCWSTR};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows_numerics::Vector2;

use wex_core::motion::{self, Easing, Pose};
use wex_core::shape::Shape;

/// The radius shape outlines are made at (they are scaled to fit).
const SHAPE_UNIT: f32 = 100.0;
use wex_core::{Color, Rect};

use crate::util::wide;

const MEASURE_EXTENT: f32 = 100_000.0;

/// Pictures of an icon pack's symbols by symbol and size in pixels.
type SymbolPictures = HashMap<(char, u32), Option<ID2D1Bitmap1>>;

/// Device-level objects shared by every surface on the UI thread.
pub struct Gfx {
    pub d3d: ID3D11Device,
    pub dxgi_factory: IDXGIFactory2,
    pub d2d_factory: ID2D1Factory1,
    pub d2d_device: ID2D1Device,
    pub dcomp: IDCompositionDevice,
    pub dwrite: IDWriteFactory,
    pub wic: IWICImagingFactory,
    /// Target-less context used to create bitmaps shared by all surfaces.
    pub res_ctx: ID2D1DeviceContext,
    /// True when running on the WARP software rasterizer (no GPU, e.g. CI VMs).
    pub software: bool,
    /// The blurred wallpaper glass surfaces draw behind their tint (see
    /// [`Painter::backdrop`]); None leaves glass to Windows' blur.
    pub glass: RefCell<Option<GlassPicture>>,
    /// Backdrops already drawn (see [`Painter::backdrop`]), newest last,
    /// and backdrops asked for once (a size that changes every frame is
    /// never kept).
    backdrops: RefCell<Vec<(String, ID2D1Bitmap1)>>,
    backdrops_seen: RefCell<Vec<String>>,
    /// Big text drawn once into pictures ([`Painter::big_text`]).
    big_texts: RefCell<Vec<(String, ID2D1Bitmap1)>>,
    /// Pictures of short costly text (colour emoji), with when each was
    /// last drawn; see [`Painter::glyph`].
    glyphs: RefCell<HashMap<String, (ID2D1Bitmap1, u64)>>,
    glyph_tick: Cell<u64>,
    /// Still backgrounds drawn once into pictures ([`Painter::cached_layer`]).
    layers: RefCell<Vec<(String, ID2D1Bitmap1)>>,
    /// Gradient ramps by their colours: each is a small texture, costly to
    /// make, and a frame of cards asks for the same few dozen again.
    ramps: RefCell<HashMap<RampKey, ID2D1GradientStopCollection>>,
    formats: RefCell<HashMap<FormatKey, IDWriteTextFormat>>,
    /// Whether each font family named so far is installed.
    families: RefCell<HashMap<String, bool>>,
    /// Material shapes as outlines of radius [`SHAPE_UNIT`] around 0,0.
    shapes: RefCell<HashMap<Shape, ID2D1PathGeometry1>>,
    /// Round caps and joins, for lines that bend.
    round: RefCell<Option<ID2D1StrokeStyle>>,
    /// The built-in fonts' collection, and the loader that serves them.
    embedded: std::cell::OnceCell<Option<(IDWriteFontCollection, IDWriteInMemoryFontFileLoader)>>,
    /// Text reads right to left (leading alignment is then the right edge).
    rtl: std::cell::Cell<bool>,
    /// The icon pack's symbol pictures drawn so far, by symbol and size in
    /// pixels (None: the picture would not draw), for the pack generation.
    symbol_pics: RefCell<(u64, SymbolPictures)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Align {
    #[default]
    Leading,
    Center,
    Trailing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Weight {
    Light,
    #[default]
    Normal,
    Medium,
    SemiBold,
    Bold,
}

/// How a piece of text is laid out: by default a single line, vertically
/// centered, ellipsized when it does not fit; with `wrap`, word-wrapped
/// paragraphs from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub family: String,
    pub size: f32,
    pub weight: Weight,
    pub align: Align,
    pub wrap: bool,
}

impl TextStyle {
    pub fn new(family: &str, size: f32) -> Self {
        Self { family: family.to_owned(), size, weight: Weight::Normal, align: Align::Leading, wrap: false }
    }
    pub fn wrapped(mut self) -> Self {
        self.wrap = true;
        self
    }
    pub fn weight(mut self, w: Weight) -> Self {
        self.weight = w;
        self
    }
    pub fn align(mut self, a: Align) -> Self {
        self.align = a;
        self
    }
}

/// Font families built into wexplorer.
pub const EMBEDDED_FAMILIES: [&str; 3] = ["Google Sans Flex", wex_core::symbols::FONT, wex_core::symbols::FONT_FILLED];

static EMBEDDED_FONTS: [&[u8]; 6] = [
    include_bytes!("../../../assets/fonts/GoogleSansFlex-Regular.ttf"),
    include_bytes!("../../../assets/fonts/GoogleSansFlex-Medium.ttf"),
    include_bytes!("../../../assets/fonts/GoogleSansFlex-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/GoogleSansFlex-Bold.ttf"),
    include_bytes!("../../../assets/fonts/WexplorerSymbols.ttf"),
    include_bytes!("../../../assets/fonts/WexplorerSymbolsFilled.ttf"),
];

/// A collection of the built-in fonts, served from memory.
unsafe fn load_embedded(dwrite: &IDWriteFactory) -> Result<(IDWriteFontCollection, IDWriteInMemoryFontFileLoader)> {
    unsafe {
        let f5: IDWriteFactory5 = dwrite.cast()?;
        let loader = f5.CreateInMemoryFontFileLoader()?;
        dwrite.RegisterFontFileLoader(&loader)?;
        let builder = f5.CreateFontSetBuilder()?;
        for data in EMBEDDED_FONTS {
            let file = loader.CreateInMemoryFontFileReference(
                dwrite,
                data.as_ptr() as *const _,
                data.len() as u32,
                None::<&windows::core::IUnknown>,
            )?;
            builder.AddFontFile(&file)?;
        }
        let set = builder.CreateFontSet()?;
        let coll = f5.CreateFontCollectionFromFontSet(&set)?;
        Ok((coll.cast()?, loader))
    }
}

/// Icons named in Segoe Fluent Icons / MDL2 Assets codes are drawn with
/// their Material Symbols counterparts.
fn fluent_as_material(style: &TextStyle, text: &str) -> Option<(TextStyle, String)> {
    let fluent = style.family.eq_ignore_ascii_case("Segoe Fluent Icons") || style.family.eq_ignore_ascii_case("Segoe MDL2 Assets");
    fluent.then(|| {
        let mut s = style.clone();
        s.family = wex_core::symbols::FONT.to_owned();
        // Material symbols sit in a 24-unit box with a margin: a touch larger matches.
        s.size = (style.size * 1.15).round();
        (s, wex_core::symbols::translate_fluent(text))
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct FormatKey {
    family: String,
    size_centi: u32,
    weight: Weight,
    align: Align,
    wrap: bool,
    rtl: bool,
}

pub fn rect_f(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h }
}

pub fn color_f(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }
}

fn is_device_lost(e: &windows::core::Error) -> bool {
    let c = e.code();
    c == DXGI_ERROR_DEVICE_REMOVED || c == DXGI_ERROR_DEVICE_RESET || c == windows::Win32::Foundation::D2DERR_RECREATE_TARGET
}

/// Rendering failed because the GPU went away; the caller should rebuild
/// every device object (wexplorer simply restarts the shell process).
pub fn error_is_device_lost(e: &windows::core::Error) -> bool {
    is_device_lost(e)
}

impl Gfx {
    /// Megabytes held by the pictures kept to draw faster, by cache, for
    /// the self-test's memory breakdown.
    pub fn cache_mb(&self) -> Vec<(&'static str, f64)> {
        fn mb<'a>(it: impl Iterator<Item = &'a ID2D1Bitmap1>) -> f64 {
            it.map(|b| {
                let s = unsafe { b.GetPixelSize() };
                s.width as f64 * s.height as f64 * 4.0
            })
            .sum::<f64>()
                / (1024.0 * 1024.0)
        }
        let glass = self.glass.borrow();
        vec![
            ("glass", mb(glass.iter().flat_map(|g| std::iter::once(&g.bitmap).chain(g.other.iter())))),
            ("backdrops", mb(self.backdrops.borrow().iter().map(|(_, b)| b))),
            ("layers", mb(self.layers.borrow().iter().map(|(_, b)| b))),
            ("big text", mb(self.big_texts.borrow().iter().map(|(_, b)| b))),
            ("glyphs", mb(self.glyphs.borrow().values().map(|(b, _)| b))),
        ]
    }

    /// Give memory back: drop the pictures kept to draw faster (they are
    /// drawn again when next needed) and let the graphics driver free what
    /// it holds for us. For low memory and sleep. Returns how many
    /// pictures were dropped.
    pub fn trim(&self) -> usize {
        let n = self.backdrops.borrow().len() + self.big_texts.borrow().len() + self.layers.borrow().len() + self.glyphs.borrow().len();
        self.glyphs.borrow_mut().clear();
        self.backdrops.borrow_mut().clear();
        self.backdrops_seen.borrow_mut().clear();
        self.big_texts.borrow_mut().clear();
        self.layers.borrow_mut().clear();
        self.ramps.borrow_mut().clear();
        self.symbol_pics.borrow_mut().1.clear();
        unsafe {
            self.res_ctx.Flush(None, None).ok();
            if let Ok(dxgi) = self.d3d.cast::<windows::Win32::Graphics::Dxgi::IDXGIDevice3>() {
                dxgi.Trim();
            }
        }
        n
    }

    /// How many icon-pack symbol pictures are drawn and kept.
    pub fn symbol_pictures(&self) -> usize {
        self.symbol_pics.borrow().1.values().filter(|b| b.is_some()).count()
    }

    /// Glass shows the light-mode picture (true) or the dark-mode one.
    pub fn set_glass_light(&self, light: bool) {
        let mut glass = self.glass.borrow_mut();
        if let Some(g) = glass.as_mut() {
            if g.light != light {
                if let Some(other) = g.other.take() {
                    g.other = Some(std::mem::replace(&mut g.bitmap, other));
                    g.light = light;
                    self.backdrops.borrow_mut().clear();
                }
            }
        }
    }

    pub fn new() -> Result<Rc<Gfx>> {
        unsafe {
            let (d3d, software) = match create_d3d(D3D_DRIVER_TYPE_HARDWARE) {
                Ok(d) => (d, false),
                Err(_) => (create_d3d(D3D_DRIVER_TYPE_WARP)?, true),
            };
            let dxgi_device: IDXGIDevice = d3d.cast()?;
            let adapter = dxgi_device.GetAdapter()?;
            let dxgi_factory: IDXGIFactory2 = adapter.GetParent()?;

            let opts = D2D1_FACTORY_OPTIONS { debugLevel: D2D1_DEBUG_LEVEL_NONE };
            let d2d_factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&opts))?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let res_ctx = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;

            Ok(Rc::new(Gfx {
                d3d,
                dxgi_factory,
                d2d_factory,
                d2d_device,
                dcomp,
                dwrite,
                wic,
                res_ctx,
                software,
                formats: RefCell::new(HashMap::new()),
                families: RefCell::new(HashMap::new()),
                shapes: RefCell::new(HashMap::new()),
                round: RefCell::new(None),
                embedded: std::cell::OnceCell::new(),
                glass: RefCell::new(None),
                backdrops: RefCell::new(Vec::new()),
                backdrops_seen: RefCell::new(Vec::new()),
                big_texts: RefCell::new(Vec::new()),
                glyphs: RefCell::new(HashMap::new()),
                glyph_tick: Cell::new(0),
                layers: RefCell::new(Vec::new()),
                ramps: RefCell::new(HashMap::new()),
                rtl: std::cell::Cell::new(false),
                symbol_pics: RefCell::new((0, HashMap::new())),
            }))
        }
    }

    /// The outline of `shape`, made once.
    fn shape_geometry(&self, shape: Shape) -> Option<ID2D1PathGeometry1> {
        if let Some(g) = self.shapes.borrow().get(&shape) {
            return Some(g.clone());
        }
        let pts = shape.outline(144);
        let at = |i: usize| Vector2 { x: pts[i].0 * SHAPE_UNIT, y: pts[i].1 * SHAPE_UNIT };
        let g = unsafe {
            let g = self.d2d_factory.CreatePathGeometry().ok()?;
            let sink = g.Open().ok()?;
            sink.BeginFigure(at(0), D2D1_FIGURE_BEGIN_FILLED);
            let rest: Vec<Vector2> = (1..pts.len()).map(at).collect();
            sink.AddLines(&rest);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close().ok()?;
            g
        };
        self.shapes.borrow_mut().insert(shape, g.clone());
        Some(g)
    }

    fn round_stroke(&self) -> Option<ID2D1StrokeStyle> {
        if let Some(s) = self.round.borrow().as_ref() {
            return Some(s.clone());
        }
        let props = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 1.0,
            dashStyle: D2D1_DASH_STYLE_SOLID,
            dashOffset: 0.0,
            transformType: D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
        };
        let s: ID2D1StrokeStyle = unsafe { self.d2d_factory.CreateStrokeStyle(&props, None) }.ok()?.into();
        *self.round.borrow_mut() = Some(s.clone());
        Some(s)
    }

    /// Right-to-left text from now on (formats made after this).
    pub fn set_rtl(&self, on: bool) {
        self.rtl.set(on);
    }

    pub fn rtl(&self) -> bool {
        self.rtl.get()
    }

    /// A cached DirectWrite format for `style`.
    pub fn format(&self, style: &TextStyle) -> Result<IDWriteTextFormat> {
        let size = drawn_size(style);
        let key = FormatKey {
            family: style.family.clone(),
            size_centi: (size * 100.0).round() as u32,
            weight: style.weight,
            align: style.align,
            wrap: style.wrap,
            rtl: self.rtl.get(),
        };
        if let Some(f) = self.formats.borrow().get(&key) {
            return Ok(f.clone());
        }
        let f = unsafe {
            let weight = match style.weight {
                Weight::Light => DWRITE_FONT_WEIGHT_LIGHT,
                Weight::Normal => DWRITE_FONT_WEIGHT_NORMAL,
                Weight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
                Weight::SemiBold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
                Weight::Bold => DWRITE_FONT_WEIGHT_BOLD,
            };
            let family = wide(&self.resolve_family(&style.family, size));
            let locale = wide("");
            let embedded =
                if EMBEDDED_FAMILIES.iter().any(|f| f.eq_ignore_ascii_case(&style.family)) { self.embedded_fonts() } else { None };
            let f = self.dwrite.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                embedded.as_ref(),
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                PCWSTR(locale.as_ptr()),
            )?;
            if style.wrap {
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            } else {
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            }
            f.SetTextAlignment(match style.align {
                Align::Leading => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Trailing => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            if key.rtl {
                f.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
            }
            let sign = self.dwrite.CreateEllipsisTrimmingSign(&f)?;
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            f.SetTrimming(&trimming, &sign)?;
            f
        };
        self.formats.borrow_mut().insert(key, f.clone());
        Ok(f)
    }

    /// Width and height `text` needs on one line, in DIPs.
    pub fn measure(&self, text: &str, style: &TextStyle) -> (f32, f32) {
        // A large finite box: DirectWrite rejects FLT_MAX-sized layouts.
        self.layout(text, style, MEASURE_EXTENT, MEASURE_EXTENT)
            .and_then(|l| unsafe {
                let mut m = DWRITE_TEXT_METRICS::default();
                l.GetMetrics(&mut m)?;
                Ok((m.widthIncludingTrailingWhitespace, m.height))
            })
            .unwrap_or((0.0, style.size * 1.33))
    }

    /// Size of word-wrapped `text` laid out at most `max_w` wide, in DIPs.
    pub fn measure_wrapped(&self, text: &str, style: &TextStyle, max_w: f32) -> (f32, f32) {
        let style = style.clone().wrapped();
        self.layout(text, &style, max_w.max(1.0), MEASURE_EXTENT)
            .and_then(|l| unsafe {
                let mut m = DWRITE_TEXT_METRICS::default();
                l.GetMetrics(&mut m)?;
                Ok((m.width, m.height))
            })
            .unwrap_or((max_w, style.size * 1.33))
    }

    /// The fonts built into wexplorer (Google Sans Flex and the line icons, wexplorer Symbols),
    /// loaded on first use. None if this Windows cannot load them.
    fn embedded_fonts(&self) -> Option<IDWriteFontCollection> {
        self.embedded
            .get_or_init(|| match unsafe { load_embedded(&self.dwrite) } {
                Ok(c) => Some(c),
                Err(e) => {
                    eprintln!("embedded fonts: {e}");
                    None
                }
            })
            .as_ref()
            .map(|(c, _)| c.clone())
    }

    /// The family text is really drawn in: "Segoe UI Variable" picks its
    /// optical size for `size` (Small, Text or Display), and a family this
    /// Windows lacks falls back to Segoe UI (Windows Server has no Segoe UI
    /// Variable, for one).
    fn resolve_family(&self, family: &str, size: f32) -> String {
        let wanted = if family.eq_ignore_ascii_case("Segoe UI Variable") {
            let cut = if size < 11.5 {
                "Small"
            } else if size < 19.5 {
                "Text"
            } else {
                "Display"
            };
            format!("Segoe UI Variable {cut}")
        } else {
            family.to_owned()
        };
        let known = self.families.borrow().get(&wanted).copied();
        let exists = known.unwrap_or_else(|| {
            let e = self.font_exists(&wanted);
            self.families.borrow_mut().insert(wanted.clone(), e);
            e
        });
        if exists {
            wanted
        } else {
            "Segoe UI".to_owned()
        }
    }

    /// Whether a font family is installed (icon fonts differ between Windows versions).
    pub fn font_exists(&self, family: &str) -> bool {
        if EMBEDDED_FAMILIES.iter().any(|f| f.eq_ignore_ascii_case(family)) {
            return self.embedded_fonts().is_some();
        }
        unsafe {
            let mut coll = None;
            if self.dwrite.GetSystemFontCollection(&mut coll, false).is_err() {
                return false;
            }
            let Some(coll) = coll else { return false };
            let name = wide(family);
            let mut index = 0u32;
            let mut exists = BOOL(0);
            coll.FindFamilyName(PCWSTR(name.as_ptr()), &mut index, &mut exists).is_ok() && exists.as_bool()
        }
    }

    pub fn layout(&self, text: &str, style: &TextStyle, max_w: f32, max_h: f32) -> Result<IDWriteTextLayout> {
        note_text(text);
        if let Some((style, text)) = fluent_as_material(style, text) {
            return self.layout(&text, &style, max_w, max_h);
        }
        let fmt = self.format(style)?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        cost(COST_LAYOUT, || unsafe { self.dwrite.CreateTextLayout(&utf16, &fmt, max_w, max_h) })
    }

    /// Wrap a WIC bitmap source as a premultiplied-BGRA Direct2D bitmap.
    pub fn bitmap_from_wic(&self, src: &IWICBitmapSource) -> Result<ID2D1Bitmap1> {
        unsafe {
            let conv = self.wic.CreateFormatConverter()?;
            conv.Initialize(src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
            let bmp = cost(COST_UPLOAD, || self.res_ctx.CreateBitmapFromWicBitmap(&conv, None))?;
            bmp.cast()
        }
    }

    /// Upload decoded pixels as a Direct2D bitmap.
    pub fn bitmap_from_pixels(&self, img: &DecodedImage) -> Result<ID2D1Bitmap1> {
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            cost(COST_UPLOAD, || {
                self.res_ctx.CreateBitmap(
                    D2D_SIZE_U { width: img.width, height: img.height },
                    Some(img.pixels.as_ptr() as *const _),
                    img.stride,
                    &props,
                )
            })
        }
    }

    /// Draw into a new `w` x `h` pixel picture (96 DPI: one unit, one
    /// pixel, until `draw` sets a transform), off any surface.
    pub fn render_offscreen(&self, w: u32, h: u32, draw: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<ID2D1Bitmap1> {
        cost(COST_LAYER, || self.render_offscreen_now(w, h, draw))
    }

    fn render_offscreen_now(&self, w: u32, h: u32, draw: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<ID2D1Bitmap1> {
        unsafe {
            let ctx = self.d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            let bmp = ctx.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &props)?;
            ctx.SetTarget(&bmp);
            ctx.BeginDraw();
            ctx.Clear(Some(&color_f(Color::TRANSPARENT)));
            let drawn = draw(&ctx);
            ctx.EndDraw(None, None)?;
            ctx.SetTarget(None);
            drawn?;
            Ok(bmp)
        }
    }
}

/// A gradient ramp's colours and stop positions (up to three stops).
type RampKey = [u32; 13];

/// The blurred wallpaper behind glass, with where it lies on screen.
pub struct GlassPicture {
    /// The picture glass draws now: the dark-mode or the light-mode one.
    pub bitmap: ID2D1Bitmap1,
    /// The other mode's picture, swapped in by [`Gfx::set_glass_light`].
    pub other: Option<ID2D1Bitmap1>,
    /// `bitmap` is the light-mode picture (brighter, see `wex_core::glass::brighten`).
    pub light: bool,
    /// Shown where the wallpaper does not reach (the desktop's colour).
    pub background: Color,
    pub pieces: Vec<wex_core::glass::Piece>,
}

/// Premultiplied BGRA pixels decoded off the UI thread.
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub pixels: Vec<u8>,
    /// Size of the file's image before any scaling.
    pub source_size: (u32, u32),
}

/// How [`decode_image`] may shrink a picture that is bigger than needed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DecodeFit {
    /// Keep every pixel.
    Original,
    /// Shrink until it just covers `w` x `h` (keeps the aspect ratio).
    Cover(u32, u32),
    /// Shrink until it fits inside `w` x `h` (keeps the aspect ratio).
    Contain(u32, u32),
}

/// Scale factor (never above 1) that `fit` applies to an `iw` x `ih` image.
pub fn decode_scale(iw: u32, ih: u32, fit: DecodeFit) -> f64 {
    match fit {
        DecodeFit::Original => 1.0,
        DecodeFit::Cover(w, h) => wex_core::geom::shrink_factor(iw, ih, w, h, true),
        DecodeFit::Contain(w, h) => wex_core::geom::shrink_factor(iw, ih, w, h, false),
    }
}

/// Decode an image file with any WIC codec (JPEG, PNG, BMP, GIF, TIFF,
/// HEIC/WebP with their codecs), shrinking it per `fit` while decoding.
/// Safe to call from any thread; initializes COM for the calling thread.
pub fn decode_image(path: &str, fit: DecodeFit) -> Result<DecodedImage> {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let p = wide(path);
        let dec = wic.CreateDecoderFromFilename(
            PCWSTR(p.as_ptr()),
            None,
            windows::Win32::Foundation::GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        decode_frame(&wic, &dec, fit)
    }
}

/// [`decode_image`] for a picture held in memory (PNG, BMP, JPEG...).
pub fn decode_image_bytes(bytes: &[u8], fit: DecodeFit) -> Result<DecodedImage> {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let dec = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        decode_frame(&wic, &dec, fit)
    }
}

unsafe fn decode_frame(wic: &IWICImagingFactory, dec: &IWICBitmapDecoder, fit: DecodeFit) -> Result<DecodedImage> {
    unsafe {
        let frame = dec.GetFrame(0)?;
        let (mut iw, mut ih) = (0u32, 0u32);
        frame.GetSize(&mut iw, &mut ih)?;
        let s = decode_scale(iw, ih, fit);
        let (w, h) = (((iw as f64 * s).round() as u32).max(1), ((ih as f64 * s).round() as u32).max(1));
        let source: IWICBitmapSource = if (w, h) != (iw, ih) {
            // JPEG decoders scale while decoding here, which is much faster than decoding in full.
            let scaler = wic.CreateBitmapScaler()?;
            scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
            scaler.cast()?
        } else {
            frame.cast()?
        };
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
        let stride = w * 4;
        let mut pixels = vec![0u8; stride as usize * h as usize];
        conv.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
        Ok(DecodedImage { width: w, height: h, stride, pixels, source_size: (iw, ih) })
    }
}

unsafe fn create_d3d(driver: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    D3D11CreateDevice(
        None,
        driver,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        None,
        D3D11_SDK_VERSION,
        Some(&mut device),
        None,
        None,
    )?;
    Ok(device.expect("D3D11CreateDevice returned no device"))
}

/// A window's drawing surface: a composition swapchain bound to the HWND
/// through a DirectComposition visual. The window must be created with
/// `WS_EX_NOREDIRECTIONBITMAP`.
#[derive(Clone)]
pub struct Surface {
    pub gfx: Rc<Gfx>,
    hwnd: HWND,
    swapchain: IDXGISwapChain1,
    ctx: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    /// The visual is not at rest (an animation left it moved or faded).
    posed: Cell<bool>,
    width: u32,
    height: u32,
    dpi: f32,
    /// The UI zoom it draws at (see [`set_ui_zoom`]).
    zoom: f32,
    /// Drawn mirrored left to right (a right-to-left layout): see
    /// [`Painter::upright`].
    mirror: bool,
    /// The name its frames are recorded under ([`perf`]).
    label: &'static str,
    /// Signalled when the swapchain can take a new frame.
    waitable: Option<Rc<Waitable>>,
    /// What the last frame redrew (pixels), or `None` for all of it: a
    /// partial frame draws into the buffer of the frame before, so it
    /// must cover what that one changed too.
    last_dirty: RefCell<Option<Vec<windows::Win32::Foundation::RECT>>>,
    /// Frames drawn since the window was last seen hidden (for
    /// [`slow_frames`]).
    shown_frames: Cell<u32>,
    /// A frame was presented while the window was still hidden.
    /// Shared by its clones (a window often draws through one).
    drew_hidden: Rc<Cell<bool>>,
}

/// Swapchains are made with a frame latency handle (see `Surface::draw`).
const SWAP_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

/// A swapchain's frame latency handle, closed with it.
struct Waitable(windows::Win32::Foundation::HANDLE);

impl Drop for Waitable {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

thread_local! {
    static PERF: std::cell::RefCell<wex_core::perf::Recorder> = std::cell::RefCell::new(Default::default());
}

/// What this thread's surfaces measured so far (frames and latencies).
pub fn perf() -> wex_core::perf::Recorder {
    PERF.with(|p| p.borrow().clone())
}

/// How icons were drawn on this thread: copied pixel for pixel, or
/// resampled (with a few of the resampled cases, "surface 32px->30.0px").
#[derive(Debug, Clone, Default)]
pub struct IconDraws {
    pub exact: u64,
    pub resampled: u64,
    pub examples: Vec<String>,
}

thread_local! {
    static ICON_DRAWS: std::cell::RefCell<IconDraws> = std::cell::RefCell::new(Default::default());
}

pub fn icon_draws() -> IconDraws {
    ICON_DRAWS.with(|d| d.borrow().clone())
}

/// Frames whose work (drawing and EndDraw) took long, on this thread: how
/// many, and the first few, "surface #3 after show, waited 2.1 (free):
/// draw 1.2, end 30.4", to tell drawing that is slow from a buffer that
/// was not free yet.
#[derive(Clone, Debug, Default)]
pub struct SlowFrames {
    pub count: u64,
    pub examples: Vec<String>,
}

/// Work (ms) over which a frame counts as slow.
const SLOW_FRAME_MS: f32 = 12.0;

/// How many glyph pictures [`Painter::glyph`] keeps (a few MB at most).
const GLYPH_LIMIT: usize = 600;

/// Glyph pictures drawn ahead by [`prerender_glyphs`], waiting to be uploaded.
static PRERENDERED: std::sync::Mutex<Option<HashMap<String, DecodedImage>>> = std::sync::Mutex::new(None);

/// Counts [`forget_prerendered`] calls: a drawing-ahead thread started
/// before the last one is drawing for a look that is gone, and stops.
static PRERENDER_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What names a glyph picture: the text, its look, the cell (DIPs) and the scale.
fn glyph_key(s: &str, style: &TextStyle, c: Color, w: f32, h: f32, scale: f32) -> String {
    format!(
        "{s}|{}|{:.2}|{:?}|{:?}|{:?}|{:.2}x{:.2}|{scale:.3}",
        style.family,
        style.size,
        style.weight,
        style.align,
        (c.r, c.g, c.b, c.a),
        w,
        h
    )
}

/// Drop what was drawn ahead and not yet used (drawn for a look that is
/// gone).
pub fn forget_prerendered() {
    if let Ok(mut m) = PRERENDERED.lock() {
        PRERENDER_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        *m = None;
    }
}

/// Draw `texts` the way [`Painter::glyph`] would, in cells `cell` DIPs at
/// `scale`, on a background thread of low priority after `delay`, so the
/// first draw that needs them only uploads them. For the emoji panel's
/// first screen: drawing its colour emoji took most of a second.
pub fn prerender_glyphs(texts: Vec<String>, style: TextStyle, c: Color, cell: (f32, f32), scale: f32, delay: std::time::Duration) {
    let gen = PRERENDER_GEN.load(std::sync::atomic::Ordering::SeqCst);
    let _ = std::thread::Builder::new().name("glyphs".into()).spawn(move || {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
        std::thread::sleep(delay);
        if PRERENDER_GEN.load(std::sync::atomic::Ordering::SeqCst) != gen {
            return;
        }
        let t0 = std::time::Instant::now();
        match unsafe { prerender_now(&texts, &style, c, cell, scale, gen) } {
            Ok(n) => eprintln!("glyphs: {n} drawn ahead in {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0),
            Err(e) => eprintln!("glyphs: drawing ahead failed: {e}"),
        }
    });
}

unsafe fn prerender_now(texts: &[String], style: &TextStyle, c: Color, cell: (f32, f32), scale: f32, gen: u64) -> Result<usize> {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let d2d: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
    let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
    let family = wide(&style.family);
    let locale = wide("");
    let fmt = dwrite.CreateTextFormat(
        PCWSTR(family.as_ptr()),
        None,
        dwrite_weight(style.weight),
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        drawn_size(style),
        PCWSTR(locale.as_ptr()),
    )?;
    fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
    fmt.SetTextAlignment(match style.align {
        Align::Leading => DWRITE_TEXT_ALIGNMENT_LEADING,
        Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
        Align::Trailing => DWRITE_TEXT_ALIGNMENT_TRAILING,
    })?;
    let (w, h) = ((cell.0 * scale).ceil() as u32, (cell.1 * scale).ceil() as u32);
    if w == 0 || h == 0 || w > 512 || h > 512 {
        return Ok(0);
    }
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0,
        dpiY: 96.0,
        usage: D2D1_RENDER_TARGET_USAGE_NONE,
        minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
    };
    let mut n = 0;
    for s in texts {
        if PRERENDER_GEN.load(std::sync::atomic::Ordering::SeqCst) != gen {
            break;
        }
        let key = glyph_key(s, style, c, cell.0, cell.1, scale);
        let bmp = wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand)?;
        let rt = d2d.CreateWicBitmapRenderTarget(&bmp, &props)?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        rt.BeginDraw();
        rt.Clear(Some(&color_f(Color::TRANSPARENT)));
        rt.SetTransform(&windows_numerics::Matrix3x2 { m11: scale, m12: 0.0, m21: 0.0, m22: scale, m31: 0.0, m32: 0.0 });
        let brush = rt.CreateSolidColorBrush(&color_f(c), None)?;
        let utf16: Vec<u16> = s.encode_utf16().collect();
        rt.DrawText(
            &utf16,
            &fmt,
            &rect_f(Rect::new(0.0, 0.0, cell.0, cell.1)),
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        rt.EndDraw(None, None)?;
        let stride = w * 4;
        let mut pixels = vec![0u8; (stride * h) as usize];
        bmp.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
        let img = DecodedImage { width: w, height: h, stride, pixels, source_size: (w, h) };
        if let Ok(mut m) = PRERENDERED.lock() {
            // Forgotten while this one was drawn: for a look that is gone.
            if PRERENDER_GEN.load(std::sync::atomic::Ordering::SeqCst) != gen {
                break;
            }
            let m = m.get_or_insert_with(HashMap::new);
            // Not taken within a while (another look, another scale): a bound.
            if m.len() >= GLYPH_LIMIT {
                m.clear();
            }
            m.insert(key, img);
        }
        n += 1;
    }
    Ok(n)
}

fn dwrite_weight(w: Weight) -> DWRITE_FONT_WEIGHT {
    match w {
        Weight::Light => DWRITE_FONT_WEIGHT_LIGHT,
        Weight::Normal => DWRITE_FONT_WEIGHT_NORMAL,
        Weight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
        Weight::SemiBold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        Weight::Bold => DWRITE_FONT_WEIGHT_BOLD,
    }
}

/// Where draw time goes, for the slow frames list: text drawn, text laid
/// out, pictures drawn into offscreen layers (their text included) and
/// pictures uploaded. Kept for the frame being drawn.
#[derive(Clone, Copy, Default)]
struct DrawCost([(f32, u32); 4]);

const COST_TEXT: usize = 0;
const COST_LAYOUT: usize = 1;
const COST_LAYER: usize = 2;
const COST_UPLOAD: usize = 3;

thread_local! {
    static COST: Cell<DrawCost> = const { Cell::new(DrawCost([(0.0, 0); 4])) };
}

/// Time `f` as part `part` of the frame's cost.
fn cost<R>(part: usize, f: impl FnOnce() -> R) -> R {
    let t = std::time::Instant::now();
    let r = f();
    let ms = t.elapsed().as_secs_f32() * 1000.0;
    COST.with(|c| {
        let mut d = c.get();
        d.0[part].0 += ms;
        d.0[part].1 += 1;
        c.set(d);
    });
    r
}

/// The parts of `d` worth telling (a millisecond or more), as ", of it
/// text 180.2 ms (412), layers 20.1 ms (3)".
fn cost_text(d: DrawCost) -> String {
    let names = ["text", "layouts", "layers", "uploads"];
    let parts: Vec<String> =
        d.0.iter().zip(names).filter(|((ms, _), _)| *ms >= 1.0).map(|((ms, n), name)| format!("{name} {ms:.1} ms ({n})")).collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!(", of it {}", parts.join(", "))
    }
}

/// Say what is going on (the self-test's step), for the slow frames list.
pub fn set_frame_note(note: &str) {
    FRAME_NOTE.with(|n| *n.borrow_mut() = note.to_owned());
}

thread_local! {
    static FRAME_NOTE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static SLOW_FRAMES: std::cell::RefCell<SlowFrames> = std::cell::RefCell::new(Default::default());
}

pub fn slow_frames() -> SlowFrames {
    SLOW_FRAMES.with(|d| d.borrow().clone())
}

thread_local! {
    static INPUT_AT: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
}

/// A key or click arrived: the next frame drawn answers it.
pub fn note_input() {
    INPUT_AT.with(|c| c.set(Some(std::time::Instant::now())));
}

/// How many of this thread's top-level windows are showing. The message
/// loop counts them round a key or click: see [`input_hid_windows`].
pub fn visible_windows() -> usize {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, IsWindowVisible};
    unsafe extern "system" fn count(h: HWND, l: LPARAM) -> windows::core::BOOL {
        if unsafe { IsWindowVisible(h) }.as_bool() {
            unsafe { *(l.0 as *mut usize) += 1 };
        }
        true.into()
    }
    let mut n = 0usize;
    unsafe {
        let _ =
            EnumThreadWindows(windows::Win32::System::Threading::GetCurrentThreadId(), Some(count), LPARAM(&mut n as *mut usize as isize));
    }
    n
}

/// The key or click just handled hid a window of ours (Escape closing a
/// flyout, a click outside a menu): that is its answer, with no frame to
/// wait for. Counted now, so a later frame drawn for another reason (the
/// desktop's clock) is not taken for it.
pub fn input_hid_windows() {
    let Some(at) = INPUT_AT.with(|c| c.take()) else { return };
    let waited = at.elapsed().as_secs_f32() * 1000.0;
    PERF.with(|p| p.borrow_mut().latency(wex_core::perf::lat::INPUT_TO_FRAME, waited));
    if waited > 50.0 {
        let line = format!("slow answer to input: {waited:.1} ms until a window of ours hid");
        SLOW_FRAMES.with(|d| {
            let mut d = d.borrow_mut();
            if d.examples.len() < 64 {
                d.examples.push(line);
            }
        });
    }
}

/// Record how long a user waited for `what` (see [`wex_core::perf::lat`]).
pub fn record_latency(what: &str, ms: f64) {
    PERF.with(|p| p.borrow_mut().latency(what, ms as f32));
}

/// The UI zoom every surface made from now on draws at (surface mode
/// draws everything larger for touch), as f32 bits.
/// Text drawn while recording is on, each distinct string once: the
/// pseudo-language check looks in it for English that skipped `tr`.
static TEXT_RECORDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TEXT_LOG: std::sync::Mutex<Option<std::collections::BTreeSet<String>>> = std::sync::Mutex::new(None);

/// Start (or stop) keeping every string drawn.
pub fn record_drawn_text(on: bool) {
    if let Ok(mut log) = TEXT_LOG.lock() {
        *log = on.then(Default::default);
    }
    TEXT_RECORDING.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The strings drawn since recording started, sorted.
pub fn drawn_texts() -> Vec<String> {
    TEXT_LOG.lock().ok().and_then(|l| l.as_ref().map(|s| s.iter().cloned().collect())).unwrap_or_default()
}

fn note_text(s: &str) {
    if !TEXT_RECORDING.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if let Ok(mut log) = TEXT_LOG.lock() {
        if let Some(set) = log.as_mut() {
            if set.len() < 50_000 && !set.contains(s) {
                set.insert(s.to_owned());
            }
        }
    }
}

static ROUNDNESS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000);
static TEXT_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000);

/// Every rounded corner `r` times as round (the theme's roundness: 0
/// square, 1 as designed).
pub fn set_roundness(r: f32) {
    ROUNDNESS.store(r.clamp(0.0, 1.5).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub fn roundness() -> f32 {
    f32::from_bits(ROUNDNESS.load(std::sync::atomic::Ordering::Relaxed))
}

/// Every text (not symbols) `s` times its size (the theme's text size).
pub fn set_text_scale(s: f32) {
    TEXT_SCALE.store(s.clamp(0.9, 1.2).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub fn text_scale() -> f32 {
    f32::from_bits(TEXT_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// The icon pack's pictures for shell symbols, and how often they changed.
static SYMBOL_PACK: std::sync::RwLock<(u64, Option<HashMap<char, std::path::PathBuf>>)> = std::sync::RwLock::new((0, None));

/// Draw these pictures in place of the symbols (empty: the symbols again).
/// Every surface picks them up from its next frame.
pub fn set_symbol_pack(pictures: Vec<(char, std::path::PathBuf)>) {
    if let Ok(mut g) = SYMBOL_PACK.write() {
        g.0 += 1;
        g.1 = (!pictures.is_empty()).then(|| pictures.into_iter().collect());
    }
}

/// The picture standing in for symbol `c`, if the pack has one, and the
/// pack's generation.
fn symbol_picture(c: char) -> Option<(u64, std::path::PathBuf)> {
    let g = SYMBOL_PACK.read().ok()?;
    let p = g.1.as_ref()?.get(&c)?.clone();
    Some((g.0, p))
}

/// The size `style` is drawn at: text follows the text scale, symbols and
/// emoji keep theirs.
fn drawn_size(style: &TextStyle) -> f32 {
    let symbol = style.family == wex_core::symbols::FONT
        || style.family == wex_core::symbols::FONT_FILLED
        || style.family.starts_with("Segoe Fluent")
        || style.family.starts_with("Segoe MDL2")
        || style.family.contains("Emoji");
    if symbol {
        style.size
    } else {
        style.size * text_scale()
    }
}

/// The theme's roundness and text size, for every surface made after.
pub fn apply_shape(theme: &wex_core::config::Theme) {
    set_roundness(theme.roundness);
    set_text_scale(theme.text_scale);
}

/// A rounded rectangle with the theme's roundness.
fn rounded(r: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    let radius = radius * roundness();
    D2D1_ROUNDED_RECT { rect: rect_f(r), radiusX: radius, radiusY: radius }
}

static UI_ZOOM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000);

/// Draw every surface `z` times larger (1.0 is normal). Surfaces pick it up
/// when they are made or resized.
pub fn set_ui_zoom(z: f32) {
    UI_ZOOM.store(z.clamp(0.5, 3.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub fn ui_zoom() -> f32 {
    f32::from_bits(UI_ZOOM.load(std::sync::atomic::Ordering::Relaxed))
}

/// DIPs to pixels at `dpi`, with the UI zoom: what a surface's
/// [`Surface::scale`] will be.
pub fn ui_scale(dpi: u32) -> f32 {
    dpi as f32 / 96.0 * ui_zoom()
}

impl Surface {
    /// `width`/`height` in physical pixels.
    pub fn new(gfx: &Rc<Gfx>, hwnd: HWND, width: u32, height: u32, dpi: u32) -> Result<Surface> {
        Self::with_layer(gfx, hwnd, width, height, dpi, true)
    }

    /// With `on_top` false our drawing goes behind the window's other
    /// content, such as live previews DWM composes into it (`thumb`).
    pub fn with_layer(gfx: &Rc<Gfx>, hwnd: HWND, width: u32, height: u32, dpi: u32, on_top: bool) -> Result<Surface> {
        let (width, height) = (width.max(1), height.max(1));
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: BOOL(0),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: SWAP_FLAGS.0 as u32,
            };
            let swapchain = gfx.dxgi_factory.CreateSwapChainForComposition(&gfx.d3d, &desc, None)?;
            // Wait for a free buffer before drawing (see `draw`), one frame
            // queued at most: input shows up a frame sooner, and drawing
            // never stalls on a buffer the screen still holds.
            let waitable = swapchain.cast::<IDXGISwapChain2>().ok().and_then(|sc| {
                sc.SetMaximumFrameLatency(1).ok()?;
                let h = sc.GetFrameLatencyWaitableObject();
                (!h.is_invalid()).then(|| Rc::new(Waitable(h)))
            });
            let ctx = gfx.d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            // ClearType needs an opaque background; ours is often translucent.
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = ctx.CreateSolidColorBrush(&color_f(Color::WHITE), None)?;

            let target = gfx.dcomp.CreateTargetForHwnd(hwnd, on_top)?;
            let visual = gfx.dcomp.CreateVisual()?;
            visual.SetContent(&swapchain)?;
            target.SetRoot(&visual)?;
            gfx.dcomp.Commit()?;

            let s = Surface {
                gfx: gfx.clone(),
                hwnd,
                swapchain,
                ctx,
                brush,
                _target: target,
                _visual: visual,
                posed: Cell::new(false),
                width,
                height,
                dpi: dpi as f32,
                zoom: ui_zoom(),
                mirror: false,
                label: "other",
                waitable,
                last_dirty: RefCell::new(None),
                shown_frames: Cell::new(0),
                drew_hidden: Rc::new(Cell::new(false)),
            };
            s.bind_target()?;
            Ok(s)
        }
    }

    /// Animate the whole surface from `from` to `to` (offset, scale around
    /// `origin` in pixels, opacity). It runs in the compositor, so it costs
    /// this thread nothing while it plays; the surface stays at `to`.
    pub fn animate(&self, from: Pose, to: Pose, origin: (f32, f32), secs: f32, easing: Easing) -> Result<f32> {
        let dcomp = &self.gfx.dcomp;
        let mut total = easing.secs(secs);
        unsafe {
            let curve = |a: f32, b: f32| -> Result<IDCompositionAnimation> {
                let anim = dcomp.CreateAnimation()?;
                let (segs, end) = motion::segments(a, b, secs, easing);
                for g in &segs {
                    anim.AddCubic(g.begin as f64, g.c[0], g.c[1], g.c[2], g.c[3])?;
                }
                anim.End(end as f64, b)?;
                Ok(anim)
            };
            if from.dx != to.dx {
                self._visual.SetOffsetX(&curve(from.dx, to.dx)?)?;
            } else {
                self._visual.SetOffsetX2(to.dx)?;
            }
            if from.dy != to.dy {
                self._visual.SetOffsetY(&curve(from.dy, to.dy)?)?;
            } else {
                self._visual.SetOffsetY2(to.dy)?;
            }
            let scale = dcomp.CreateScaleTransform()?;
            scale.SetCenterX2(origin.0)?;
            scale.SetCenterY2(origin.1)?;
            if from.scale != to.scale {
                let a = curve(from.scale, to.scale)?;
                scale.SetScaleX(&a)?;
                scale.SetScaleY(&a)?;
            } else {
                scale.SetScaleX2(to.scale)?;
                scale.SetScaleY2(to.scale)?;
            }
            self._visual.SetTransform(&scale)?;
            let fx = dcomp.CreateEffectGroup()?;
            if from.opacity != to.opacity {
                // Opacity follows a curve without overshoot.
                let fade = match easing {
                    Easing::Spring { .. } => Easing::Standard,
                    e => e,
                };
                let anim = dcomp.CreateAnimation()?;
                let fade_secs = total.min(0.25);
                let (segs, end) = motion::segments(from.opacity, to.opacity, fade_secs, fade);
                for g in &segs {
                    anim.AddCubic(g.begin as f64, g.c[0], g.c[1], g.c[2], g.c[3])?;
                }
                anim.End(end as f64, to.opacity)?;
                total = total.max(end);
                fx.SetOpacity(&anim)?;
            } else {
                fx.SetOpacity2(to.opacity)?;
            }
            self._visual.SetEffect(&fx)?;
            dcomp.Commit()?;
        }
        self.posed.set(to != Pose::REST);
        Ok(total)
    }

    /// Put the surface back at rest (after an exit animation, when the next
    /// opening plays no animation).
    pub fn rest(&self) -> Result<()> {
        if !self.posed.replace(false) {
            return Ok(());
        }
        unsafe {
            self._visual.SetOffsetX2(0.0)?;
            self._visual.SetOffsetY2(0.0)?;
            self._visual.SetTransform(None::<&IDCompositionTransform>)?;
            self._visual.SetEffect(None::<&IDCompositionEffect>)?;
            self.gfx.dcomp.Commit()
        }
    }

    fn bind_target(&self) -> Result<()> {
        unsafe {
            let buffer: IDXGISurface = self.swapchain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: self.dpi * self.zoom,
                dpiY: self.dpi * self.zoom,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            let bitmap = self.ctx.CreateBitmapFromDxgiSurface(&buffer, Some(&props))?;
            self.ctx.SetTarget(&bitmap);
            self.ctx.SetDpi(self.dpi * self.zoom, self.dpi * self.zoom);
            Ok(())
        }
    }

    pub fn size_px(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn dpi(&self) -> f32 {
        self.dpi
    }

    /// Scale factor from DIPs to pixels (with the UI zoom).
    pub fn scale(&self) -> f32 {
        self.dpi * self.zoom / 96.0
    }

    /// Size in DIPs.
    pub fn size_dip(&self) -> (f32, f32) {
        (self.width as f32 / self.scale(), self.height as f32 / self.scale())
    }

    /// Whether `resize` with these would make the buffers again (which
    /// leaves the surface empty until the next frame is drawn).
    pub fn would_resize(&self, width: u32, height: u32, dpi: u32) -> bool {
        let (width, height) = (width.max(1), height.max(1));
        !(width == self.width && height == self.height && dpi as f32 == self.dpi && ui_zoom() == self.zoom)
    }

    pub fn resize(&mut self, width: u32, height: u32, dpi: u32) -> Result<()> {
        if !self.would_resize(width, height, dpi) {
            return Ok(());
        }
        let (width, height) = (width.max(1), height.max(1));
        let zoom = ui_zoom();
        unsafe {
            self.ctx.SetTarget(None);
            self.swapchain.ResizeBuffers(2, width, height, DXGI_FORMAT_B8G8R8A8_UNORM, SWAP_FLAGS)?;
        }
        self.width = width;
        self.height = height;
        self.dpi = dpi as f32;
        self.zoom = zoom;
        self.last_dirty.replace(None);
        self.bind_target()
    }

    /// Draw every frame from now on mirrored left to right: the painter's
    /// coordinates stay left-to-right, and x = 0 is the right edge.
    pub fn set_mirror(&mut self, on: bool) {
        self.mirror = on;
    }

    pub fn mirrored(&self) -> bool {
        self.mirror
    }

    /// Name the surface for the frame measurements.
    pub fn set_label(&mut self, label: &'static str) {
        self.label = label;
    }

    /// Frames presented since the window was last shown (the first of
    /// them is counted as a latency, not a frame, in [`perf`]).
    pub fn frames_since_shown(&self) -> u32 {
        self.shown_frames.get()
    }

    /// Whether a frame was ready before the window was first shown (so
    /// its opening animation shows the content, not an empty frame).
    pub fn drew_before_shown(&self) -> bool {
        self.drew_hidden.get()
    }

    /// `x` (DIPs) where it is on screen, or back: the same either way.
    pub fn mirror_x(&self, x: f32) -> f32 {
        if self.mirror {
            self.size_dip().0 - x
        } else {
            x
        }
    }

    /// `r` where it is on screen (mirrored if the surface is).
    pub fn mirror_rect(&self, r: Rect) -> Rect {
        if self.mirror {
            Rect::new(self.size_dip().0 - r.x - r.w, r.y, r.w, r.h)
        } else {
            r
        }
    }

    /// Draw a frame and present it.
    pub fn draw(&mut self, f: impl FnOnce(&mut Painter)) -> Result<()> {
        let mut f = Some(f);
        self.draw_in(None, |p| {
            if let Some(f) = f.take() {
                f(p)
            }
        })
    }

    /// Like [`Surface::draw`], but only `dirty` (DIPs) changed: `f` draws
    /// once into each of those rectangles (and those the frame before
    /// changed), clipped to it, and the screen is told so. For animations
    /// in parts of a large surface, whose every full frame would cost a
    /// whole screen of pixels.
    pub fn draw_in(&mut self, dirty: Option<&[Rect]>, mut f: impl FnMut(&mut Painter)) -> Result<()> {
        let mirror = self.mirror.then(|| self.size_dip().0);
        let s = self.scale();
        let (w, h) = (self.width as i32, self.height as i32);
        let px = |r: Rect| {
            let r = self.mirror_rect(r);
            windows::Win32::Foundation::RECT {
                left: ((r.x * s).floor() as i32).clamp(0, w),
                top: ((r.y * s).floor() as i32).clamp(0, h),
                right: (((r.x + r.w) * s).ceil() as i32).clamp(0, w),
                bottom: (((r.y + r.h) * s).ceil() as i32).clamp(0, h),
            }
        };
        let now: Option<Vec<windows::Win32::Foundation::RECT>> = dirty
            .map(|d| d.iter().map(|r| px(*r)).filter(|r| r.right > r.left && r.bottom > r.top).take(MAX_DIRTY).collect())
            .filter(|v: &Vec<_>| !v.is_empty());
        let before = self.last_dirty.replace(now.clone());
        // The pixels to draw: this frame's change and the last one's.
        let clips: Option<Vec<windows::Win32::Foundation::RECT>> = match (&now, before) {
            (Some(a), Some(b)) => {
                let mut all = a.clone();
                all.extend(b.into_iter().filter(|r| !a.contains(r)));
                Some(all)
            }
            _ => None,
        };
        let ms = |a: std::time::Instant, b: std::time::Instant| (b - a).as_secs_f32() * 1000.0;
        let tw = std::time::Instant::now();
        // Not for a window still hidden: nothing takes its frames yet. And
        // bounded, should the screen not take them.
        let visible = unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(self.hwnd) }.as_bool();
        if !visible {
            self.shown_frames.set(0);
        }
        let mut waited = "no wait";
        if let Some(w) = self.waitable.as_ref().filter(|_| visible) {
            let r = unsafe { windows::Win32::System::Threading::WaitForSingleObjectEx(w.0, 40, false) };
            waited = if r == windows::Win32::Foundation::WAIT_OBJECT_0 { "free" } else { "timed out" };
        }
        let t0 = std::time::Instant::now();
        COST.with(|c| c.set(DrawCost::default()));
        unsafe {
            self.ctx.BeginDraw();
            // Where the surface is on screen, for the glass behind it.
            let mut at = windows::Win32::Foundation::POINT::default();
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.hwnd, &mut at);
            let mut p = Painter {
                ctx: &self.ctx,
                brush: &self.brush,
                gfx: &self.gfx,
                origin: (at.x, at.y),
                scale: self.scale(),
                mirror,
                label: self.label,
            };
            let passes: Vec<Option<Rect>> = match &clips {
                // In DIPs, before any mirroring (the clip is set untransformed).
                Some(c) => c
                    .iter()
                    .map(|c| {
                        Some(Rect::new(c.left as f32 / s, c.top as f32 / s, (c.right - c.left) as f32 / s, (c.bottom - c.top) as f32 / s))
                    })
                    .collect(),
                None => vec![None],
            };
            for clip in passes {
                if let Some(r) = clip {
                    self.ctx.PushAxisAlignedClip(&rect_f(r), D2D1_ANTIALIAS_MODE_ALIASED);
                }
                p.clear(Color::TRANSPARENT);
                if let Some(w) = mirror {
                    self.ctx.SetTransform(&flip_about(w));
                }
                f(&mut p);
                if mirror.is_some() {
                    self.ctx.SetTransform(&windows_numerics::Matrix3x2::identity());
                }
                if clip.is_some() {
                    self.ctx.PopAxisAlignedClip();
                }
            }
            let t1 = std::time::Instant::now();
            let spent = cost_text(COST.with(|c| c.get()));
            self.ctx.EndDraw(None, None)?;
            let t2 = std::time::Instant::now();
            let part = match &now {
                Some(r) => {
                    let area: i64 = r.iter().map(|r| (r.right - r.left) as i64 * (r.bottom - r.top) as i64).sum();
                    format!("{} rects, {}%", r.len(), area * 100 / (w as i64 * h as i64).max(1))
                }
                None => "whole".to_owned(),
            };
            match now {
                Some(mut r) => {
                    let params = DXGI_PRESENT_PARAMETERS {
                        DirtyRectsCount: r.len() as u32,
                        pDirtyRects: r.as_mut_ptr(),
                        pScrollRect: std::ptr::null_mut(),
                        pScrollOffset: std::ptr::null_mut(),
                    };
                    self.swapchain.Present1(1, DXGI_PRESENT(0), &params).ok()?;
                }
                None => self.swapchain.Present(1, DXGI_PRESENT(0)).ok()?,
            }
            let t3 = std::time::Instant::now();
            let f = wex_core::perf::Frame { wait: ms(tw, t0), draw: ms(t0, t1), end: ms(t1, t2), present: ms(t2, t3) };
            let n = self.shown_frames.get();
            PERF.with(|p| {
                let mut p = p.borrow_mut();
                if visible && n == 0 {
                    p.latency(wex_core::perf::lat::SHOWN_FRAME, f.draw + f.end);
                } else {
                    p.frame(self.label, f);
                }
            });
            self.shown_frames.set(n.saturating_add(1));
            if !visible {
                self.drew_hidden.set(true);
            }
            if f.draw + f.end > SLOW_FRAME_MS {
                let shown = if visible { format!("#{} after show", n + 1) } else { "hidden".to_owned() };
                let note = FRAME_NOTE.with(|n| n.borrow().clone());
                let line = format!(
                    "{} {shown}, {}x{} ({part}){}{note}, waited {:.1} ({waited}): draw {:.1}{spent}, end {:.1}, present {:.1}",
                    self.label,
                    self.width,
                    self.height,
                    if note.is_empty() { "" } else { " at " },
                    f.wait,
                    f.draw,
                    f.end,
                    f.present
                );
                SLOW_FRAMES.with(|d| {
                    let mut d = d.borrow_mut();
                    d.count += 1;
                    if d.examples.len() < 64 {
                        d.examples.push(line);
                    }
                });
            }
            // An input with no frame within half a second changed nothing
            // on screen: it is not counted.
            if let Some(at) = INPUT_AT.with(|c| c.take()) {
                let waited = at.elapsed().as_secs_f32() * 1000.0;
                if waited <= 500.0 {
                    PERF.with(|p| p.borrow_mut().latency(wex_core::perf::lat::INPUT_TO_FRAME, waited));
                    // A slow answer is told with the slow frames: which surface, and how its time went.
                    if waited > 50.0 {
                        let note = FRAME_NOTE.with(|n| n.borrow().clone());
                        // What ran between the input and this frame: its handler.
                        let before = (waited - f.wait - f.draw - f.end - f.present).max(0.0);
                        let line = format!(
                            "slow answer to input: {waited:.1} ms until {} drew{}{note} ({before:.1} before the frame; wait {:.1}, draw {:.1}{spent}, end {:.1}, present {:.1})",
                            self.label,
                            if note.is_empty() { "" } else { " at " },
                            f.wait,
                            f.draw,
                            f.end,
                            f.present
                        );
                        SLOW_FRAMES.with(|d| {
                            let mut d = d.borrow_mut();
                            if d.examples.len() < 64 {
                                d.examples.push(line);
                            }
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

/// The most rectangles a partial frame tells the screen about.
const MAX_DIRTY: usize = 4;

/// A screen rectangle (pixels) in a surface's DIPs, for a surface whose
/// top-left corner is at `origin` on screen.
fn local_rect(origin: (i32, i32), scale: f32, x: f32, y: f32, w: f32, h: f32) -> Rect {
    let s = scale.max(0.01);
    Rect::new((x - origin.0 as f32) / s, (y - origin.1 as f32) / s, w / s, h / s)
}

/// Fill the rounded rect `r` (local DIPs) with the part of the glass
/// picture that lies under it; `to_local` turns screen pixels into local DIPs.
/// Backdrops this small (in device pixels) are kept from their first frame.
const SMALL_BACKDROP_PX: u32 = 96 * 1024;

fn is_small(b: &ID2D1Bitmap1) -> bool {
    let s = unsafe { b.GetPixelSize() };
    s.width * s.height <= SMALL_BACKDROP_PX
}

fn fill_backdrop(
    ctx: &ID2D1DeviceContext,
    g: &GlassPicture,
    r: Rect,
    radius: f32,
    to_local: impl Fn(f32, f32, f32, f32) -> Rect,
) -> Result<()> {
    let rr = rounded(r, radius);
    let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
        extendModeX: D2D1_EXTEND_MODE_CLAMP,
        extendModeY: D2D1_EXTEND_MODE_CLAMP,
        interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
    };
    unsafe {
        let solid = ctx.CreateSolidColorBrush(&color_f(g.background.with_alpha(1.0)), None)?;
        ctx.FillRoundedRectangle(&rr, &solid);
        let size = g.bitmap.GetSize();
        if size.width <= 0.0 || size.height <= 0.0 {
            return Ok(());
        }
        let brush = ctx.CreateBitmapBrush(&g.bitmap, Some(&props), None)?;
        let several = g.pieces.len() > 1;
        for piece in &g.pieces {
            let m = piece.monitor;
            let mon = to_local(m.left as f32, m.top as f32, m.width() as f32, m.height() as f32);
            if several && !mon.intersects(&r) {
                continue;
            }
            let img = to_local(piece.image.x, piece.image.y, piece.image.w, piece.image.h);
            brush.SetTransform(&windows_numerics::Matrix3x2 {
                m11: img.w / size.width,
                m12: 0.0,
                m21: 0.0,
                m22: img.h / size.height,
                m31: img.x,
                m32: img.y,
            });
            if several {
                ctx.PushAxisAlignedClip(&rect_f(mon), D2D1_ANTIALIAS_MODE_ALIASED);
            }
            ctx.FillRoundedRectangle(&rr, &brush);
            if several {
                ctx.PopAxisAlignedClip();
            }
        }
    }
    Ok(())
}

/// Immediate-mode drawing helpers over a Direct2D device context, in DIPs.
pub struct Painter<'a> {
    ctx: &'a ID2D1DeviceContext,
    brush: &'a ID2D1SolidColorBrush,
    pub gfx: &'a Gfx,
    /// The surface's top-left corner on screen (pixels) and its DPI scale.
    origin: (i32, i32),
    scale: f32,
    /// The surface's width when it is drawn mirrored (and not inside
    /// [`Painter::upright`]).
    mirror: Option<f32>,
    /// The surface's name, for measurements.
    label: &'static str,
}

/// `r` (DIPs) with its corners on whole device pixels at `scale`. The size
/// is rounded on its own, so an icon keeps its size wherever it lands.
pub fn snap_to_pixels(r: Rect, scale: f32) -> Rect {
    let s = scale.max(0.01);
    let (x, y) = ((r.x * s).round() / s, (r.y * s).round() / s);
    let (w, h) = ((r.w * s).round().max(1.0) / s, (r.h * s).round().max(1.0) / s);
    Rect::new(x, y, w, h)
}

/// x -> `w` - x.
fn flip_about(w: f32) -> windows_numerics::Matrix3x2 {
    windows_numerics::Matrix3x2 { m11: -1.0, m12: 0.0, m21: 0.0, m22: 1.0, m31: w, m32: 0.0 }
}

impl Painter<'_> {
    /// Whether this frame is drawn mirrored.
    pub fn mirrored(&self) -> bool {
        self.mirror.is_some()
    }

    /// Run `draw` so that what it draws in `r` lands where the mirror puts
    /// `r`, but reads the right way round: text, pictures and text boxes.
    /// Inside, the painter is not mirrored. Without a mirror, just `draw`.
    pub fn upright<R>(&mut self, r: Rect, draw: impl FnOnce(&mut Self) -> R) -> R {
        if self.mirror.is_none() {
            return draw(self);
        }
        let mut before = windows_numerics::Matrix3x2::default();
        unsafe {
            self.ctx.GetTransform(&mut before);
            // Flip about `r`'s middle first: the two flips leave a move.
            self.ctx.SetTransform(&(flip_about(2.0 * r.x + r.w) * before));
        }
        let mirror = self.mirror.take();
        let out = draw(self);
        self.mirror = mirror;
        unsafe { self.ctx.SetTransform(&before) };
        out
    }

    /// Run `draw` mirrored left to right about `axis / 2` (DIPs): part of
    /// an unmirrored window laid out right to left, such as the desktop's
    /// icons and widgets on the main monitor. Inside, the painter is
    /// mirrored as a mirrored surface's is (text and pictures upright).
    /// Already mirrored: just `draw`.
    pub fn mirrored_about<R>(&mut self, axis: f32, draw: impl FnOnce(&mut Self) -> R) -> R {
        if self.mirror.is_some() {
            return draw(self);
        }
        let mut before = windows_numerics::Matrix3x2::default();
        unsafe {
            self.ctx.GetTransform(&mut before);
            self.ctx.SetTransform(&(flip_about(axis) * before));
        }
        self.mirror = Some(axis);
        let out = draw(self);
        self.mirror = None;
        unsafe { self.ctx.SetTransform(&before) };
        out
    }

    /// Run `draw` in screen-true coordinates (x = 0 at the left edge),
    /// with no mirror.
    fn unmirrored<R>(&mut self, draw: impl FnOnce(&mut Self, f32) -> R) -> Option<R> {
        let w = self.mirror?;
        let mut before = windows_numerics::Matrix3x2::default();
        unsafe {
            self.ctx.GetTransform(&mut before);
            self.ctx.SetTransform(&(flip_about(w) * before));
        }
        self.mirror = None;
        let out = draw(self, w);
        self.mirror = Some(w);
        unsafe { self.ctx.SetTransform(&before) };
        Some(out)
    }

    fn brush(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color_f(c)) };
        self.brush
    }

    pub fn context(&self) -> &ID2D1DeviceContext {
        self.ctx
    }

    pub fn clear(&mut self, c: Color) {
        unsafe { self.ctx.Clear(Some(&color_f(c))) }
    }

    pub fn fill_rect(&mut self, r: Rect, c: Color) {
        if c.a <= 0.0 || r.is_empty() {
            return;
        }
        unsafe { self.ctx.FillRectangle(&rect_f(r), self.brush(c)) }
    }

    pub fn fill_round(&mut self, r: Rect, radius: f32, c: Color) {
        if c.a <= 0.0 || r.is_empty() {
            return;
        }
        let rr = rounded(r, radius);
        unsafe { self.ctx.FillRoundedRectangle(&rr, self.brush(c)) }
    }

    pub fn stroke_round(&mut self, r: Rect, radius: f32, c: Color, width: f32) {
        if c.a <= 0.0 {
            return;
        }
        // Inset by half the stroke so it stays inside `r`.
        let r = r.inset(width / 2.0, width / 2.0);
        let rr = rounded(r, radius);
        unsafe { self.ctx.DrawRoundedRectangle(&rr, self.brush(c), width, None) }
    }

    /// A brush running from `top` at `y0` to `bottom` at `y1`.
    /// The ramp through `stops`, made once and kept (see `Gfx::ramps`).
    fn ramp(&self, stops: &[D2D1_GRADIENT_STOP]) -> Option<ID2D1GradientStopCollection> {
        let mut key: RampKey = [0; 13];
        key[12] = stops.len() as u32;
        for (i, s) in stops.iter().take(3).enumerate() {
            let c = &s.color;
            key[i * 4..i * 4 + 4].copy_from_slice(&[c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits() ^ s.position.to_bits()]);
        }
        if let Some(c) = self.gfx.ramps.borrow().get(&key) {
            return Some(c.clone());
        }
        let rt: &ID2D1RenderTarget = self.ctx;
        let coll = unsafe { rt.CreateGradientStopCollection(stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()? };
        let mut ramps = self.gfx.ramps.borrow_mut();
        // A fade through changing colours makes a new ramp each frame:
        // start afresh rather than keep them all.
        if ramps.len() >= 256 {
            ramps.clear();
        }
        ramps.insert(key, coll.clone());
        Some(coll)
    }

    fn vertical_gradient(&self, y0: f32, y1: f32, top: Color, bottom: Color) -> Option<ID2D1LinearGradientBrush> {
        let rt: &ID2D1RenderTarget = self.ctx;
        let stops =
            [D2D1_GRADIENT_STOP { position: 0.0, color: color_f(top) }, D2D1_GRADIENT_STOP { position: 1.0, color: color_f(bottom) }];
        unsafe {
            let coll = self.ramp(&stops)?;
            let props =
                D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { x: 0.0, y: y0 }, endPoint: Vector2 { x: 0.0, y: y1 } };
            rt.CreateLinearGradientBrush(&props, None, &coll).ok()
        }
    }

    /// Fill a rounded rect with a vertical gradient over `y0..y1`.
    pub fn fill_round_gradient(&mut self, r: Rect, radius: f32, y0: f32, y1: f32, top: Color, bottom: Color) {
        if (top.a <= 0.0 && bottom.a <= 0.0) || r.is_empty() {
            return;
        }
        let Some(b) = self.vertical_gradient(y0, y1, top, bottom) else { return };
        let rr = rounded(r, radius);
        unsafe { self.ctx.FillRoundedRectangle(&rr, &b) }
    }

    /// A soft glow: `c` at (`cx`, `cy`), fading out to nothing at `rx` across
    /// and `ry` up and down (an ellipse).
    pub fn fill_glow(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, c: Color) {
        if c.a <= 0.0 || rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let rt: &ID2D1RenderTarget = self.ctx;
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: color_f(c) },
            D2D1_GRADIENT_STOP { position: 0.55, color: color_f(c.with_alpha(c.a * 0.45)) },
            D2D1_GRADIENT_STOP { position: 1.0, color: color_f(c.with_alpha(0.0)) },
        ];
        unsafe {
            let Some(coll) = self.ramp(&stops) else { return };
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: Vector2 { x: cx, y: cy },
                gradientOriginOffset: Vector2 { x: 0.0, y: 0.0 },
                radiusX: rx,
                radiusY: ry,
            };
            let Ok(b) = rt.CreateRadialGradientBrush(&props, None, &coll) else { return };
            let e = D2D1_ELLIPSE { point: Vector2 { x: cx, y: cy }, radiusX: rx, radiusY: ry };
            self.ctx.FillEllipse(&e, &b);
        }
    }

    /// Outline a circle.
    pub fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, c: Color, width: f32) {
        if c.a <= 0.0 {
            return;
        }
        let e = D2D1_ELLIPSE { point: Vector2 { x: cx, y: cy }, radiusX: r, radiusY: r };
        unsafe { self.ctx.DrawEllipse(&e, self.brush(c), width, None) }
    }

    /// Fill `r` with a vertical gradient over `y0..y1` (no rounding).
    pub fn fill_rect_gradient(&mut self, r: Rect, y0: f32, y1: f32, top: Color, bottom: Color) {
        self.fill_round_gradient(r, 0.0, y0, y1, top, bottom);
    }

    /// Outline a rounded rect with a colour running from `top` to `bottom`.
    pub fn stroke_round_gradient(&mut self, r: Rect, radius: f32, top: Color, bottom: Color, width: f32) {
        if top.a <= 0.0 && bottom.a <= 0.0 {
            return;
        }
        let r = r.inset(width / 2.0, width / 2.0);
        let Some(b) = self.vertical_gradient(r.y, r.bottom(), top, bottom) else { return };
        let rr = rounded(r, radius);
        unsafe { self.ctx.DrawRoundedRectangle(&rr, &b, width, None) }
    }

    /// Fill the rounded rect `r` with the blurred wallpaper that lies under
    /// it on screen ([`Gfx::glass`]). Returns false (drawing nothing) when
    /// there is none, and glass is left to Windows' blur.
    pub fn backdrop(&mut self, r: Rect, radius: f32) -> bool {
        // The wallpaper is sampled where `r` really is on screen.
        if let Some(drawn) = self.unmirrored(|p, w| p.backdrop(Rect::new(w - r.x - r.w, r.y, r.w, r.h), radius)) {
            return drawn;
        }
        let glass = self.gfx.glass.borrow();
        let Some(g) = glass.as_ref() else { return false };
        if r.is_empty() {
            return true;
        }
        // Filling a big rounded shape from a stretched picture is costly
        // without a GPU, and the same every frame: it is drawn once into a
        // picture of its own, then copied pixel for pixel.
        let mut t = windows_numerics::Matrix3x2::default();
        unsafe { self.ctx.GetTransform(&mut t) };
        if t == windows_numerics::Matrix3x2::identity() && self.cached_backdrop(g, r, radius) {
            return true;
        }
        let (origin, scale) = (self.origin, self.scale);
        let _ = fill_backdrop(self.ctx, g, r, radius, |x, y, w, h| local_rect(origin, scale, x, y, w, h));
        true
    }

    /// Draw the backdrop for `r` from (or into) the backdrop cache. False if
    /// it is not kept (yet) or could not be made: the caller draws it.
    fn cached_backdrop(&mut self, g: &GlassPicture, r: Rect, radius: f32) -> bool {
        let s = self.scale.max(0.01);
        // Whole device pixels around `r`.
        let (x0, y0) = ((r.x * s).floor(), (r.y * s).floor());
        let (x1, y1) = (((r.x + r.w) * s).ceil(), ((r.y + r.h) * s).ceil());
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        if w == 0 || h == 0 || w > 8192 || h > 8192 {
            return false;
        }
        let key = format!(
            "{:p}|{:?}|{:?}|{:?}|{radius}|{s}|{:?}",
            g.bitmap.as_raw(),
            g.background,
            self.origin,
            (r.x, r.y, r.w, r.h),
            g.pieces.len()
        );
        let found = {
            let mut cache = self.gfx.backdrops.borrow_mut();
            match cache.iter().position(|(k, _)| *k == key) {
                Some(i) => {
                    let e = cache.remove(i);
                    let b = e.1.clone();
                    cache.push(e);
                    Some(b)
                }
                None => None,
            }
        };
        let bmp = match found {
            Some(b) => b,
            None => {
                // Kept only once asked for twice the same, except small ones
                // (tooltips, bubbles): drawn straight, their first frame
                // cost 20 ms on CI, where a kept copy costs 1.
                let small = w * h <= SMALL_BACKDROP_PX;
                let mut seen = self.gfx.backdrops_seen.borrow_mut();
                if !small && !seen.contains(&key) {
                    if seen.len() >= 16 {
                        seen.remove(0);
                    }
                    seen.push(key);
                    return false;
                }
                seen.retain(|k| *k != key);
                drop(seen);
                let (origin, ox, oy) = (self.origin, x0, y0);
                let Ok(b) = self.gfx.render_offscreen(w, h, |ctx| {
                    unsafe {
                        ctx.SetTransform(&windows_numerics::Matrix3x2 { m11: s, m12: 0.0, m21: 0.0, m22: s, m31: -ox, m32: -oy });
                    }
                    fill_backdrop(ctx, g, r, radius, |x, y, w, h| local_rect(origin, s, x, y, w, h))
                }) else {
                    return false;
                };
                let mut cache = self.gfx.backdrops.borrow_mut();
                // Small ones make way for each other, not for the big ones.
                let smalls: Vec<usize> = cache.iter().enumerate().filter(|(_, (_, b))| is_small(b)).map(|(i, _)| i).collect();
                if small && smalls.len() >= 4 {
                    cache.remove(smalls[0]);
                } else if cache.len() >= 8 + smalls.len().min(4) {
                    cache.remove(0);
                }
                cache.push((key, b.clone()));
                b
            }
        };
        let dst = Rect::new(x0 / s, y0 / s, w as f32 / s, h as f32 / s);
        unsafe { self.ctx.DrawBitmap(&bmp, Some(&rect_f(dst)), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None) };
        true
    }

    /// Frosted glass: the blurred wallpaper under it (when the shell draws
    /// glass itself; otherwise Windows' blur shows through), a thin `tint`,
    /// a sheen of light fading down from the top, and a rim lit at the top
    /// (`rim`) that fades into `edge` at the bottom.
    pub fn glass(&mut self, r: Rect, radius: f32, tint: Color, rim: Color, edge: Color, sheen: f32) {
        self.backdrop(r, radius);
        self.fill_round(r, radius, tint);
        if sheen > 0.0 {
            let h = (r.h * 0.6).min(160.0);
            self.fill_round_gradient(r, radius, r.y, r.y + h, Color::WHITE.with_alpha(sheen), Color::WHITE.with_alpha(0.0));
        }
        self.stroke_round_gradient(r, radius, rim, edge, 1.0);
    }

    /// A whole popup, flyout or menu as glass, in the theme's colours.
    pub fn glass_surface(&mut self, r: Rect, theme: &wex_core::config::Theme) {
        let radius = theme.corner_radius + 2.0;
        self.glass(r, radius, theme.menu_background, theme.tokens.rim, theme.menu_border, theme.tokens.sheen);
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, width: f32) {
        unsafe { self.ctx.DrawLine(Vector2 { x: x0, y: y0 }, Vector2 { x: x1, y: y1 }, self.brush(c), width, None) }
    }

    /// A line through `pts`, with round caps and joins.
    pub fn polyline(&mut self, pts: &[(f32, f32)], c: Color, width: f32) {
        if pts.len() < 2 || c.a <= 0.0 {
            return;
        }
        let v = |p: &(f32, f32)| Vector2 { x: p.0, y: p.1 };
        let style = self.gfx.round_stroke();
        unsafe {
            let Ok(g) = self.gfx.d2d_factory.CreatePathGeometry() else { return };
            let Ok(sink) = g.Open() else { return };
            sink.BeginFigure(v(&pts[0]), D2D1_FIGURE_BEGIN_HOLLOW);
            let rest: Vec<Vector2> = pts[1..].iter().map(v).collect();
            sink.AddLines(&rest);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_err() {
                return;
            }
            self.ctx.DrawGeometry(&g, self.brush(c), width, style.as_ref());
        }
    }

    /// Fill the polygon through `pts` (closed back to the first point) with
    /// a vertical gradient from `top` at `y0` to `bottom` at `y1`: the area
    /// under a graph's line.
    pub fn fill_polygon_gradient(&mut self, pts: &[(f32, f32)], y0: f32, y1: f32, top: Color, bottom: Color) {
        if pts.len() < 3 || (top.a <= 0.0 && bottom.a <= 0.0) {
            return;
        }
        let Some(b) = self.vertical_gradient(y0, y1, top, bottom) else { return };
        let v = |p: &(f32, f32)| Vector2 { x: p.0, y: p.1 };
        unsafe {
            let Ok(g) = self.gfx.d2d_factory.CreatePathGeometry() else { return };
            let Ok(sink) = g.Open() else { return };
            sink.BeginFigure(v(&pts[0]), D2D1_FIGURE_BEGIN_FILLED);
            let rest: Vec<Vector2> = pts[1..].iter().map(v).collect();
            sink.AddLines(&rest);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_err() {
                return;
            }
            self.ctx.FillGeometry(&g, &b, None);
        }
    }

    /// An arc of the circle at (`cx`, `cy`) of radius `r`, from `start`
    /// degrees (0 = up, clockwise) through `sweep` degrees, round-capped.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, c: Color, width: f32) {
        let n = ((sweep.abs() / 3.0).ceil() as usize).max(2);
        let pts: Vec<(f32, f32)> = (0..=n)
            .map(|i| {
                let a = (start + sweep * i as f32 / n as f32).to_radians();
                (cx + r * a.sin(), cy - r * a.cos())
            })
            .collect();
        self.polyline(&pts, c, width);
    }

    /// Fill `shape` inside the square `r` (centred if `r` is not square),
    /// turned by `turn` degrees.
    pub fn fill_shape(&mut self, r: Rect, shape: Shape, c: Color, turn: f32) {
        if c.a <= 0.0 || r.is_empty() {
            return;
        }
        let size = r.w.min(r.h) / 2.0;
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        if shape == Shape::Circle {
            return self.fill_circle(cx, cy, size, c);
        }
        let Some(g) = self.gfx.shape_geometry(shape) else { return };
        let k = size / SHAPE_UNIT;
        let (sn, cs) = turn.to_radians().sin_cos();
        let m = windows_numerics::Matrix3x2 { m11: k * cs, m12: k * sn, m21: -k * sn, m22: k * cs, m31: cx, m32: cy };
        unsafe {
            let mut before = windows_numerics::Matrix3x2::default();
            self.ctx.GetTransform(&mut before);
            self.ctx.SetTransform(&(m * before));
            self.ctx.FillGeometry(&g, self.brush(c), None);
            self.ctx.SetTransform(&before);
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Color) {
        let e = D2D1_ELLIPSE { point: Vector2 { x: cx, y: cy }, radiusX: r, radiusY: r };
        unsafe { self.ctx.FillEllipse(&e, self.brush(c)) }
    }

    /// Single-line text, vertically centered in `r`, ellipsized if too long.
    pub fn text(&mut self, s: &str, r: Rect, style: &TextStyle, c: Color) {
        if s.is_empty() || r.is_empty() {
            return;
        }
        note_text(s);
        if let Some((style, s)) = fluent_as_material(style, s) {
            return self.text(&s, r, &style, c);
        }
        if self.mirror.is_some() {
            let mut chars = s.chars();
            let turned = match (chars.next().and_then(wex_core::symbols::mirrored), chars.next()) {
                (Some(m), None) => m.to_string(),
                _ => s.to_owned(),
            };
            return self.upright(r, |p| p.text(&turned, r, style, c));
        }
        if style.family == wex_core::symbols::FONT || style.family == wex_core::symbols::FONT_FILLED {
            let mut chars = s.chars();
            if let (Some(ch), None) = (chars.next(), chars.next()) {
                if self.pack_symbol(ch, r, style, c) {
                    return;
                }
            }
        }
        let Ok(fmt) = self.gfx.format(style) else { return };
        let utf16: Vec<u16> = s.encode_utf16().collect();
        let brush = self.brush(c);
        cost(COST_TEXT, || unsafe {
            self.ctx.DrawText(
                &utf16,
                &fmt,
                &rect_f(r),
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            )
        })
    }

    /// The icon pack's picture for symbol `ch`, tinted `c`, where the
    /// symbol would be: a square of the font's size, placed as the text
    /// would be. False when the pack has none (or it would not draw).
    fn pack_symbol(&mut self, ch: char, r: Rect, style: &TextStyle, c: Color) -> bool {
        let Some((generation, path)) = symbol_picture(ch) else { return false };
        let sc = self.scale.max(0.01);
        let size = style.size.min(r.h.max(1.0) * 1.5);
        let px = (size * sc).round().clamp(4.0, 256.0) as u32;
        let bmp = {
            let mut cache = self.gfx.symbol_pics.borrow_mut();
            if cache.0 != generation {
                *cache = (generation, HashMap::new());
            }
            match cache.1.get(&(ch, px)) {
                Some(b) => b.clone(),
                None => {
                    let made = crate::icons::picture_pixels(&self.gfx.wic, &path, px).and_then(|pixels| {
                        let img = DecodedImage { width: px, height: px, stride: px * 4, pixels, source_size: (px, px) };
                        self.gfx.bitmap_from_pixels(&img).ok()
                    });
                    cache.1.insert((ch, px), made.clone());
                    made
                }
            }
        };
        let Some(bmp) = bmp else { return false };
        let leading_right = self.gfx.rtl.get();
        let x = match (style.align, leading_right) {
            (Align::Center, _) => r.x + (r.w - size) / 2.0,
            (Align::Leading, false) | (Align::Trailing, true) => r.x,
            _ => r.right() - size,
        };
        let dest = snap_to_pixels(Rect::new(x, r.y + (r.h - size) / 2.0, size, size), sc);
        let brush = self.brush(c);
        unsafe {
            let mode = self.ctx.GetAntialiasMode();
            self.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            self.ctx.FillOpacityMask(&bmp, brush, Some(&rect_f(dest)), None);
            self.ctx.SetAntialiasMode(mode);
        }
        true
    }

    /// Draw what `draw` draws over `r` from a picture of it kept under
    /// `key`, drawing it into one first if there is none. For a window's
    /// still background (glass, shadows, panels): one copy each frame in
    /// place of many big blends. `key` must name everything that changes
    /// the drawing; where the surface is and the glass under it are added.
    pub fn cached_layer(&mut self, key: &str, r: Rect, draw: impl FnOnce(&mut Painter)) {
        let mut t = windows_numerics::Matrix3x2::default();
        unsafe { self.ctx.GetTransform(&mut t) };
        let sc = self.scale.max(0.01);
        let (x0, y0) = ((r.x * sc).floor(), (r.y * sc).floor());
        let (w, h) = ((((r.x + r.w) * sc).ceil() - x0) as u32, (((r.y + r.h) * sc).ceil() - y0) as u32);
        if self.mirror.is_some() || t != windows_numerics::Matrix3x2::identity() || w == 0 || h == 0 || w > 8192 || h > 8192 {
            return draw(self);
        }
        let glass = self.gfx.glass.borrow().as_ref().map(|g| (g.bitmap.as_raw() as usize, g.background, g.pieces.len()));
        let full = format!("{key}|{:?}|{w}x{h}+{x0}+{y0}|{sc}|{glass:?}", self.origin);
        let found = {
            let mut cache = self.gfx.layers.borrow_mut();
            cache.iter().position(|(k, _)| *k == full).map(|i| {
                let e = cache.remove(i);
                let b = e.1.clone();
                cache.push(e);
                b
            })
        };
        let bmp = match found {
            Some(b) => b,
            None => {
                let (gfx, origin, label) = (self.gfx, self.origin, self.label);
                let made = gfx.render_offscreen(w, h, |ctx| unsafe {
                    ctx.SetTransform(&windows_numerics::Matrix3x2 { m11: sc, m12: 0.0, m21: 0.0, m22: sc, m31: -x0, m32: -y0 });
                    let brush = ctx.CreateSolidColorBrush(&color_f(Color::BLACK), None)?;
                    let mut p = Painter { ctx, brush: &brush, gfx, origin, scale: sc, mirror: None, label };
                    draw(&mut p);
                    Ok(())
                });
                let Ok(b) = made else { return };
                let mut cache = self.gfx.layers.borrow_mut();
                if cache.len() >= 4 {
                    cache.remove(0);
                }
                cache.push((full, b.clone()));
                b
            }
        };
        let dst = Rect::new(x0 / sc, y0 / sc, w as f32 / sc, h as f32 / sc);
        unsafe { self.ctx.DrawBitmap(&bmp, Some(&rect_f(dst)), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None) };
    }

    /// Like [`Painter::text`], for a short run that is costly to draw and
    /// drawn often, such as a colour emoji: drawn once into a picture of its
    /// own (or taken from [`prerender_glyphs`]), then copied pixel for pixel.
    /// DirectWrite lays out and paints a colour glyph's layers again on
    /// every draw; a panel of them took tens of milliseconds a frame.
    pub fn glyph(&mut self, s: &str, r: Rect, style: &TextStyle, c: Color) {
        if s.is_empty() || r.is_empty() {
            return;
        }
        if self.mirror.is_some() {
            return self.upright(r, |p| p.glyph(s, r, style, c));
        }
        note_text(s);
        let sc = self.scale.max(0.01);
        let (w, h) = ((r.w * sc).ceil() as u32, (r.h * sc).ceil() as u32);
        if w == 0 || h == 0 || w > 512 || h > 512 {
            return self.text(s, r, style, c);
        }
        let key = glyph_key(s, style, c, r.w, r.h, sc);
        let tick = self.gfx.glyph_tick.get() + 1;
        self.gfx.glyph_tick.set(tick);
        let found = self.gfx.glyphs.borrow_mut().get_mut(&key).map(|e| {
            e.1 = tick;
            e.0.clone()
        });
        let bmp = match found {
            Some(b) => b,
            None => {
                let ready = PRERENDERED.lock().ok().and_then(|mut m| m.as_mut().and_then(|m| m.remove(&key)));
                let made = match ready {
                    Some(img) => self.gfx.bitmap_from_pixels(&img),
                    None => {
                        let Ok(fmt) = self.gfx.format(style) else { return };
                        let utf16: Vec<u16> = s.encode_utf16().collect();
                        let (dw, dh) = (r.w, r.h);
                        self.gfx.render_offscreen(w, h, |ctx| unsafe {
                            ctx.SetTransform(&windows_numerics::Matrix3x2 { m11: sc, m12: 0.0, m21: 0.0, m22: sc, m31: 0.0, m32: 0.0 });
                            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                            let brush = ctx.CreateSolidColorBrush(&color_f(c), None)?;
                            ctx.DrawText(
                                &utf16,
                                &fmt,
                                &rect_f(Rect::new(0.0, 0.0, dw, dh)),
                                &brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            Ok(())
                        })
                    }
                };
                let Ok(b) = made else { return self.text(s, r, style, c) };
                let mut cache = self.gfx.glyphs.borrow_mut();
                // Past the limit, the least recently drawn quarter goes.
                if cache.len() >= GLYPH_LIMIT {
                    let mut ticks: Vec<u64> = cache.values().map(|e| e.1).collect();
                    ticks.sort_unstable();
                    let cut = ticks[GLYPH_LIMIT / 4];
                    cache.retain(|_, e| e.1 > cut);
                }
                cache.insert(key, (b.clone(), tick));
                b
            }
        };
        let (x, y) = ((r.x * sc).round() / sc, (r.y * sc).round() / sc);
        let dst = Rect::new(x, y, w as f32 / sc, h as f32 / sc);
        unsafe { self.ctx.DrawBitmap(&bmp, Some(&rect_f(dst)), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None) };
    }

    /// Like [`Painter::text`], for big text that stays the same for a
    /// while (the desktop clock): its glyphs, too big for the glyph cache,
    /// are drawn once into a picture, then copied pixel for pixel. Its
    /// alpha (fading in) is applied to the copy.
    pub fn big_text(&mut self, s: &str, r: Rect, style: &TextStyle, c: Color) {
        note_text(s);
        let mut t = windows_numerics::Matrix3x2::default();
        unsafe { self.ctx.GetTransform(&mut t) };
        let sc = self.scale.max(0.01);
        let (w, h) = ((r.w * sc).ceil() as u32, (r.h * sc).ceil() as u32);
        if s.is_empty() || self.mirror.is_some() || t != windows_numerics::Matrix3x2::identity() || w == 0 || h == 0 || w > 4096 || h > 4096
        {
            return self.text(s, r, style, c);
        }
        let solid = c.with_alpha(1.0);
        let key = format!("{s}|{style:?}|{:?}|{w}x{h}|{sc}", (solid.r, solid.g, solid.b));
        let found = {
            let mut cache = self.gfx.big_texts.borrow_mut();
            cache.iter().position(|(k, _)| *k == key).map(|i| {
                let e = cache.remove(i);
                let b = e.1.clone();
                cache.push(e);
                b
            })
        };
        let bmp = match found {
            Some(b) => b,
            None => {
                let Ok(fmt) = self.gfx.format(style) else { return };
                let utf16: Vec<u16> = s.encode_utf16().collect();
                let made = self.gfx.render_offscreen(w, h, |ctx| unsafe {
                    ctx.SetTransform(&windows_numerics::Matrix3x2 { m11: sc, m12: 0.0, m21: 0.0, m22: sc, m31: 0.0, m32: 0.0 });
                    let brush = ctx.CreateSolidColorBrush(&color_f(solid), None)?;
                    ctx.DrawText(
                        &utf16,
                        &fmt,
                        &rect_f(Rect::new(0.0, 0.0, r.w, r.h)),
                        &brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    Ok(())
                });
                let Ok(b) = made else { return self.text(s, r, style, c) };
                let mut cache = self.gfx.big_texts.borrow_mut();
                if cache.len() >= 12 {
                    cache.remove(0);
                }
                cache.push((key, b.clone()));
                b
            }
        };
        // On whole device pixels, so the copy is exact.
        let (x, y) = ((r.x * sc).round() / sc, (r.y * sc).round() / sc);
        let dst = Rect::new(x, y, w as f32 / sc, h as f32 / sc);
        unsafe { self.ctx.DrawBitmap(&bmp, Some(&rect_f(dst)), c.a, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None) };
    }

    pub fn text_layout(&mut self, layout: &IDWriteTextLayout, x: f32, y: f32, c: Color) {
        if self.mirror.is_some() {
            let (w, h) = unsafe { (layout.GetMaxWidth(), layout.GetMaxHeight()) };
            let r = Rect::new(x, y, w.min(1.0e6), h.min(1.0e6));
            return self.upright(r, |p| p.text_layout(layout, x, y, c));
        }
        let brush = self.brush(c);
        cost(COST_TEXT, || unsafe { self.ctx.DrawTextLayout(Vector2 { x, y }, layout, brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) })
    }

    pub fn bitmap(&mut self, bmp: &ID2D1Bitmap1, dst: Rect, opacity: f32) {
        if self.mirror.is_some() {
            return self.upright(dst, |p| p.bitmap(bmp, dst, opacity));
        }
        unsafe { self.ctx.DrawBitmap(bmp, Some(&rect_f(dst)), opacity, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None) }
    }

    /// An icon: `dst` is moved onto whole device pixels, so the icon's own
    /// pixels land on the screen's instead of being smeared between two,
    /// and an icon made at exactly the drawn size is copied pixel for pixel.
    pub fn icon(&mut self, bmp: &ID2D1Bitmap1, dst: Rect, opacity: f32) {
        self.crisp(bmp, dst, opacity, true)
    }

    /// Snap `dst` to pixels and copy `bmp` pixel for pixel if it fits;
    /// `count` adds it to [`icon_draws`].
    fn crisp(&mut self, bmp: &ID2D1Bitmap1, dst: Rect, opacity: f32, count: bool) {
        let dst = snap_to_pixels(dst, self.scale);
        if self.mirror.is_some() {
            return self.upright(dst, |p| p.crisp(bmp, dst, opacity, count));
        }
        let size = unsafe { bmp.GetPixelSize() };
        let s = self.scale.max(0.01);
        let (bw, bh) = (size.width as f32, size.height as f32);
        let (dw, dh) = (dst.w * s, dst.h * s);
        // An icon a little smaller than its place (a 16 px tray icon in a
        // 20 px slot) is sharper at its own size, centred, than blown up.
        let dst = if count && bw < dw - 0.5 && bh < dh - 0.5 && bw >= dw * 0.7 && bh >= dh * 0.7 {
            let x = (dst.x * s + (dw - bw) / 2.0).round();
            let y = (dst.y * s + (dh - bh) / 2.0).round();
            Rect::new(x / s, y / s, bw / s, bh / s)
        } else {
            dst
        };
        let exact = (bw - dst.w * s).abs() < 0.5 && (bh - dst.h * s).abs() < 0.5;
        let mode = if exact { D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
        ICON_DRAWS.with(|d| {
            if !count {
                return;
            }
            let mut d = d.borrow_mut();
            if exact {
                d.exact += 1;
            } else {
                d.resampled += 1;
                let e = format!("{} {}->{:.0}px", self.label, size.width, dst.w * self.scale);
                if d.examples.len() < 16 && !d.examples.contains(&e) {
                    d.examples.push(e);
                }
            }
        });
        unsafe { self.ctx.DrawBitmap(bmp, Some(&rect_f(dst)), opacity, mode, None, None) }
    }

    /// A still picture (the wallpaper) made for the size it is drawn at:
    /// copied pixel for pixel, which costs next to nothing, instead of being
    /// resampled every frame. Pictures of another size are resampled.
    pub fn picture(&mut self, bmp: &ID2D1Bitmap1, dst: Rect, opacity: f32) {
        self.crisp(bmp, dst, opacity, false)
    }

    /// Fill `r` with `bmp` repeated, starting at `r`'s top-left corner.
    pub fn tile(&mut self, bmp: &ID2D1Bitmap1, r: Rect) {
        if self.mirror.is_some() {
            return self.upright(r, |p| p.tile(bmp, r));
        }
        unsafe {
            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_WRAP,
                extendModeY: D2D1_EXTEND_MODE_WRAP,
                interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
            };
            if let Ok(brush) = self.ctx.CreateBitmapBrush(bmp, Some(&props), None) {
                brush.SetTransform(&windows_numerics::Matrix3x2::translation(r.x, r.y));
                self.ctx.FillRectangle(&rect_f(r), &brush);
            }
        }
    }

    pub fn push_clip(&mut self, r: Rect) {
        unsafe { self.ctx.PushAxisAlignedClip(&rect_f(r), D2D1_ANTIALIAS_MODE_ALIASED) }
    }

    /// Draw only inside a rounded rectangle (and at `opacity`) until
    /// [`Painter::pop_layer`]. False (push nothing) if the layer could not be made.
    pub fn push_round_clip(&mut self, r: Rect, radius: f32, opacity: f32) -> bool {
        let rr = rounded(r, radius);
        let Ok(g) = (unsafe { self.gfx.d2d_factory.CreateRoundedRectangleGeometry(&rr) }) else { return false };
        let params = D2D1_LAYER_PARAMETERS1 {
            contentBounds: rect_f(r),
            geometricMask: std::mem::ManuallyDrop::new(Some(g.into())),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: windows_numerics::Matrix3x2::identity(),
            opacity,
            opacityBrush: std::mem::ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe { self.ctx.PushLayer(&params, None) };
        // The struct took a reference to the geometry; give it back.
        let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
        true
    }

    pub fn pop_layer(&mut self) {
        unsafe { self.ctx.PopLayer() }
    }

    /// Fill `dst` with `bmp`, cropped to keep its shape (like CSS `cover`).
    pub fn bitmap_cover(&mut self, bmp: &ID2D1Bitmap1, dst: Rect, opacity: f32) {
        if self.mirror.is_some() {
            return self.upright(dst, |p| p.bitmap_cover(bmp, dst, opacity));
        }
        let size = unsafe { bmp.GetSize() };
        let (bw, bh) = (size.width.max(1.0), size.height.max(1.0));
        let k = (dst.w / bw).max(dst.h / bh);
        let (sw, sh) = (dst.w / k, dst.h / k);
        let src = Rect::new((bw - sw) / 2.0, (bh - sh) / 2.0, sw, sh);
        unsafe {
            self.ctx.DrawBitmap(bmp, Some(&rect_f(dst)), opacity, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, Some(&rect_f(src)), None)
        }
    }

    pub fn pop_clip(&mut self) {
        unsafe { self.ctx.PopAxisAlignedClip() }
    }
}

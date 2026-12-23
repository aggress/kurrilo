//! Draws kurrilo-vt frames with Direct3D 11: one instanced quad per background, glyph, decoration and cursor, with
//! glyphs rasterized on demand by DirectWrite (through Direct2D) into an atlas texture. The titlebar is drawn on top
//! with Direct2D.

use std::collections::HashMap;
use std::mem::{ManuallyDrop, size_of};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kurrilo_config::settings::{Control, Nav, Page};
use kurrilo_config::{Config, keybind};
use kurrilo_vt::{Cell, Cursor, CursorStyle, Finished, Found, Frame, Image, Layer, Rgb};

use crate::activity::{self, Line, State};
use crate::chrome::{BUTTONS, Button, Chrome, Titlebar};
use crate::confirm;
use crate::field;
use crate::find::{self, Bar};
use crate::held;
use crate::keys;
use crate::marks;
use crate::menu;
use crate::palette::{Layout, View};
use crate::paste;
use crate::settings::{self, Spot};
use crate::shape::Shaper;
use crate::split::{Divider, Rect};
use crate::sprite;
use crate::tabs::{self, Rename, Tab};
use kurrilo_config::line::{Item as Part, Show};
use windows::Win32::Foundation::{E_FAIL, HANDLE, HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE, D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BORDER_MODE_HARD,
    D2D1_COLOR_F, D2D1_COMPOSITE_MODE_SOURCE_OVER, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, CLSID_D2D1Shadow, D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_PROPERTY_TYPE_ENUM, D2D1_PROPERTY_TYPE_FLOAT, D2D1_PROPERTY_TYPE_VECTOR4, D2D1_ROUNDED_RECT,
    D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION, D2D1_SHADOW_PROP_COLOR, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Effect, ID2D1Factory1, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_METRICS, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_LIGHT,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_GLYPH_METRICS, DWRITE_GLYPH_OFFSET,
    DWRITE_GLYPH_RUN, DWRITE_LINE_METRICS, DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_UNICODE_RANGE, DWRITE_WORD_WRAPPING_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory5, IDWriteFont1,
    IDWriteFontCollection, IDWriteTextFormat, IDWriteTextFormat1,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_RGBA, DXGI_SCALING_NONE, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain2,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICIcoDecoder, CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, GUID_WICPixelFormat32bppRGBA,
    IWICBitmapDecoder, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{HSTRING, Interface, PCWSTR, Result, s, w};

const ATLAS_SIZE: u32 = 2048;
/// Shipped in `fonts/` beside the exe (scripts/xbuild); not installed.
const FONT_FILES: [&str; 5] = [
    "JetBrainsMono-Regular.ttf",
    "JetBrainsMono-Bold.ttf",
    "JetBrainsMono-Italic.ttf",
    "JetBrainsMono-BoldItalic.ttf",
    "SymbolsNerdFontMono-Regular.ttf",
];
/// The font when the config names none that is installed.
const FONT: &str = "JetBrains Mono";
const SYMBOLS: &str = "Symbols Nerd Font Mono";
/// Nerd Fonts' icons: the private use areas, and the IEC power symbols outside them.
const SYMBOL_RANGES: [(u32, u32); 4] = [(0xE000, 0xF8FF), (0xF0000, 0xFFFFD), (0x23FB, 0x23FE), (0x2B58, 0x2B58)];
/// The titlebar: Windows 11's caption icons and sizes in DIPs, and its button colours on a dark caption.
const TITLE_FONT: &str = "Segoe UI";
const TITLE_SIZE: f32 = 12.0;
const ICON_FONTS: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];
const ICON_SIZE: f32 = 10.0;
const CLOSE_RED: Rgb = [0xC4, 0x2B, 0x1C];
/// The command palette's colours, from the approved mock.
const PANEL: Rgb = [0x2C, 0x31, 0x3A];
const PANEL_EDGE: Rgb = [0x3E, 0x44, 0x51];
/// Secondary dialog button edge, lighter than PANEL_EDGE for >= 3:1 contrast on PANEL.
const BUTTON_EDGE: Rgb = [0x7A, 0x82, 0x92];
const PANEL_SELECTED: Rgb = [0x3A, 0x41, 0x50];
/// Selected text in a field, as on the rename mock.
const TEXT_SELECTED: Rgb = [0x26, 0x4F, 0x78];
/// "Copied to clipboard"'s edge, lighter than the panels' so it shows on the terminal (its critique, 22 Nov).
const COPIED_EDGE: Rgb = [0x6B, 0x73, 0x85];
/// The search bar's, sampled from Ghostty's image.
const FIND_PANEL: Rgb = [0x24, 0x2A, 0x2F];
const FIND_FIELD: Rgb = [0x37, 0x3C, 0x41];
/// The tab strip's, from the approved mock.
const TAB_BAR: Rgb = [0x21, 0x25, 0x2B];
const TAB_HOVERED: Rgb = [0x2A, 0x2E, 0x36];
const TAB_EDGE: Rgb = [0x1B, 0x1E, 0x23];
const BELL: Rgb = [0xFF, 0xE0, 0x82];
const PROGRESS: Rgb = [0x4C, 0xC2, 0xFF];
/// The drop edge and the Copy button: the same blue.
const DROP: Rgb = PROGRESS;
const PROGRESS_ERROR: Rgb = [0xFF, 0x99, 0xA4];
const DONE: Rgb = [0xB5, 0xBD, 0x68];
/// The settings window's page and its links.
const SETTINGS: Rgb = [0x28, 0x2C, 0x34];
const POP_EDGE: Rgb = [0x4B, 0x53, 0x63];
/// Popover footer link on PANEL (#2C313A): 6.65:1 contrast.
const LINK_HI: Rgb = [0x9B, 0xBD, 0xDB];
/// Accent colour for editable values and shortcuts on a settings page.
const VALUE: Rgb = [0x61, 0xAF, 0xEF];
/// Destructive sidebar action (`− Delete profile`): warm red matching VALUE's contrast on TAB_BAR (6.5:1).
const DELETE_TEXT: Rgb = [0xFF, 0x5E, 0x57];
const DELETE_HOVER: Rgb = [0xFF, 0x78, 0x70];
/// The mark beside a line its file holds.
const SET_MARK: Rgb = [0xE5, 0xC0, 0x7B];
/// "no ssh keys" on the activity line.
const NO_KEYS: Rgb = [0xFF, 0xE0, 0x82];
/// A chip being dragged on the activity line's settings.
const DRAGGED: Rgb = [0x3A, 0x41, 0x50];
/// Unfocused panes show through a veil of their background (Ghostty's `unfocused-split-opacity`).
const UNFOCUSED: f32 = 0.7;

/// One pane to draw: its frame, its place, and whether it has the keyboard.
pub struct PaneView<'a> {
    pub frame: &'a Frame,
    pub rect: Rect,
    pub focused: bool,
    /// Its profile's `cursor-text`.
    pub cursor_text: Option<Rgb>,
    /// Shows its scrollbar: scrolled back, or the mouse is near it.
    pub bar: bool,
    /// Its tab's profile, for its font size and padding.
    pub profile: Option<&'a str>,
    /// Footer bar when a profile's custom command failed to start or exited non-zero immediately.
    pub held: Option<held::View<'a>>,
}

/// Everything one draw shows.
pub struct Scene<'a> {
    /// One of them focused.
    pub panes: Vec<PaneView<'a>>,
    pub dividers: Vec<Divider>,
    /// The divider showing its handle: hovered or dragged.
    pub handle: Option<usize>,
    /// The cursor's blink phase.
    pub cursor_on: bool,
    pub chrome: Chrome,
    pub palette: Option<View<'a>>,
    pub keys: Option<keys::View<'a>>,
    /// "Copied to clipboard" shows, this opaque.
    pub copied: Option<f32>,
    pub menu: Option<menu::View<'a>>,
    /// Over the focused pane.
    pub find: Option<Bar<'a>>,
    pub tabs: Vec<Tab<'a>>,
    pub rename: Option<Rename<'a>>,
    /// A tab being dragged along the strip to reorder it.
    pub tab_drag: Option<tabs::Drag>,
    /// Drawn while the renderer shows the line.
    pub activity: Line<'a>,
    /// The box a drop on another computer's pane opens.
    pub confirm: Option<confirm::View<'a>>,
    /// The box a multi-line paste opens.
    pub paste: Option<paste::View<'a>>,
    /// The pane files are being dragged over, edged in blue.
    pub dropping: Option<Rect>,
    /// The faint bar down the left of the command a menu is open for.
    pub block: Option<Rect>,
}

impl Scene<'_> {
    fn focused(&self) -> &PaneView<'_> {
        self.panes.iter().find(|p| p.focused).unwrap_or(&self.panes[0])
    }
}

/// A frame's row, its quads, and how many of them, first, are backgrounds.
type Row = (Arc<[Cell]>, Vec<Quad>, usize);

/// A decoded custom background image texture and its pixel dimensions.
type BgTexture = (ID3D11ShaderResourceView, (u32, u32));

#[repr(C)]
#[derive(Clone, Copy)]
struct Quad {
    rect: [f32; 4],
    uv: [f32; 2],
    solid: f32,
    pad: f32,
    color: [f32; 4],
}

/// Cell size, padding and line positions in pixels, from the font's metrics at the window's DPI.
#[derive(Clone, Copy)]
struct Metrics {
    cell: (f32, f32),
    /// Left, top, right, bottom.
    padding: [f32; 4],
    /// The font size and the baseline's distance from the cell's top.
    size: f32,
    baseline: f32,
    underline: f32,
    strikethrough: f32,
    thickness: f32,
}

/// A profile's cells: their metrics, the four text formats and the shaper, at its font size.
struct Face {
    metrics: Metrics,
    formats: [IDWriteTextFormat; 4],
    shaper: Shaper,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct GlyphKey {
    /// Identity of the deduplicated `Rc<Face>`, so different font families at the same size never collide.
    face: usize,
    /// The font size's bits; profiles sharing one `Rc<Face>` share their glyphs.
    size: u32,
    text: String,
    color: Rgb,
    bold: bool,
    italic: bool,
    wide: bool,
    /// The shaped glyph in the style's face, or `None` to draw `text`.
    glyph: Option<u16>,
}

pub struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain2,
    waitable: HANDLE,
    target: Option<ID3D11RenderTargetView>,
    size: (u32, u32),
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    blend: ID3D11BlendState,
    /// Blends RGB with source-over while keeping destination alpha intact (for background images and translucent cells).
    preserve_alpha: ID3D11BlendState,
    viewport: ID3D11Buffer,
    quads: Option<(ID3D11Buffer, ID3D11ShaderResourceView, usize)>,
    atlas_view: ID3D11ShaderResourceView,
    d2d: ID2D1DeviceContext,
    /// Direct2D's targets: the glyph atlas, and the back buffer for the titlebar.
    atlas_bitmap: ID2D1Bitmap1,
    back_bitmap: Option<ID2D1Bitmap1>,
    titlebar: Titlebar,
    /// The quick terminal's window has no titlebar and defaults to 86% acrylic opacity.
    quick: bool,
    /// Uses DirectComposition with premultiplied alpha so background opacity and Windows 11 blur work live.
    composition: bool,
    _composition: Option<(IDCompositionDevice, IDCompositionTarget, IDCompositionVisual)>,
    /// The title, the button icons, the palette's field, rows and shortcuts, the search bar's text and count, then
    /// the activity line's notice title and text; then the settings window's headings, key lines and group titles,
    /// its file lines, and the side list's foot; then [16] the configurable tab bar title and [17..=18] the
    /// configurable activity bar text (untrimmed and trimmed).
    chrome_formats: [IDWriteTextFormat; 19],
    /// The font picker's samples, each in its font, made as each first shows.
    samples: std::cell::RefCell<Vec<(String, Option<IDWriteTextFormat>)>>,
    /// The logo beside the version in the settings window, at this DPI.
    logo: std::cell::RefCell<Option<ID2D1Bitmap1>>,
    /// The activity line is shown, and where its tabs and its × were last drawn.
    activity: bool,
    activity_spots: std::cell::RefCell<Vec<([f32; 4], activity::Spot)>>,
    /// A copy of the frame for the blur behind the palette, made when first needed at each size.
    backdrop: Option<(ID3D11Texture2D, ID2D1Bitmap1)>,
    blur: ID2D1Effect,
    shadow: ID2D1Effect,
    brush: ID2D1SolidColorBrush,
    dwrite: IDWriteFactory5,
    /// Regular, bold, italic, bold italic.
    /// The defaults' face, then each profile's in the config's order.
    faces: Vec<std::rc::Rc<Face>>,
    /// Each glyph's atlas position, and how many pixels its drawing reaches left of its cell (a ligature's).
    glyphs: HashMap<GlyphKey, ([f32; 2], f32)>,
    /// Where the next glyph goes: x and y of the atlas row being filled, and its height.
    shelf: [u32; 3],
    drawing_glyphs: bool,
    /// Each pane's rows' quads, kept while its frame shares that row.
    rows: Vec<Vec<Row>>,
    /// Each image's texture, by its pixels' address, kept while it is drawn; the pixels are held so the address
    /// isn't reused. Then this frame's, by the index image quads carry.
    textures: HashMap<usize, (Arc<[u8]>, ID3D11ShaderResourceView, bool)>,
    /// Cached custom background images decoded via WIC, keyed by path (`None` if unreadable/invalid).
    bg_images: HashMap<PathBuf, Option<BgTexture>>,
    drawn: Vec<ID3D11ShaderResourceView>,
    /// Image bytes made into textures this frame, and whether some had to wait for the next.
    made: (usize, bool),
    sampler: ID3D11SamplerState,
    dpi: u32,
    config: Config,
}

impl Renderer {
    /// The renderer, and warnings about the config's fonts.
    pub fn new(
        hwnd: HWND,
        dpi: u32,
        width: u32,
        height: u32,
        config: &Config,
        quick: bool,
        composition: bool,
    ) -> Result<(Self, Vec<String>)> {
        // SAFETY: Direct3D, DXGI, Direct2D and DirectWrite calls with valid, initialised arguments throughout.
        unsafe {
            let (mut device, mut context) = (None, None);
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            // WARP, Direct3D on the CPU, when asked for or when there is no GPU.
            let first = if config.software_drawing {
                D3D_DRIVER_TYPE_WARP
            } else {
                D3D_DRIVER_TYPE_HARDWARE
            };
            D3D11CreateDevice(
                None,
                first,
                HMODULE::default(),
                flags,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .or_else(|_| {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    flags,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            })?;
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.unwrap(), context.unwrap());
            let dxgi: IDXGIDevice = device.cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width.max(1),
                Height: height.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                // Triple-buffer DirectComposition swap chains so DWM holding the front buffer never stalls presents.
                BufferCount: if composition { 3 } else { 2 },
                // A composition swap chain must stretch.
                Scaling: if composition {
                    DXGI_SCALING_STRETCH
                } else {
                    DXGI_SCALING_NONE
                },
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: if composition {
                    DXGI_ALPHA_MODE_PREMULTIPLIED
                } else {
                    DXGI_ALPHA_MODE_IGNORE
                },
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                ..Default::default()
            };
            let (swap_chain, comp_tree): (IDXGISwapChain2, _) = if composition {
                let chain = factory.CreateSwapChainForComposition(&device, &desc, None)?;
                let comp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
                let (target, visual) = (comp.CreateTargetForHwnd(hwnd, true)?, comp.CreateVisual()?);
                visual.SetContent(&chain)?;
                target.SetRoot(&visual)?;
                comp.Commit()?;
                (chain.cast()?, Some((comp, target, visual)))
            } else {
                (
                    factory
                        .CreateSwapChainForHwnd(&device, hwnd, &desc, None, None)?
                        .cast()?,
                    None,
                )
            };
            swap_chain.SetMaximumFrameLatency(1)?;
            let waitable = swap_chain.GetFrameLatencyWaitableObject();

            let vs_code = shader_bytecode("vs", s!("vs"), "vs_5_0", s!("vs_5_0"))?;
            let ps_code = shader_bytecode("ps", s!("ps"), "ps_5_0", s!("ps_5_0"))?;
            let (mut vs, mut ps) = (None, None);
            if device.CreateVertexShader(&vs_code, None, Some(&mut vs)).is_err() {
                let fresh = compile_and_cache("vs", s!("vs"), "vs_5_0", s!("vs_5_0"))?;
                device.CreateVertexShader(&fresh, None, Some(&mut vs))?;
            }
            if device.CreatePixelShader(&ps_code, None, Some(&mut ps)).is_err() {
                let fresh = compile_and_cache("ps", s!("ps"), "ps_5_0", s!("ps_5_0"))?;
                device.CreatePixelShader(&fresh, None, Some(&mut ps))?;
            }

            let mut blend_desc = D3D11_BLEND_DESC::default();
            blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend = None;
            device.CreateBlendState(&blend_desc, Some(&mut blend))?;
            blend_desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ZERO;
            blend_desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_ONE;
            let mut preserve_alpha = None;
            device.CreateBlendState(&blend_desc, Some(&mut preserve_alpha))?;

            let mut viewport = None;
            let viewport_desc = D3D11_BUFFER_DESC {
                ByteWidth: 16,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            device.CreateBuffer(&viewport_desc, None, Some(&mut viewport))?;

            let atlas_desc = D3D11_TEXTURE2D_DESC {
                Width: ATLAS_SIZE,
                Height: ATLAS_SIZE,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                ..Default::default()
            };
            let mut atlas = None;
            device.CreateTexture2D(&atlas_desc, None, Some(&mut atlas))?;
            let atlas = atlas.unwrap();
            let mut atlas_view = None;
            device.CreateShaderResourceView(&atlas, None, Some(&mut atlas_view))?;
            let sampler_desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            device.CreateSamplerState(&sampler_desc, Some(&mut sampler))?;

            let d2d_factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d = d2d_factory
                .CreateDevice(&dxgi)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let bitmap = d2d.CreateBitmapFromDxgiSurface(
                &atlas.cast::<IDXGISurface>()?,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                }),
            )?;
            d2d.SetTarget(&bitmap);
            // Font sizes are already in pixels.
            d2d.SetDpi(96.0, 96.0);
            d2d.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = d2d.CreateSolidColorBrush(&color([255; 3]), None)?;

            let dwrite: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let (faces, warnings) = faces(&dwrite, dpi, config)?;
            let chrome_formats = chrome_formats(&dwrite, dpi, &faces[0].formats[0].GetFontCollection()?, config)?;
            let blur = d2d.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            // Hard edges, so the window's border doesn't fade into the blur.
            let hard = D2D1_BORDER_MODE_HARD.0 as u32;
            blur.SetValue(
                D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32,
                D2D1_PROPERTY_TYPE_ENUM,
                &hard.to_le_bytes(),
            )?;
            let shadow = d2d.CreateEffect(&CLSID_D2D1Shadow)?;
            // The mock's 45% black.
            let black: Vec<u8> = [0.0f32, 0.0, 0.0, 0.45].iter().flat_map(|v| v.to_le_bytes()).collect();
            shadow.SetValue(D2D1_SHADOW_PROP_COLOR.0 as u32, D2D1_PROPERTY_TYPE_VECTOR4, &black)?;
            let mut renderer = Self {
                device,
                context,
                swap_chain,
                waitable,
                target: None,
                size: (0, 0),
                vs: vs.unwrap(),
                ps: ps.unwrap(),
                blend: blend.unwrap(),
                preserve_alpha: preserve_alpha.unwrap(),
                viewport: viewport.unwrap(),
                quads: None,
                atlas_view: atlas_view.unwrap(),
                d2d,
                atlas_bitmap: bitmap,
                back_bitmap: None,
                titlebar: titlebar(dpi, quick),
                quick,
                composition,
                _composition: comp_tree,
                chrome_formats,
                samples: Default::default(),
                logo: Default::default(),
                activity: config.activity_line_show == Show::Always,
                activity_spots: Default::default(),
                backdrop: None,
                blur,
                shadow,
                brush,
                dwrite,
                faces,
                glyphs: HashMap::new(),
                shelf: [0; 3],
                drawing_glyphs: false,
                rows: Vec::new(),
                textures: HashMap::new(),
                bg_images: HashMap::new(),
                drawn: Vec::new(),
                made: (0, false),
                sampler: sampler.unwrap(),
                dpi,
                config: config.clone(),
            };
            renderer.resize(width, height)?;
            Ok((renderer, warnings))
        }
    }

    /// Signalled when the swap chain can take another frame; draw only then, to keep latency low.
    pub fn waitable(&self) -> HANDLE {
        self.waitable
    }

    /// The cell size in pixels of a pane in `profile`.
    pub fn cell_size(&self, profile: Option<&str>) -> (u32, u32) {
        let m = self.faces[self.face(profile)].metrics;
        (m.cell.0 as u32, m.cell.1 as u32)
    }

    /// The face of a pane in `profile`, by index.
    fn face(&self, profile: Option<&str>) -> usize {
        profile
            .and_then(|name| self.config.profiles.iter().position(|p| p.name == name))
            .map_or(0, |i| i + 1)
    }

    /// The scrollbar of a pane at `pane`.
    pub fn bar(&self, pane: [f32; 4]) -> marks::Bar {
        marks::Bar::new(self.dpi, pane)
    }

    /// Where the grid of a pane at `pane` in `profile` starts, inside the padding.
    pub fn grid_origin(&self, pane: [f32; 4], profile: Option<&str>) -> [f32; 2] {
        let [left, top, ..] = self.faces[self.face(profile)].metrics.padding;
        [pane[0] + left, pane[1] + top]
    }

    /// The titlebar's layout at the current DPI.
    pub fn titlebar(&self) -> Titlebar {
        self.titlebar
    }

    /// The grid that fits a `width` × `height` pixel client area below the titlebar, inside the padding.
    /// Where the panes go: below the titlebar, clear of the activity line.
    pub fn content(&self) -> Rect {
        let below = [0.0, self.titlebar.height, self.size.0 as f32, self.size.1 as f32];
        if self.activity {
            self.activity_layout().split(below, self.config.activity_line_top).1
        } else {
            below
        }
    }

    fn activity_layout(&self) -> activity::Layout {
        activity::Layout::new(self.dpi)
    }

    /// Shows or hides the activity line, always or never shown if the config says so; returns whether that changed the
    /// room for the panes.
    pub fn show_activity(&mut self, shown: bool) -> bool {
        let show = self.config.activity_line_show;
        let shown = show == Show::Always || shown && show != Show::Never;
        std::mem::replace(&mut self.activity, shown) != shown
    }

    pub fn activity_shown(&self) -> bool {
        self.activity
    }

    pub fn activity_at(&self, x: f32, y: f32) -> Option<activity::Spot> {
        let hit = |[l, t, r, b]: [f32; 4]| (l..r).contains(&x) && (t..b).contains(&y);
        let spots = self.activity_spots.borrow();
        spots.iter().find(|s| self.activity && hit(s.0)).map(|s| s.1)
    }

    /// The list of `rows` that "+N more" or the keys opens, from `spot`, toward the terminal.
    pub fn line_menu(&self, spot: activity::Spot, rows: usize) -> Option<menu::Layout> {
        let spots = self.activity_spots.borrow();
        let [left, top, _, bottom] = spots.iter().find(|s| s.1 == spot)?.0;
        let y = if self.config.activity_line_top { bottom } else { top };
        let window = [self.size.0 as f32, self.size.1 as f32];
        let mut menu = menu::Layout::at(self.dpi, [left, y], window, rows, None);
        // Wide enough for a name and why.
        menu.width = (380.0 * self.dpi as f32 / 96.0).round().min(window[0]);
        menu.left = left.min(window[0] - menu.width);
        if !self.config.activity_line_top {
            menu.top = (y - (menu.rect(rows)[3] - menu.top)).max(0.0);
        }
        Some(menu)
    }

    /// The columns and rows that fit in a pane at `rect` in `profile`, inside the padding.
    pub fn grid(&self, [l, t, r, b]: Rect, profile: Option<&str>) -> (u16, u16) {
        let m = self.faces[self.face(profile)].metrics;
        let [left, top, right, bottom] = m.padding;
        let fit = |pixels: f32, cell: f32| ((pixels / cell) as u16).max(1);
        (fit(r - l - left - right, m.cell.0), fit(b - t - top - bottom, m.cell.1))
    }

    /// The pane's background opacity; opaque on non-composition windows, 86% default in the quick terminal.
    fn opacity(&self, profile: Option<&str>) -> f32 {
        if !self.composition {
            return 1.0;
        }
        let opacity = self.config.profile(profile).background_opacity;
        if self.quick && opacity >= 1.0 { 0.86 } else { opacity }
    }

    /// The back buffer's alpha: premultiplied on DirectComposition windows so opacity and blur show through.
    fn alpha_mode(&self) -> D2D1_ALPHA_MODE {
        if self.composition {
            D2D1_ALPHA_MODE_PREMULTIPLIED
        } else {
            D2D1_ALPHA_MODE_IGNORE
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        let (width, height) = (width.max(1), height.max(1));
        if (width, height) == self.size {
            return Ok(());
        }
        (self.target, self.back_bitmap, self.backdrop) = (None, None, None);
        // SAFETY: no view of the old buffers remains; the flags match the swap chain's creation.
        unsafe {
            self.context.OMSetRenderTargets(None, None);
            self.swap_chain.ResizeBuffers(
                0,
                width,
                height,
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
            )?;
            let buffer: ID3D11Texture2D = self.swap_chain.GetBuffer(0)?;
            let mut target = None;
            self.device.CreateRenderTargetView(&buffer, None, Some(&mut target))?;
            self.target = target;
            self.back_bitmap = Some(self.d2d.CreateBitmapFromDxgiSurface(
                &buffer.cast::<IDXGISurface>()?,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: self.alpha_mode(),
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                }),
            )?);
            self.context.UpdateSubresource(
                &self.viewport,
                0,
                None,
                [width as f32, height as f32, 0.0, 0.0].as_ptr().cast(),
                0,
                0,
            );
        }
        self.size = (width, height);
        Ok(())
    }

    /// Rebuilds the fonts and the atlas for a new DPI.
    pub fn set_dpi(&mut self, dpi: u32) -> Result<()> {
        self.dpi = dpi;
        self.samples.get_mut().clear();
        *self.logo.get_mut() = None;
        // SAFETY: a live format.
        let shipped = unsafe { self.faces[0].formats[0].GetFontCollection()? };
        self.chrome_formats = chrome_formats(&self.dwrite, dpi, &shipped, &self.config)?;
        self.titlebar = titlebar(dpi, self.quick);
        self.rebuild().map(drop)
    }

    /// Takes a reloaded config's fonts, padding and cursor text colour; returns warnings about its fonts.
    pub fn set_config(&mut self, config: &Config) -> Result<Vec<String>> {
        let chrome_font_changed = self.config.tab_bar_font_family != config.tab_bar_font_family
            || self.config.activity_line_font_family != config.activity_line_font_family;
        config.clone_into(&mut self.config);
        self.bg_images.clear();
        // When needed, it stays as it was; the window fits the panes again after.
        match config.activity_line_show {
            Show::Always => self.activity = true,
            Show::Never => self.activity = false,
            Show::Needed => {}
        }
        let warnings = self.rebuild()?;
        if chrome_font_changed {
            // SAFETY: a live format.
            let shipped = unsafe { self.faces[0].formats[0].GetFontCollection()? };
            self.chrome_formats = chrome_formats(&self.dwrite, self.dpi, &shipped, &self.config)?;
        }
        Ok(warnings)
    }

    fn rebuild(&mut self) -> Result<Vec<String>> {
        let warnings;
        (self.faces, warnings) = faces(&self.dwrite, self.dpi, &self.config)?;
        self.clear_glyphs();
        Ok(warnings)
    }

    /// Draws the panes under the titlebar, with the search bar and the command palette over them if open, and
    /// presents it.
    pub fn draw(&mut self, scene: &Scene) -> Result<()> {
        self.made = (0, false);
        let quads = match self.scene_quads(scene, false)? {
            Some(quads) => quads,
            None => {
                // The atlas filled up: start again with an empty one. A frame of more distinct glyphs than even that
                // holds (every cell its own colour) leaves out the ones that don't fit.
                self.clear_glyphs();
                self.scene_quads(scene, true)?.unwrap_or_default()
            }
        };
        if self.drawing_glyphs {
            self.drawing_glyphs = false;
            // SAFETY: pairs the BeginDraw in `glyph`.
            unsafe { self.d2d.EndDraw(None, None)? };
        }
        self.upload(&quads)?;
        let Some(target) = self.target.as_ref() else {
            return Ok(());
        };
        let srvs = [self.quads.as_ref().map(|q| q.1.clone()), Some(self.atlas_view.clone())];
        let background = scene.focused().frame.background;
        // SAFETY: all resources are live and were created on this device.
        unsafe {
            let c = &self.context;
            // Each pane draws its own background; clearing to transparent avoids doubling opacity on composition windows.
            c.ClearRenderTargetView(
                target,
                &premultiplied(background, if self.composition { 0.0 } else { 1.0 }),
            );
            c.OMSetRenderTargets(Some(std::slice::from_ref(&self.target)), None);
            c.OMSetBlendState(&self.blend, None, u32::MAX);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: self.size.0 as f32,
                Height: self.size.1 as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c.IASetInputLayout(None);
            c.VSSetShader(&self.vs, None);
            c.VSSetConstantBuffers(0, Some(&[Some(self.viewport.clone())]));
            c.VSSetShaderResources(0, Some(&srvs));
            c.PSSetShader(&self.ps, None);
            c.PSSetShaderResources(0, Some(&srvs));
            c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            // Runs of quads, each image on its own with its texture; the shader reads the run's first from the
            // constant buffer, as an instance's ID starts at 0 whatever the draw's start.
            let mut first = 0;
            let mut preserving = false;
            while first < quads.len() {
                let s = quads[first].solid;
                let image = s == IMAGE || s == BG_IMAGE;
                let preserve = s == BG_IMAGE || s == CELL_BG;
                let count = match image {
                    true => 1,
                    false => quads[first..]
                        .iter()
                        .position(|q| q.solid == IMAGE || q.solid == BG_IMAGE || (q.solid == CELL_BG) != preserve)
                        .unwrap_or(quads.len() - first),
                };
                if preserve != preserving {
                    c.OMSetBlendState(
                        if preserve { &self.preserve_alpha } else { &self.blend },
                        None,
                        u32::MAX,
                    );
                    preserving = preserve;
                }
                if image {
                    c.PSSetShaderResources(2, Some(&[Some(self.drawn[quads[first].pad as usize].clone())]));
                }
                let viewport = [
                    self.size.0 as f32,
                    self.size.1 as f32,
                    f32::from_bits(first as u32),
                    0.0,
                ];
                c.UpdateSubresource(&self.viewport, 0, None, viewport.as_ptr().cast(), 0, 0);
                c.DrawInstanced(4, count as u32, 0, 0);
                first += count;
            }
            if preserving {
                c.OMSetBlendState(&self.blend, None, u32::MAX);
            }
            let viewport = [self.size.0 as f32, self.size.1 as f32, 0.0, 0.0];
            c.UpdateSubresource(&self.viewport, 0, None, viewport.as_ptr().cast(), 0, 0);
        }
        // Textures not drawn this frame go.
        self.textures.retain(|_, (.., drawn)| std::mem::take(drawn));
        self.draw_chrome(scene)?;
        // SAFETY: the swap chain is live. DirectComposition swap chains are always VSynced by DWM, so sync
        // interval 0 avoids double-waiting for VSync while staying tear-free.
        let sync = u32::from(!self.composition);
        unsafe { self.swap_chain.Present(sync, DXGI_PRESENT(0)).ok() }
    }

    /// Each pane's background and cells at its place, a veil over those without the keyboard, then the dividers.
    /// `None` if the atlas is full.
    fn scene_quads(&mut self, scene: &Scene, skip_unfit: bool) -> Result<Option<Vec<Quad>>> {
        self.rows.resize_with(scene.panes.len(), Vec::new);
        self.drawn.clear();
        let mut out = Vec::new();
        for (k, pane) in scene.panes.iter().enumerate() {
            let (frame, [l, t, r, b]) = (pane.frame, pane.rect);
            let face = self.face(pane.profile);
            let [left, top, ..] = self.faces[face].metrics.padding;
            // Unfocused panes show a still, hollow cursor, as on the mock.
            let cursor = frame
                .cursor
                .filter(|c| !pane.focused || scene.cursor_on || !c.blinking)
                .map(|c| match pane.focused {
                    true => c,
                    false => Cursor {
                        style: CursorStyle::Hollow,
                        ..c
                    },
                });
            let Some((backgrounds, text)) = self.quads(k, face, frame, cursor, pane.cursor_text, skip_unfit)? else {
                return Ok(None);
            };
            let at = |quads: Vec<Quad>| {
                quads.into_iter().map(move |q| Quad {
                    rect: [q.rect[0] + l + left, q.rect[1] + t + top, q.rect[2], q.rect[3]],
                    ..q
                })
            };
            let grid = ([l + left, t + top], self.faces[face].metrics.cell, [l, t, r, b]);
            let pane_opacity = self.opacity(pane.profile);
            let (bg_opacity_cells, bg_img_opacity, bg_img_fit, bg_img_pos, has_bg_img) = {
                let prof = self.config.profile(pane.profile);
                (
                    prof.background_opacity_cells,
                    prof.background_image_opacity,
                    prof.background_image_fit,
                    prof.background_image_position,
                    prof.background_image.is_some(),
                )
            };
            out.push(Quad {
                color: premultiplied(frame.background, pane_opacity),
                ..solid([l, t, r - l, b - t], frame.background)
            });
            if has_bg_img && bg_img_opacity > 0.0 && pane_opacity > 0.0 {
                let loaded = self.background_image_for(pane.profile);
                if let Some((view, img_size)) = loaded
                    && let Some((rect, uv_rect)) =
                        crate::bg_image::placement(img_size, [l, t, r, b], bg_img_fit, bg_img_pos)
                {
                    out.push(Quad {
                        rect,
                        uv: [bg_img_opacity, pane_opacity],
                        solid: BG_IMAGE,
                        pad: self.drawn.len() as f32,
                        color: uv_rect,
                    });
                    self.drawn.push(view);
                }
            }
            self.image_quads(&frame.images, Layer::BelowBackground, grid, &mut out);
            if bg_opacity_cells && pane_opacity < 1.0 {
                out.extend(at(backgrounds).map(|mut q| {
                    q.solid = CELL_BG;
                    q.color = [
                        q.color[0] * pane_opacity,
                        q.color[1] * pane_opacity,
                        q.color[2] * pane_opacity,
                        1.0,
                    ];
                    q
                }));
            } else {
                out.extend(at(backgrounds));
            }
            self.image_quads(&frame.images, Layer::BelowText, grid, &mut out);
            out.extend(at(text));
            self.image_quads(&frame.images, Layer::AboveText, grid, &mut out);
            if !pane.focused {
                out.push(Quad {
                    color: premultiplied(frame.background, 1.0 - UNFOCUSED),
                    ..solid([l, t, r - l, b - t], frame.background)
                });
            }
        }
        let colour = divider(scene.focused().frame.background);
        out.extend(scene.dividers.iter().map(|d| {
            solid(
                [d.line[0], d.line[1], d.line[2] - d.line[0], d.line[3] - d.line[1]],
                colour,
            )
        }));
        Ok(Some(out))
    }

    /// A quad for each of `images` in `layer`, drawn with their grid at `origin` in cells of `cell`, cut to `pane`.
    /// One whose texture can't be made, or that is empty or outside the pane, is left out.
    fn image_quads(
        &mut self,
        images: &[Image],
        layer: Layer,
        (origin, cell, pane): ([f32; 2], (f32, f32), Rect),
        out: &mut Vec<Quad>,
    ) {
        for image in images.iter().filter(|i| i.layer == layer) {
            let [sx, sy, sw, sh] = image.source.map(f64::from);
            let (w, h) = (f64::from(image.width), f64::from(image.height));
            let (sw, sh) = (sw.min(w - sx.min(w)), sh.min(h - sy.min(h)));
            let (dw, dh) = (f64::from(image.size.0), f64::from(image.size.1));
            if sw <= 0.0 || sh <= 0.0 || dw <= 0.0 || dh <= 0.0 {
                continue;
            }
            // In f64: a program's cell and size can be anything an i32 or u32 holds.
            let x0 = f64::from(origin[0]) + f64::from(image.cell.0) * f64::from(cell.0) + f64::from(image.offset.0);
            let y0 = f64::from(origin[1]) + f64::from(image.cell.1) * f64::from(cell.1) + f64::from(image.offset.1);
            let [l, t, r, b] = pane.map(f64::from);
            let (cx0, cy0, cx1, cy1) = (x0.max(l), y0.max(t), (x0 + dw).min(r), (y0 + dh).min(b));
            if cx0 >= cx1 || cy0 >= cy1 {
                continue;
            }
            let Some(view) = self.texture(image) else {
                continue;
            };
            let u = |x: f64| ((sx + (x - x0) / dw * sw) / w) as f32;
            let v = |y: f64| ((sy + (y - y0) / dh * sh) / h) as f32;
            out.push(Quad {
                rect: [cx0 as f32, cy0 as f32, (cx1 - cx0) as f32, (cy1 - cy0) as f32],
                uv: [1.0, 0.0],
                solid: IMAGE,
                pad: self.drawn.len() as f32,
                color: [u(cx0), v(cy0), u(cx1), v(cy1)],
            });
            self.drawn.push(view);
        }
    }

    /// Whether the last frame left images to make in the next.
    pub fn behind(&self) -> bool {
        self.made.1
    }

    /// `image`'s texture, made the first time it is drawn; `None` if it can't be, or not this frame.
    fn texture(&mut self, image: &Image) -> Option<ID3D11ShaderResourceView> {
        let key = image.pixels.as_ptr() as usize;
        if let Some((_, view, drawn)) = self.textures.get_mut(&key) {
            *drawn = true;
            return Some(view.clone());
        }
        let (w, h) = (image.width, image.height);
        let fits = (1..=MAX_TEXTURE).contains(&w) && (1..=MAX_TEXTURE).contains(&h);
        if !fits || image.pixels.len() != w as usize * h as usize * 4 {
            return None;
        }
        // At most TEXTURE_BYTES a frame, but always one image, so every image is drawn in time.
        if self.made.0 > 0 && self.made.0 + image.pixels.len() > TEXTURE_BYTES {
            self.made.1 = true;
            return None;
        }
        self.made.0 += image.pixels.len();
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: image.pixels.as_ptr().cast(),
            SysMemPitch: w * 4,
            SysMemSlicePitch: 0,
        };
        let (mut texture, mut view) = (None, None);
        // SAFETY: `data` holds the w×h×4 bytes the description needs, checked above.
        unsafe {
            self.device
                .CreateTexture2D(&desc, Some(&data), Some(&mut texture))
                .ok()?;
            self.device
                .CreateShaderResourceView(texture.as_ref()?, None, Some(&mut view))
                .ok()?;
        }
        let view = view?;
        self.textures.insert(key, (image.pixels.clone(), view.clone(), true));
        Some(view)
    }

    /// Loads and caches the custom background image for `profile` via WIC, capped at 8192×8192 and 64 MiB decoded.
    fn background_image_for(&mut self, profile: Option<&str>) -> Option<BgTexture> {
        let path = self.config.profile(profile).background_image.as_deref()?;
        if let Some(entry) = self.bg_images.get(path) {
            return entry.clone();
        }
        let path = path.to_path_buf();
        let loaded = self.load_background_image(&path);
        self.bg_images.insert(path, loaded.clone());
        loaded
    }

    fn load_background_image(&self, path: &Path) -> Option<BgTexture> {
        const MAX_FILE: u64 = 32 * 1024 * 1024;
        const MAX_SIDE: u32 = 8_192;
        const MAX_PIXELS: u64 = 64 * 1024 * 1024;
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_FILE {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        // SAFETY: COM/WIC and Direct3D calls with valid, size-checked buffers on the UI thread (COM initialized).
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let stream = factory.CreateStream().ok()?;
            stream.InitializeFromMemory(&bytes).ok()?;
            let decoder = factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let (mut w, mut h) = (0u32, 0u32);
            frame.GetSize(&mut w, &mut h).ok()?;
            if !(1..=MAX_SIDE).contains(&w)
                || !(1..=MAX_SIDE).contains(&h)
                || u64::from(w) * u64::from(h) * 4 > MAX_PIXELS
            {
                return None;
            }
            let stride = w.checked_mul(4)?;
            let mut pixels = vec![0u8; (stride as usize).checked_mul(h as usize)?];
            let converter = factory.CreateFormatConverter().ok()?;
            converter
                .Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppRGBA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            converter.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let data = D3D11_SUBRESOURCE_DATA {
                pSysMem: pixels.as_ptr().cast(),
                SysMemPitch: stride,
                SysMemSlicePitch: 0,
            };
            let (mut texture, mut view) = (None, None);
            self.device
                .CreateTexture2D(&desc, Some(&data), Some(&mut texture))
                .ok()?;
            self.device
                .CreateShaderResourceView(texture.as_ref()?, None, Some(&mut view))
                .ok()?;
            Some((view?, (w, h)))
        }
    }

    /// The settings window's parts at this DPI and size.
    pub fn settings_layout(&self) -> settings::Layout {
        let cell = self.measure("0", &self.chrome_formats[14]);
        settings::Layout::new(
            self.dpi,
            self.size.0 as f32,
            self.size.1 as f32,
            self.titlebar.height,
            cell,
        )
    }

    /// Draws the settings window, as on the mock, and presents it.
    pub fn draw_settings(&self, view: &settings::View) -> Result<()> {
        let Some(back_bitmap) = self.back_bitmap.as_ref() else {
            return Ok(());
        };
        let layout = self.settings_layout();
        // SAFETY: Direct2D calls on live resources between BeginDraw and EndDraw; the target goes back to the atlas.
        unsafe {
            self.d2d.SetTarget(back_bitmap);
            self.d2d.BeginDraw();
            self.d2d.Clear(Some(&color(SETTINGS)));
            self.draw_settings_page(view, layout);
            self.draw_settings_side(view, layout);
            if view.confirm.is_some() {
                self.draw_delete_confirm(view, layout);
            }
            self.draw_titlebar("kurrilo settings", (SETTINGS, 1.0), view.chrome, &[], None, None);
            let ended = self.d2d.EndDraw(None, None);
            self.d2d.SetTarget(&self.atlas_bitmap);
            ended?;
            // While a resize outruns the drawing, Windows fills the window past the last frame with this, not black.
            let D2D1_COLOR_F { r, g, b, a } = color(SETTINGS);
            self.swap_chain.SetBackgroundColor(&DXGI_RGBA { r, g, b, a })?;
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    /// `s` in `format` and `colour` within `at`, clipped to it.
    unsafe fn text(
        &self,
        s: &str,
        format: &IDWriteTextFormat,
        [left, top, right, bottom]: [f32; 4],
        colour: D2D1_COLOR_F,
    ) {
        let s: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            self.brush.SetColor(&colour);
            self.d2d.DrawText(
                &s,
                format,
                &D2D_RECT_F {
                    left,
                    top,
                    right,
                    bottom,
                },
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                Default::default(),
            );
        }
    }

    unsafe fn fill(&self, [left, top, right, bottom]: [f32; 4], colour: D2D1_COLOR_F) {
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            self.brush.SetColor(&colour);
            self.d2d.FillRectangle(
                &D2D_RECT_F {
                    left,
                    top,
                    right,
                    bottom,
                },
                &self.brush,
            );
        }
    }

    /// An outline `width` thick just inside `rect`, rounded by `radius`.
    unsafe fn outline(&self, [left, top, right, bottom]: [f32; 4], radius: f32, width: f32, colour: D2D1_COLOR_F) {
        let h = width / 2.0;
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            self.brush.SetColor(&colour);
            self.d2d.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: left + h,
                        top: top + h,
                        right: right - h,
                        bottom: bottom - h,
                    },
                    radiusX: radius,
                    radiusY: radius,
                },
                &self.brush,
                width,
                None,
            );
        }
    }

    /// How wide `s` is in `format`.
    fn measure(&self, s: &str, format: &IDWriteTextFormat) -> f32 {
        let s: Vec<u16> = s.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: DirectWrite with a live format. Force leading alignment on the temporary layout so
        // trailing- or center-aligned formats never measure as ~0 width under f32::MAX.
        let measured = unsafe {
            self.dwrite
                .CreateTextLayout(&s, format, f32::MAX, f32::MAX)
                .and_then(|layout| {
                    let _ = layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                    layout.GetMetrics(&mut metrics)
                })
        };
        measured.map_or(0.0, |()| metrics.widthIncludingTrailingWhitespace)
    }

    /// How wide `s` is in the settings text field's font (`chrome_formats[14]`), for caret placement and wrapping.
    pub fn measure_field(&self, s: &str) -> f32 {
        self.measure(s, &self.chrome_formats[14])
    }

    /// Measured layout of the delete/reset profile confirmation dialog when open.
    pub fn settings_modal(&self, view: &settings::View) -> Option<settings::DeleteModal> {
        let confirm = view.confirm?;
        let l = self.settings_layout();
        let d = l.dip;
        let f = &self.chrome_formats;
        let inner = l.delete_modal_inner();
        let title_text = confirm.title();
        let body_text = confirm.body();
        let title_lines = field::wrap(&title_text, inner, |s| self.measure(s, &f[11]));
        let body_lines = field::wrap(&body_text, inner, |s| self.measure(s, &f[5]));
        let path_lines = field::wrap(confirm.file, (inner - 20.0 * d).max(1.0), |s| self.measure(s, &f[14]));
        let warn_lines = confirm.warning().map_or_else(Vec::new, |w| {
            field::wrap(&w, (inner - 52.0 * d).max(1.0), |s| self.measure(s, &f[5]))
        });
        let confirm_w = self.measure(confirm.confirm_label(), &f[5]) + 36.0 * d;
        Some(l.delete_modal(title_lines, body_lines, path_lines, warn_lines, confirm_w))
    }

    /// The open editor's parts, the text field's wrapped lines or the line's builder measured.
    pub fn settings_popover(&self, view: &settings::View) -> Option<settings::Popover> {
        let open = view.open?;
        let l = self.settings_layout();
        let (g, r) = open.at;
        let row = view.groups.get(g)?.rows.get(r)?;
        let page_lines = settings::lines_with_status(view.groups, l.cols(), view.command_status.is_some());
        let first_i = page_lines.iter().position(|line| *line == settings::Line::Key(g, r))?;
        let last_i = page_lines
            .iter()
            .rposition(|line| {
                *line == settings::Line::Key(g, r)
                    || matches!(line, settings::Line::Cont(cg, cr, _) if (*cg, *cr) == (g, r))
            })
            .unwrap_or(first_i);
        let first_val = l.value_part(l.line(first_i, view.scroll), row, 0);
        let last_rect = l.line(last_i, view.scroll);
        // Anchor below the last wrapped line of the value so the popover never covers continuation lines.
        let anchor = [first_val[0], first_val[1], first_val[2], last_rect[3]];
        let remove = open
            .default
            .map(|to| self.measure(&removing(to), &self.chrome_formats[9]));
        let has_error = view.problem.is_some();
        let (f, d) = (&self.chrome_formats, l.dip);
        // Measure the actual rendered content and footer hint with DirectWrite so every popover sizes cleanly at any DPI.
        let (content_w, hint_str): (f32, String) = match &row.control {
            Control::Toggle(_) | Control::Choice(..) => {
                let (opts, _) = settings::options(&row.control);
                let w = opts
                    .iter()
                    .map(|o| 28.0 * d + self.measure(o, &f[14]) + 12.0 * d)
                    .fold(0.0_f32, f32::max);
                (w, "↑ ↓ choose  ·  Enter keeps  ·  Esc puts back".into())
            }
            Control::Text(val) => {
                let w = self.measure_field(val) + 2.0 * l.field_pad + 48.0 * d;
                let is_num = open.typed.trim().parse::<f64>().ok().is_some_and(f64::is_finite)
                    || val.trim().parse::<f64>().ok().is_some_and(f64::is_finite);
                let hint = if is_num {
                    "↑ ↓ step by 1  ·  Enter keeps  ·  Esc puts back"
                } else {
                    "Enter keeps  ·  Esc puts back"
                };
                (w, hint.into())
            }
            Control::Font(fonts) => {
                let w = fonts
                    .iter()
                    .map(|name| 8.0 * d + self.measure(name, &f[8]) + 16.0 * d + 170.0 * d)
                    .fold(0.0_f32, f32::max);
                (
                    w,
                    "Type to narrow  ·  ↑ ↓ choose  ·  Enter keeps  ·  Esc puts back".into(),
                )
            }
            Control::Theme(themes) => {
                let sb = if themes.len() > settings::MAX_THEME_ROWS {
                    18.0 * d
                } else {
                    0.0
                };
                let w = themes
                    .iter()
                    .map(|t| {
                        28.0 * d + self.measure(&t.name, &f[8]) + if t.custom { 64.0 * d } else { 0.0 } + 120.0 * d + sb
                    })
                    .fold(0.0_f32, f32::max);
                (w, "↑ ↓ preview  ·  Enter keeps  ·  Esc puts back".into())
            }
            Control::Features(features) => {
                let w = features
                    .iter()
                    .map(|&(name, about, _)| {
                        30.0 * d + self.measure(name, &f[14]).max(self.measure(about, &f[9])) + 12.0 * d
                    })
                    .fold(0.0_f32, f32::max);
                (w, "Space turns one on or off  ·  Enter keeps  ·  Esc puts back".into())
            }
            Control::Shortcut(_) => {
                let (start, end) = settings::value(row);
                let keys: String = row.line.chars().skip(start).take(end - start).collect();
                let action: String = row.line.chars().skip(end + 1).collect();
                let prompt = format!("Press the keys for {action}");
                let w = self.measure(&prompt, &f[3]) + 12.0 * d;
                let hint = format!("Esc puts back {}", if keys.is_empty() { "none" } else { &keys });
                (w, hint)
            }
            Control::Parts => (
                640.0 * d - 2.0 * l.pop_pad,
                "Drag a part, or Alt+arrows  ·  Enter keeps  ·  Esc puts back".into(),
            ),
        };
        let footer_w = self.measure(&hint_str, &f[9]) + remove.map_or(0.0, |rw| rw + 16.0 * d + 20.0 * d) + 4.0 * d;
        let measured = Some(content_w.max(footer_w));
        if matches!(row.control, Control::Text(_) | Control::Font(_) | Control::Theme(_)) {
            let probe = l.popover_sized(anchor, &row.control, l.pop_field, remove, measured, has_error);
            let inner_w = (probe.items[0][2] - probe.items[0][0] - 2.0 * l.field_pad).max(1.0);
            let field_lines = field::wrap(open.typed, inner_w, |s| self.measure_field(s));
            let field_h = match row.control {
                Control::Text(_) => l.field_height(field_lines.len()),
                _ => l.pop_field,
            };
            let mut pop = l.popover_sized(anchor, &row.control, field_h, remove, measured, has_error);
            pop.field_lines = field_lines;
            return Some(pop);
        }
        let mut pop = l.popover_sized(anchor, &row.control, 0.0, remove, measured, false);
        if let Some(b) = open.builder {
            let chip =
                |(label, key): (&str, String)| 38.0 * d + self.measure(label, &f[5]) + self.measure(&key, &f[12]);
            let widths: [Vec<f32>; 4] = std::array::from_fn(|part| match part {
                3 => b.tray.iter().map(|item| chip(in_tray(item))).collect(),
                _ => b.parts[part]
                    .iter()
                    .enumerate()
                    .map(|(i, item)| chip(on_line(item, b.typing.filter(|_| b.focus == Some((part, i))))))
                    .collect(),
            });
            let [left, _, right, _] = pop.items[0];
            let height = l.builder([left, 0.0, right], &widths).preview[3];
            pop = l.popover_sized(anchor, &row.control, height, remove, measured, false);
            let [left, top, right, _] = pop.items[0];
            pop.built = Some(l.builder([left, top, right], &widths));
        }
        Some(pop)
    }

    /// The activity line's builder, in its editor.
    unsafe fn draw_builder(&self, b: settings::Builder, built: &settings::Built, l: settings::Layout) {
        let (f, d) = (&self.chrome_formats, l.dip);
        let white = |a| D2D1_COLOR_F { a, ..color([255; 3]) };
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            for (part, (rect, name)) in built.parts.iter().zip(["LEFT", "MIDDLE", "RIGHT"]).enumerate() {
                let label = [rect[0], rect[1] - l.part_label, rect[2], rect[1] - 4.0 * d];
                self.text(name, &f[9], label, white(0.6));
                self.fill(*rect, color(TAB_BAR));
                self.outline(*rect, 0.0, d, color(TAB_EDGE));
                for (i, (&chip, item)) in built.chips[part].iter().zip(&b.parts[part]).enumerate() {
                    let typing = b.typing.filter(|_| b.focus == Some((part, i)));
                    let dragged = b.drag.is_some_and(|g| g.from == (part, i));
                    let style = if dragged { Chip::Left } else { Chip::On };
                    self.chip(chip, on_line(item, typing), style, b.focus == Some((part, i)), l);
                    if let Some(typed) = typing {
                        let x = chip[0] + 23.0 * d;
                        self.caret(typed, &f[5], [x, chip[1], chip[2], chip[3]]);
                    }
                }
            }
            // Where a dragged chip would go.
            if let Some(settings::Drag {
                to: Some((part, i)), ..
            }) = b.drag
            {
                let chips = &built.chips[part];
                let (x, top) = match (chips.get(i), i.checked_sub(1).and_then(|j| chips.get(j))) {
                    (Some(c), _) => (c[0] - 4.0 * d, c[1]),
                    (None, Some(c)) => (c[2] + 2.0 * d, c[1]),
                    (None, None) => (built.parts[part][0] + 4.0 * d, built.parts[part][1] + l.box_pad),
                };
                self.fill([x, top + d, x + 2.0 * d, top + 25.0 * d], color(PROGRESS));
            }
            let [left, _, right, _] = built.preview;
            let shelf = [left, built.shelf, right, built.shelf + l.part_label - 4.0 * d];
            self.text("NOT IN THE LINE", &f[9], shelf, white(0.6));
            let tray = &built.chips[3];
            for (i, (&chip, item)) in tray.iter().zip(b.tray).enumerate() {
                self.chip(chip, in_tray(item), Chip::Tray, b.focus == Some((3, i)), l);
            }
            // The line as it will read: each part's words at its place.
            self.fill(built.preview, color(TAB_BAR));
            let p = built.preview;
            let inside = [p[0] + 10.0 * d, p[1], p[2] - 10.0 * d, p[3]];
            for (part, format) in b.parts.iter().zip([&f[5], &f[0], &f[6]]) {
                let words: Vec<&str> = part.iter().map(|item| on_line(item, None).0).collect();
                self.text(&words.join("   "), format, inside, white(0.85));
            }
            // The chip being dragged, over everything.
            if let Some(drag) = b.drag {
                let (part, i) = drag.from;
                let (words, width) = match part {
                    3 => (in_tray(&b.tray[i]), tray[i][2] - tray[i][0]),
                    _ => (on_line(&b.parts[part][i], None), {
                        let c = built.chips[part][i];
                        c[2] - c[0]
                    }),
                };
                let (x, y) = drag.at;
                self.fill(
                    [x, y + 4.0 * d, x + width, y + 30.0 * d],
                    D2D1_COLOR_F {
                        a: 0.35,
                        ..color([0; 3])
                    },
                );
                self.chip([x, y, x + width, y + l.chip], words, Chip::Dragged, false, l);
            }
        }
    }

    /// A chip: its grip, label and key, as `style` has it.
    unsafe fn chip(
        &self,
        rect: [f32; 4],
        (label, key): (&str, String),
        style: Chip,
        focused: bool,
        l: settings::Layout,
    ) {
        let (f, d) = (&self.chrome_formats, l.dip);
        let white = |a| D2D1_COLOR_F { a, ..color([255; 3]) };
        let [left, top, right, bottom] = rect;
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            match style {
                Chip::On => self.fill(rect, color(FIND_FIELD)),
                // Where it was, while it is dragged.
                Chip::Left => self.outline(rect, 0.0, d, white(0.3)),
                Chip::Dragged => {
                    self.fill(rect, color(DRAGGED));
                    self.outline(rect, 0.0, d, color(PROGRESS));
                }
                Chip::Tray => self.dashed(rect, d, white(0.45)),
            }
            if style == Chip::Left {
                return;
            }
            let mut x = left + 9.0 * d;
            // The grip: two columns of three dots.
            let middle = ((top + bottom) / 2.0).round();
            for (dx, dy) in [(2.0, -4.0), (6.0, -4.0), (2.0, 0.0), (6.0, 0.0), (2.0, 4.0), (6.0, 4.0)] {
                let (cx, cy) = (x + dx * d, middle + dy * d);
                self.fill_round([cx - d, cy - d, cx + d, cy + d], d, white(0.5));
            }
            x += 14.0 * d;
            let w = self.measure(label, &f[5]);
            self.text(label, &f[5], [x, top, (x + w).min(right), bottom], white(1.0));
            x += w + 6.0 * d;
            let w = self.measure(&key, &f[12]);
            self.text(&key, &f[12], [x, top, (x + w).min(right), bottom], white(0.7));
            if focused {
                let ring = [left - 3.0 * d, top - 3.0 * d, right + 3.0 * d, bottom + 3.0 * d];
                self.outline(ring, 0.0, 2.0 * d, white(1.0));
            }
        }
    }

    /// A dashed outline, `d` thick: 3 on, 3 off.
    unsafe fn dashed(&self, [left, top, right, bottom]: [f32; 4], d: f32, colour: D2D1_COLOR_F) {
        let step = 6.0 * d;
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            let mut x = left;
            while x < right {
                let end = (x + 3.0 * d).min(right);
                self.fill([x, top, end, top + d], colour);
                self.fill([x, bottom - d, end, bottom], colour);
                x += step;
            }
            let mut y = top;
            while y < bottom {
                let end = (y + 3.0 * d).min(bottom);
                self.fill([left, y, left + d, end], colour);
                self.fill([right - d, y, right, end], colour);
                y += step;
            }
        }
    }

    /// The list down the side: the search field, then each file and its pages.
    unsafe fn draw_settings_side(&self, view: &settings::View, l: settings::Layout) {
        let d = l.dip;
        let f = &self.chrome_formats;
        let rail_bg = color([0x18, 0x1A, 0x1F]);
        let rail_deep = color([0x13, 0x15, 0x19]);
        let card_bg = color([0x25, 0x28, 0x30]);
        let hover_bg = color([0x2C, 0x30, 0x3A]);
        let active_bg = color([0x26, 0x35, 0x44]);
        let border = color([0x32, 0x37, 0x42]);
        let border_hi = color([0x5D, 0x66, 0x78]);
        let ink_hi = color([0xEC, 0xEF, 0xF4]);
        let ink_muted = color([0xA6, 0xAE, 0xBB]);
        let accent = color(PROGRESS);
        let danger = color([0xF2, 0x8B, 0x82]);
        let danger_bg = color([0x3A, 0x22, 0x24]);
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            self.fill([0.0, l.top, l.nav, l.height], rail_bg);
            self.fill([l.nav - d, l.top, l.nav, l.height], border);

            // 44 DIP search box with high-contrast border.
            let field = l.search();
            self.fill_round(field, 7.0 * d, rail_deep);
            if view.searching {
                self.outline(field, 7.0 * d, 2.0 * d, accent);
            } else {
                self.outline(field, 7.0 * d, d, border_hi);
            }
            let inside = [field[0] + 12.0 * d, field[1], field[2] - 12.0 * d, field[3]];
            match view.query {
                "" => self.text("Search settings…", &f[3], inside, ink_muted),
                q => self.text(q, &f[3], inside, ink_hi),
            }
            if view.searching {
                self.caret(view.query, &f[3], inside);
            }

            // Scrollable middle navigation list clipped between search box and pinned footer (or error banner).
            let has_problem = view.problem.is_some() && view.open.is_none();
            let clip = l.nav_clip(has_problem);
            self.d2d.PushAxisAlignedClip(
                &D2D_RECT_F {
                    left: clip[0],
                    top: clip[1],
                    right: clip[2],
                    bottom: clip[3],
                },
                D2D1_ANTIALIAS_MODE_ALIASED,
            );

            // Framed active-profile card behind the expanded profile's header, sections, and delete row.
            let card_range = settings::Layout::active_card_range(view.nav, view.chosen);
            if let Some(card) = l.active_card(view.nav, view.chosen, view.nav_scroll) {
                self.fill_round(card, 8.0 * d, card_bg);
                self.outline(card, 8.0 * d, d, border_hi);
            }

            for (i, (rect, entry)) in l
                .entries(view.nav, view.chosen, view.nav_scroll)
                .into_iter()
                .zip(view.nav)
                .enumerate()
            {
                let [left_r, top, right, bottom] = rect;
                if bottom < clip[1] || top > clip[3] {
                    continue;
                }
                let hovered = view.hovered == Some(Spot::Nav(i));
                let in_card = card_range.is_some_and(|(s, e)| (s..=e).contains(&i));
                let (label, chosen, parent, is_new, lines) = match entry {
                    Nav::Heading(file) => {
                        let title = file.trim_end_matches('\\').to_ascii_uppercase();
                        self.text(
                            &title,
                            &f[10],
                            [left_r + 6.0 * d, top + 6.0 * d, right, bottom],
                            ink_muted,
                        );
                        continue;
                    }
                    Nav::Page {
                        label,
                        page,
                        indent,
                        lines,
                    } => {
                        let header = matches!(
                            (page, indent),
                            (Page::Profile(None, _), 1) | (Page::Profile(Some(_), _), 0)
                        );
                        let parent = header
                            && matches!(
                                (view.chosen, page),
                                (Some(Page::Profile(a, _)), Page::Profile(b, _)) if a == *b
                            );
                        let chosen = !header && view.chosen == Some(*page);
                        (label.as_str(), chosen, parent, false, *lines)
                    }
                    Nav::DeleteProfile { reset_wsl } => {
                        // Crisp 1px separator above Delete/Reset inside the profile card.
                        let sep_y = (top - 5.0 * d).round();
                        self.fill([left_r + 4.0 * d, sep_y, right - 4.0 * d, sep_y + d], border);
                        let focused = view.action_focused;
                        if hovered || focused {
                            self.fill_round(rect, 6.0 * d, danger_bg);
                        }
                        if focused {
                            self.outline(rect, 6.0 * d, 2.0 * d, accent);
                        }
                        let label = if *reset_wsl {
                            "Reset to WSL defaults"
                        } else {
                            "Delete profile"
                        };
                        let ink = if hovered || focused {
                            color(DELETE_HOVER)
                        } else {
                            danger
                        };
                        self.text(label, &f[3], [left_r + 12.0 * d, top, right - 10.0 * d, bottom], ink);
                        continue;
                    }
                    Nav::NewProfile => ("+ New profile", false, false, true, 0),
                };
                if chosen {
                    self.fill_round(rect, 6.0 * d, active_bg);
                    self.fill_round(
                        [left_r, top + 10.0 * d, left_r + 3.0 * d, bottom - 10.0 * d],
                        2.0 * d,
                        accent,
                    );
                } else if hovered && !parent {
                    self.fill_round(rect, 6.0 * d, hover_bg);
                }
                let ink = if is_new {
                    accent
                } else if chosen || parent || !in_card {
                    ink_hi
                } else {
                    ink_muted
                };
                let pill_info = (lines > 0).then(|| {
                    let count = lines.to_string();
                    let text_w = self.measure(&count, &f[8]);
                    let w = (text_w + 14.0 * d).max(24.0 * d);
                    let ph = 20.0 * d;
                    let py = ((top + bottom - ph) / 2.0).round();
                    let pill = [right - 8.0 * d - w, py, right - 8.0 * d, py + ph];
                    let pad = ((w - text_w) / 2.0).round();
                    (count, pill, pad)
                });
                let text_right = pill_info
                    .as_ref()
                    .map_or(right - 10.0 * d, |(_, pill, _)| pill[0] - 6.0 * d);
                self.text(label, &f[3], [left_r + 12.0 * d, top, text_right, bottom], ink);
                if let Some((count, pill, pad)) = pill_info {
                    let r = (pill[3] - pill[1]) / 2.0;
                    self.fill_round(pill, r, if in_card { rail_deep } else { card_bg });
                    self.outline(pill, r, d, border_hi);
                    self.text(&count, &f[4], [pill[0], pill[1], pill[2] - pad, pill[3]], ink_muted);
                }
            }

            if view.chosen.is_some() {
                let rect = l.open_file(view.nav, view.chosen, view.nav_scroll);
                if rect[3] >= clip[1] && rect[1] <= clip[3] {
                    if view.hovered == Some(Spot::OpenFile) {
                        self.fill_round(rect, 6.0 * d, hover_bg);
                    }
                    let label = if view.file == "config" {
                        "Open config file"
                    } else {
                        "Open profile file"
                    };
                    self.text(
                        label,
                        &f[3],
                        [rect[0] + 12.0 * d, rect[1], rect[2] - 8.0 * d, rect[3]],
                        ink_muted,
                    );
                }
            }

            if let Some((_, thumb)) = l.nav_scrollbar(
                view.nav,
                view.chosen,
                view.chosen.is_some(),
                has_problem,
                view.nav_scroll,
            ) {
                self.fill_round(thumb, 3.0 * d, border_hi);
            }

            self.d2d.PopAxisAlignedClip();

            // Compact error banner directly above the pinned footer if a write failed.
            let [left, top, right, bottom] = l.footer();
            if let Some(problem) = view.problem.filter(|_| view.open.is_none()) {
                let err_top = top - 56.0 * d;
                self.fill([0.0, err_top, l.nav - d, top], danger_bg);
                self.fill([0.0, err_top, l.nav - d, err_top + d], danger);
                self.text(problem, &f[15], [left, err_top + 6.0 * d, right, top - 6.0 * d], danger);
            }

            // Pinned 40 DIP 1-line footer: compact `| set # default` legend + logo & version.
            self.fill([0.0, top, l.nav - d, bottom], rail_bg);
            self.fill([0.0, top, l.nav - d, top + d], border);
            self.text("|", &f[8], [left, top, left + 10.0 * d, bottom], accent);
            self.text(
                "set   # default",
                &f[8],
                [left + 10.0 * d, top, right - 72.0 * d, bottom],
                ink_muted,
            );

            let version = concat!("v", env!("CARGO_PKG_VERSION"));
            // Measure & draw with `&f[9]` (11 DIP leading-aligned): trailing-aligned `&f[4]` measures ~0 wide with f32::MAX.
            let ver_w = self.measure(version, &f[9]).ceil();
            let logo_lit = view.hovered == Some(settings::Spot::Logo);
            let mut logo = self.logo.borrow_mut();
            if logo.is_none() {
                *logo = self.logo(16.0 * d).ok();
            }
            let pad = (8.0 * d).round();
            let gap = (6.0 * d).round();
            let icon_w = logo
                .as_ref()
                .map_or((16.0 * d).round(), |b| b.GetPixelSize().width as f32);
            let text_right = right - pad;
            let text_left = (text_right - ver_w).round();
            let icon_left = (text_left - gap - icon_w).round();
            if logo_lit {
                self.fill_round(
                    [(icon_left - pad).max(left), top + 5.0 * d, right, bottom - 5.0 * d],
                    6.0 * d,
                    hover_bg,
                );
            }
            if let Some(bitmap) = &*logo {
                let size = bitmap.GetPixelSize();
                let at = [icon_left, (top + (bottom - top - size.height as f32) / 2.0).round()];
                self.d2d.DrawImage(
                    bitmap,
                    Some(std::ptr::from_ref(&at).cast()),
                    None,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
            }
            self.text(
                version,
                &f[9],
                [text_left, top, text_right + 2.0 * d, bottom],
                if logo_lit { accent } else { ink_muted },
            );
            if logo_lit {
                let tip = "kurrilo on GitHub";
                let tw = self.measure(tip, &f[8]).ceil() + 16.0 * d;
                let th = (28.0 * d).round();
                let tr = [(right - tw).max(left), top - th - 6.0 * d, right, top - 6.0 * d];
                self.fill_round(tr, 6.0 * d, card_bg);
                self.outline(tr, 6.0 * d, d, border_hi);
                self.text(tip, &f[8], [tr[0] + 8.0 * d, tr[1], tr[2] - 8.0 * d, tr[3]], ink_hi);
            }
        }
    }

    /// The logo from kurrilo.ico: of its pictures, the one nearest `px` pixels across, drawn at its own size.
    fn logo(&self, px: f32) -> Result<ID2D1Bitmap1> {
        const ICO: &[u8] = include_bytes!("../../../assets/kurrilo.ico");
        // SAFETY: COM calls with valid arguments on the UI thread, which has COM; `ICO` outlives the stream.
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = wic.CreateStream()?;
            stream.InitializeFromMemory(ICO)?;
            let decoder: IWICBitmapDecoder = CoCreateInstance(&CLSID_WICIcoDecoder, None, CLSCTX_INPROC_SERVER)?;
            decoder.Initialize(&stream, WICDecodeMetadataCacheOnDemand)?;
            let mut nearest = None;
            for i in 0..decoder.GetFrameCount()? {
                let frame = decoder.GetFrame(i)?;
                let (mut width, mut height) = (0, 0);
                frame.GetSize(&mut width, &mut height)?;
                let off = (width as f32 - px).abs();
                if nearest.as_ref().is_none_or(|(best, _)| off < *best) {
                    nearest = Some((off, frame));
                }
            }
            let converter = wic.CreateFormatConverter()?;
            converter.Initialize(
                &nearest.ok_or(E_FAIL)?.1,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            self.d2d.CreateBitmapFromWicBitmap(&converter, None)
        }
    }

    unsafe fn fill_round(&self, [left, top, right, bottom]: [f32; 4], radius: f32, colour: D2D1_COLOR_F) {
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            self.brush.SetColor(&colour);
            self.d2d.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left,
                        top,
                        right,
                        bottom,
                    },
                    radiusX: radius,
                    radiusY: radius,
                },
                &self.brush,
            );
        }
    }

    /// A caret after `typed` in `field`, as in the palette.
    unsafe fn caret(&self, typed: &str, format: &IDWriteTextFormat, field: [f32; 4]) {
        let s: Vec<u16> = typed.encode_utf16().collect();
        let (top, bottom) = (field[1], field[3]);
        // SAFETY: DirectWrite with a live format, between BeginDraw and EndDraw.
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&s, format, f32::MAX, bottom - top) else {
                return;
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_err() {
                return;
            }
            let x = (field[0] + metrics.widthIncludingTrailingWhitespace)
                .min(field[2])
                .round();
            let inset = ((bottom - top) * 0.25).round();
            let dips = (self.dpi as f32 / 96.0).round();
            self.fill([x, top + inset, x + dips, bottom - inset], color([255; 3]));
        }
    }

    /// The chosen page's lines, or the search's, scrolled, under the file's name and the page's; the open editor;
    /// and the foot saying how it works.
    unsafe fn draw_settings_page(&self, view: &settings::View, l: settings::Layout) {
        let d = l.dip;
        let (f, white) = (&self.chrome_formats, |a| D2D1_COLOR_F { a, ..color([255; 3]) });
        let [page_left, page_top, page_right, page_bottom] = l.page();
        let (x, right) = (page_left + l.pad_x, page_right - l.pad_x);
        let top = page_top + l.pad_y - view.scroll;
        let words = l.words();
        // Where a search's words are in `s`, in characters, to light them.
        let query = view.query.to_lowercase();
        let found = |s: &str, from: f32, line: [f32; 4]| {
            let lower = s.to_lowercase();
            let rects: Vec<[f32; 4]> = match query.as_str() {
                "" => Vec::new(),
                q => lower
                    .match_indices(q)
                    .map(|(i, _)| {
                        let start = from + lower[..i].chars().count() as f32 * l.cell;
                        let end = start + q.chars().count() as f32 * l.cell;
                        [start, line[1] + 3.0 * d, end, line[3] - 3.0 * d]
                    })
                    .collect(),
            };
            rects
        };
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            self.d2d.PushAxisAlignedClip(
                &D2D_RECT_F {
                    left: page_left,
                    top: page_top,
                    right: page_right,
                    bottom: page_bottom,
                },
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            self.text(view.title, &f[2], [x, top, right, top + 28.0 * d], white(1.0));
            let lit = D2D1_COLOR_F { a: 0.35, ..color(BELL) };
            let lines = settings::lines_with_status(view.groups, l.cols(), view.command_status.is_some());
            for (i, line) in lines.iter().enumerate() {
                let rect = l.line(i, view.scroll);
                if rect[3] < page_top || rect[1] > page_bottom {
                    continue;
                }
                let at = |from: f32| [from, rect[1], rect[2], rect[3]];
                let (g, r, part) = match *line {
                    settings::Line::Blank | settings::Line::CommandStatus(_) => continue,
                    settings::Line::Comment(ref s) => {
                        for r in found(s, words, rect) {
                            self.fill(r, lit);
                        }
                        self.text(s, &f[14], at(words), white(0.5));
                        continue;
                    }
                    settings::Line::Key(g, r) => (g, r, 0),
                    settings::Line::Cont(g, r, k) => (g, r, k),
                };
                let row = &view.groups[g].rows[r];
                let (_, wraps) = settings::row_wraps(row, l.cols());
                let value = l.value_part(rect, row, part);
                let (start, end) = settings::value(row);
                let chars: Vec<char> = row.line.chars().collect();
                let piece = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
                let (lead, a) = if row.set { ("", 1.0) } else { ("# ", 0.4) };
                let open = view.open.is_some_and(|o| o.at == (g, r));
                let hovered = view.hovered == Some(Spot::Value(g, r));
                let val_slice = wraps.get(part).map_or("", |range| &row.line[range.clone()]);
                if part == 0 && row.set {
                    self.fill(
                        [rect[0], rect[1] + 3.0 * d, rect[0] + 3.0 * d, rect[3] - 3.0 * d],
                        color(SET_MARK),
                    );
                }
                if open {
                    self.fill(value, color(PANEL_SELECTED));
                }
                if part == 0 {
                    let tail = if end < chars.len() {
                        piece(end, chars.len())
                    } else {
                        String::new()
                    };
                    let first_text = format!("{lead}{}{val_slice}{tail}", piece(0, start));
                    for r in found(&first_text, words, rect) {
                        self.fill(r, lit);
                    }
                    self.text(&format!("{lead}{}", piece(0, start)), &f[14], at(words), white(0.8 * a));
                } else {
                    for r in found(val_slice, value[0], rect) {
                        self.fill(r, lit);
                    }
                }
                // Open value uses #FFFFFF on #3A4150 (10.23:1 contrast).
                let val_colour = if open { white(1.0) } else { color(VALUE) };
                self.text(val_slice, &f[14], at(value[0]), val_colour);
                if part == 0 && end < chars.len() {
                    self.text(&piece(end, chars.len()), &f[14], at(value[2]), white(0.8 * a));
                }
                let under = [value[0], value[3] - 4.0 * d, value[2], value[3] - 3.0 * d];
                match hovered || open {
                    true => self.fill(under, white(0.9)),
                    false => self.fill(under, D2D1_COLOR_F { a: 0.7, ..color(VALUE) }),
                }
                if part == 0 && view.focus == Some((g, r)) && !open {
                    let ring = [value[0] - 3.0 * d, value[1] + d, value[2] + 3.0 * d, value[3] - d];
                    self.outline(ring, 2.0 * d, d, white(0.9));
                }
            }
            if view.can_test_command
                && let Some(btn) = l.test_command_rect(&lines, view.groups, view.scroll)
                && btn[3] >= page_top
                && btn[1] <= page_bottom
            {
                let hot = view.hovered == Some(Spot::TestCommand);
                let bg = if hot { [0x42, 0x49, 0x56] } else { [0x35, 0x3B, 0x45] };
                self.fill_round(btn, 6.0 * d, color(bg));
                self.outline(btn, 6.0 * d, d, color([0x73, 0x7C, 0x91]));
                let label = match view.command_status {
                    Some(settings::CommandStatus::Testing) => "Testing…",
                    _ => "Test",
                };
                self.text(label, &f[0], btn, color([0xF2, 0xF4, 0xF8]));
            }
            if let Some(status) = view.command_status
                && let Some(band) = l.command_status_rect(&lines, view.scroll)
                && band[3] >= page_top
                && band[1] <= page_bottom
            {
                let (bg, border, stripe, head_col, detail_col, glyph_bg, glyph_fg, glyph, head, detail) = match status {
                    settings::CommandStatus::Testing => (
                        [0x23, 0x27, 0x30],
                        [0x73, 0x7C, 0x91],
                        [0x7A, 0xB4, 0xFF],
                        [0xE6, 0xEE, 0xF8],
                        [0xB2, 0xBA, 0xC6],
                        [0x7A, 0xB4, 0xFF],
                        [0x18, 0x1A, 0x1F],
                        "…",
                        "Testing command…",
                        "",
                    ),
                    settings::CommandStatus::Ok(msg) => (
                        [0x1F, 0x33, 0x26],
                        [0x4E, 0x8F, 0x62],
                        [0x7C, 0xD4, 0x95],
                        [0xD9, 0xF7, 0xE1],
                        [0xB7, 0xF0, 0xC4],
                        [0x7C, 0xD4, 0x95],
                        [0x12, 0x20, 0x16],
                        "✓",
                        msg.as_str(),
                        "",
                    ),
                    settings::CommandStatus::Error { headline, detail } => (
                        [0x3A, 0x22, 0x26],
                        [0xB4, 0x63, 0x6D],
                        [0xE8, 0x7D, 0x86],
                        [0xFC, 0xE3, 0xE5],
                        [0xF5, 0xD5, 0xD8],
                        [0xE8, 0x7D, 0x86],
                        [0x1E, 0x12, 0x14],
                        "!",
                        headline.as_str(),
                        detail.as_str(),
                    ),
                };
                self.fill_round(band, 6.0 * d, color(bg));
                self.outline(band, 6.0 * d, d, color(border));
                self.fill(
                    [band[0], band[1] + 2.0 * d, band[0] + 4.0 * d, band[3] - 2.0 * d],
                    color(stripe),
                );
                let gx = band[0] + 14.0 * d;
                let gy = band[1] + 10.0 * d;
                let gr = [gx, gy, gx + 18.0 * d, gy + 18.0 * d];
                self.fill_round(gr, 9.0 * d, color(glyph_bg));
                self.text(glyph, &f[13], gr, color(glyph_fg));
                let tx = gx + 26.0 * d;
                let head_r = [tx, band[1] + 8.0 * d, band[2] - 12.0 * d, band[1] + 30.0 * d];
                self.text(head, &f[8], head_r, color(head_col));
                if !detail.is_empty() {
                    let det_r = [
                        band[0] + 14.0 * d,
                        band[1] + 32.0 * d,
                        band[2] - 12.0 * d,
                        band[3] - 6.0 * d,
                    ];
                    self.text(detail, &f[14], det_r, color(detail_col));
                }
            }
            if let Some((track, thumb)) = l.scrollbar(lines.len(), view.scroll) {
                let wide = matches!(view.hovered, Some(Spot::Thumb | Spot::Track));
                let width = if wide { l.thumb_wide } else { l.thumb };
                let middle = (track[0] + track[2]) / 2.0;
                if wide {
                    self.fill_round(track, l.thumb_wide / 2.0, white(0.06));
                }
                let thumb = [middle - width / 2.0, thumb[1], middle + width / 2.0, thumb[3]];
                let a = if view.hovered == Some(Spot::Thumb) { 0.55 } else { 0.38 };
                self.fill_round(thumb, width / 2.0, white(a));
            }
            if let Some(pop) = self.settings_popover(view) {
                self.draw_popover(view, l, &pop);
            }
            self.d2d.PopAxisAlignedClip();
        }
    }

    /// The editor open on a line's value, and its footer.
    unsafe fn draw_popover(&self, view: &settings::View, l: settings::Layout, pop: &settings::Popover) {
        let Some(open) = view.open else { return };
        let row = &view.groups[open.at.0].rows[open.at.1];
        let (f, d) = (&self.chrome_formats, l.dip);
        let white = |a| D2D1_COLOR_F { a, ..color([255; 3]) };
        let tick = |rect: [f32; 4]| [rect[0], rect[1], rect[0] + 24.0 * d, rect[3]];
        let lit = |i| i == open.lit || view.hovered == Some(Spot::Item(i));
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            let r = pop.rect;
            let shadow = D2D1_COLOR_F {
                a: 0.35,
                ..color([0; 3])
            };
            self.fill([r[0], r[1] + 6.0 * d, r[2], r[3] + 10.0 * d], shadow);
            self.fill(r, color(PANEL));
            self.outline(r, 0.0, d, color(POP_EDGE));
            let draw_field = |rect: [f32; 4], s: &str, multi: bool, caret: bool| {
                let border = if view.problem.is_some() && caret {
                    color(PROGRESS_ERROR)
                } else {
                    color(PROGRESS)
                };
                self.fill(rect, color(FIND_FIELD));
                self.outline(rect, 0.0, 1.5 * d, border);
                let pad = l.field_pad;
                let clip = D2D_RECT_F {
                    left: rect[0] + pad - 2.0 * d,
                    top: rect[1] + 2.0 * d,
                    right: rect[2] - pad + 2.0 * d,
                    bottom: rect[3] - 2.0 * d,
                };
                self.d2d.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
                if multi && !pop.field_lines.is_empty() {
                    let top0 = rect[1] + pad;
                    for (idx, range) in pop
                        .field_lines
                        .iter()
                        .skip(open.field_scroll)
                        .take(settings::MAX_FIELD_LINES)
                        .enumerate()
                    {
                        let y = top0 + idx as f32 * l.field_line;
                        if caret && let Some((sel_start, sel_end)) = open.selection {
                            let a = sel_start.max(range.start).min(range.end);
                            let b = sel_end.max(range.start).min(range.end);
                            if a < b {
                                let x0 = rect[0] + pad + self.measure_field(&s[range.start..a]);
                                let x1 = rect[0] + pad + self.measure_field(&s[range.start..b]);
                                self.fill([x0, y + 2.0 * d, x1, y + l.field_line - 2.0 * d], color(TEXT_SELECTED));
                            }
                        }
                        self.text(
                            &s[range.clone()],
                            &f[14],
                            [rect[0] + pad, y, rect[2] - pad, y + l.field_line],
                            white(if caret { 1.0 } else { 0.6 }),
                        );
                    }
                    if caret && !open.remove_focused {
                        let (line, cx) = field::caret_at(s, &pop.field_lines, open.caret, |t| self.measure_field(t));
                        if line >= open.field_scroll && line < open.field_scroll + settings::MAX_FIELD_LINES {
                            let y = top0 + (line - open.field_scroll) as f32 * l.field_line;
                            let x = (rect[0] + pad + cx).round();
                            self.fill([x, y + 2.0 * d, x + 2.0 * d, y + l.field_line - 2.0 * d], white(1.0));
                        }
                    }
                } else {
                    let inside = [rect[0] + pad, rect[1], rect[2] - pad, rect[3]];
                    if caret && let Some((sel_start, sel_end)) = open.selection {
                        let a = sel_start.min(s.len());
                        let b = sel_end.min(s.len());
                        if a < b {
                            let x0 = inside[0] + self.measure_field(&s[..a]);
                            let x1 = inside[0] + self.measure_field(&s[..b]);
                            let mid = (rect[1] + rect[3]) / 2.0;
                            let half = (l.field_line - 4.0 * d) / 2.0;
                            self.fill([x0, mid - half, x1, mid + half], color(TEXT_SELECTED));
                        }
                    }
                    self.text(s, &f[14], inside, white(if caret { 1.0 } else { 0.6 }));
                    if caret && !open.remove_focused {
                        let cx = self.measure_field(&s[..open.caret.min(s.len())]);
                        let x = (inside[0] + cx).round();
                        let mid = (rect[1] + rect[3]) / 2.0;
                        let half = (l.field_line - 4.0 * d) / 2.0;
                        self.fill([x, mid - half, x + 2.0 * d, mid + half], white(1.0));
                    }
                }
                self.d2d.PopAxisAlignedClip();
            };
            let hint = match &row.control {
                Control::Text(_) => {
                    draw_field(pop.items[0], open.typed, true, true);
                    match open.typed.trim().parse::<f64>().ok().filter(|n| n.is_finite()) {
                        Some(_) if pop.field_lines.len() <= 1 => {
                            "↑ ↓ step by 1  ·  Enter keeps  ·  Esc puts back".into()
                        }
                        _ => "Enter keeps  ·  Esc puts back".into(),
                    }
                }
                Control::Toggle(_) | Control::Choice(..) => {
                    let (options, chosen) = settings::options(&row.control);
                    for (i, (&rect, option)) in pop.items.iter().zip(&options).enumerate() {
                        if lit(i) {
                            self.fill(rect, color(PANEL_SELECTED));
                        }
                        if i == chosen {
                            self.text("\u{E73E}", &f[1], tick(rect), color(PROGRESS));
                        }
                        let words = [rect[0] + 28.0 * d, rect[1], rect[2], rect[3]];
                        self.text(option, &f[14], words, white(if i == chosen { 1.0 } else { 0.8 }));
                    }
                    "↑ ↓ choose  ·  Enter keeps  ·  Esc puts back".into()
                }
                Control::Features(features) => {
                    for (i, (&rect, &(name, about, on))) in pop.items.iter().zip(features).enumerate() {
                        if lit(i) {
                            self.fill(rect, color(PANEL_SELECTED));
                        }
                        let y = rect[1] + 13.0 * d;
                        let tick = [rect[0] + 4.0 * d, y - 8.0 * d, rect[0] + 20.0 * d, y + 8.0 * d];
                        if on {
                            self.fill_round(tick, 3.0 * d, color(PROGRESS));
                            self.text("\u{E73E}", &f[1], tick, color(TAB_EDGE));
                        } else {
                            self.outline(tick, 3.0 * d, d, white(0.7));
                        }
                        let x = rect[0] + 30.0 * d;
                        self.text(
                            name,
                            &f[14],
                            [x, rect[1] + 3.0 * d, rect[2], rect[1] + 23.0 * d],
                            white(1.0),
                        );
                        self.text(
                            about,
                            &f[9],
                            [x, rect[1] + 23.0 * d, rect[2], rect[3] - 3.0 * d],
                            white(0.7),
                        );
                    }
                    "Space turns one on or off  ·  Enter keeps  ·  Esc puts back".into()
                }
                Control::Font(fonts) => {
                    draw_field(pop.items[0], open.typed, false, true);
                    for (i, (&rect, name)) in pop.items[1..].iter().zip(fonts).enumerate() {
                        if lit(i) {
                            self.fill(rect, color(PANEL_SELECTED));
                        }
                        let words = [
                            rect[0] + 8.0 * d,
                            rect[1],
                            (rect[2] - 178.0 * d).max(rect[0] + 8.0 * d),
                            rect[3],
                        ];
                        self.text(name, &f[8], words, white(0.9));
                        // A sample in the font itself; bundled JetBrains Mono uses `&f[14]`.
                        let sample = "0Oo 1lI {} => !=";
                        let at = [rect[2] - 170.0 * d, rect[1], rect[2] - 8.0 * d, rect[3]];
                        if name.eq_ignore_ascii_case(FONT) || name == "Default (JetBrains Mono)" {
                            self.text(sample, &f[14], at, white(0.7));
                        } else {
                            let family = if name == "Default (Segoe UI)" { TITLE_FONT } else { name };
                            if let Some(face) = self.sample_format(family, 14.0 * d) {
                                self.text(sample, &face, at, white(0.7));
                            }
                        }
                    }
                    "Type to narrow  ·  ↑ ↓ choose  ·  Enter keeps  ·  Esc puts back".into()
                }
                Control::Theme(themes) => {
                    draw_field(pop.items[0], open.typed, false, true);
                    let frect = pop.items[0];
                    let pad = l.field_pad;
                    if open.typed.is_empty() {
                        self.text(
                            "Type to filter themes…",
                            &f[8],
                            [frect[0] + pad + 4.0 * d, frect[1], frect[2] - 96.0 * d, frect[3]],
                            color([0x9A, 0xA3, 0xB2]),
                        );
                    }
                    if open.typed.is_empty()
                        || self.measure_field(open.typed) + 120.0 * d < frect[2] - frect[0] - 2.0 * pad
                    {
                        let count = if themes.is_empty() {
                            "custom".to_string()
                        } else if open.typed.is_empty() {
                            format!("{} themes", themes.len())
                        } else {
                            format!("{} match{}", themes.len(), if themes.len() == 1 { "" } else { "es" })
                        };
                        self.text(
                            &count,
                            &f[4],
                            [frect[2] - 110.0 * d, frect[1], frect[2] - pad, frect[3]],
                            color([0x9A, 0xA3, 0xB2]),
                        );
                    }
                    if themes.is_empty() {
                        if let Some(&rect) = pop.items.get(1) {
                            self.fill_round(rect, 4.0 * d, color(PANEL_SELECTED));
                            self.fill(
                                [rect[0], rect[1] + 2.0 * d, rect[0] + 3.0 * d, rect[3] - 2.0 * d],
                                color(PROGRESS),
                            );
                            let label = format!("Use “{}”", open.typed.trim());
                            self.text(
                                &label,
                                &f[8],
                                [rect[0] + 28.0 * d, rect[1], rect[2] - 64.0 * d, rect[3]],
                                white(0.95),
                            );
                            self.text(
                                "Enter",
                                &f[4],
                                [rect[2] - 60.0 * d, rect[1], rect[2] - 10.0 * d, rect[3]],
                                color([0xB3, 0xBA, 0xC6]),
                            );
                        }
                        "Enter writes custom value  ·  Esc puts back".into()
                    } else {
                        let start = open.list_scroll.min(themes.len().saturating_sub(1));
                        for (slot, (&rect, theme)) in pop.items[1..].iter().zip(themes.iter().skip(start)).enumerate() {
                            let idx = start + slot;
                            let is_preview = open.lit == idx;
                            let is_hovered = view.hovered == Some(Spot::Item(slot));
                            if is_preview {
                                self.fill_round(rect, 4.0 * d, color(PANEL_SELECTED));
                                self.fill(
                                    [rect[0], rect[1] + 2.0 * d, rect[0] + 3.0 * d, rect[3] - 2.0 * d],
                                    color(PROGRESS),
                                );
                            } else if is_hovered {
                                self.fill_round(rect, 4.0 * d, color(TAB_HOVERED));
                            }
                            let is_saved = match open.saved_theme {
                                None | Some("") => !theme.custom && theme.name == kurrilo_config::themes::DEFAULT_THEME,
                                Some(saved) => theme.name.eq_ignore_ascii_case(saved),
                            };
                            if is_saved {
                                self.text(
                                    "✓",
                                    &f[3],
                                    [rect[0] + 10.0 * d, rect[1], rect[0] + 26.0 * d, rect[3]],
                                    color(VALUE),
                                );
                            }
                            // Swatch chip on the right: background + "Aa" in foreground + 4 ANSI accent dots.
                            let sw_w = 104.0 * d;
                            let sw_h = 26.0 * d;
                            let sw_t = ((rect[1] + rect[3] - sw_h) / 2.0).round();
                            let sw = [rect[2] - 8.0 * d - sw_w, sw_t, rect[2] - 8.0 * d, sw_t + sw_h];
                            let bg = theme.background;
                            let light_bg = (u16::from(bg[0]) + u16::from(bg[1]) + u16::from(bg[2])) > 380;
                            let sw_edge = if light_bg {
                                [0x8A, 0x94, 0xA6]
                            } else {
                                [0x5A, 0x64, 0x78]
                            };
                            self.fill_round(sw, 4.0 * d, color(bg));
                            self.outline(sw, 4.0 * d, d, color(sw_edge));
                            self.text(
                                "Aa",
                                &f[14],
                                [sw[0] + 7.0 * d, sw[1], sw[0] + 34.0 * d, sw[3]],
                                color(theme.foreground),
                            );
                            let dot_r = 4.0 * d;
                            let dot_y = (sw[1] + sw[3]) / 2.0;
                            for (di, &acc) in theme.accents.iter().enumerate() {
                                let cx = sw[0] + 44.0 * d + di as f32 * 13.0 * d;
                                self.fill_round(
                                    [cx - dot_r, dot_y - dot_r, cx + dot_r, dot_y + dot_r],
                                    dot_r,
                                    color(acc),
                                );
                            }
                            let name_left = rect[0] + 28.0 * d;
                            let badge_w = if theme.custom { 64.0 * d } else { 0.0 };
                            let name_max_r = (sw[0] - 8.0 * d - badge_w).max(name_left + 40.0 * d);
                            self.text(
                                &theme.name,
                                &f[8],
                                [name_left, rect[1], name_max_r, rect[3]],
                                white(0.95),
                            );
                            if theme.custom {
                                let nw = self.measure(&theme.name, &f[8]).min(name_max_r - name_left);
                                let bl = name_left + nw + 8.0 * d;
                                let bh = 20.0 * d;
                                let bt = ((rect[1] + rect[3] - bh) / 2.0).round();
                                let br = [bl, bt, bl + 54.0 * d, bt + bh];
                                self.fill_round(br, 3.0 * d, color([0x2F, 0x35, 0x42]));
                                self.outline(br, 3.0 * d, d, color([0x56, 0x60, 0x75]));
                                self.text(
                                    "themes\\",
                                    &f[12],
                                    [bl + 6.0 * d, bt, br[2], br[3]],
                                    color([0xC8, 0xD1, 0xE0]),
                                );
                            }
                        }
                        if let (Some(tr), Some(thumb)) = (pop.theme_track, pop.theme_thumb(themes.len(), start, d)) {
                            self.fill_round(tr, 4.0 * d, color([0x1B, 0x1E, 0x25]));
                            let thumb_color = if view.hovered == Some(Spot::ThemeThumb) {
                                [0x8B, 0x98, 0xB2]
                            } else {
                                [0x6C, 0x78, 0x91]
                            };
                            self.fill_round(
                                [thumb[0] + 2.0 * d, thumb[1], thumb[2] - 2.0 * d, thumb[3]],
                                3.0 * d,
                                color(thumb_color),
                            );
                        }
                        "↑ ↓ preview  ·  Enter keeps  ·  Esc puts back".into()
                    }
                }
                Control::Shortcut(_) => {
                    let (start, end) = settings::value(row);
                    let keys: String = row.line.chars().skip(start).take(end - start).collect();
                    let action = row.line.chars().skip(end + 1).collect::<String>();
                    let prompt = format!("Press the keys for {action}");
                    self.text(&prompt, &f[3], pop.items[0], white(1.0));
                    draw_field(pop.items[1], "…", false, false);
                    format!("Esc puts back {}", if keys.is_empty() { "none" } else { &keys })
                }
                Control::Parts => {
                    if let (Some(b), Some(built)) = (open.builder, &pop.built) {
                        self.draw_builder(b, built, l);
                    }
                    "Drag a part, or Alt+arrows  ·  Enter keeps  ·  Esc puts back".into()
                }
            };
            if let (Some(err), Some(problem)) = (pop.error, view.problem) {
                let size = 16.0 * d;
                let y = err[1] + ((err[3] - err[1]) - size) / 2.0 + 2.0 * d;
                let badge = [err[0], y, err[0] + size, y + size];
                self.fill_round(badge, size / 2.0, color(PROGRESS_ERROR));
                self.text("!", &f[13], badge, color(TAB_EDGE));
                self.text(
                    problem,
                    &f[7],
                    [err[0] + size + 8.0 * d, err[1] + 4.0 * d, err[2], err[3]],
                    color(PROGRESS_ERROR),
                );
            }
            let foot = pop.footer;
            self.fill([foot[0], foot[1], foot[2], foot[1] + d], color(PANEL_EDGE));
            let words = [
                foot[0],
                foot[1],
                pop.remove.map_or(foot[2], |r| r[0] - 12.0 * d),
                foot[3],
            ];
            match (pop.error, view.problem) {
                (None, Some(problem)) => self.text(problem, &f[9], words, color(PROGRESS_ERROR)),
                _ => self.text(&hint, &f[9], words, white(0.8)),
            }
            if let (Some(rect), Some(to)) = (pop.remove, open.default) {
                let lit = view.hovered == Some(Spot::Remove) || open.remove_focused;
                if open.remove_focused {
                    let ring = [
                        rect[0] + 2.0 * d,
                        rect[1] + 6.0 * d,
                        rect[2] - 2.0 * d,
                        rect[3] - 6.0 * d,
                    ];
                    self.outline(ring, 3.0 * d, 2.0 * d, color(PROGRESS));
                }
                self.text(
                    &removing(to),
                    &f[9],
                    [rect[0] + 8.0 * d, rect[1], rect[2] - 8.0 * d, rect[3]],
                    if lit { white(1.0) } else { color(LINK_HI) },
                );
            }
        }
    }

    /// The delete/reset profile confirmation dialog over a dimmed scrim (approved mock).
    unsafe fn draw_delete_confirm(&self, view: &settings::View, l: settings::Layout) {
        let (Some(confirm), Some(modal)) = (view.confirm, self.settings_modal(view)) else {
            return;
        };
        let d = l.dip;
        let (f, white) = (&self.chrome_formats, |a| D2D1_COLOR_F { a, ..color([255; 3]) });
        let title_text = confirm.title();
        let body_text = confirm.body();
        let warn_text = confirm.warning();
        // SAFETY: between BeginDraw and EndDraw on live Direct2D resources.
        unsafe {
            self.fill(
                [0.0, l.top, l.width, l.height],
                D2D1_COLOR_F {
                    a: 0.62,
                    ..color([0x0E, 0x10, 0x14])
                },
            );
            self.fill_round(modal.rect, 6.0 * d, color(PANEL));
            self.outline(modal.rect, 6.0 * d, d, color(POP_EDGE));
            for (i, range) in modal.title_lines.iter().enumerate() {
                let y = modal.title[1] + i as f32 * 24.0 * d;
                self.text(
                    &title_text[range.clone()],
                    &f[11],
                    [modal.title[0], y, modal.title[2], y + 24.0 * d],
                    white(1.0),
                );
            }
            for (i, range) in modal.body_lines.iter().enumerate() {
                let y = modal.body[1] + i as f32 * 20.0 * d;
                self.text(
                    &body_text[range.clone()],
                    &f[5],
                    [modal.body[0], y, modal.body[2], y + 20.0 * d],
                    color([0xDC, 0xE0, 0xE8]),
                );
            }
            let pb = modal.path_box;
            self.fill_round(pb, 4.0 * d, color(TAB_BAR));
            self.outline(pb, 4.0 * d, d, color(POP_EDGE));
            for (i, range) in modal.path_lines.iter().enumerate() {
                let y = pb[1] + 8.0 * d + i as f32 * 20.0 * d;
                self.text(
                    &confirm.file[range.clone()],
                    &f[14],
                    [pb[0] + 10.0 * d, y, pb[2] - 10.0 * d, y + 20.0 * d],
                    white(1.0),
                );
            }
            if let (Some(warn), Some(w_text)) = (modal.warn, warn_text.as_deref()) {
                self.fill(warn, color([0x24, 0x28, 0x30]));
                self.fill([warn[0], warn[1], warn[0] + 3.0 * d, warn[3]], color(PROGRESS_ERROR));
                let size = 18.0 * d;
                let badge = [
                    warn[0] + 13.0 * d,
                    warn[1] + 10.0 * d,
                    warn[0] + 13.0 * d + size,
                    warn[1] + 10.0 * d + size,
                ];
                self.fill_round(badge, size / 2.0, color(PROGRESS_ERROR));
                self.text("!", &f[13], badge, color([0x1B, 0x1E, 0x24]));
                for (i, range) in modal.warn_lines.iter().enumerate() {
                    let y = warn[1] + 10.0 * d + i as f32 * 19.0 * d;
                    self.text(
                        &w_text[range.clone()],
                        &f[5],
                        [badge[2] + 10.0 * d, y, warn[2] - 10.0 * d, y + 19.0 * d],
                        color([0xFF, 0xB0, 0xB9]),
                    );
                }
            }
            let cancel_hov = view.hovered == Some(Spot::ModalCancel);
            let cancel_bg = if cancel_hov { [0x38, 0x3F, 0x4B] } else { PANEL };
            let cancel_edge = if cancel_hov { [0x9B, 0xA4, 0xB5] } else { BUTTON_EDGE };
            self.fill_round(modal.cancel, 4.0 * d, color(cancel_bg));
            self.outline(modal.cancel, 4.0 * d, d, color(cancel_edge));
            self.text("Cancel", &f[0], modal.cancel, white(1.0));
            let confirm_hov = view.hovered == Some(Spot::ModalConfirm);
            let (confirm_bg, confirm_fg) = match (confirm.action, confirm_hov) {
                (settings::ProfileAction::Delete, false) => ([0xC4, 0x2B, 0x1C], white(1.0)),
                (settings::ProfileAction::Delete, true) => ([0xD9, 0x38, 0x29], white(1.0)),
                (settings::ProfileAction::ResetWsl, false) => (DROP, color([0x1B, 0x1E, 0x24])),
                (settings::ProfileAction::ResetWsl, true) => ([0x7A, 0xD4, 0xFF], color([0x1B, 0x1E, 0x24])),
            };
            self.fill_round(modal.confirm, 4.0 * d, color(confirm_bg));
            self.text(confirm.confirm_label(), &f[0], modal.confirm, confirm_fg);
            let focused = match confirm.focused {
                settings::DeleteButton::Cancel => modal.cancel,
                settings::DeleteButton::Confirm => modal.confirm,
            };
            let out = 2.0 * d;
            self.outline(
                [focused[0] - out, focused[1] - out, focused[2] + out, focused[3] + out],
                5.0 * d,
                2.0 * d,
                color(PROGRESS),
            );
        }
    }

    /// A format for the font picker's sample in `name`, kept for the next draw; none for a font that won't load.
    fn sample_format(&self, name: &str, size: f32) -> Option<IDWriteTextFormat> {
        let mut samples = self.samples.borrow_mut();
        if let Some((_, format)) = samples.iter().find(|(n, _)| n == name) {
            return format.clone();
        }
        // SAFETY: DirectWrite calls with live arguments.
        let format = unsafe {
            self.dwrite
                .CreateTextFormat(
                    &HSTRING::from(name),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )
                .and_then(|f| f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER).map(|()| f))
                .ok()
        };
        samples.push((name.to_string(), format.clone()));
        format
    }

    /// The installed fixed-width fonts' family names, in order, for the settings' font picker.
    pub fn fixed_width_fonts(&self) -> Vec<String> {
        self.system_fonts(true)
    }

    /// All installed font family names (plus the bundled JetBrains Mono), for tab-bar and activity-line pickers.
    pub fn installed_fonts(&self) -> Vec<String> {
        let mut names = self.system_fonts(false);
        if !names.iter().any(|n| n.eq_ignore_ascii_case(FONT)) {
            names.push(FONT.into());
            names.sort_by_key(|n| n.to_lowercase());
        }
        names
    }

    fn system_fonts(&self, fixed_only: bool) -> Vec<String> {
        let mut names = Vec::new();
        // SAFETY: DirectWrite calls on live objects, each name read into a buffer of the length it gives.
        unsafe {
            let mut fonts = None;
            if self.dwrite.GetSystemFontCollection(false, &mut fonts, false).is_err() {
                return names;
            }
            let Some(fonts) = fonts else { return names };
            for i in 0..fonts.GetFontFamilyCount() {
                let Ok(family) = fonts.GetFontFamily(i) else { continue };
                if fixed_only {
                    let fixed = family.GetFont(0).ok().and_then(|f| f.cast::<IDWriteFont1>().ok());
                    if !fixed.is_some_and(|f| f.IsMonospacedFont().as_bool()) {
                        continue;
                    }
                }
                let Ok(localised) = family.GetFamilyNames() else {
                    continue;
                };
                let (mut at, mut exists) = (0, false.into());
                let _ = localised.FindLocaleName(w!("en-us"), &mut at, &mut exists);
                let at = if exists.as_bool() { at } else { 0 };
                let Ok(length) = localised.GetStringLength(at) else {
                    continue;
                };
                let mut name = vec![0u16; length as usize + 1];
                if localised.GetString(at, &mut name).is_ok() {
                    let name = String::from_utf16_lossy(&name[..length as usize]);
                    // `@` names are the vertical forms of East Asian fonts; skip any with control chars.
                    if !name.is_empty() && !name.starts_with('@') && !name.chars().any(char::is_control) {
                        names.push(name);
                    }
                }
            }
        }
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        names
    }

    /// The palette's place at this DPI and size.
    pub fn palette_layout(&self) -> Layout {
        Layout::new(self.dpi, self.size.0 as f32, self.titlebar.height)
    }

    /// The shortcuts panel's place at this DPI and size.
    pub fn keys_layout(&self, rows: &[kurrilo_config::keybind::Shortcut]) -> keys::Layout {
        keys::Layout::new(
            self.dpi,
            [self.size.0 as f32, self.size.1 as f32],
            self.titlebar.height,
            rows,
        )
    }

    /// The paste box's place at this DPI and size.
    pub fn paste_layout(&self, preview: &paste::Preview) -> paste::Layout {
        let size = (self.size.0 as f32, self.size.1 as f32);
        paste::Layout::new(self.dpi, size, self.titlebar.height, preview)
    }

    /// Width of `s` in the drop-confirm destination box's font.
    pub fn measure_confirm(&self, s: &str) -> f32 {
        self.measure(s, &self.faces[0].formats[0])
    }

    /// The drop box's place at this DPI and size.
    pub fn confirm_layout(&self, view: &confirm::View) -> confirm::Layout {
        let wrap = |s: &str, width| self.lines(s, &self.faces[0].formats[0], width);
        let size = (self.size.0 as f32, self.size.1 as f32);
        confirm::Layout::new(
            self.dpi,
            size,
            self.titlebar.height,
            self.faces[0].metrics.cell,
            view,
            wrap,
        )
    }

    /// `s` broken by character into lines `format` draws within `width`, as DirectWrite measures them (fallback
    /// fonts included); a character a line each if it can't.
    fn lines(&self, s: &str, format: &IDWriteTextFormat, width: f32) -> Vec<String> {
        let units: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: DirectWrite with a live format; the metrics buffer is sized from the first call's count.
        let lengths = unsafe {
            self.dwrite
                .CreateTextLayout(&units, format, width, f32::MAX)
                .and_then(|layout| {
                    layout.SetWordWrapping(DWRITE_WORD_WRAPPING_CHARACTER)?;
                    let mut n = 0;
                    let _ = layout.GetLineMetrics(None, &mut n);
                    let mut metrics = vec![DWRITE_LINE_METRICS::default(); n as usize];
                    layout.GetLineMetrics(Some(&mut metrics), &mut n)?;
                    Ok(metrics.iter().map(|m| m.length as usize).collect::<Vec<_>>())
                })
        };
        let Ok(lengths) = lengths else {
            return s.chars().map(String::from).collect();
        };
        let mut rest = &units[..];
        lengths
            .into_iter()
            .map(|n| {
                let (line, after) = rest.split_at(n.min(rest.len()));
                rest = after;
                String::from_utf16_lossy(line)
            })
            .collect()
    }

    /// The search bar's place over a pane at `pane`.
    pub fn find_layout(&self, pane: Rect) -> find::Layout {
        find::Layout::new(self.dpi, pane[2], pane[1])
    }

    /// How many of the grid's rows the search bar reaches down over, in a pane at `pane` in `profile`.
    pub fn rows_under_find(&self, pane: Rect, profile: Option<&str>) -> u16 {
        let m = self.faces[self.face(profile)].metrics;
        ((self.find_layout(pane).bottom() - pane[1] - m.padding[1]) / m.cell.1)
            .ceil()
            .max(0.0) as u16
    }

    /// Direct2D's part over the cells: the palette's blurred backdrop, the titlebar, the search bar, then the palette.
    fn draw_chrome(&mut self, scene: &Scene) -> Result<()> {
        let (focused, palette) = (scene.focused(), scene.palette.as_ref());
        let frame = focused.frame;
        // SAFETY: Direct3D and Direct2D calls on live resources; drawing happens between BeginDraw and EndDraw, then
        // the target goes back to the atlas.
        unsafe {
            let shadow = match (palette, &scene.menu) {
                _ if let Some(view) = &scene.confirm => {
                    let layout = self.confirm_layout(view);
                    Some(self.panel_shadow(D2D_RECT_F {
                        left: layout.left,
                        top: layout.top,
                        right: layout.left + layout.width,
                        bottom: layout.bottom(),
                    })?)
                }
                _ if let Some(view) = &scene.paste => {
                    let layout = self.paste_layout(view.preview);
                    Some(self.panel_shadow(D2D_RECT_F {
                        left: layout.left,
                        top: layout.top,
                        right: layout.left + layout.width,
                        bottom: layout.bottom(),
                    })?)
                }
                _ if let Some(view) = &scene.keys => {
                    let [left, top, right, bottom] = self.keys_layout(view.rows).panel;
                    Some(self.prepare_backdrop(D2D_RECT_F {
                        left,
                        top,
                        right,
                        bottom,
                    })?)
                }
                (Some(view), _) => {
                    let layout = self.palette_layout();
                    Some(self.prepare_backdrop(D2D_RECT_F {
                        left: layout.left,
                        top: layout.top,
                        right: layout.left + layout.width,
                        bottom: layout.top + layout.height(view.shown().1),
                    })?)
                }
                (None, Some(menu)) => {
                    let [left, top, right, bottom] = menu.layout.rect(menu.names.len());
                    Some(self.panel_shadow(D2D_RECT_F {
                        left,
                        top,
                        right,
                        bottom,
                    })?)
                }
                (None, None) => None,
            };
            let Some(back_bitmap) = self.back_bitmap.as_ref() else {
                return Ok(());
            };
            self.d2d.SetTarget(back_bitmap);
            self.d2d.BeginDraw();
            let drawn = (|| {
                if let Some(shadow) = &shadow {
                    if (palette.is_some() || scene.keys.is_some()) && scene.confirm.is_none() && scene.paste.is_none() {
                        self.draw_backdrop(frame.background)?;
                    }
                    self.d2d.DrawImage(
                        shadow,
                        None,
                        None,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        D2D1_COMPOSITE_MODE_SOURCE_OVER,
                    );
                }
                if let Some(d) = scene.handle.and_then(|n| scene.dividers.get(n)) {
                    self.draw_handle(d);
                }
                // The search bar is drawn over the focused pane's first rows: its labels there would show through.
                scene.panes.iter().for_each(|pane| {
                    let covered = if scene.find.is_some() && pane.focused {
                        self.rows_under_find(pane.rect, pane.profile)
                    } else {
                        0
                    };
                    self.draw_marks(pane, covered);
                    if let Some(held) = pane.held {
                        self.draw_held(pane.rect, &held);
                    }
                });
                let name = scene.tabs.get(scene.chrome.active).map_or(&*frame.title, |t| t.title);
                self.draw_titlebar(
                    name,
                    (frame.background, self.opacity(focused.profile)),
                    scene.chrome,
                    &scene.tabs,
                    scene.rename.as_ref(),
                    scene.tab_drag,
                );
                if self.activity {
                    self.draw_activity(&scene.activity, scene.chrome.lit)?;
                }
                if let Some(bar) = &scene.find {
                    self.draw_find(bar, focused.rect)?;
                }
                if let Some(bar) = scene.block {
                    self.fill_round(
                        bar,
                        (bar[2] - bar[0]) / 2.0,
                        D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.4,
                        },
                    );
                }
                if let Some(menu) = &scene.menu {
                    self.draw_menu(menu);
                }
                if let Some([l, t, r, b]) = scene.dropping {
                    let dips = (self.dpi as f32 / 96.0).round();
                    self.brush.SetColor(&color(DROP));
                    let edge = D2D_RECT_F {
                        left: l + 0.5 * dips,
                        top: t + 0.5 * dips,
                        right: r - 0.5 * dips,
                        bottom: b - 0.5 * dips,
                    };
                    self.d2d.DrawRectangle(&edge, &self.brush, dips, None);
                }
                if let Some(alpha) = scene.copied {
                    self.draw_copied(scene, alpha);
                }
                if let Some(view) = &scene.confirm {
                    return self.draw_confirm(view);
                }
                if let Some(view) = &scene.paste {
                    return self.draw_paste(view);
                }
                if let Some(view) = &scene.keys {
                    self.draw_keys(view);
                }
                match palette {
                    Some(view) => self.draw_palette(view),
                    None => Ok(()),
                }
            })();
            let ended = self.d2d.EndDraw(None, None);
            self.d2d.SetTarget(&self.atlas_bitmap);
            drawn.and(ended)
        }
    }

    /// How each finished command in view went, at the end of its prompt row where that is blank, and the scrollbar
    /// with a mark at each prompt; none in the first `covered` rows.
    unsafe fn draw_marks(&self, pane: &PaneView, covered: u16) {
        let (frame, [l, t, ..]) = (pane.frame, pane.rect);
        let face = &self.faces[self.face(pane.profile)];
        let ([left, top, ..], (cw, ch)) = (face.metrics.padding, face.metrics.cell);
        let white = |a| D2D1_COLOR_F { a, ..color([255; 3]) };
        let faint = white(0.45);
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            let said = |finished: &Finished| {
                let (exit, took) = marks::ended(finished);
                match exit {
                    Some(exit) => (format!("{exit} · {took}"), color(marks::FAILED)),
                    None => (took, faint),
                }
            };
            // At the end of the row, where it is blank.
            let label = |row: u16, (said, colour): (String, D2D1_COLOR_F)| {
                let n = said.chars().count() + 1;
                let Some(line) = frame.lines.get(usize::from(row)).filter(|_| row >= covered) else {
                    return;
                };
                let from = line.len().saturating_sub(n + 1);
                if n + 1 > line.len() || line[from..].iter().any(|c| !c.text.trim().is_empty()) {
                    return;
                }
                let (x, y) = (l + left + (line.len() - n) as f32 * cw, t + top + f32::from(row) * ch);
                self.text(&said, &face.formats[0], [x, y, x + n as f32 * cw, y + ch], colour);
            };
            for (row, finished) in &frame.finished {
                label(*row, said(finished));
            }
            // The sticky header: a divider under it, and how long its command took or has run.
            if let Some(header) = &frame.header {
                let y = t + top + ch;
                self.fill(
                    [
                        l + left,
                        y,
                        l + left + frame.cols as f32 * cw,
                        y + (self.dpi as f32 / 96.0).round(),
                    ],
                    white(0.1),
                );
                match (&header.finished, header.since) {
                    (Some(finished), _) => label(0, said(finished)),
                    (None, Some(since)) => label(0, (format!("running · {}", marks::took(since.elapsed())), faint)),
                    (None, None) => {}
                }
            }
            let scroll = frame.scroll;
            if !pane.bar || scroll.0 <= scroll.2 {
                return;
            }
            let bar = marks::Bar::new(self.dpi, pane.rect);
            let [bl, bt, br, bb] = bar.track;
            self.fill(bar.track, white(0.06));
            let [from, to] = bar.thumb(scroll);
            self.fill([bl, from, br, to], white(0.18));
            for m in &frame.marks {
                let y = bar.y(scroll, m.row).min(bb - bar.mark).max(bt);
                let colour = if m.failed { color(marks::FAILED) } else { white(0.55) };
                self.fill([bl, y, br, y + bar.mark], colour);
            }
            // Bookmarks over the prompt marks, a little wider.
            let wider = bar.mark / 2.0;
            for m in frame.marks.iter().filter(|m| m.bookmarked) {
                let y = bar.y(scroll, m.row).min(bb - bar.mark - wider).max(bt);
                self.fill(
                    [bl - wider, y, br + wider, y + bar.mark + wider],
                    color(marks::BOOKMARK),
                );
            }
        }
    }

    /// Before drawing starts: copies the cells for the blur and records the panel's shape for its shadow, whose image
    /// it returns.
    unsafe fn prepare_backdrop(&mut self, panel: D2D_RECT_F) -> Result<windows::Win32::Graphics::Direct2D::ID2D1Image> {
        let dips = self.dpi as f32 / 96.0;
        // SAFETY: as in `draw_chrome`; the copy has the back buffer's size and format.
        unsafe {
            let back: ID3D11Texture2D = self.swap_chain.GetBuffer(0)?;
            if self.backdrop.is_none() {
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                back.GetDesc(&mut desc);
                desc.BindFlags = D3D11_BIND_SHADER_RESOURCE.0 as u32;
                desc.MiscFlags = 0;
                let mut copy = None;
                self.device.CreateTexture2D(&desc, None, Some(&mut copy))?;
                let copy = copy.unwrap();
                let bitmap = self.d2d.CreateBitmapFromDxgiSurface(
                    &copy.cast::<IDXGISurface>()?,
                    Some(&D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: self.alpha_mode(),
                        },
                        dpiX: 96.0,
                        dpiY: 96.0,
                        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                        ..Default::default()
                    }),
                )?;
                self.backdrop = Some((copy, bitmap));
            }
            let (copy, bitmap) = self.backdrop.as_ref().unwrap();
            self.context.CopyResource(copy, &back);
            // Each frame, so Direct2D can't reuse a blur of the last copy.
            self.blur.SetInput(0, bitmap, true);
            // The mock's blur(3px) and its shadow, 0 8px 24px: a CSS blur radius is twice the deviation.
            let float = |effect: &ID2D1Effect, prop: u32, value: f32| {
                effect.SetValue(prop, D2D1_PROPERTY_TYPE_FLOAT, &value.to_le_bytes())
            };
            float(
                &self.blur,
                D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                1.5 * dips,
            )?;
            self.panel_shadow(panel)
        }
    }

    /// Records `panel`'s shape and returns its shadow, the mock's 0 8px 24px (a CSS blur radius is twice the
    /// deviation). Before drawing starts.
    unsafe fn panel_shadow(&self, panel: D2D_RECT_F) -> Result<windows::Win32::Graphics::Direct2D::ID2D1Image> {
        let dips = self.dpi as f32 / 96.0;
        // SAFETY: as in `draw_chrome`.
        unsafe {
            self.shadow.SetValue(
                D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &(12.0 * dips).to_le_bytes(),
            )?;
            let offset = (8.0 * dips).round();
            let shape = self.d2d.CreateCommandList()?;
            self.d2d.SetTarget(&shape);
            self.d2d.BeginDraw();
            self.brush.SetColor(&color([0; 3]));
            self.d2d.FillRectangle(
                &D2D_RECT_F {
                    top: panel.top + offset,
                    bottom: panel.bottom + offset,
                    ..panel
                },
                &self.brush,
            );
            self.d2d.EndDraw(None, None)?;
            shape.Close()?;
            self.shadow.SetInput(0, &shape, true);
            self.shadow.GetOutput()
        }
    }

    /// The cells below the titlebar, blurred and a fifth faded to the background, as on the mock.
    unsafe fn draw_backdrop(&self, background: Rgb) -> Result<()> {
        let below = D2D_RECT_F {
            left: 0.0,
            top: self.titlebar.height,
            right: self.size.0 as f32,
            bottom: self.size.1 as f32,
        };
        // SAFETY: between BeginDraw and EndDraw on the back buffer.
        unsafe {
            self.d2d.PushAxisAlignedClip(&below, D2D1_ANTIALIAS_MODE_ALIASED);
            self.d2d.DrawImage(
                &self.blur.GetOutput()?,
                None,
                None,
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
            self.d2d.PopAxisAlignedClip();
            self.brush.SetColor(&D2D1_COLOR_F {
                a: 0.2,
                ..color(background)
            });
            self.d2d.FillRectangle(&below, &self.brush);
        }
        Ok(())
    }

    /// The panel: the query field with its caret, or the placeholder, then the commands with their shortcuts.
    unsafe fn draw_palette(&self, view: &View) -> Result<()> {
        let layout = self.palette_layout();
        let (first, shown) = view.shown();
        let white = |a| D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a,
        };
        let (left, right) = (layout.left, layout.left + layout.width);
        let rect = |top: f32, bottom: f32| D2D_RECT_F {
            left,
            top,
            right,
            bottom,
        };
        let inner = |top: f32, bottom: f32| D2D_RECT_F {
            left: left + layout.inset,
            top,
            right: right - layout.inset,
            bottom,
        };
        let text = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        // SAFETY: between BeginDraw and EndDraw on the back buffer, with live formats and brush.
        unsafe {
            let panel = rect(layout.top, layout.top + layout.height(shown));
            self.brush.SetColor(&color(PANEL));
            self.d2d.FillRectangle(&panel, &self.brush);
            let field_bottom = layout.top + layout.field;
            let field = inner(layout.top, field_bottom);
            let draw = |s: &[u16], format: &IDWriteTextFormat, at: &D2D_RECT_F| {
                self.d2d.DrawText(
                    s,
                    format,
                    at,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    Default::default(),
                )
            };
            if view.query.is_empty() {
                self.brush.SetColor(&white(0.4));
                draw(&text("Execute a command…"), &self.chrome_formats[2], &field);
            } else {
                self.brush.SetColor(&white(1.0));
                draw(&text(view.query), &self.chrome_formats[2], &field);
            }
            // The caret after the query, as wide as a pixel per 96 DPI.
            let typed =
                self.dwrite
                    .CreateTextLayout(&text(view.query), &self.chrome_formats[2], f32::MAX, layout.field)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            typed.GetMetrics(&mut metrics)?;
            let x = (field.left + metrics.widthIncludingTrailingWhitespace)
                .min(field.right)
                .round();
            let (caret, dips) = (layout.field * 0.25, (self.dpi as f32 / 96.0).round());
            self.brush.SetColor(&white(1.0));
            self.d2d.FillRectangle(
                &D2D_RECT_F {
                    left: x,
                    top: layout.top + caret,
                    right: x + dips,
                    bottom: field_bottom - caret,
                },
                &self.brush,
            );
            self.brush.SetColor(&color(PANEL_EDGE));
            if shown > 0 {
                self.d2d
                    .FillRectangle(&rect(field_bottom - dips, field_bottom), &self.brush);
            }
            for (i, command) in view.commands[first..first + shown].iter().enumerate() {
                let top = layout.row_top(i);
                let selected = first + i == view.selected;
                if selected {
                    self.brush.SetColor(&color(PANEL_SELECTED));
                    self.d2d.FillRectangle(&rect(top, top + layout.row), &self.brush);
                }
                let row = inner(top, top + layout.row);
                self.brush.SetColor(&white(if selected { 1.0 } else { 0.85 }));
                draw(&text(&command.title), &self.chrome_formats[3], &row);
                self.brush.SetColor(&white(0.65));
                draw(&text(&command.shortcut), &self.chrome_formats[4], &row);
            }
            // The edge last, over the selected row's fill.
            self.brush.SetColor(&color(PANEL_EDGE));
            self.d2d.DrawRectangle(
                &D2D_RECT_F {
                    left: panel.left + 0.5 * dips,
                    top: panel.top + 0.5 * dips,
                    right: panel.right - 0.5 * dips,
                    bottom: panel.bottom - 0.5 * dips,
                },
                &self.brush,
                dips,
                None,
            );
        }
        Ok(())
    }

    /// "Copied to clipboard", centred 24 dips above the panes' foot, or 20 below their top when the focused pane's
    /// cursor would be under it, so it never hides the line being typed (as on the mock).
    unsafe fn draw_copied(&self, scene: &Scene, alpha: f32) {
        let (f, d, words) = (&self.chrome_formats, self.dpi as f32 / 96.0, "Copied to clipboard");
        let [l, t, r, b] = self.content();
        let (w, h, pad) = (
            (self.measure(words, &f[3]) + 40.0 * d).round(),
            (40.0 * d).round(),
            (20.0 * d).round(),
        );
        let x = ((l + r - w) / 2.0).round();
        let at = |top: f32| [x, top, x + w, top + h];
        let low = at((b - 24.0 * d).round() - h);
        let under = scene.panes.iter().filter(|p| p.focused).any(|p| {
            let face = &self.faces[self.face(p.profile)];
            let (top, ch) = (p.rect[1] + face.metrics.padding[1], face.metrics.cell.1);
            p.frame.cursor.is_some_and(|c| {
                let y = top + f32::from(c.y) * ch;
                y < low[3] && y + ch > low[1]
            })
        });
        let [left, top, right, bottom] = if under { at((t + 20.0 * d).round()) } else { low };
        let with = |c: Rgb, a: f32| D2D1_COLOR_F {
            a: a * alpha,
            ..color(c)
        };
        let line = d.round();
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe {
            self.fill(
                [left - 2.0 * d, top + 2.0 * d, right + 2.0 * d, bottom + 6.0 * d],
                with([0; 3], 0.25),
            );
            self.fill([left, top, right, bottom], with(PANEL_SELECTED, 1.0));
            self.outline([left, top, right, bottom], 0.0, line, with(COPIED_EDGE, 1.0));
            self.text(words, &f[3], [left + pad, top, right, bottom], with([255; 3], 0.9));
        }
    }

    /// The shortcuts panel, as on the mock: the title, the filter and the ×; the groups in two columns, scrolled
    /// within the body; then the foot, with the link to Settings.
    unsafe fn draw_keys(&self, view: &keys::View) {
        let l = self.keys_layout(view.rows);
        let (f, d, white) = (&self.chrome_formats, l.dip, |a| D2D1_COLOR_F { a, ..color([255; 3]) });
        let [left, top, right, bottom] = l.panel;
        let line = (self.dpi as f32 / 96.0).round();
        let lit = |spot| view.hovered == Some(spot);
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe {
            self.fill(l.panel, color(PANEL));
            self.text("Keyboard Shortcuts", &f[11], l.title, white(1.0));
            self.fill(l.field, color(FIND_FIELD));
            let [fl, ft, fr, fb] = l.field;
            self.fill([fl, fb - 2.0 * line, fr, fb], color(PROGRESS));
            let typed = [fl + 10.0 * d, ft, fr - 10.0 * d, fb];
            match view.query {
                "" => self.text("Type to filter by action or key", &f[3], typed, white(0.65)),
                query => self.text(query, &f[3], typed, white(1.0)),
            }
            self.caret(view.query, &f[3], typed);
            if lit(keys::Spot::Close) {
                self.fill(l.close, color(PANEL_SELECTED));
            }
            self.text("\u{E8BB}", &f[1], l.close, white(1.0));
            self.fill([left, l.body[1] - line, right, l.body[1]], color(PANEL_EDGE));
            self.d2d.PushAxisAlignedClip(
                &D2D_RECT_F {
                    left,
                    top: l.body[1],
                    right,
                    bottom: l.body[3],
                },
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            // A resize may leave less to scroll than the wheel last allowed.
            let scroll = view.scroll.min(l.most);
            let up = |[a, b, c, e]: [f32; 4]| [a, b - scroll, c, e - scroll];
            for item in &l.items {
                match *item {
                    keys::Item::Heading(group, at) => {
                        self.text(keybind::GROUPS[group], &f[7], up(at), white(0.7));
                    }
                    keys::Item::Row(i, at) => {
                        let row = &view.rows[i];
                        self.text(&row.title, &f[3], up(at), white(0.9));
                        self.text(&row.keys, &f[4], up(at), white(0.65));
                    }
                }
            }
            if view.rows.is_empty() {
                let [_, body, ..] = l.body;
                let at = [l.foot[0], body + 16.0 * d, l.foot[2], body + 42.0 * d];
                self.text("No shortcut matches", &f[3], at, white(0.75));
            }
            self.d2d.PopAxisAlignedClip();
            self.fill([left, l.foot[1], right, l.foot[1] + line], color(PANEL_EDGE));
            let words = "Your config's shortcuts, as set now · Esc closes";
            self.text(words, &f[8], l.foot, white(0.75));
            let link = if lit(keys::Spot::Settings) {
                white(1.0)
            } else {
                color(VALUE)
            };
            self.text("Change them in Settings", &f[6], l.link(), link);
            self.outline([left, top, right, bottom], 0.0, line, color(PANEL_EDGE));
        }
    }

    /// The drop box, as on the mock: the question, the files and their sizes, "To" over the destination in the
    /// terminal's font, the note, then Cancel and Copy.
    /// Draws the held-pane footer bar at the bottom of `pane` when a profile command fails fast.
    unsafe fn draw_held(&self, pane: Rect, view: &held::View) {
        let l = held::Layout::new(pane, self.dpi);
        let d = self.dpi as f32 / 96.0;
        let f = &self.chrome_formats;
        // SAFETY: called between BeginDraw and EndDraw with live D2D resources.
        unsafe {
            self.d2d.PushAxisAlignedClip(
                &D2D_RECT_F {
                    left: pane[0],
                    top: pane[1],
                    right: pane[2],
                    bottom: pane[3],
                },
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            self.fill(l.bar, color([0x23, 0x27, 0x30]));
            self.fill(
                [l.bar[0], l.bar[1], l.bar[2], l.bar[1] + 3.0 * d],
                color([0xE8, 0x7D, 0x86]),
            );
            let gy = ((l.status[1] + l.status[3]) / 2.0 - 9.0 * d).round();
            let gr = [l.status[0], gy, l.status[0] + 18.0 * d, gy + 18.0 * d];
            self.fill_round(gr, 9.0 * d, color([0xE8, 0x7D, 0x86]));
            self.text("!", &f[13], gr, color([0x1E, 0x12, 0x14]));
            let st = [l.status[0] + 26.0 * d, l.status[1], l.status[2], l.status[3]];
            self.text(view.status, &f[8], st, color([0xFC, 0xE3, 0xE5]));

            for (btn, label) in [
                (held::Button::Edit, "Edit in Settings  [E]"),
                (held::Button::Retry, "Retry  [Enter]"),
                (held::Button::Close, "Close  [Esc]"),
            ] {
                let r = l.rect(btn);
                let primary = btn == held::Button::Retry;
                let focused = view.focused == btn;
                let bg = if primary {
                    [0x28, 0x57, 0x94]
                } else {
                    [0x35, 0x3B, 0x45]
                };
                let border = if primary {
                    [0x7A, 0xB4, 0xFF]
                } else {
                    [0x73, 0x7C, 0x91]
                };
                let fg = if primary {
                    [0xFF, 0xFF, 0xFF]
                } else {
                    [0xF2, 0xF4, 0xF8]
                };
                self.fill_round(r, 6.0 * d, color(bg));
                self.outline(r, 6.0 * d, d, color(border));
                if focused {
                    let ring = [r[0] - 2.0 * d, r[1] - 2.0 * d, r[2] + 2.0 * d, r[3] + 2.0 * d];
                    self.outline(ring, 8.0 * d, 2.0 * d, color([0x7A, 0xB4, 0xFF]));
                }
                self.text(label, &f[0], r, color(fg));
            }
            self.d2d.PopAxisAlignedClip();
        }
    }

    unsafe fn draw_confirm(&self, view: &confirm::View) -> Result<()> {
        let layout = self.confirm_layout(view);
        let (left, right) = (layout.left + layout.pad, layout.left + layout.width - layout.pad);
        let white = |a| D2D1_COLOR_F { a, ..color([255; 3]) };
        let f = &self.chrome_formats;
        // SAFETY: called only below, between BeginDraw and EndDraw.
        let fill = |[left, top, right, bottom]: [f32; 4], c: Rgb| unsafe {
            self.brush.SetColor(&color(c));
            let rect = D2D_RECT_F {
                left,
                top,
                right,
                bottom,
            };
            self.d2d.FillRectangle(&rect, &self.brush);
        };
        let dips = (self.dpi as f32 / 96.0).round();
        // SAFETY: between BeginDraw and EndDraw on the back buffer, with live formats and brush.
        unsafe {
            fill(
                [layout.left, layout.top, layout.left + layout.width, layout.bottom()],
                PANEL,
            );
            let top = layout.top + layout.pad;
            let title = if layout.visible {
                view.title()
            } else {
                "Make the window taller to see where the files go".into()
            };
            self.text(&title, &f[11], [left, top, right, top + layout.title], white(1.0));
            for i in 0..view.rows() {
                let top = layout.files_top() + i as f32 * layout.row;
                let at = [left, top, right, top + layout.row];
                match view.files.get(i).filter(|_| i < confirm::FILES) {
                    Some((name, size)) => {
                        self.text(size, &f[6], at, white(0.7));
                        self.text(
                            name,
                            &f[8],
                            [left, top, right - 8.0 * layout.inset, top + layout.row],
                            white(0.85),
                        );
                    }
                    None => self.text(
                        &format!("and {} more", view.files.len() - confirm::FILES),
                        &f[8],
                        at,
                        white(0.7),
                    ),
                }
            }
            let top = layout.label_top();
            let to_label = format!("To ({})", confirm::shown_host(view.host, 44));
            self.text(&to_label, &f[9], [left, top, right, top + layout.label], white(0.7));
            let [l, t, r, b] = layout.destination_rect();
            fill([l, t, r, b], [0x21, 0x25, 0x2B]);
            let box_edge = if view.error.is_some() {
                DELETE_TEXT
            } else if view.caret.is_some() {
                DROP
            } else {
                POP_EDGE
            };
            let stroke = if view.caret.is_some() || view.error.is_some() {
                1.5 * dips
            } else {
                dips
            };
            self.brush.SetColor(&color(box_edge));
            let field_edge = D2D_RECT_F {
                left: l + 0.5 * stroke,
                top: t + 0.5 * stroke,
                right: r - 0.5 * stroke,
                bottom: b - 0.5 * stroke,
            };
            self.d2d.DrawRectangle(&field_edge, &self.brush, stroke, None);
            let ranges = layout.dest_ranges();
            if let Some((sel_start, sel_end)) = view.selection {
                for (i, range) in ranges.iter().enumerate() {
                    let s = sel_start.max(range.start);
                    let e = sel_end.min(range.end);
                    if s < e {
                        let y = t + layout.inset + i as f32 * layout.cell.1;
                        let x0 = l + layout.inset + self.measure_confirm(&view.destination[range.start..s]);
                        let x1 = l + layout.inset + self.measure_confirm(&view.destination[range.start..e]);
                        fill([x0, y, x1.min(r - layout.inset), y + layout.cell.1], TEXT_SELECTED);
                    }
                }
            }
            for (i, line) in layout.destination.iter().enumerate() {
                let y = t + layout.inset + i as f32 * layout.cell.1;
                self.text(
                    line,
                    &self.faces[0].formats[0],
                    [l + layout.inset, y, r, y + layout.cell.1],
                    white(1.0),
                );
            }
            if let Some(caret) = view.caret {
                let (line_i, cx) = field::caret_at(view.destination, &ranges, caret, |s| self.measure_confirm(s));
                let cy = t + layout.inset + line_i as f32 * layout.cell.1;
                let x = (l + layout.inset + cx).min(r - layout.inset - 2.0 * dips);
                fill([x, cy, x + 2.0 * dips, cy + layout.cell.1], [255, 255, 255]);
            }
            let top = layout.note_top();
            if let Some(err) = view.error {
                self.text(err, &f[9], [left, top, right, top + layout.label], color(DELETE_TEXT));
            } else {
                self.text(
                    view.source.note(),
                    &f[9],
                    [left, top, right, top + layout.label],
                    white(0.7),
                );
            }
            for (part, label) in [(confirm::Part::Cancel, "Cancel"), (confirm::Part::Copy, "Copy")] {
                let [l, t, r, b] = layout.button(part);
                let copy = part == confirm::Part::Copy;
                if copy {
                    fill([l, t, r, b], DROP);
                } else {
                    self.brush.SetColor(&color(BUTTON_EDGE));
                    let edge = D2D_RECT_F {
                        left: l + 0.5 * dips,
                        top: t + 0.5 * dips,
                        right: r - 0.5 * dips,
                        bottom: b - 0.5 * dips,
                    };
                    self.d2d.DrawRectangle(&edge, &self.brush, dips, None);
                }
                let ink = if copy { color([0x1B, 0x1E, 0x23]) } else { white(1.0) };
                self.text(label, &f[0], [l, t, r, b], ink);
            }
            self.brush.SetColor(&color(PANEL_EDGE));
            let edge = D2D_RECT_F {
                left: layout.left + 0.5 * dips,
                top: layout.top + 0.5 * dips,
                right: layout.left + layout.width - 0.5 * dips,
                bottom: layout.bottom() - 0.5 * dips,
            };
            self.d2d.DrawRectangle(&edge, &self.brush, dips, None);
        }
        Ok(())
    }

    /// The paste warning box (board PasteWarn): title, warning note, preview of the first lines clipped
    /// with an ellipsis, remaining count, and Cancel and Paste (focused by default) buttons.
    unsafe fn draw_paste(&self, view: &paste::View) -> Result<()> {
        let layout = self.paste_layout(view.preview);
        let (left, right) = (layout.left + layout.pad, layout.left + layout.width - layout.pad);
        let white = |a| D2D1_COLOR_F { a, ..color([255; 3]) };
        let f = &self.chrome_formats;
        // SAFETY: called only below, between BeginDraw and EndDraw.
        let fill = |[left, top, right, bottom]: [f32; 4], c: Rgb| unsafe {
            self.brush.SetColor(&color(c));
            let rect = D2D_RECT_F {
                left,
                top,
                right,
                bottom,
            };
            self.d2d.FillRectangle(&rect, &self.brush);
        };
        let dips = (self.dpi as f32 / 96.0).round();
        // SAFETY: between BeginDraw and EndDraw on the back buffer, with live formats and brush.
        unsafe {
            fill(
                [layout.left, layout.top, layout.left + layout.width, layout.bottom()],
                PANEL,
            );
            let top = layout.top + layout.pad;
            self.text(
                &view.preview.title,
                &f[11],
                [left, top, right, top + layout.title],
                white(1.0),
            );
            let top = layout.note_top();
            self.text(
                "Text with line breaks may run commands.",
                &f[8],
                [left, top, right, top + layout.label],
                white(0.8),
            );
            let [l, t, r, b] = layout.preview_rect();
            fill([l, t, r, b], TAB_BAR);
            self.brush.SetColor(&color(PANEL_EDGE));
            self.d2d.DrawRectangle(
                &D2D_RECT_F {
                    left: l + 0.5 * dips,
                    top: t + 0.5 * dips,
                    right: r - 0.5 * dips,
                    bottom: b - 0.5 * dips,
                },
                &self.brush,
                dips,
                None,
            );
            for (i, line) in view.preview.lines.iter().enumerate() {
                let y = t + layout.inset + i as f32 * layout.line;
                self.text(
                    line,
                    &f[14],
                    [l + layout.inset, y, r - layout.inset, y + layout.line],
                    white(0.95),
                );
            }
            if !view.preview.more.is_empty() {
                let top = layout.more_top();
                self.text(
                    &view.preview.more,
                    &f[8],
                    [left, top, right, top + layout.label],
                    white(0.75),
                );
            }
            for (part, label) in [(paste::Part::Cancel, "Cancel"), (paste::Part::Paste, "Paste")] {
                let [l, t, r, b] = layout.button(part);
                let paste_btn = part == paste::Part::Paste;
                if paste_btn {
                    fill([l, t, r, b], DROP);
                } else {
                    self.brush.SetColor(&color(BUTTON_EDGE));
                    let edge = D2D_RECT_F {
                        left: l + 0.5 * dips,
                        top: t + 0.5 * dips,
                        right: r - 0.5 * dips,
                        bottom: b - 0.5 * dips,
                    };
                    self.d2d.DrawRectangle(&edge, &self.brush, dips, None);
                }
                if part == view.focused {
                    let ring = if paste_btn { white(1.0) } else { color(DROP) };
                    self.brush.SetColor(&ring);
                    let out = 2.0 * dips;
                    let focus = D2D_RECT_F {
                        left: l - out,
                        top: t - out,
                        right: r + out,
                        bottom: b + out,
                    };
                    self.d2d.DrawRectangle(&focus, &self.brush, 2.0 * dips, None);
                }
                let ink = if paste_btn {
                    color([0x1B, 0x1E, 0x23])
                } else {
                    white(1.0)
                };
                self.text(label, &f[0], [l, t, r, b], ink);
            }
            self.brush.SetColor(&color(PANEL_EDGE));
            let edge = D2D_RECT_F {
                left: layout.left + 0.5 * dips,
                top: layout.top + 0.5 * dips,
                right: layout.left + layout.width - 0.5 * dips,
                bottom: layout.bottom() - 0.5 * dips,
            };
            self.d2d.DrawRectangle(&edge, &self.brush, dips, None);
        }
        Ok(())
    }

    /// A divider's handle, as on the mock: three dots at its middle, along it.
    unsafe fn draw_handle(&self, d: &Divider) {
        let dips = self.dpi as f32 / 96.0;
        let [l, t, r, b] = d.line;
        let (x, y) = ((l + r) / 2.0, (t + b) / 2.0);
        // SAFETY: between BeginDraw and EndDraw on the back buffer.
        unsafe {
            self.brush.SetColor(&D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.35,
            });
            for step in [-9.5, 0.0, 9.5] {
                let offset = step * dips;
                let (x, y) = if d.across { (x, y + offset) } else { (x + offset, y) };
                let radius = 1.5 * dips;
                // A rounded square of full radius: a circle with no `Vector2`, which the windows crate can't name.
                self.d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x - radius,
                            top: y - radius,
                            right: x + radius,
                            bottom: y + radius,
                        },
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &self.brush,
                );
            }
        }
    }

    /// The search bar over the pane at `pane`: the field with the query or "Search", the count at its right, then up,
    /// down and close.
    unsafe fn draw_find(&self, bar: &Bar, pane: Rect) -> Result<()> {
        let layout = self.find_layout(pane);
        let white = |a| D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a,
        };
        let rect = |[left, top, right, bottom]: [f32; 4]| D2D_RECT_F {
            left,
            top,
            right,
            bottom,
        };
        let text = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        // SAFETY: between BeginDraw and EndDraw on the back buffer, with live formats and brush.
        unsafe {
            let draw = |s: &[u16], format: &IDWriteTextFormat, at: &D2D_RECT_F| {
                self.d2d.DrawText(
                    s,
                    format,
                    at,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    Default::default(),
                )
            };
            let width = |s: &[u16], format: &IDWriteTextFormat| -> Result<f32> {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                self.dwrite
                    .CreateTextLayout(s, format, f32::MAX, layout.size)?
                    .GetMetrics(&mut metrics)?;
                Ok(metrics.widthIncludingTrailingWhitespace)
            };
            self.brush.SetColor(&color(FIND_PANEL));
            self.d2d.FillRectangle(
                &rect([layout.left, layout.top, layout.right(), layout.bottom()]),
                &self.brush,
            );
            let [left, top, right, bottom] = layout.rect(find::Part::Field);
            self.brush.SetColor(&color(FIND_FIELD));
            self.d2d.FillRectangle(&rect([left, top, right, bottom]), &self.brush);
            let dips = (self.dpi as f32 / 96.0).round();
            // The `.*` button, lit when on.
            let regex = layout.rect(find::Part::Regex);
            if bar.regex {
                self.brush.SetColor(&color(marks::BOOKMARK));
                self.d2d.FillRectangle(&rect(regex), &self.brush);
            }
            self.brush.SetColor(&if bar.regex {
                color([0x1B, 0x1E, 0x23])
            } else {
                white(0.6)
            });
            draw(&text(".*"), &self.chrome_formats[13], &rect(regex));
            // Find in Output's chip, the query after it.
            let left = match bar.within {
                Some(within) => {
                    let chip = layout.rect(find::Part::Chip);
                    let radius = (chip[3] - chip[1]) / 2.0;
                    self.brush.SetColor(&color([0x3A, 0x41, 0x50]));
                    self.d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(chip),
                            radiusX: radius,
                            radiusY: radius,
                        },
                        &self.brush,
                    );
                    let cross = [chip[2] - 2.0 * radius, chip[1], chip[2], chip[3]];
                    self.brush.SetColor(&white(1.0));
                    let label = rect([chip[0] + radius * 0.6, chip[1], cross[0], chip[3]]);
                    draw(&text(&format!("in: {within}")), &self.chrome_formats[8], &label);
                    self.brush.SetColor(&white(0.7));
                    draw(&['\u{E8BB}' as u16], &self.chrome_formats[1], &rect(cross));
                    chip[2] + layout.gap
                }
                None => left + layout.inset,
            };
            let right = regex[0] - layout.gap;
            // The count first, so the query stops short of it; a pattern that doesn't compile says so in red, with a
            // red underline.
            let bad = bar.count == Some(Found::BadPattern);
            let count = text(&bar.count.map(find::count).unwrap_or_default());
            let count_width = width(&count, &self.chrome_formats[6])?;
            if bad {
                self.brush.SetColor(&color(marks::FAILED));
                self.d2d.FillRectangle(
                    &rect([
                        left - layout.inset,
                        bottom - 2.0 * dips,
                        regex[2] + layout.inset,
                        bottom,
                    ]),
                    &self.brush,
                );
            } else {
                self.brush.SetColor(&white(0.6));
            }
            draw(&count, &self.chrome_formats[6], &rect([left, top, right, bottom]));
            let query_right = right - count_width - if count.is_empty() { 0.0 } else { layout.inset };
            let query = text(bar.query);
            if bar.query.is_empty() {
                self.brush.SetColor(&white(0.4));
                draw(
                    &text("Search"),
                    &self.chrome_formats[5],
                    &rect([left, top, query_right, bottom]),
                );
            } else {
                self.brush.SetColor(&white(1.0));
                draw(&query, &self.chrome_formats[5], &rect([left, top, query_right, bottom]));
            }
            if bar.focused {
                let x = (left + width(&query, &self.chrome_formats[5])?)
                    .min(query_right)
                    .round();
                let inset = layout.size * 0.25;
                self.brush.SetColor(&white(1.0));
                self.d2d
                    .FillRectangle(&rect([x, top + inset, x + dips, bottom - inset]), &self.brush);
            }
            for part in find::BUTTONS {
                let icon = match part {
                    find::Part::Next => '\u{E70E}',
                    find::Part::Previous => '\u{E70D}',
                    _ => '\u{E8BB}',
                };
                draw(&[icon as u16], &self.chrome_formats[1], &rect(layout.rect(part)));
            }
        }
        Ok(())
    }

    /// The tabs' layout at this DPI and size.
    pub fn tabs_layout(&self, count: usize) -> tabs::Layout {
        tabs::Layout::new(self.dpi, self.size.0 as f32, self.titlebar, count)
    }

    /// The profile menu's place, under the + of a strip of `tabs` tabs.
    pub fn menu_layout(&self, tabs: usize) -> menu::Layout {
        let strip = self.tabs_layout(tabs);
        menu::Layout::new(
            self.dpi,
            strip.count as f32 * strip.width,
            self.titlebar.height,
            self.size.0 as f32,
        )
    }

    /// A tab right-click menu's place, under the titlebar at `left`.
    pub fn tab_menu_layout(&self, left: f32) -> menu::Layout {
        menu::Layout::new(self.dpi, left, self.titlebar.height, self.size.0 as f32)
    }

    /// A menu: each row's name, any shortcut beside it, the chosen one lit.
    unsafe fn draw_menu(&self, view: &menu::View) {
        let (dips, layout) = ((self.dpi as f32 / 96.0).round(), view.layout);
        let [left, top, right, bottom] = layout.rect(view.names.len());
        let white = |a| D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a,
        };
        let rect = |top: f32, bottom: f32| D2D_RECT_F {
            left,
            top,
            right,
            bottom,
        };
        let draw = |s: &str, format: &IDWriteTextFormat, top: f32| {
            let text: Vec<u16> = s.encode_utf16().collect();
            let at = D2D_RECT_F {
                left: left + layout.inset,
                top,
                right: right - layout.inset,
                bottom: top + layout.row,
            };
            // SAFETY: between BeginDraw and EndDraw, with a live format and brush.
            unsafe {
                self.d2d.DrawText(
                    &text,
                    format,
                    &at,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    Default::default(),
                )
            }
        };
        // SAFETY: between BeginDraw and EndDraw on the back buffer, with live formats and brush.
        unsafe {
            self.brush.SetColor(&color(PANEL));
            self.d2d.FillRectangle(&rect(top, bottom), &self.brush);
            for (i, name) in view.names.iter().enumerate() {
                let row = layout.row_top(i);
                let selected = i == view.selected;
                if selected {
                    self.brush.SetColor(&color(PANEL_SELECTED));
                    self.d2d.FillRectangle(&rect(row, row + layout.row), &self.brush);
                }
                self.brush.SetColor(&white(if selected { 1.0 } else { 0.85 }));
                draw(name, &self.chrome_formats[3], row);
                if let Some((_, shortcut)) = view.shortcuts.iter().find(|(d, _)| *d == i) {
                    self.brush.SetColor(&white(0.65));
                    draw(shortcut, &self.chrome_formats[4], row);
                }
            }
            if let Some(gap) = layout.gap {
                let y = layout.row_top(gap) - layout.pad;
                self.brush.SetColor(&color(PANEL_EDGE));
                self.d2d.FillRectangle(&rect(y, y + dips), &self.brush);
            }
            self.brush.SetColor(&color(PANEL_EDGE));
            self.d2d.DrawRectangle(
                &D2D_RECT_F {
                    left: left + 0.5 * dips,
                    top: top + 0.5 * dips,
                    right: right - 0.5 * dips,
                    bottom: bottom - 0.5 * dips,
                },
                &self.brush,
                dips,
                None,
            );
        }
    }

    /// Draws the buttons, then the tabs or the centred title, over the top of the back buffer, which is already in the
    /// background.
    unsafe fn draw_titlebar(
        &self,
        name: &str,
        (background, opacity): (Rgb, f32),
        chrome: Chrome,
        tabs: &[Tab],
        rename: Option<&Rename>,
        tab_drag: Option<tabs::Drag>,
    ) {
        let (bar, width) = (self.titlebar, self.size.0 as f32);
        if self.quick {
            return;
        }
        let strip = self.tabs_layout(tabs.len());
        let light = !strip.shown()
            && 0.299 * f32::from(background[0]) + 0.587 * f32::from(background[1]) + 0.114 * f32::from(background[2])
                > 127.5;
        let white = |alpha| D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        };
        let ink = |alpha| {
            if light {
                D2D1_COLOR_F {
                    r: 0.12,
                    g: 0.14,
                    b: 0.17,
                    a: alpha,
                }
            } else {
                white(alpha)
            }
        };
        let rect = |left, right| D2D_RECT_F {
            left,
            top: 0.0,
            right,
            bottom: bar.height,
        };
        // SAFETY: between BeginDraw and EndDraw on the back buffer.
        unsafe {
            if strip.shown() {
                self.brush.SetColor(&color(TAB_BAR));
                self.d2d.FillRectangle(&rect(0.0, width), &self.brush);
            } else {
                self.brush.SetColor(&D2D1_COLOR_F {
                    a: opacity,
                    ..color(background)
                });
                self.d2d.FillRectangle(&rect(0.0, width), &self.brush);
            }
            for button in BUTTONS {
                let left = bar.button_left(width, button);
                let rect = rect(left, left + bar.button_width);
                let hovered = chrome.hovered == Some(button);
                if hovered {
                    let pressed = chrome.pressed == Some(button);
                    self.brush.SetColor(&match button {
                        Button::Close => D2D1_COLOR_F {
                            a: if pressed { 0.9 } else { 1.0 },
                            ..color(CLOSE_RED)
                        },
                        _ => ink(if pressed { 0.18 } else { 0.1 }),
                    });
                    self.d2d.FillRectangle(&rect, &self.brush);
                }
                let icon = match button {
                    Button::Minimise => '\u{E921}',
                    Button::Maximise if chrome.maximised => '\u{E923}',
                    Button::Maximise => '\u{E922}',
                    Button::Close => '\u{E8BB}',
                };
                let icon_col = if hovered && button == Button::Close {
                    white(1.0)
                } else {
                    ink(1.0)
                };
                self.brush.SetColor(&icon_col);
                self.d2d.DrawText(
                    &[icon as u16],
                    &self.chrome_formats[1],
                    &rect,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    Default::default(),
                );
            }
            // Clear of the buttons on both sides, so the title stays centred in the window.
            let side = 3.0 * bar.button_width;
            if strip.shown() {
                self.draw_tabs(background, chrome, tabs, strip, rename, tab_drag);
            } else if width > 2.0 * side && rename.is_none() {
                let tint = self
                    .config
                    .tab_bar_text_color
                    .map_or(ink(0.85), |c| D2D1_COLOR_F { a: 0.85, ..color(c) });
                self.brush.SetColor(&tint);
                self.d2d.DrawText(
                    &title(name),
                    &self.chrome_formats[16],
                    &rect(side, width - side),
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    Default::default(),
                );
            }
            if let Some(r) = rename {
                self.draw_rename(r, strip);
            }
        }
    }

    /// Where a tab's name is typed: in its tab, 6 DIPs in from its sides and 28 high; with one tab, a tab's width at
    /// the title's place (as on the mock).
    fn rename_field(&self, tab: usize, strip: tabs::Layout) -> [f32; 4] {
        let d = self.dpi as f32 / 96.0;
        let (inset, h) = ((6.0 * d).round(), (28.0 * d).round());
        let (left, right) = match strip.shown() {
            true => (tab as f32 * strip.width, (tab + 1) as f32 * strip.width),
            false => {
                let w = (200.0 * d)
                    .round()
                    .min(self.size.0 as f32 - 6.0 * self.titlebar.button_width)
                    .max(0.0);
                ((self.size.0 as f32 - w) / 2.0, (self.size.0 as f32 + w) / 2.0)
            }
        };
        let top = ((strip.height - h) / 2.0).round();
        [(left + inset).round(), top, (right - inset).round(), top + h]
    }

    /// The field with the name, all selected as it starts, and the caret after it; under the tabs, a strip that says
    /// what the keys do.
    unsafe fn draw_rename(&self, r: &Rename, strip: tabs::Layout) {
        let (d, f, width) = (self.dpi as f32 / 96.0, &self.chrome_formats[5], self.size.0 as f32);
        let [l, t, right, b] = self.rename_field(r.tab, strip);
        let (line, pad, mid) = (d.round(), (6.0 * d).round(), ((t + b) / 2.0).round());
        let (room, wide) = ((right - l - 2.0 * pad - line).max(0.0), self.measure(r.text, f));
        // A name too long for the field shows its end, where the caret is.
        let x = l + pad - (wide - room).max(0.0);
        let caret = x + wide;
        let white = |a| D2D1_COLOR_F { a, ..color([255; 3]) };
        let hint = "Enter keeps it · Esc cancels · empty gives back the shell's title";
        let (bar, h) = (self.titlebar.height, (28.0 * d).round());
        let hint_x = (l + pad).min(width - self.measure(hint, f) - pad).max(pad);
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            self.fill([l, t, right, b], color(FIND_FIELD));
            self.fill([l, b - 2.0 * line, right, b], color(PROGRESS));
            self.d2d.PushAxisAlignedClip(
                &D2D_RECT_F {
                    left: l + pad,
                    top: t,
                    right: right - pad,
                    bottom: b,
                },
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            if r.fresh && !r.text.is_empty() {
                self.fill([x, mid - 8.0 * d, caret, mid + 8.0 * d], color(TEXT_SELECTED));
            }
            self.text(r.text, f, [x, t, caret + line, b - 2.0 * line], white(1.0));
            self.fill([caret, mid - 8.0 * d, caret + line, mid + 8.0 * d], white(1.0));
            self.d2d.PopAxisAlignedClip();
            self.fill([0.0, bar, width, bar + h], color(PANEL));
            self.fill([0.0, bar, width, bar + line], color(PANEL_EDGE));
            self.text(hint, f, [hint_x, bar + line, width, bar + h], white(0.75));
        }
    }

    /// Under a hovered tab with a name given it: the name and the shell's own title, so a name that stops changing
    /// doesn't look broken.
    unsafe fn draw_shell_title(&self, tab: &Tab, shell: &str, left: f32, strip: tabs::Layout) {
        let (d, f, width) = (self.dpi as f32 / 96.0, &self.chrome_formats[5], self.size.0 as f32);
        let words = format!("{} · shell title: {}", tab.title, shell);
        let (pad, h) = ((10.0 * d).round(), (28.0 * d).round());
        let w = (self.measure(&words, f) + 2.0 * pad).min(width).round();
        let x = (left + (36.0 * d).round()).min(width - w).max(0.0);
        let top = strip.height + (6.0 * d).round();
        // SAFETY: between BeginDraw and EndDraw.
        unsafe {
            self.fill([x, top, x + w, top + h], color(PANEL));
            self.outline([x, top, x + w, top + h], 0.0, d.round(), color(PANEL_EDGE));
            self.text(
                &words,
                &self.chrome_formats[8],
                [x + pad, top, x + w - pad, top + h],
                D2D1_COLOR_F {
                    a: 0.9,
                    ..color([255; 3])
                },
            );
        }
    }

    /// The activity line: its left, middle and right parts, or with `when-needed` only Needs you. Needs
    /// you, as on mock, is laid out first: each entry its tab's icon, name and why, most urgent first; those
    /// that don't fit behind "+N more"; then the × that dismisses them all; the hovered entry lit. The other items take
    /// what is left, each at most a quarter of the line, in order while they fit.
    unsafe fn draw_activity(&self, line: &Line, lit: Option<usize>) -> Result<()> {
        let layout = self.activity_layout();
        let below = [0.0, self.titlebar.height, self.size.0 as f32, self.size.1 as f32];
        let ([left, top, right, bottom], _) = layout.split(below, self.config.activity_line_top);
        let at = |l, r| D2D_RECT_F {
            left: l,
            top,
            right: r,
            bottom,
        };
        let text_rgb = self.config.activity_line_text_color.unwrap_or([255, 255, 255]);
        let white = |a| D2D1_COLOR_F { a, ..color(text_rgb) };
        let rule_color = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.2,
        };
        let f = &self.chrome_formats;
        let text = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let only = [vec![Part::NeedsYou], Vec::new(), Vec::new()];
        let parts = if self.config.activity_line_show == Show::Always {
            line.parts
        } else {
            &only
        };
        // SAFETY: between BeginDraw and EndDraw on the back buffer.
        unsafe {
            let width = |s: &[u16], format: &IDWriteTextFormat| -> Result<f32> {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                self.dwrite
                    .CreateTextLayout(s, format, f32::MAX, layout.height)?
                    .GetMetrics(&mut metrics)?;
                Ok(metrics.widthIncludingTrailingWhitespace)
            };
            let draw = |s: &[u16], format: &IDWriteTextFormat, l: f32, r: f32| {
                self.d2d.DrawText(
                    s,
                    format,
                    &at(l, r),
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    Default::default(),
                )
            };
            self.brush.SetColor(&color(TAB_BAR));
            self.d2d.FillRectangle(&at(left, right), &self.brush);
            // The edge toward the terminal.
            let edge = if self.config.activity_line_top {
                bottom - 1.0
            } else {
                top
            };
            self.brush.SetColor(&color(PANEL_EDGE));
            self.d2d.FillRectangle(
                &D2D_RECT_F {
                    left,
                    top: edge,
                    right,
                    bottom: edge + 1.0,
                },
                &self.brush,
            );
            let centre = ((top + bottom) / 2.0).round();
            let rule = |x: f32| {
                self.brush.SetColor(&rule_color);
                let half = layout.rule / 2.0;
                self.d2d.FillRectangle(
                    &D2D_RECT_F {
                        left: x,
                        top: centre - half,
                        right: x + 1.0,
                        bottom: centre + half,
                    },
                    &self.brush,
                );
            };
            let room = right - left - 2.0 * layout.inset;
            let apart = 2.0 * layout.pad;
            // Stop measuring once past `room` so 256 untrusted OSC 7501 records don't create 512+ TextLayouts/frame.
            let mut entries = Vec::new();
            let mut measured = 0.0;
            for item in &line.items {
                let (name, says) = (text(item.name), text(&item.says));
                let (n, s) = (width(&name, &f[17])?, width(&says, &f[18])?);
                let w = 2.0 * layout.pad + layout.icon + 2.0 * layout.near + n + s + 1.0;
                entries.push((name, says, n, w));
                measured += w;
                if measured > room {
                    break;
                }
            }
            let more = |n: usize| text(&format!("+{n} more"));
            let more_width = width(&more(line.items.len()), &f[17])? + 2.0 * layout.pad;
            let widths: Vec<f32> = entries.iter().map(|e| e.3).collect();
            // Every other item: an icon, then its words, each run in its colour and at most a quarter of the line.
            enum Icon {
                State(State),
                Key(D2D1_COLOR_F),
            }
            enum Piece {
                NeedsYou,
                Item(Option<Icon>, Vec<(Vec<u16>, f32, D2D1_COLOR_F)>, Option<activity::Spot>),
            }
            let dim = white(0.75);
            let item = |icon, runs: Vec<(String, D2D1_COLOR_F)>, spot| -> Result<Piece> {
                let runs = runs
                    .into_iter()
                    .map(|(s, c)| {
                        let s = text(&s);
                        let w = width(&s, &f[17])?.min(room / 4.0);
                        Ok((s, w, c))
                    })
                    .collect::<Result<_>>()?;
                Ok(Piece::Item(icon, runs, spot))
            };
            let front = &line.front;
            let mut pieces: [Vec<(Piece, f32)>; 3] = Default::default();
            for (pieces, part) in pieces.iter_mut().zip(parts) {
                for part in part {
                    let piece = match part {
                        Part::NeedsYou if !line.items.is_empty() => {
                            pieces.push((Piece::NeedsYou, 0.0));
                            continue;
                        }
                        Part::NeedsYou => continue,
                        Part::Notice => match line.notice {
                            Some((tab, title, body)) => item(
                                Some(Icon::State(State::Notice(1))),
                                vec![
                                    (format!("{} · ", tab + 1), white(0.6)),
                                    (
                                        if title.is_empty() {
                                            String::new()
                                        } else {
                                            format!("{title}  ")
                                        },
                                        white(1.0),
                                    ),
                                    (body.into(), dim),
                                ],
                                Some(activity::Spot::Tab(tab)),
                            )?,
                            None => continue,
                        },
                        Part::Progress => match front.progress {
                            Some(p) => item(
                                Some(Icon::State(if p.error {
                                    State::Error(p.percent)
                                } else {
                                    State::Running(p.percent)
                                })),
                                vec![(p.percent.map_or("working".into(), |p| format!("{p}%")), dim)],
                                None,
                            )?,
                            None if !front.working.is_empty() => {
                                // Named working sessions (OSC 7501): dot-separated within half the bar, "+N" for the rest.
                                let measure = |s: &str| width(&text(s), &f[17]).map(|w| w.min(room / 4.0));
                                let plus = |n: usize| if n == 0 { String::new() } else { format!(" +{n}") };
                                let count = front.working.len();
                                let (mut runs, mut used) = (vec![], 0.0);
                                for (i, name) in front.working.iter().enumerate() {
                                    let sep = if i == 0 { "" } else { " · " };
                                    let next = used + measure(sep)? + measure(name)?;
                                    if i > 0 && next + measure(&plus(count - i - 1))? > room / 2.0 {
                                        break;
                                    }
                                    runs.extend([(sep.into(), dim), (name.clone(), white(1.0))]);
                                    used = next;
                                }
                                let shown = runs.len() / 2;
                                if count > shown {
                                    runs.push((plus(count - shown), dim));
                                }
                                item(Some(Icon::State(State::Running(None))), runs, None)?
                            }
                            None => continue,
                        },
                        Part::LastCommand => match front.last {
                            Some(last) => {
                                let (exit, took) = marks::ended(last);
                                let failed = exit.is_some();
                                item(
                                    Some(Icon::State(if failed { State::Failed } else { State::Done })),
                                    vec![
                                        (last.command.clone(), dim),
                                        // pwsh without PSReadLine sends no command line.
                                        (if last.command.is_empty() { "" } else { " · " }.into(), dim),
                                        match exit {
                                            Some(exit) => (exit, color(marks::FAILED)),
                                            None => (took, dim),
                                        },
                                    ],
                                    None,
                                )?
                            }
                            None => continue,
                        },
                        Part::Keys => match front.keys {
                            Some(keys) if keys.count == 0 => {
                                let yellow = color(NO_KEYS);
                                item(Some(Icon::Key(yellow)), vec![("no ssh keys".into(), yellow)], None)?
                            }
                            Some(keys) => {
                                // Every name in turn while the item stays within half the line; the rest as "+N".
                                let measure = |s: &str| width(&text(s), &f[17]).map(|w| w.min(room / 4.0));
                                let plus = |n: usize| if n == 0 { String::new() } else { format!(" +{n}") };
                                let count = (keys.count as usize).max(keys.names.len());
                                let (mut runs, mut used) = (vec![], 0.0);
                                for (i, name) in keys.names.iter().enumerate() {
                                    let sep = if i == 0 { "" } else { " · " };
                                    let next = used + measure(sep)? + measure(name)?;
                                    if i > 0 && next + measure(&plus(count - i - 1))? > room / 2.0 {
                                        break;
                                    }
                                    runs.extend([(sep.into(), dim), (name.clone(), white(1.0))]);
                                    used = next;
                                }
                                let shown = runs.len() / 2;
                                runs.push(match shown {
                                    // Names that all cleaned away: only how many.
                                    0 => (format!("{count} ssh keys"), dim),
                                    _ => (plus(count - shown), dim),
                                });
                                item(Some(Icon::Key(dim)), runs, Some(activity::Spot::Keys))?
                            }
                            None => continue,
                        },
                        part => match front.says(part) {
                            Some(words) => item(None, vec![(words, dim)], None)?,
                            None => continue,
                        },
                    };
                    let Piece::Item(icon, runs, _) = &piece else {
                        unreachable!()
                    };
                    let w = runs.iter().map(|r| r.1).sum::<f32>()
                        + if icon.is_some() { layout.icon + layout.near } else { 0.0 };
                    pieces.push((piece, w));
                }
            }
            // Needs you takes what the rest leave, down to its first icon, "+N more" and ×, which nothing can hide;
            // then the rest go in order while they fit, skipping any that don't. Alone, its × is at
            // the line's end. Each entry's width holds its rule.
            let others: f32 = pieces
                .iter()
                .flatten()
                .filter(|p| !matches!(p.0, Piece::NeedsYou))
                .map(|p| p.1 + apart)
                .sum();
            let least = 2.0 * layout.pad + layout.icon + more_width + layout.height;
            let needs_room = (room - others).max(least).min(room);
            let shown = activity::Layout::fit(needs_room - layout.height, &widths, line.items.len(), more_width);
            let needs_width = if parts == &only {
                room
            } else {
                (widths[..shown].iter().sum::<f32>()
                    + if shown < line.items.len() { more_width } else { 0.0 }
                    + layout.height)
                    .min(needs_room)
            };
            let mut left_room = room - if line.items.is_empty() { 0.0 } else { needs_width };
            for part in &mut pieces {
                part.retain_mut(|(piece, w)| match piece {
                    Piece::NeedsYou => {
                        *w = needs_width;
                        true
                    }
                    _ if *w + apart <= left_room => {
                        left_room -= *w + apart;
                        true
                    }
                    _ => false,
                });
            }
            let widths = pieces.each_ref().map(|p| p.iter().map(|p| p.1).collect::<Vec<_>>());
            let starts = layout.arrange(
                left + layout.inset,
                right - layout.inset,
                [&widths[0], &widths[1], &widths[2]],
            );
            let mut spots = Vec::new();
            for (part, starts) in pieces.iter().zip(&starts) {
                for (k, ((piece, w), &start)) in part.iter().zip(starts).enumerate() {
                    if k > 0 {
                        rule((start - layout.pad).round());
                    }
                    let limit = start + w;
                    self.d2d
                        .PushAxisAlignedClip(&at(start, limit), D2D1_ANTIALIAS_MODE_ALIASED);
                    match piece {
                        Piece::NeedsYou => {
                            let end = limit - layout.height;
                            let stop = end - if shown < line.items.len() { more_width } else { 0.0 };
                            let mut x = start;
                            for (i, (item, (name, says, name_width, w))) in
                                line.items.iter().zip(&entries).take(shown).enumerate()
                            {
                                // The first, cut short, keeps at least its icon.
                                let to = (x + w).min(stop).max(x + layout.pad + layout.icon);
                                if i > 0 {
                                    rule(x);
                                    x += 1.0;
                                }
                                let spot = item.spot;
                                let hovered = item.actionable
                                    && (line.lit == Some(spot)
                                        || (matches!(spot, activity::Spot::Tab(_)) && lit == Some(item.tab)));
                                if hovered {
                                    self.brush.SetColor(&color(TAB_HOVERED));
                                    self.d2d.FillRectangle(&at(x, to), &self.brush);
                                }
                                let from = x;
                                x += layout.pad;
                                self.state_icon(item.state, [x, top, x + layout.icon, bottom]);
                                x += layout.icon + layout.near;
                                let words_end = to - layout.pad;
                                self.brush.SetColor(&white(1.0));
                                draw(name, &f[17], x, (x + name_width).min(words_end).max(x));
                                x += name_width + layout.near;
                                // Why, in its state's colour, ending in "…" when cut short.
                                self.brush.SetColor(&color(tint(item.state)));
                                draw(says, &f[18], x, words_end.max(x));
                                if item.actionable {
                                    spots.push(([from, top, to, bottom], spot));
                                }
                                x = to;
                            }
                            if shown < line.items.len() {
                                if line.lit == Some(activity::Spot::More(shown)) {
                                    self.brush.SetColor(&color(TAB_HOVERED));
                                    self.d2d.FillRectangle(&at(stop, end), &self.brush);
                                }
                                self.brush.SetColor(&white(0.75));
                                draw(&more(line.items.len() - shown), &f[17], stop + layout.pad, end);
                                spots.push(([stop, top, end, bottom], activity::Spot::More(shown)));
                            }
                            rule(end);
                            if line.lit == Some(activity::Spot::Clear) {
                                self.brush.SetColor(&color(TAB_HOVERED));
                                self.d2d.FillRectangle(&at(end + 1.0, limit), &self.brush);
                            }
                            self.brush.SetColor(&white(1.0));
                            draw(&['\u{E8BB}' as u16], &f[1], end, limit);
                            spots.push(([end, top, limit, bottom], activity::Spot::Clear));
                        }
                        Piece::Item(icon, runs, spot) => {
                            let mut x = start;
                            match icon {
                                Some(Icon::State(state)) => self.state_icon(*state, [x, top, x + layout.icon, bottom]),
                                // Segoe's key.
                                Some(Icon::Key(tint)) => {
                                    self.brush.SetColor(tint);
                                    draw(&['\u{E8D7}' as u16], &f[1], x, x + layout.icon);
                                }
                                None => {}
                            }
                            if icon.is_some() {
                                x += layout.icon + layout.near;
                            }
                            // Each run its own, so a name in a right-to-left script can't move what is around it.
                            for (words, w, tint) in runs {
                                self.brush.SetColor(tint);
                                draw(words, &f[17], x, x + w);
                                x += w;
                            }
                            if let Some(spot) = spot {
                                spots.push(([start, top, limit, bottom], *spot));
                            }
                        }
                    }
                    self.d2d.PopAxisAlignedClip();
                }
            }
            *self.activity_spots.borrow_mut() = spots;
            Ok(())
        }
    }

    /// A state's icon in its colour, centred in `at`: Segoe's glyph, or drawn as on the mock: a still ring for a running
    /// job (its meter shows it moving, so nothing needs a timer), and a ring round a dot for a program that needs you.
    unsafe fn state_icon(&self, state: State, [left, top, right, bottom]: [f32; 4]) {
        let glyph = match state {
            State::Notice(_) => Some('\u{EA8F}'),
            State::Bell(_) => Some('\u{E7ED}'),
            State::Failed => Some('\u{E711}'),
            State::Error(_) => Some('\u{E7BA}'),
            State::Done => Some('\u{E73E}'),
            State::Blocked | State::Running(_) => None,
        };
        let (x, y, size) = ((left + right) / 2.0, ((top + bottom) / 2.0).round(), right - left);
        let circle = |r: f32| D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x - r,
                top: y - r,
                right: x + r,
                bottom: y + r,
            },
            radiusX: r,
            radiusY: r,
        };
        // SAFETY: between BeginDraw and EndDraw, with a live format and brush.
        unsafe {
            self.brush.SetColor(&color(tint(state)));
            if let Some(glyph) = glyph {
                let at = D2D_RECT_F {
                    left,
                    top,
                    right,
                    bottom,
                };
                let options = D2D1_DRAW_TEXT_OPTIONS_CLIP;
                self.d2d.DrawText(
                    &[glyph as u16],
                    &self.chrome_formats[1],
                    &at,
                    &self.brush,
                    options,
                    Default::default(),
                );
                return;
            }
            let stroke = 1.4 * self.dpi as f32 / 96.0;
            self.d2d
                .DrawRoundedRectangle(&circle((size * 0.38).round()), &self.brush, stroke, None);
            if state == State::Blocked {
                self.d2d.FillRoundedRectangle(&circle(size * 0.16), &self.brush);
            }
        }
    }

    /// The tab strip: each tab with its title centred, the shown one in the terminal's background, the hovered one
    /// lighter with its ×, one with something waiting with its icon from the activity line before its title, and
    /// progress along its foot; then the +.
    unsafe fn draw_tabs(
        &self,
        background: Rgb,
        chrome: Chrome,
        tabs: &[Tab],
        strip: tabs::Layout,
        rename: Option<&Rename>,
        tab_drag: Option<tabs::Drag>,
    ) {
        let white = |a| D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a,
        };
        let rect = |[left, top, right, bottom]: [f32; 4]| D2D_RECT_F {
            left,
            top,
            right,
            bottom,
        };
        let scale = self.dpi as f32 / 96.0;
        let dips = scale.round();
        let icon = |c: char, at: [f32; 4]| {
            // SAFETY: between BeginDraw and EndDraw, with a live format and brush.
            unsafe {
                self.d2d.DrawText(
                    &[c as u16],
                    &self.chrome_formats[1],
                    &rect(at),
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    Default::default(),
                )
            }
        };
        let draw_one = |i: usize, tab: &Tab, left: f32, right: f32, dragging: bool| {
            let active = i == chrome.active;
            let hovered = !dragging && tab_drag.is_none() && chrome.tab == Some(i);
            let lit = hovered || (tab_drag.is_none() && chrome.lit == Some(i));
            // Its field takes the title's place.
            let editing = rename.is_some_and(|r| r.tab == i);
            // SAFETY: between BeginDraw and EndDraw on the back buffer.
            unsafe {
                if active || lit || dragging {
                    self.brush
                        .SetColor(&color(if active || dragging { background } else { TAB_HOVERED }));
                    self.d2d
                        .FillRectangle(&rect([left, 0.0, right, strip.height]), &self.brush);
                }
                if active || dragging {
                    self.brush.SetColor(&color(PROGRESS));
                    self.d2d
                        .FillRectangle(&rect([left, 0.0, right - dips, (2.0 * scale).round()]), &self.brush);
                }
                self.brush.SetColor(&color(TAB_EDGE));
                if dragging {
                    self.d2d
                        .FillRectangle(&rect([left, 0.0, left + dips, strip.height]), &self.brush);
                }
                self.d2d
                    .FillRectangle(&rect([right - dips, 0.0, right, strip.height]), &self.brush);
                let pad = if hovered { strip.hovered_pad } else { strip.pad };
                let (mut text_left, mut text_right) = (left + pad, right - pad);
                let text = title(tab.title);
                if let Some(state) = tab.state.filter(|_| !editing) {
                    // The icon and the title centred together, as on the mock: an 11 DIP icon, then 6 DIPs.
                    let (bell, gap) = ((11.0 * scale).round(), (6.0 * scale).round());
                    let room = (text_right - text_left - bell - gap).max(0.0);
                    // Measured in the room it has: an unbounded layout of centred text measures about 0 wide.
                    let width = self
                        .dwrite
                        .CreateTextLayout(&text, &self.chrome_formats[16], room, strip.height)
                        .and_then(|layout| {
                            let mut metrics = DWRITE_TEXT_METRICS::default();
                            layout
                                .GetMetrics(&mut metrics)
                                .map(|_| metrics.widthIncludingTrailingWhitespace)
                        })
                        .map_or(room, |w| w.min(room));
                    let start = (text_left + (room - width) / 2.0).round();
                    self.state_icon(state, [start, 0.0, start + bell, strip.height]);
                    text_left = start + bell + gap;
                    // Exactly the title's width: the format centres it.
                    text_right = text_left + width;
                }
                let ink = |a| {
                    if let Some(c) = self.config.tab_bar_text_color {
                        D2D1_COLOR_F { a, ..color(c) }
                    } else if (active || dragging) && tabs::dark_ink_on(background) {
                        D2D1_COLOR_F {
                            r: 0x1F as f32 / 255.0,
                            g: 0x23 as f32 / 255.0,
                            b: 0x28 as f32 / 255.0,
                            a,
                        }
                    } else {
                        white(a)
                    }
                };
                self.brush.SetColor(&ink(match (active || dragging, lit) {
                    (true, _) => 1.0,
                    _ if tab.state.is_some_and(|s| !matches!(s, State::Running(_))) => 1.0,
                    (false, true) => 0.75,
                    _ => 0.6,
                }));
                if !editing {
                    self.d2d.DrawText(
                        &text,
                        &self.chrome_formats[16],
                        &rect([text_left, 0.0, text_right, strip.height]),
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        Default::default(),
                    );
                }
                if let Some(progress) = tab.progress
                    && (progress.percent.is_some() || progress.error)
                {
                    let share = progress.percent.map_or(1.0, |p| f32::from(p.min(100)) / 100.0);
                    let top = strip.height - (2.0 * scale).round();
                    self.brush
                        .SetColor(&color(if progress.error { PROGRESS_ERROR } else { PROGRESS }));
                    self.d2d.FillRectangle(
                        &rect([left, top, left + (right - left) * share, strip.height]),
                        &self.brush,
                    );
                }
                if let Some(shell) = tab.shell.filter(|_| hovered && rename.is_none()) {
                    self.draw_shell_title(tab, shell, left, strip);
                }
                if hovered {
                    let close = strip.close_rect(i);
                    self.brush.SetColor(&ink(0.1));
                    self.d2d.FillRectangle(&rect(close), &self.brush);
                    self.brush.SetColor(&ink(1.0));
                    icon('\u{E8BB}', close);
                }
            }
        };
        // SAFETY: between BeginDraw and EndDraw on the back buffer.
        unsafe {
            for (i, tab) in tabs.iter().enumerate() {
                if tab_drag.is_some_and(|d| d.tab == i) {
                    continue;
                }
                draw_one(i, tab, i as f32 * strip.width, (i + 1) as f32 * strip.width, false);
            }
            let end = tabs.len() as f32 * strip.width;
            let plus = end + strip.plus;
            if chrome.menu {
                self.brush.SetColor(&white(0.1));
                self.d2d
                    .FillRectangle(&rect([end, 0.0, plus + strip.menu, strip.height]), &self.brush);
            }
            self.brush.SetColor(&white(0.7));
            icon('\u{E710}', [end, 0.0, plus, strip.height]);
            if strip.menu > 0.0 {
                icon('\u{E70D}', [plus, 0.0, plus + strip.menu, strip.height]);
            }
            // Drawn last so the dragged tab glides cleanly over its neighbours.
            if let Some(d) = tab_drag
                && let Some(tab) = tabs.get(d.tab)
            {
                draw_one(d.tab, tab, d.left, d.left + strip.width, true);
            }
        }
    }

    /// The frame's quads: backgrounds, the block cursor, glyphs, decorations, other cursors. `None` if the atlas is
    /// full.
    /// `skip_unfit` leaves out glyphs that don't fit instead of giving up.
    fn quads(
        &mut self,
        k: usize,
        face: usize,
        frame: &Frame,
        cursor: Option<Cursor>,
        cursor_text: Option<Rgb>,
        skip_unfit: bool,
    ) -> Result<Option<(Vec<Quad>, Vec<Quad>)>> {
        self.rows[k].truncate(frame.lines.len());
        let cap = frame.lines.len().saturating_mul(frame.cols as usize);
        let (mut backgrounds, mut out) = (Vec::with_capacity(cap / 4), Vec::with_capacity(cap));
        let mut cursor_quads = Vec::new();
        for (y, line) in frame.lines.iter().enumerate() {
            let hit = self.rows[k].get(y).is_some_and(|(row, ..)| Arc::ptr_eq(row, line));
            if !hit {
                let Some((quads, split)) = self.row(face, y, line, frame.background, skip_unfit)? else {
                    return Ok(None);
                };
                let entry = (line.clone(), quads, split);
                if y < self.rows[k].len() {
                    self.rows[k][y] = entry;
                } else {
                    self.rows[k].push(entry);
                }
            }
            let (_, quads, split) = &self.rows[k][y];
            backgrounds.extend_from_slice(&quads[..*split]);
            out.extend_from_slice(&quads[*split..]);
        }
        if let Some(c) = cursor
            && let Some(cell) = frame.lines.get(c.y as usize).and_then(|l| l.get(c.x as usize))
        {
            let m = self.faces[face].metrics;
            let (x, y) = (c.x as f32 * m.cell.0, c.y as f32 * m.cell.1);
            let width = m.cell.0 * if cell.wide { 2.0 } else { 1.0 };
            let colour = c.color.unwrap_or(cell.fg);
            let line = m.thickness.max(1.0);
            match c.style {
                CursorStyle::Block => {
                    cursor_quads.push(solid([x, y, width, m.cell.1], colour));
                    let text = cursor_text.unwrap_or(cell.bg);
                    if let Some(quads) = sprite_quads(&cell.text, x, y, m, text) {
                        cursor_quads.extend(quads);
                    } else if !cell.text.is_empty() {
                        match self.glyph(face, cell, text, None)? {
                            Some((glyph, _)) => cursor_quads.push(glyph_quad(x, y, width, m.cell.1, glyph)),
                            None if skip_unfit => {}
                            None => return Ok(None),
                        }
                    }
                }
                CursorStyle::Bar => cursor_quads.push(solid([x, y, (2.0 * line).max(2.0), m.cell.1], colour)),
                CursorStyle::Underline => {
                    cursor_quads.push(solid([x, y + m.cell.1 - 2.0 * line, width, 2.0 * line], colour))
                }
                CursorStyle::Hollow => cursor_quads.extend([
                    solid([x, y, width, line], colour),
                    solid([x, y + m.cell.1 - line, width, line], colour),
                    solid([x, y, line, m.cell.1], colour),
                    solid([x + width - line, y, line, m.cell.1], colour),
                ]),
            }
        }
        out.extend(cursor_quads);
        Ok(Some((backgrounds, out)))
    }

    /// One row's quads, backgrounds first, then glyphs and decorations, and how many are backgrounds. `None` if the
    /// atlas is full.
    fn row(
        &mut self,
        face: usize,
        y: usize,
        line: &[Cell],
        background: Rgb,
        skip_unfit: bool,
    ) -> Result<Option<(Vec<Quad>, usize)>> {
        let m = self.faces[face].metrics;
        let top = y as f32 * m.cell.1;
        let mut quads: Vec<Quad> = line
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.bg != background)
            .map(|(x, cell)| solid([x as f32 * m.cell.0, top, m.cell.0, m.cell.1], cell.bg))
            .collect();
        let backgrounds = quads.len();
        let shaped = self.faces[face].shaper.shape(line)?;
        for (x, cell) in line.iter().enumerate() {
            let left = x as f32 * m.cell.0;
            let width = m.cell.0 * if cell.wide { 2.0 } else { 1.0 };
            if let Some(sprite) = sprite_quads(&cell.text, left, top, m, cell.fg) {
                quads.extend(sprite);
            } else if !cell.text.is_empty() && cell.text != " " {
                match self.glyph(face, cell, cell.fg, shaped[x])? {
                    Some((glyph, reach)) => quads.push(glyph_quad(left - reach, top, width + reach, m.cell.1, glyph)),
                    None if skip_unfit => {}
                    None => return Ok(None),
                }
            }
            let line_height = m.thickness.max(1.0);
            if cell.underline {
                quads.push(solid([left, top + m.underline, width, line_height], cell.fg));
            }
            if cell.strikethrough {
                quads.push(solid([left, top + m.strikethrough, width, line_height], cell.fg));
            }
        }
        Ok(Some((quads, backgrounds)))
    }

    /// The atlas position of `cell` drawn in `colour`, as the shaped `glyph` or else from its text, rasterizing it on
    /// first use, and how many pixels the drawing reaches left of the cell. `None` if the atlas is full.
    fn glyph(&mut self, face: usize, cell: &Cell, colour: Rgb, glyph: Option<u16>) -> Result<Option<([f32; 2], f32)>> {
        let m = self.faces[face].metrics;
        // When a glyph index is already resolved (shaped / ASCII LUT), skip cloning `cell.text`.
        let key = GlyphKey {
            face: std::rc::Rc::as_ptr(&self.faces[face]) as usize,
            size: m.size.to_bits(),
            text: if glyph.is_some() {
                String::new()
            } else {
                cell.text.clone()
            },
            color: colour,
            bold: cell.bold,
            italic: cell.italic,
            wide: cell.wide,
            glyph,
        };
        if let Some(&found) = self.glyphs.get(&key) {
            return Ok(Some(found));
        }
        let face = &self.faces[face];
        let (cw, ch) = (m.cell.0 as u32, m.cell.1 as u32);
        let style = key.bold as usize + 2 * key.italic as usize;
        let reach = match key.glyph {
            Some(index) => face.shaper.overhang(style, index, m.size, cw as f32)?,
            None => 0,
        };
        let (font, format) = (face.shaper.faces[style].clone(), face.formats[style].clone());
        // A slot holds every cell the drawing covers, in an atlas row of its own cell height; a new row starts when
        // the height changes (another profile's size) or the row is full.
        let width = reach.saturating_add(if key.wide { 2 } else { 1 }).saturating_mul(cw);
        let [mut x, mut y, height] = self.shelf;
        if x + width > ATLAS_SIZE || height != ch {
            (x, y) = (0, y + height);
        }
        // A huge font at a high scale: a drawing wider or taller than the atlas can't be kept (fonts() warns).
        if width > ATLAS_SIZE || y + ch > ATLAS_SIZE {
            return Ok(None);
        }
        self.shelf = [x + width, y, ch];
        let uv = [x as f32, y as f32];
        let rect = D2D_RECT_F {
            left: uv[0],
            top: uv[1],
            right: uv[0] + width as f32,
            bottom: uv[1] + ch as f32,
        };
        // SAFETY: drawing into the atlas bitmap between BeginDraw and the EndDraw in `draw`.
        unsafe {
            if !self.drawing_glyphs {
                self.d2d.BeginDraw();
                self.drawing_glyphs = true;
            }
            self.brush.SetColor(&color(colour));
            self.d2d.PushAxisAlignedClip(&rect, D2D1_ANTIALIAS_MODE_ALIASED);
            self.d2d.Clear(Some(&D2D1_COLOR_F::default()));
            if let Some(index) = key.glyph {
                let (advance, offset) = (cw as f32, DWRITE_GLYPH_OFFSET::default());
                let run = DWRITE_GLYPH_RUN {
                    fontFace: ManuallyDrop::new(Some(font)),
                    fontEmSize: m.size,
                    glyphCount: 1,
                    glyphIndices: &index,
                    glyphAdvances: &advance,
                    glyphOffsets: &offset,
                    ..Default::default()
                };
                // The origin is a `Vector2` from the windows-numerics crate, which `windows` doesn't re-export: two
                // f32s, x then y.
                #[expect(
                    clippy::missing_transmute_annotations,
                    reason = "Vector2 can't be named without the crate"
                )]
                self.d2d.DrawGlyphRun(
                    std::mem::transmute::<[f32; 2], _>([uv[0] + (reach * cw) as f32, uv[1] + m.baseline]),
                    &run,
                    None,
                    &self.brush,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                drop(ManuallyDrop::into_inner(run.fontFace));
            } else {
                let text: Vec<u16> = key.text.encode_utf16().collect();
                self.d2d.DrawText(
                    &text,
                    &format,
                    &rect,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    Default::default(),
                );
            }
            self.d2d.PopAxisAlignedClip();
        }
        let found = (uv, (reach * cw) as f32);
        self.glyphs.insert(key, found);
        Ok(Some(found))
    }

    fn clear_glyphs(&mut self) {
        self.glyphs.clear();
        self.shelf = [0; 3];
        self.rows.clear();
    }

    /// Copies `quads` into the instance buffer, growing it as needed.
    fn upload(&mut self, quads: &[Quad]) -> Result<()> {
        if self.quads.as_ref().is_none_or(|q| q.2 < quads.len()) {
            let capacity = quads.len().next_power_of_two().max(1024);
            let byte_width = capacity
                .checked_mul(size_of::<Quad>())
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY))?;
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: byte_width,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
                StructureByteStride: size_of::<Quad>() as u32,
            };
            let (mut buffer, mut view) = (None, None);
            // SAFETY: a valid structured-buffer description; the view covers the whole buffer.
            unsafe {
                self.device.CreateBuffer(&desc, None, Some(&mut buffer))?;
                self.device
                    .CreateShaderResourceView(buffer.as_ref().unwrap(), None, Some(&mut view))?;
            }
            self.quads = Some((buffer.unwrap(), view.unwrap(), capacity));
        }
        let buffer = &self.quads.as_ref().unwrap().0;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the buffer holds at least `quads.len()` quads; WRITE_DISCARD gives us the whole buffer.
        unsafe {
            self.context
                .Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
            std::ptr::copy_nonoverlapping(quads.as_ptr(), mapped.pData.cast(), quads.len());
            self.context.Unmap(buffer, 0);
        }
        Ok(())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        // SAFETY: the waitable object is ours to close.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.waitable) };
    }
}

/// The faces for the defaults and each profile, in the config's order, and the fonts' warnings, each once.
/// Builds the embedded+system DirectWrite font collection once and shares `Face`s across profiles with identical font
/// settings.
fn faces(dwrite: &IDWriteFactory5, dpi: u32, config: &Config) -> Result<(Vec<std::rc::Rc<Face>>, Vec<String>)> {
    let dir = std::env::current_exe()
        .map_err(|e| windows::core::Error::new(E_FAIL, format!("the exe's path: {e}")))?
        .with_file_name("fonts");
    // SAFETY: DirectWrite calls with valid arguments.
    let collection = unsafe {
        let builder = dwrite.CreateFontSetBuilder()?;
        for name in FONT_FILES {
            let path = dir.join(name);
            let file = dwrite
                .CreateFontFileReference(&HSTRING::from(path.as_os_str()), None)
                .map_err(|e| {
                    windows::core::Error::new(e.code(), format!("font {}: {}", path.display(), e.message()))
                })?;
            builder.AddFontFile(&file)?;
        }
        // The shipped fonts first, so ours is the JetBrains Mono found, then the installed ones.
        builder.AddFontSet(&dwrite.GetSystemFontSet()?)?;
        dwrite.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?
    };
    type FontKey = (Vec<String>, u32, u32, u32, u32, u32);
    let mut warnings = Vec::new();
    let mut cache: Vec<(FontKey, std::rc::Rc<Face>)> = Vec::new();
    let faces = std::iter::once(config)
        .chain(config.profiles.iter().map(|p| &p.config))
        .map(|c| {
            let key = (
                c.font_family.clone(),
                c.font_size.to_bits(),
                c.window_padding_x.0.to_bits(),
                c.window_padding_x.1.to_bits(),
                c.window_padding_y.0.to_bits(),
                c.window_padding_y.1.to_bits(),
            );
            if let Some((_, existing)) = cache.iter().find(|(k, _)| *k == key) {
                return Ok(existing.clone());
            }
            let (face, said) = fonts(dwrite, &collection, &dir, dpi, c)?;
            said.into_iter().for_each(|w| {
                if !warnings.contains(&w) {
                    warnings.push(w)
                }
            });
            let face = std::rc::Rc::new(face);
            cache.push((key, face.clone()));
            Ok(face)
        })
        .collect::<Result<_>>()?;
    Ok((faces, warnings))
}

/// The config's font (the first of its families that is installed or shipped, else JetBrains Mono): its metrics at
/// `dpi`, its four text formats, with Nerd Fonts' icons ahead of the system fallback, the shaper for its faces, and a
/// warning for each family named before it that isn't there.
fn fonts(
    dwrite: &IDWriteFactory5,
    fonts: &windows::Win32::Graphics::DirectWrite::IDWriteFontCollection1,
    dir: &std::path::Path,
    dpi: u32,
    config: &Config,
) -> Result<(Face, Vec<String>)> {
    let dips = dpi as f32 / 96.0;
    let px = config.font_size * dips;
    // SAFETY: DirectWrite calls with valid arguments.
    unsafe {
        let find = |name: &str| -> Result<Option<u32>> {
            let (mut index, mut exists) = (0, false.into());
            fonts.FindFamilyName(&HSTRING::from(name), &mut index, &mut exists)?;
            Ok(exists.as_bool().then_some(index))
        };
        let mut warnings = Vec::new();
        let mut chosen = None;
        for name in &config.font_family {
            if let Some(index) = find(name)? {
                chosen = Some((name.as_str(), index));
                break;
            }
            warnings.push(format!("font-family `{name}` isn't installed"));
        }
        let (name, index) = match chosen {
            Some(chosen) => chosen,
            None => (
                FONT,
                find(FONT)?
                    .ok_or_else(|| windows::core::Error::new(E_FAIL, format!("{FONT} is not in {}", dir.display())))?,
            ),
        };
        let family = fonts.GetFontFamily(index)?;
        let shaper = Shaper::new(dwrite, &family)?;
        let font = family.GetFirstMatchingFont(
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
        )?;
        let mut fm = DWRITE_FONT_METRICS::default();
        font.GetMetrics(&mut fm);
        let face = font.CreateFontFace()?;
        let mut glyph = 0u16;
        face.GetGlyphIndices(&(b'0' as u32), 1, &mut glyph)?;
        let mut gm = DWRITE_GLYPH_METRICS::default();
        face.GetDesignGlyphMetrics(&glyph, 1, &mut gm, false)?;

        let scale = px / fm.designUnitsPerEm as f32;
        let ascent = (fm.ascent as f32 * scale).round();
        let descent = (fm.descent as f32 * scale).round();
        let gap = (fm.lineGap as f32 * scale).round();
        let cell = (
            (gm.advanceWidth as f32 * scale).round().max(1.0),
            (ascent + descent + gap).max(1.0),
        );
        if cell.0 > ATLAS_SIZE as f32 / 4.0 || cell.1 > ATLAS_SIZE as f32 / 2.0 {
            warnings.push(format!(
                "font-size {} is too large to draw at this display scale",
                config.font_size
            ));
        }
        let baseline = (gap / 2.0).floor() + ascent;
        let thickness = (fm.underlineThickness as f32 * scale).round().max(1.0);
        let metrics = Metrics {
            cell,
            padding: [
                config.window_padding_x.0,
                config.window_padding_y.0,
                config.window_padding_x.1,
                config.window_padding_y.1,
            ]
            .map(|padding| (padding * dips).round()),
            size: px,
            baseline,
            underline: (baseline - fm.underlinePosition as f32 * scale)
                .round()
                .min(cell.1 - thickness),
            strikethrough: (baseline - fm.strikethroughPosition as f32 * scale).round(),
            thickness,
        };

        let fallback = dwrite.CreateFontFallbackBuilder()?;
        let ranges = SYMBOL_RANGES.map(|(first, last)| DWRITE_UNICODE_RANGE { first, last });
        let symbols = HSTRING::from(SYMBOLS);
        fallback.AddMapping(&ranges, &[symbols.as_ptr()], fonts, None, None, 1.0)?;
        fallback.AddMappings(&dwrite.GetSystemFontFallback()?)?;
        let fallback = fallback.CreateFontFallback()?;

        let family = HSTRING::from(name);
        let format = |bold: bool, italic: bool| -> Result<IDWriteTextFormat> {
            let format = dwrite.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                fonts,
                if bold {
                    DWRITE_FONT_WEIGHT_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                if italic {
                    DWRITE_FONT_STYLE_ITALIC
                } else {
                    DWRITE_FONT_STYLE_NORMAL
                },
                DWRITE_FONT_STRETCH_NORMAL,
                px,
                w!("en-us"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            // Every line, fallback fonts included, sits on the same baseline in a cell-high box.
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, cell.1, baseline)?;
            format.cast::<IDWriteTextFormat1>()?.SetFontFallback(&fallback)?;
            Ok(format)
        };
        let formats = [
            format(false, false)?,
            format(true, false)?,
            format(false, true)?,
            format(true, true)?,
        ];
        Ok((
            Face {
                metrics,
                formats,
                shaper,
            },
            warnings,
        ))
    }
}

/// The title's and the button icons' text formats at `dpi`, centred in their boxes, then the palette's: the field in
/// 20 DIP light, rows in 13, shortcuts in 11 to the right; then the search bar's text, and its count to the right, in
/// 12. All centred top to bottom.
/// `shipped` holds the fonts that come with kurrilo, for the settings window's key lines.
fn chrome_formats(
    dwrite: &IDWriteFactory5,
    dpi: u32,
    shipped: &IDWriteFontCollection,
    config: &Config,
) -> Result<[IDWriteTextFormat; 19]> {
    let scale = dpi as f32 / 96.0;
    // SAFETY: DirectWrite calls with valid arguments.
    unsafe {
        let mut system = None;
        dwrite.GetSystemFontCollection(false, &mut system, false)?;
        let system = system.unwrap();
        // Windows 11 has Segoe Fluent Icons; Windows 10 only Segoe MDL2 Assets.
        let (mut index, mut exists) = (0, false.into());
        system.FindFamilyName(&HSTRING::from(ICON_FONTS[0]), &mut index, &mut exists)?;
        let icons = ICON_FONTS[!exists.as_bool() as usize];
        let from = |fonts: &IDWriteFontCollection,
                    family: &str,
                    size: f32,
                    weight: DWRITE_FONT_WEIGHT,
                    align: DWRITE_TEXT_ALIGNMENT| {
            let format = dwrite.CreateTextFormat(
                &HSTRING::from(family),
                fonts,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size * scale,
                w!("en-us"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetTextAlignment(align)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            Ok::<_, windows::core::Error>(format)
        };
        let format = |family: &str, size, weight, align| from(&system, family, size, weight, align);
        let ui_format = |family: Option<&str>, size, weight, align| {
            let name = family.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(TITLE_FONT);
            if name.eq_ignore_ascii_case(FONT) {
                return from(shipped, FONT, size, weight, align);
            }
            let (mut idx, mut ok) = (0, false.into());
            let resolved = if system.FindFamilyName(&HSTRING::from(name), &mut idx, &mut ok).is_ok() && ok.as_bool() {
                name
            } else {
                TITLE_FONT
            };
            from(&system, resolved, size, weight, align)
        };
        let (normal, centre) = (DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER);
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            ..Default::default()
        };
        let trimmed = |format: IDWriteTextFormat| {
            format.SetTrimming(&trimming, &dwrite.CreateEllipsisTrimmingSign(&format)?)?;
            Ok::<_, windows::core::Error>(format)
        };
        let title = trimmed(format(TITLE_FONT, TITLE_SIZE, normal, centre)?)?;
        let leading = DWRITE_TEXT_ALIGNMENT_LEADING;
        Ok([
            title,
            format(icons, ICON_SIZE, normal, centre)?,
            format(
                TITLE_FONT,
                20.0,
                DWRITE_FONT_WEIGHT_LIGHT,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            format(TITLE_FONT, 13.0, normal, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            format(TITLE_FONT, 11.0, normal, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
            format(TITLE_FONT, TITLE_SIZE, normal, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            format(TITLE_FONT, TITLE_SIZE, normal, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
            trimmed(format(TITLE_FONT, TITLE_SIZE, DWRITE_FONT_WEIGHT_SEMI_BOLD, leading)?)?,
            trimmed(format(TITLE_FONT, TITLE_SIZE, normal, leading)?)?,
            format(TITLE_FONT, 11.0, normal, leading)?,
            trimmed(from(shipped, FONT, 11.0, normal, leading)?)?,
            format(TITLE_FONT, 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, leading)?,
            from(shipped, FONT, 10.0, normal, leading)?,
            from(shipped, FONT, 11.0, DWRITE_FONT_WEIGHT_BOLD, centre)?,
            trimmed(from(shipped, FONT, 13.0, normal, leading)?)?,
            // Words that wrap, from the top.
            {
                let wraps = format(TITLE_FONT, TITLE_SIZE, normal, leading)?;
                wraps.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                wraps.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                wraps
            },
            // [16] Tab bar title (configurable font family).
            trimmed(ui_format(
                config.tab_bar_font_family.as_deref(),
                TITLE_SIZE,
                normal,
                centre,
            )?)?,
            // [17] Activity bar text (configurable font family).
            ui_format(config.activity_line_font_family.as_deref(), TITLE_SIZE, normal, leading)?,
            // [18] Activity bar trimmed text (configurable font family).
            trimmed(ui_format(
                config.activity_line_font_family.as_deref(),
                TITLE_SIZE,
                normal,
                leading,
            )?)?,
        ])
    }
}

/// How a chip on the activity line's page is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Chip {
    On,
    /// Its place on the line while it is dragged.
    Left,
    Dragged,
    Tray,
}

/// A chip's words on the line: its label, or a text item's words, and its key.
fn on_line<'a>(item: &'a Part, typing: Option<&'a str>) -> (&'a str, String) {
    match item {
        Part::Text(words) => (
            typing.unwrap_or(if words.is_empty() { item.label() } else { words }),
            "text".into(),
        ),
        item => (item.label(), key(item)),
    }
}

/// An item's key, and that it needs the script.
fn key(item: &Part) -> String {
    match item.needs_script() {
        true => format!("{} · needs the script", item.name()),
        false => item.name(),
    }
}

fn in_tray(item: &Part) -> (&'static str, String) {
    match item {
        Part::Text(_) => (item.label(), "text:…".into()),
        item => (item.label(), key(item)),
    }
}

fn removing(to: &str) -> String {
    format!("Remove the line: back to {}", if to.is_empty() { "none" } else { to })
}

fn shader_cache_path(entry: &str, target: &str) -> Option<std::path::PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for chunk in [
        include_str!("quad.hlsl").as_bytes(),
        entry.as_bytes(),
        target.as_bytes(),
    ] {
        for &b in chunk {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    Some(
        std::path::PathBuf::from(base)
            .join("kurrilo")
            .join("shader-cache")
            .join(format!("{entry}-{target}-{h:016x}.dxbc")),
    )
}

/// Loads cached DXBC shader bytecode from `%LOCALAPPDATA%\kurrilo\shader-cache\`, compiling and caching on miss.
fn shader_bytecode(
    entry_name: &str,
    entry: windows::core::PCSTR,
    target_name: &str,
    target: windows::core::PCSTR,
) -> Result<Vec<u8>> {
    if let Some(path) = shader_cache_path(entry_name, target_name)
        && let Ok(meta) = std::fs::symlink_metadata(&path)
        && !meta.file_type().is_symlink()
        && meta.is_file()
        && (1..=262_144).contains(&meta.len())
        && let Ok(bytes) = std::fs::read(&path)
        && !bytes.is_empty()
    {
        return Ok(bytes);
    }
    compile_and_cache(entry_name, entry, target_name, target)
}

fn compile_and_cache(
    entry_name: &str,
    entry: windows::core::PCSTR,
    target_name: &str,
    target: windows::core::PCSTR,
) -> Result<Vec<u8>> {
    let compiled = compile(entry, target)?;
    let bytes = blob(&compiled).to_vec();
    if let Some(path) = shader_cache_path(entry_name, target_name)
        && let Some(dir) = path.parent()
        && std::fs::create_dir_all(dir).is_ok()
    {
        use std::io::Write as _;
        let tmp = dir.join(format!(".{entry_name}-{target_name}-{}.tmp", std::process::id()));
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            let ok = f.write_all(&bytes).is_ok();
            drop(f);
            if !ok || std::fs::rename(&tmp, &path).is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
    Ok(bytes)
}

fn compile(entry: windows::core::PCSTR, target: windows::core::PCSTR) -> Result<ID3DBlob> {
    let source = include_str!("quad.hlsl");
    let (mut code, mut errors) = (None, None);
    // SAFETY: the source buffer is valid for its length; the out-params are written on return.
    let result = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            s!("quad.hlsl"),
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(e) = result {
        let message = errors
            .map(|b| String::from_utf8_lossy(blob(&b)).into_owned())
            .unwrap_or_default();
        return Err(windows::core::Error::new(e.code(), format!("shader: {message}")));
    }
    Ok(code.unwrap())
}

fn blob(b: &ID3DBlob) -> &[u8] {
    // SAFETY: the blob owns this buffer for its lifetime; guard null/empty.
    unsafe {
        let ptr = b.GetBufferPointer();
        let len = b.GetBufferSize();
        if ptr.is_null() || len == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(ptr.cast(), len)
        }
    }
}

/// `text`'s box-drawing or block shape as solid quads in the cell at (`x`, `y`), if it has one.
fn sprite_quads(text: &str, x: f32, y: f32, m: Metrics, colour: Rgb) -> Option<Vec<Quad>> {
    let rects = sprite::rects(text, m.cell, m.thickness)?;
    Some(
        rects
            .into_iter()
            .map(|([rx, ry, w, h], coverage)| Quad {
                color: premultiplied(colour, coverage),
                ..solid([x + rx, y + ry, w, h], colour)
            })
            .collect(),
    )
}

/// A quad's `solid` for an image: its texture is `pad`'s in `drawn`, and `color` holds its source rect, from 0 to 1.
const IMAGE: f32 = 2.0;
/// Custom background image: composited with `preserve_alpha` so pane alpha stays exact.
const BG_IMAGE: f32 = 3.0;
/// Explicit cell background with `background-opacity-cells = true`: replaces RGB while keeping pane alpha exact.
const CELL_BG: f32 = 4.0;

/// D3D11's largest texture side.
const MAX_TEXTURE: u32 = 16_384;
/// Image bytes made into textures in one frame; the rest wait for the next (a 2,048-pixel square).
const TEXTURE_BYTES: usize = 16 << 20;

fn solid(rect: [f32; 4], colour: Rgb) -> Quad {
    Quad {
        rect,
        uv: [0.0; 2],
        solid: 1.0,
        pad: 0.0,
        color: premultiplied(colour, 1.0),
    }
}

fn glyph_quad(x: f32, y: f32, width: f32, height: f32, uv: [f32; 2]) -> Quad {
    Quad {
        rect: [x, y, width, height],
        uv,
        solid: 0.0,
        pad: 0.0,
        color: [0.0; 4],
    }
}

/// The divider between panes: the background darkened, less so when it is light.
fn divider([r, g, b]: Rgb) -> Rgb {
    let light = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32 > 127.5;
    let keep = if light { 0.92 } else { 0.6 };
    [r, g, b].map(|c| (c as f32 * keep).round() as u8)
}

/// The quick terminal has no title bar.
fn titlebar(dpi: u32, quick: bool) -> Titlebar {
    Titlebar {
        height: if quick { 0.0 } else { Titlebar::new(dpi).height },
        ..Titlebar::new(dpi)
    }
}

fn premultiplied([r, g, b]: Rgb, a: f32) -> [f32; 4] {
    [r as f32 / 255.0 * a, g as f32 / 255.0 * a, b as f32 / 255.0 * a, a]
}

/// A title for the titlebar or a tab: "kurrilo" until the program sets one.
/// A state's colour on the activity line and the tabs.
fn tint(state: State) -> Rgb {
    match state {
        State::Blocked | State::Notice(_) | State::Bell(_) => BELL,
        State::Failed | State::Error(_) => PROGRESS_ERROR,
        State::Done => DONE,
        State::Running(_) => PROGRESS,
    }
}

fn title(title: &str) -> Vec<u16> {
    if title.is_empty() { "kurrilo" } else { title }
        .encode_utf16()
        .collect()
}

fn color([r, g, b]: Rgb) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

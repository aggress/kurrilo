//! Run shaping, so JetBrains Mono's ligatures form. They are same-width contextual alternates, so a shaped
//! stretch of a row still has one glyph per cell, but a ligature is drawn by its last cell's glyph reaching left over
//! the cells before it ([`Shaper::overhang`]). A stretch is shaped only where every cell is one character in the font,
//! and only if every cell gets exactly one glyph; otherwise the whole stretch is drawn cell by cell from its text,
//! through DirectWrite's fallback.

use std::cell::RefCell;

use kurrilo_vt::Cell;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_METRICS, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_GLYPH_METRICS, DWRITE_LINE_BREAKPOINT,
    DWRITE_READING_DIRECTION, DWRITE_READING_DIRECTION_LEFT_TO_RIGHT, DWRITE_SCRIPT_ANALYSIS,
    DWRITE_SHAPING_GLYPH_PROPERTIES, DWRITE_SHAPING_TEXT_PROPERTIES, IDWriteFactory5, IDWriteFont, IDWriteFontFace,
    IDWriteFontFamily, IDWriteNumberSubstitution, IDWriteTextAnalysisSink, IDWriteTextAnalysisSink_Impl,
    IDWriteTextAnalysisSource, IDWriteTextAnalysisSource_Impl, IDWriteTextAnalyzer,
};
use windows::core::{ComObject, OutRef, PCWSTR, Ref, Result, implement, w};

pub struct Shaper {
    analyzer: IDWriteTextAnalyzer,
    /// Regular, bold, italic, bold italic, as `Renderer::formats`.
    fonts: [IDWriteFont; 4],
    pub faces: [IDWriteFontFace; 4],
    /// Precomputed ASCII glyph indices (0..128) per style, avoiding per-cell COM `HasCharacter` / `GetGlyphs`.
    ascii: [[Option<u16>; 128]; 4],
    units_per_em: f32,
}

impl Shaper {
    pub fn new(dwrite: &IDWriteFactory5, family: &IDWriteFontFamily) -> Result<Self> {
        // SAFETY: DirectWrite calls with valid arguments.
        unsafe {
            let font = |bold: bool, italic: bool| {
                family.GetFirstMatchingFont(
                    if bold {
                        DWRITE_FONT_WEIGHT_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STRETCH_NORMAL,
                    if italic {
                        DWRITE_FONT_STYLE_ITALIC
                    } else {
                        DWRITE_FONT_STYLE_NORMAL
                    },
                )
            };
            let fonts = [
                font(false, false)?,
                font(true, false)?,
                font(false, true)?,
                font(true, true)?,
            ];
            let faces = [
                fonts[0].CreateFontFace()?,
                fonts[1].CreateFontFace()?,
                fonts[2].CreateFontFace()?,
                fonts[3].CreateFontFace()?,
            ];
            let codepoints: [u32; 128] = std::array::from_fn(|i| i as u32);
            let mut ascii = [[None; 128]; 4];
            for (style, face) in faces.iter().enumerate() {
                let mut indices = [0u16; 128];
                if face
                    .GetGlyphIndices(codepoints.as_ptr(), 128, indices.as_mut_ptr())
                    .is_ok()
                {
                    for (b, &idx) in indices.iter().enumerate().skip(0x20) {
                        if idx != 0 {
                            ascii[style][b] = Some(idx);
                        }
                    }
                }
            }
            let mut metrics = DWRITE_FONT_METRICS::default();
            fonts[0].GetMetrics(&mut metrics);
            Ok(Self {
                analyzer: dwrite.CreateTextAnalyzer()?,
                fonts,
                faces,
                ascii,
                units_per_em: metrics.designUnitsPerEm as f32,
            })
        }
    }

    /// Each cell's glyph in its style's face, or `None` where the cell is drawn from its text.
    pub fn shape(&self, line: &[Cell]) -> Result<Vec<Option<u16>>> {
        // A stretch is one style and colour, so a ligature never takes another cell's colour.
        let style = |cell: &Cell| (cell.bold as usize + 2 * cell.italic as usize, cell.fg, cell.bg);
        let mut glyphs = vec![None; line.len()];
        let mut start = 0;
        while start < line.len() {
            let s = style(&line[start]);
            let mut end = start;
            while end < line.len() && style(&line[end]) == s && self.in_font(&line[end], s.0)? {
                end += 1;
            }
            if end > start {
                let stretch = &line[start..end];
                // Fast-path single ASCII chars and stretches without programming-ligature punctuation directly via the
                // precomputed LUT, preserving JetBrains Mono ligatures while skipping DirectWrite shaping.
                let plain_ascii = stretch.len() == 1
                    || stretch.iter().all(|c| {
                        let b = c.text.as_bytes();
                        b.len() == 1
                            && (b[0].is_ascii_alphanumeric()
                                || matches!(
                                    b[0],
                                    b' ' | b',' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'"' | b'\'' | b';'
                                ))
                    });
                let has_alnum_ligature = stretch.windows(2).any(|w| {
                    let (a, b) = (w[0].text.as_bytes()[0], w[1].text.as_bytes()[0]);
                    (a.is_ascii_digit() && b == b'x') || (a == b'x' && b.is_ascii_digit()) || (a == b'w' && b == b'w')
                });
                if plain_ascii
                    && !has_alnum_ligature
                    && stretch.iter().all(|c| c.text.len() == 1 && c.text.as_bytes()[0] < 128)
                {
                    for (slot, cell) in glyphs[start..end].iter_mut().zip(stretch) {
                        *slot = self.ascii[s.0][cell.text.as_bytes()[0] as usize];
                    }
                } else if end > start + 1
                    && let Some(shaped) = self.shape_stretch(stretch, s.0)?
                {
                    for (slot, glyph) in glyphs[start..end].iter_mut().zip(shaped) {
                        *slot = Some(glyph);
                    }
                }
            }
            start = end.max(start + 1);
        }
        Ok(glyphs)
    }

    /// How many whole cells `glyph` reaches left of its own at `size` pixels in cells `cell_width` wide.
    pub fn overhang(&self, style: usize, glyph: u16, size: f32, cell_width: f32) -> Result<u32> {
        let mut metrics = DWRITE_GLYPH_METRICS::default();
        // SAFETY: one glyph index and one metrics struct.
        unsafe { self.faces[style].GetDesignGlyphMetrics(&glyph, 1, &mut metrics, false)? };
        let left = -metrics.leftSideBearing as f32 * size / self.units_per_em;
        Ok((left / cell_width).ceil().max(0.0) as u32)
    }

    /// Whether `cell` is one narrow character in the style's font. Cells with combining marks are left out: they
    /// rarely shape to one glyph, and leaving them out bounds a stretch's length.
    fn in_font(&self, cell: &Cell, style: usize) -> Result<bool> {
        if cell.wide {
            return Ok(false);
        }
        let bytes = cell.text.as_bytes();
        if bytes.len() == 1 && bytes[0] < 128 {
            return Ok(self.ascii[style][bytes[0] as usize].is_some());
        }
        let mut chars = cell.text.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return Ok(false);
        };
        // SAFETY: a plain DirectWrite query.
        Ok(unsafe { self.fonts[style].HasCharacter(c as u32)? }.as_bool())
    }

    /// One glyph per cell for a stretch, or `None` if shaping merged or split any cell's glyphs.
    fn shape_stretch(&self, cells: &[Cell], style: usize) -> Result<Option<Vec<u16>>> {
        let mut text = Vec::new();
        let mut starts = Vec::new();
        for cell in cells {
            starts.push(text.len());
            text.extend(cell.text.encode_utf16());
        }
        let analysis = ComObject::new(Analysis {
            text,
            scripts: RefCell::default(),
        });
        let n = analysis.text.len();
        // A failure only loses the ligatures, so it falls back to drawing from the text rather than ending the window.
        // SAFETY: the source and sink live through the call; the buffers are the sizes GetGlyphs is told.
        unsafe {
            let analysed = self.analyzer.AnalyzeScript(
                &analysis.to_interface::<IDWriteTextAnalysisSource>(),
                0,
                n as u32,
                &analysis.to_interface::<IDWriteTextAnalysisSink>(),
            );
            if analysed.is_err() {
                return Ok(None);
            }
            // DirectWrite doesn't promise the ranges in order, and the glyphs are collected in text order.
            analysis.scripts.borrow_mut().sort_unstable_by_key(|range| range.0);
            let mut out = Vec::with_capacity(cells.len());
            for &(pos, len, script) in analysis.scripts.borrow().iter() {
                let (pos, len) = (pos as usize, len as usize);
                let max = 3 * len / 2 + 16;
                let mut clusters = vec![0u16; len];
                let mut text_props = vec![DWRITE_SHAPING_TEXT_PROPERTIES::default(); len];
                let mut glyphs = vec![0u16; max];
                let mut glyph_props = vec![DWRITE_SHAPING_GLYPH_PROPERTIES::default(); max];
                let mut count = 0;
                let shaped = self.analyzer.GetGlyphs(
                    PCWSTR(analysis.text[pos..].as_ptr()),
                    len as u32,
                    &self.faces[style],
                    false,
                    false,
                    &script,
                    w!("en-us"),
                    None::<&IDWriteNumberSubstitution>,
                    None,
                    None,
                    0,
                    max as u32,
                    clusters.as_mut_ptr(),
                    text_props.as_mut_ptr(),
                    glyphs.as_mut_ptr(),
                    glyph_props.as_mut_ptr(),
                    &mut count,
                );
                if shaped.is_err() {
                    return Ok(None);
                }
                // The cells starting in this script range; each must begin a cluster of exactly one glyph.
                let ends = starts.iter().skip(1).copied().chain([n]);
                for (start, end) in starts.iter().copied().zip(ends) {
                    if !(pos..pos + len).contains(&start) {
                        continue;
                    }
                    if end > pos + len {
                        return Ok(None);
                    }
                    let first = clusters[start - pos] as u32;
                    let next = if end < pos + len {
                        clusters[end - pos] as u32
                    } else {
                        count
                    };
                    if next != first + 1 {
                        return Ok(None);
                    }
                    out.push(glyphs[first as usize]);
                }
            }
            Ok((out.len() == cells.len()).then_some(out))
        }
    }
}

/// The text DirectWrite analyses, and the script ranges it reports back.
#[implement(IDWriteTextAnalysisSource, IDWriteTextAnalysisSink)]
struct Analysis {
    text: Vec<u16>,
    scripts: RefCell<Vec<(u32, u32, DWRITE_SCRIPT_ANALYSIS)>>,
}

impl IDWriteTextAnalysisSource_Impl for Analysis_Impl {
    fn GetTextAtPosition(&self, position: u32, text: *mut *mut u16, length: *mut u32) -> Result<()> {
        if text.is_null() || length.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }
        let rest = self.text.get(position as usize..).unwrap_or_default();
        // SAFETY: non-null out pointers; the text outlives the analysis.
        unsafe { (*text, *length) = text_or_null(rest) };
        Ok(())
    }

    fn GetTextBeforePosition(&self, position: u32, text: *mut *mut u16, length: *mut u32) -> Result<()> {
        if text.is_null() || length.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }
        let before = self.text.get(..position as usize).unwrap_or_default();
        // SAFETY: as above.
        unsafe { (*text, *length) = text_or_null(before) };
        Ok(())
    }

    fn GetParagraphReadingDirection(&self) -> DWRITE_READING_DIRECTION {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    }

    fn GetLocaleName(&self, position: u32, length: *mut u32, locale: *mut *mut u16) -> Result<()> {
        if length.is_null() || locale.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }
        // SAFETY: as above; the locale is a static string.
        unsafe {
            *length = (self.text.len() as u32).saturating_sub(position);
            *locale = w!("en-us").0.cast_mut();
        }
        Ok(())
    }

    fn GetNumberSubstitution(
        &self,
        position: u32,
        length: *mut u32,
        substitution: OutRef<IDWriteNumberSubstitution>,
    ) -> Result<()> {
        if length.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }
        // SAFETY: as above.
        unsafe { *length = (self.text.len() as u32).saturating_sub(position) };
        substitution.write(None)
    }
}

/// The pointer and length a source hands DirectWrite: null for no text, as Microsoft's sample does.
fn text_or_null(text: &[u16]) -> (*mut u16, u32) {
    if text.is_empty() {
        (std::ptr::null_mut(), 0)
    } else {
        (text.as_ptr().cast_mut(), text.len() as u32)
    }
}

impl IDWriteTextAnalysisSink_Impl for Analysis_Impl {
    fn SetScriptAnalysis(&self, position: u32, length: u32, script: *const DWRITE_SCRIPT_ANALYSIS) -> Result<()> {
        if script.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }
        // SAFETY: non-null analysis pointer from DirectWrite.
        self.scripts.borrow_mut().push((position, length, unsafe { *script }));
        Ok(())
    }

    fn SetLineBreakpoints(&self, _: u32, _: u32, _: *const DWRITE_LINE_BREAKPOINT) -> Result<()> {
        Ok(())
    }

    fn SetBidiLevel(&self, _: u32, _: u32, _: u8, _: u8) -> Result<()> {
        Ok(())
    }

    fn SetNumberSubstitution(&self, _: u32, _: u32, _: Ref<IDWriteNumberSubstitution>) -> Result<()> {
        Ok(())
    }
}

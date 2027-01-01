//! PNG images sent with the Kitty graphics protocol, decoded by Windows' own PNG codec.

use std::panic::{AssertUnwindSafe, catch_unwind};

use libghostty_vt::alloc::{Allocator, Bytes};
use libghostty_vt::kitty::graphics::{DecodePng, DecodedImage};
use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, CLSID_WICPngDecoder2, CLSID_WICPngEncoder, GUID_WICPixelFormat32bppRGBA,
    IWICBitmapDecoder, IWICBitmapEncoder, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapIgnoreAlpha, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, STATFLAG_NONAME, STATSTG};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_BITMAP;
use windows::core::w;

use kurrilo_vt::IMAGE_STORAGE;

/// Ghostty's limit on an image's side.
const MAX_SIDE: u32 = 10_000;
/// Cap on clipboard image PNG bytes (32 MiB).
const MAX_CLIPBOARD_PNG: usize = 32 * 1024 * 1024;

/// Decodes on the terminal threads, which have COM; a program's bytes may be anything, so every failure, even a
/// panic, is a refused image rather than an aborted kurrilo (the decoder runs inside a C callback).
pub struct Wic;

impl DecodePng for Wic {
    fn decode_png<'alloc, 'ctx>(
        &mut self,
        alloc: &'alloc Allocator<'ctx>,
        data: &[u8],
    ) -> Option<DecodedImage<'alloc>> {
        catch_unwind(AssertUnwindSafe(|| decode(alloc, data))).ok().flatten()
    }
}

fn decode<'alloc>(alloc: &'alloc Allocator<'_>, data: &[u8]) -> Option<DecodedImage<'alloc>> {
    // Only a PNG, and only to Microsoft's own decoder: WIC would otherwise sniff the bytes and pick any codec installed.
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    // SAFETY: COM calls with valid arguments; `data` outlives the stream that reads it.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(data).ok()?;
        let decoder: IWICBitmapDecoder = CoCreateInstance(&CLSID_WICPngDecoder2, None, CLSCTX_INPROC_SERVER).ok()?;
        decoder.Initialize(&stream, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height).ok()?;
        // Larger than the storage would be refused after the work of decoding it.
        let fits = u64::from(width) * u64::from(height) * 4 <= IMAGE_STORAGE;
        if !fits || !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            return None;
        }
        let stride = width.checked_mul(4)?;
        let mut pixels = Bytes::new_zeroed_with_alloc(alloc, (stride as usize).checked_mul(height as usize)?).ok()?;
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
        Some(DecodedImage {
            width,
            height,
            data: pixels,
        })
    }
}

/// Validates that `data` is a well-formed PNG within `MAX_SIDE` and `IMAGE_STORAGE` using Microsoft's PNG decoder.
fn valid_png(data: &[u8]) -> bool {
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return false;
    }
    // SAFETY: COM calls with valid arguments; `data` outlives the stream that reads it.
    unsafe {
        let Ok(factory): windows::core::Result<IWICImagingFactory> =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        let Ok(stream) = factory.CreateStream() else {
            return false;
        };
        if stream.InitializeFromMemory(data).is_err() {
            return false;
        }
        let Ok(decoder): windows::core::Result<IWICBitmapDecoder> =
            CoCreateInstance(&CLSID_WICPngDecoder2, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        if decoder.Initialize(&stream, WICDecodeMetadataCacheOnDemand).is_err() {
            return false;
        }
        let Ok(frame) = decoder.GetFrame(0) else {
            return false;
        };
        let (mut width, mut height) = (0, 0);
        if frame.GetSize(&mut width, &mut height).is_err() {
            return false;
        }
        (1..=MAX_SIDE).contains(&width)
            && (1..=MAX_SIDE).contains(&height)
            && u64::from(width) * u64::from(height) * 4 <= IMAGE_STORAGE
    }
}

/// Reads an image from the Windows clipboard as PNG bytes: uses the registered `"PNG"` format directly when
/// present (e.g. Snipping Tool, browsers), otherwise encodes `CF_BITMAP` via Windows WIC.
pub fn clipboard_png(hwnd: HWND) -> Option<Vec<u8>> {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            // SAFETY: pairs with OpenClipboard below.
            let _ = unsafe { CloseClipboard() };
        }
    }
    // SAFETY: Win32 clipboard and COM/WIC calls on the UI thread (which has OLE/COM initialized).
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let _guard = Guard;

        // Fast path: raw PNG bytes already on the clipboard.
        let png_fmt = RegisterClipboardFormatW(w!("PNG"));
        if png_fmt != 0
            && let Ok(handle) = GetClipboardData(png_fmt)
        {
            let hglobal = HGLOBAL(handle.0);
            let size = GlobalSize(hglobal);
            if (8..=MAX_CLIPBOARD_PNG).contains(&size) {
                let ptr = GlobalLock(hglobal);
                if !ptr.is_null() {
                    let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), size).to_vec();
                    let _ = GlobalUnlock(hglobal);
                    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                        drop(_guard);
                        return valid_png(&bytes).then_some(bytes);
                    }
                }
            }
        }

        // Fallback: CF_BITMAP (Windows synthesizes this from CF_DIB / CF_DIBV5) -> WIC PNG encoder.
        let handle = GetClipboardData(u32::from(CF_BITMAP.0)).ok()?;
        let hbitmap = HBITMAP(handle.0);
        if hbitmap.is_invalid() {
            return None;
        }
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let bitmap = factory
            .CreateBitmapFromHBITMAP(hbitmap, HPALETTE::default(), WICBitmapIgnoreAlpha)
            .ok()?;
        drop(_guard);
        let (mut width, mut height) = (0, 0);
        bitmap.GetSize(&mut width, &mut height).ok()?;
        if !(1..=MAX_SIDE).contains(&width)
            || !(1..=MAX_SIDE).contains(&height)
            || u64::from(width) * u64::from(height) * 4 > kurrilo_vt::IMAGE_STORAGE
        {
            return None;
        }
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).ok()?;
        let encoder: IWICBitmapEncoder = CoCreateInstance(&CLSID_WICPngEncoder, None, CLSCTX_INPROC_SERVER).ok()?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache).ok()?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut()).ok()?;
        let frame = frame?;
        frame.Initialize(None).ok()?;
        frame.SetSize(width, height).ok()?;
        frame.WriteSource(&bitmap, std::ptr::null()).ok()?;
        frame.Commit().ok()?;
        encoder.Commit().ok()?;

        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME).ok()?;
        let len = usize::try_from(stat.cbSize).ok()?;
        if !(8..=MAX_CLIPBOARD_PNG).contains(&len) {
            return None;
        }
        let hglobal = GetHGlobalFromStream(&stream).ok()?;
        if len > GlobalSize(hglobal) {
            return None;
        }
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), len).to_vec();
        let _ = GlobalUnlock(hglobal);
        bytes.starts_with(b"\x89PNG\r\n\x1a\n").then_some(bytes)
    }
}

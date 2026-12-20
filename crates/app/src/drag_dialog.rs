//! Standalone dark-theme folder-zip prompt window (`K-107`).
//!
//! Runs on its own unowned top-level `HWND` and message loop from the MTA drop worker thread so it never
//! depends on kurrilo's UI thread (which is blocked inside `SHDoDragDrop`'s COM modal wait while Explorer's
//! `IDropTarget::Drop` waits on `GetData`).

use std::cell::RefCell;

use kurrilo_render::confirm::{FolderZipButton, FolderZipLayout, FolderZipView};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FONT_CHARSET, FONT_CLIP_PRECISION,
    FONT_OUTPUT_PRECISION, FillRect, GetMonitorInfoW, GetStockObject, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromWindow, NULL_BRUSH, PAINTSTRUCT, PS_SOLID, RoundRect, SRCCOPY, ScreenToClient,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetWindowRect, HTCAPTION, HTCLIENT,
    IDC_ARROW, IDC_HAND, LoadCursorW, MSG, PostQuitMessage, RegisterClassW, SW_SHOW, SetCursor, ShowWindow,
    TranslateMessage, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCHITTEST,
    WM_PAINT, WM_SETCURSOR, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

struct State {
    host: String,
    folder: String,
    size: String,
    files: usize,
    layout: FolderZipLayout,
    focused: FolderZipButton,
    hovered: Option<FolderZipButton>,
    tracking: bool,
    choice: Option<bool>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn rgb(c: [u8; 3]) -> COLORREF {
    COLORREF(u32::from(c[0]) | (u32::from(c[1]) << 8) | (u32::from(c[2]) << 16))
}

/// Shows kurrilo's standalone dark-theme folder-zip prompt centered over `anchor` and blocks the calling
/// worker thread until the user picks `Download as .zip` (`Some(true)`), `Download unpacked` (`Some(false)`),
/// or cancels (`None`).
pub(crate) fn ask(anchor: HWND, host: &str, folder: &str, size: String, files: usize) -> Option<bool> {
    if crate::win::is_closing() {
        return None;
    }
    // SAFETY: GetDpiForWindow returns 0 on invalid HWND, in which case we fall back to 96 DPI.
    let dpi = match unsafe { GetDpiForWindow(anchor) } {
        0 => 96,
        d => d,
    };
    let layout = FolderZipLayout::popup(dpi);
    let (w, h) = (layout.width.round() as i32, layout.height.round() as i32);
    let (x, y) = center_over(anchor, w, h);

    let title = FolderZipView {
        host,
        folder,
        size: &size,
        files,
        focused: FolderZipButton::Zip,
        hovered: None,
    }
    .title();

    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            host: host.to_string(),
            folder: folder.to_string(),
            size,
            files,
            layout,
            focused: FolderZipButton::Zip,
            hovered: None,
            tracking: false,
            choice: None,
        });
    });

    // SAFETY: registering a process-local window class and running a standard Win32 message loop for it.
    unsafe {
        let hinst = GetModuleHandleW(None).ok()?;
        let class = w!("KurriloFolderZipDialog");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            &HSTRING::from(title),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            STATE.with(|s| *s.borrow_mut() = None);
            return None;
        };

        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const pref).cast(),
            size_of_val(&pref) as u32,
        );

        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    STATE.with(|s| s.borrow_mut().take().and_then(|st| st.choice))
}

fn center_over(anchor: HWND, w: i32, h: i32) -> (i32, i32) {
    let mut r = RECT::default();
    let mut work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    // SAFETY: plain Win32 geometry queries with valid out pointers.
    unsafe {
        let mon = MonitorFromWindow(anchor, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            work = mi.rcWork;
        }
        if GetWindowRect(anchor, &mut r).is_err() || r.right <= r.left || r.bottom <= r.top {
            r = work;
        }
    }
    let x = (r.left + (r.right - r.left - w) / 2).clamp(work.left, (work.right - w).max(work.left));
    let y = (r.top + (r.bottom - r.top - h) / 2).clamp(work.top, (work.bottom - h).max(work.top));
    (x, y)
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wndproc_inner(hwnd, msg, wparam, lparam)
    }))
    .unwrap_or(LRESULT(0))
}

fn wndproc_inner(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            // SAFETY: hwnd is this window, pt is valid.
            let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
            let on_btn = STATE.with(|s| {
                s.borrow()
                    .as_ref()
                    .is_some_and(|st| st.layout.button_at(pt.x as f32, pt.y as f32).is_some())
            });
            LRESULT(if on_btn { HTCLIENT } else { HTCAPTION } as isize)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let (changed, track) = STATE.with(|s| {
                let mut borrow = s.borrow_mut();
                let Some(st) = borrow.as_mut() else {
                    return (false, false);
                };
                let hit = st.layout.button_at(x, y);
                let changed = st.hovered != hit;
                st.hovered = hit;
                let track = !st.tracking;
                st.tracking = true;
                (changed, track)
            });
            if track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: valid TRACKMOUSEEVENT struct for this window.
                let _ = unsafe { TrackMouseEvent(&mut tme) };
            }
            if changed {
                // SAFETY: invalidating this live window.
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let changed = STATE.with(|s| {
                let mut borrow = s.borrow_mut();
                let Some(st) = borrow.as_mut() else { return false };
                st.tracking = false;
                st.hovered.take().is_some()
            });
            if changed {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT => {
            let over = STATE.with(|s| s.borrow().as_ref().is_some_and(|st| st.hovered.is_some()));
            // SAFETY: stock system cursors.
            unsafe {
                let _ = SetCursor(LoadCursorW(None, if over { IDC_HAND } else { IDC_ARROW }).ok());
            }
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let hit = STATE.with(|s| s.borrow().as_ref().and_then(|st| st.layout.button_at(x, y)));
            if let Some(btn) = hit {
                finish(hwnd, btn);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = VIRTUAL_KEY(wparam.0 as u16);
            if vk == VK_ESCAPE {
                finish(hwnd, FolderZipButton::Cancel);
            } else if vk == VK_RETURN || vk == VK_SPACE {
                let btn = STATE.with(|s| s.borrow().as_ref().map_or(FolderZipButton::Cancel, |st| st.focused));
                finish(hwnd, btn);
            } else if vk == VK_TAB || vk == VK_LEFT || vk == VK_RIGHT {
                // SAFETY: plain keyboard modifier query.
                let shift = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0;
                let back = vk == VK_LEFT || (vk == VK_TAB && shift);
                STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        st.focused = if back { st.focused.prev() } else { st.focused.next() };
                    }
                });
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            finish(hwnd, FolderZipButton::Cancel);
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends this dialog thread's message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: default window procedure for unhandled messages.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn finish(hwnd: HWND, btn: FolderZipButton) {
    let choice = match btn {
        FolderZipButton::Zip => Some(true),
        FolderZipButton::Unpacked => Some(false),
        FolderZipButton::Cancel => None,
    };
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.choice = choice;
        }
    });
    // SAFETY: destroys this dialog window on its owning thread.
    let _ = unsafe { DestroyWindow(hwnd) };
}

fn paint(hwnd: HWND) {
    STATE.with(|s| {
        let borrow = s.borrow();
        let Some(st) = borrow.as_ref() else { return };
        let l = &st.layout;
        let d = l.dip;
        let (w, h) = (l.width.round() as i32, l.height.round() as i32);
        let view = FolderZipView {
            host: &st.host,
            folder: &st.folder,
            size: &st.size,
            files: st.files,
            focused: st.focused,
            hovered: st.hovered,
        };

        // SAFETY: standard double-buffered GDI paint inside BeginPaint/EndPaint.
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mem = CreateCompatibleDC(Some(hdc));
            let bmp = CreateCompatibleBitmap(hdc, w, h);
            let old_bmp = SelectObject(mem, bmp.into());

            let bg_brush = CreateSolidBrush(rgb([0x1E, 0x22, 0x2A]));
            let full = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            FillRect(mem, &full, bg_brush);
            let _ = DeleteObject(bg_brush.into());

            // 1px outer card border.
            let border_pen = CreatePen(PS_SOLID, d.round().max(1.0) as i32, rgb([0x6E, 0x76, 0x81]));
            let old_pen = SelectObject(mem, border_pen.into());
            let old_brush = SelectObject(mem, GetStockObject(NULL_BRUSH));
            let _ = RoundRect(mem, 0, 0, w, h, (12.0 * d) as i32, (12.0 * d) as i32);
            SelectObject(mem, old_pen);
            SelectObject(mem, old_brush);
            let _ = DeleteObject(border_pen.into());

            SetBkMode(mem, TRANSPARENT);
            draw_text(
                mem,
                &view.title(),
                l.title_rect(),
                rgb([0xFF, 0xFF, 0xFF]),
                -(16.0 * d).round() as i32,
                600,
                w!("Segoe UI"),
                windows::Win32::Graphics::Gdi::DT_LEFT
                    | windows::Win32::Graphics::Gdi::DT_VCENTER
                    | windows::Win32::Graphics::Gdi::DT_SINGLELINE
                    | windows::Win32::Graphics::Gdi::DT_END_ELLIPSIS
                    | windows::Win32::Graphics::Gdi::DT_NOPREFIX,
            );
            draw_text(
                mem,
                &view.folder_display(),
                l.folder_rect(),
                rgb([0xFF, 0xFF, 0xFF]),
                -(14.0 * d).round() as i32,
                400,
                w!("Consolas"),
                windows::Win32::Graphics::Gdi::DT_LEFT
                    | windows::Win32::Graphics::Gdi::DT_VCENTER
                    | windows::Win32::Graphics::Gdi::DT_SINGLELINE
                    | windows::Win32::Graphics::Gdi::DT_PATH_ELLIPSIS
                    | windows::Win32::Graphics::Gdi::DT_NOPREFIX,
            );
            draw_text(
                mem,
                &view.stats(),
                l.stats_rect(),
                rgb([0xC8, 0xD0, 0xDC]),
                -(13.0 * d).round() as i32,
                400,
                w!("Segoe UI"),
                windows::Win32::Graphics::Gdi::DT_LEFT
                    | windows::Win32::Graphics::Gdi::DT_VCENTER
                    | windows::Win32::Graphics::Gdi::DT_SINGLELINE
                    | windows::Win32::Graphics::Gdi::DT_NOPREFIX,
            );
            draw_text(
                mem,
                "Zipping is faster for folders with many files.",
                l.note_rect(),
                rgb([0xA3, 0xAC, 0xB9]),
                -(13.0 * d).round() as i32,
                400,
                w!("Segoe UI"),
                windows::Win32::Graphics::Gdi::DT_LEFT
                    | windows::Win32::Graphics::Gdi::DT_VCENTER
                    | windows::Win32::Graphics::Gdi::DT_SINGLELINE
                    | windows::Win32::Graphics::Gdi::DT_NOPREFIX,
            );

            let rad = (12.0 * d).round() as i32;
            for btn in FolderZipButton::ALL {
                let r = l.button(btn);
                let (rl, rt, rr, rb) = (
                    r[0].round() as i32,
                    r[1].round() as i32,
                    r[2].round() as i32,
                    r[3].round() as i32,
                );
                let hovered = st.hovered == Some(btn);
                let primary = btn == FolderZipButton::Zip;
                let (fill_c, edge_c, fg_c) = if primary {
                    let bg = if hovered {
                        [0x78, 0xBD, 0xF5]
                    } else {
                        [0x61, 0xAF, 0xEF]
                    };
                    (bg, bg, [0x1B, 0x1E, 0x23])
                } else {
                    let bg = if hovered {
                        [0x34, 0x3B, 0x4A]
                    } else {
                        [0x2A, 0x30, 0x3C]
                    };
                    (bg, [0x8B, 0x94, 0x9E], [0xFF, 0xFF, 0xFF])
                };
                let b_brush = CreateSolidBrush(rgb(fill_c));
                let b_pen = CreatePen(PS_SOLID, d.round().max(1.0) as i32, rgb(edge_c));
                let ob = SelectObject(mem, b_brush.into());
                let op = SelectObject(mem, b_pen.into());
                let _ = RoundRect(mem, rl, rt, rr, rb, rad, rad);
                SelectObject(mem, ob);
                SelectObject(mem, op);
                let _ = DeleteObject(b_brush.into());
                let _ = DeleteObject(b_pen.into());

                if st.focused == btn {
                    let off = (3.0 * d).round() as i32;
                    let f_pen = CreatePen(PS_SOLID, (2.0 * d).round().max(1.0) as i32, rgb([0xFF, 0xFF, 0xFF]));
                    let op = SelectObject(mem, f_pen.into());
                    let ob = SelectObject(mem, GetStockObject(NULL_BRUSH));
                    let _ = RoundRect(
                        mem,
                        rl - off,
                        rt - off,
                        rr + off,
                        rb + off,
                        (16.0 * d).round() as i32,
                        (16.0 * d).round() as i32,
                    );
                    SelectObject(mem, op);
                    SelectObject(mem, ob);
                    let _ = DeleteObject(f_pen.into());
                }

                draw_text(
                    mem,
                    btn.label(),
                    r,
                    rgb(fg_c),
                    -(13.0 * d).round() as i32,
                    if primary { 600 } else { 400 },
                    w!("Segoe UI"),
                    windows::Win32::Graphics::Gdi::DT_CENTER
                        | windows::Win32::Graphics::Gdi::DT_VCENTER
                        | windows::Win32::Graphics::Gdi::DT_SINGLELINE
                        | windows::Win32::Graphics::Gdi::DT_NOPREFIX,
                );
            }

            let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
            SelectObject(mem, old_bmp);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            let _ = EndPaint(hwnd, &ps);
        }
    });
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_text(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    text: &str,
    rect: [f32; 4],
    color: COLORREF,
    height: i32,
    weight: i32,
    face: PCWSTR,
    flags: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT,
) {
    // SAFETY: valid HDC, font, and UTF-16 buffer.
    unsafe {
        let font = CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            FONT_CHARSET(0),
            FONT_OUTPUT_PRECISION(0),
            FONT_CLIP_PRECISION(0),
            CLEARTYPE_QUALITY,
            0,
            face,
        );
        let old = SelectObject(hdc, font.into());
        SetTextColor(hdc, color);
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut r = RECT {
            left: rect[0].round() as i32,
            top: rect[1].round() as i32,
            right: rect[2].round() as i32,
            bottom: rect[3].round() as i32,
        };
        DrawTextW(hdc, &mut wide, &mut r, flags);
        SelectObject(hdc, old);
        let _ = DeleteObject(font.into());
    }
}

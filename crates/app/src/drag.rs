//! A selection dragged out of a pane: the data it carries and the source that ends it. The text always goes;
//! a file on this computer goes as the shell's own item, as Explorer's drags do, and another computer's file or
//! folder goes as virtual shell items fetched on drop via sftp with live progress on the activity line.

use std::ffi::c_void;
use std::io::{Read, Seek, SeekFrom};
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use kurrilo_config::DragFolderZip;
use kurrilo_render::copy;
use kurrilo_render::drag::{self as rdrag, Preflight, Source};
use windows::Win32::Foundation::{
    COLORREF, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_LINDEX, E_FAIL, E_NOTIMPL,
    E_OUTOFMEMORY, E_POINTER, ERROR_CANCELLED, GlobalFree, HWND, LPARAM, POINT, RECT, S_FALSE, S_OK, SIZE,
    STG_E_ACCESSDENIED, STG_E_INVALIDFUNCTION, STG_E_INVALIDPOINTER, STG_E_MEDIUMFULL, STG_E_READFAULT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, CreateFontIndirectW, DIB_RGB_COLORS,
    DRAW_TEXT_FORMAT, DT_CALCRECT, DT_END_ELLIPSIS, DT_NOPREFIX, DT_PATH_ELLIPSIS, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, GdiFlush, InvalidateRect, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, GetDiskFreeSpaceExW};
use windows::Win32::System::Com::Marshal::{CoMarshalInterThreadInterfaceInStream, CoUnmarshalInterface};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoIncrementMTAUsage, CoInitializeEx, CoTaskMemAlloc,
    CoUninitialize, DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl,
    IEnumFORMATETC, IEnumSTATDATA, ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATFLAG_NONAME,
    STATSTG, STGC, STGMEDIUM, STGMEDIUM_0, STGTY_STREAM, STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_SET, TYMED_HGLOBAL,
    TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, IDropSource, IDropSource_Impl,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::Shell::{
    BHID_DataObject, CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, CLSID_DragDropHelper, DROPFILES, FD_ATTRIBUTES,
    FD_FILESIZE, FD_PROGRESSUI, FD_UNICODE, FILEDESCRIPTORW, IDataObjectAsyncCapability,
    IDataObjectAsyncCapability_Impl, IDragSourceHelper, IShellItem, SHCreateDataObject, SHCreateItemFromParsingName,
    SHCreateStdEnumFmtEtc, SHDRAGIMAGE, SHDoDragDrop,
};
use windows::Win32::UI::WindowsAndMessaging::{NONCLIENTMETRICSW, PostMessageW, SPI_GETNONCLIENTMETRICS, WM_APP};
use windows::core::{AgileReference, BOOL, HRESULT, HSTRING, Interface, PCWSTR, PWSTR, Ref, implement, w};

/// A fetch for a drag ended: failures go in `FAILED` and completed copies `(file, host)` in `COPIED`.
pub(crate) const WM_GOT: u32 = WM_APP + 10;
/// Live drag-out progress updated in `PROGRESS` (`None` when idle).
pub(crate) const WM_DRAG_PROGRESS: u32 = WM_APP + 12;

pub(crate) static FAILED: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub(crate) static COPIED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
pub(crate) static PROGRESS: Mutex<Option<Option<u8>>> = Mutex::new(None);

/// urlmon.h's URLZONE_INTERNET (Mark-of-the-Web ZoneId=3, DECISIONS N).
const URLZONE_INTERNET: u32 = 3;

/// A drag of ours is under way, so the window's own drop target lets it pass.
pub(crate) static OUT: AtomicBool = AtomicBool::new(false);

/// Set when the button is let go over a target, so a target that reads the contents while only hovering gets nothing
/// and nothing connects before the drop.
#[implement(IDropSource)]
struct Dragging(Arc<AtomicBool>);

impl IDropSource_Impl for Dragging_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        match (escape.as_bool(), keys.0 & MK_LBUTTON.0 != 0) {
            (true, _) => DRAGDROP_S_CANCEL,
            (_, false) => {
                self.0.store(true, Ordering::Release);
                DRAGDROP_S_DROP
            }
            _ => S_OK,
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// How long a fetch may take, and how long its temp folder may outlive kurrilo's crash.
const LIMIT: Duration = Duration::from_secs(600);
const PREFLIGHT_LIMIT: Duration = Duration::from_secs(30);

type Herdr = (Arc<Vec<Vec<String>>>, [u32; 4]);

/// Removes `%TEMP%\kurrilo-get-<secret>` only after both `RemoteData` and every `LocalStream` have closed.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct DescriptorItem {
    /// Windows relative path inside the drop target (e.g. `kurrilo-media\sub1\file.txt`).
    win_name: String,
    is_dir: bool,
    size: u64,
    /// Local path in `%TEMP%` for regular files (`None` for directories).
    local_path: Option<PathBuf>,
}

/// Drags `text`, and the file or folder `source` names with it when there is one, until the drop or Esc; a copy only.
/// `max_bytes` caps remote file/folder transfers and `folder_zip` controls zipping (from Settings).
pub(crate) fn out(
    hwnd: HWND,
    text: &str,
    source: Option<&Source>,
    max_bytes: u64,
    folder_zip: DragFolderZip,
) -> windows::core::Result<()> {
    // SAFETY: COM objects of the shell's, used on this, the window's, STA thread.
    unsafe {
        let dropped = Arc::new(AtomicBool::new(false));
        let item = match source {
            Some(Source::Local(path)) => SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(path), None)
                .and_then(|item| item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
                .ok(),
            _ => None,
        };
        let words = match (source, &item) {
            (Some(Source::Local(path)), Some(_)) => (path.clone(), DT_PATH_ELLIPSIS),
            (Some(Source::Remote { host, path } | Source::Herdr { host, name: path, .. }), _) => {
                let label = match path.rsplit_once('/') {
                    Some((dir, file)) if !dir.is_empty() => {
                        let parent = dir.rsplit('/').next().unwrap_or("");
                        if parent.is_empty() {
                            format!("{file} · from {host}")
                        } else {
                            format!("…/{parent}/{file} · from {host}")
                        }
                    }
                    _ => format!("{} · from {host}", name(path)),
                };
                (label, DT_PATH_ELLIPSIS)
            }
            _ => {
                let line: String = text.trim().lines().next().unwrap_or("").chars().take(200).collect();
                (format!("“{line}” · text"), DT_END_ELLIPSIS)
            }
        };
        let has_local_file = item.is_some();
        let bytes: Vec<u8> = text
            .replace('\n', "\r\n")
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();

        let remote = match source {
            Some(Source::Remote { host, path }) => Some((host.clone(), path.clone(), None)),
            Some(Source::Herdr {
                host,
                name,
                screen,
                cells,
            }) => Some((host.clone(), name.clone(), Some((screen.clone(), *cells)))),
            _ => None,
        };

        let data: IDataObject = if let Some((host, path, herdr)) = remote {
            let dir = std::env::temp_dir().join(format!(
                "kurrilo-get-{}",
                crate::win::secret().ok_or(windows::core::Error::from(E_FAIL))?
            ));
            // Construct RemoteData and its inner shell data object in the process-wide MTA and marshal via
            // CoMarshalInterThreadInterfaceInStream (not AgileReference, which bypasses marshaling for
            // windows-core's IAgileObject). That gives SHDoDragDrop a real STA->MTA proxy so Explorer's
            // cross-process GetData calls run on a COM MTA RPC worker thread instead of kurrilo's UI thread.
            ensure_mta()?;
            let hwnd_raw = hwnd.0 as isize;
            let dropped_for_mta = dropped.clone();
            let fmt_desc = format(CFSTR_FILEDESCRIPTORW);
            let fmt_contents = format(CFSTR_FILECONTENTS);
            let fmt_zone = format(w!("ZoneIdentifier"));
            let stream_raw = std::thread::Builder::new()
                .name("drag-mta".into())
                .spawn(move || -> windows::core::Result<usize> {
                    struct ComGuard;
                    impl Drop for ComGuard {
                        fn drop(&mut self) {
                            // SAFETY: paired with CoInitializeEx below on this thread.
                            unsafe { CoUninitialize() };
                        }
                    }
                    // SAFETY: initializing COM MTA on this dedicated helper thread (inside outer unsafe).
                    CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
                    let _com = ComGuard;
                    // SAFETY: creating an empty shell data object in the MTA.
                    let inner = SHCreateDataObject(None, None, None)?;
                    set(&inner, CF_UNICODETEXT.0, &bytes, -1)?;
                    // Tag remote drag-outs with Mark-of-the-Web (ZoneId=3) without raising Windows'
                    // "from this website" prompt (DECISIONS N: "Tag it, no prompt").
                    let _ = set(&inner, fmt_zone, &URLZONE_INTERNET.to_le_bytes(), -1);
                    let obj: IDataObject = RemoteData {
                        inner: AgileReference::new(&inner)?,
                        hwnd: hwnd_raw,
                        host,
                        path,
                        herdr,
                        max_bytes,
                        folder_zip,
                        dropped: dropped_for_mta,
                        async_mode: AtomicBool::new(true),
                        in_operation: AtomicBool::new(false),
                        dir: Arc::new(TempDir(dir)),
                        resolved: Mutex::new(None),
                        fmt_desc,
                        fmt_contents,
                    }
                    .into();
                    let stream = CoMarshalInterThreadInterfaceInStream(&IDataObject::IID, &obj)?;
                    Ok(stream.into_raw() as usize)
                })
                .map_err(|_| windows::core::Error::from(E_FAIL))?
                .join()
                .map_err(|_| windows::core::Error::from(E_FAIL))??;
            // SAFETY: stream_raw came from CoMarshalInterThreadInterfaceInStream; IStream::from_raw owns the single ref
            // and drops it after CoUnmarshalInterface produces an STA->MTA proxy to RemoteData.
            let stream = IStream::from_raw(stream_raw as *mut c_void);
            CoUnmarshalInterface::<_, IDataObject>(&stream)?
        } else {
            let inner = match item {
                Some(data) => data,
                None => SHCreateDataObject(None, None, None)?,
            };
            set(&inner, CF_UNICODETEXT.0, &bytes, -1)?;
            if let Ok(async_) = inner.cast::<IDataObjectAsyncCapability>() {
                let _ = async_.SetAsyncMode(true);
            }
            inner
        };

        let _ = image(hwnd, &data, &words.0, words.1);
        OUT.store(true, Ordering::Relaxed);
        let source_obj: IDropSource = Dragging(dropped.clone()).into();
        let done = SHDoDragDrop(Some(hwnd), &data, &source_obj, DROPEFFECT_COPY);
        OUT.store(false, Ordering::Relaxed);

        let in_op = data
            .cast::<IDataObjectAsyncCapability>()
            .and_then(|a| a.InOperation())
            .is_ok_and(|b| b.as_bool());
        if !in_op && !matches!(done, Ok(effect) if effect == DROPEFFECT_COPY) {
            dropped.store(false, Ordering::Release);
        }
        if has_local_file
            && let (Some(Source::Local(path)), Ok(effect)) = (source, &done)
            && *effect == DROPEFFECT_COPY
        {
            let file = path.rsplit(['\\', '/']).next().unwrap_or(path).to_string();
            COPIED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((file, String::new()));
            let _ = PostMessageW(Some(hwnd), WM_GOT, WPARAM(0), LPARAM(0));
        }
        done.map(|_| ())
    }
}

fn post_progress(hwnd: isize, pct: Option<Option<u8>>) {
    *PROGRESS.lock().unwrap_or_else(PoisonError::into_inner) = pct;
    let target = HWND(hwnd as _);
    // SAFETY: posting/invalidating a window that may already be gone only fails, which is harmless.
    // InvalidateRect triggers WM_PAINT even while SHDoDragDrop is inside COM's modal wait loop (which filters WM_APP).
    unsafe {
        let _ = PostMessageW(Some(target), WM_DRAG_PROGRESS, WPARAM(0), LPARAM(0));
        let _ = InvalidateRect(Some(target), None, false);
    }
}

/// Keeps the process-wide COM MTA apartment alive for `RemoteData` objects after their creator thread exits.
fn ensure_mta() -> windows::core::Result<()> {
    static MTA: OnceLock<usize> = OnceLock::new();
    if MTA.get().is_some() {
        return Ok(());
    }
    // SAFETY: process-lifetime MTA usage increment; cookie is intentionally held until process exit.
    let cookie = unsafe { CoIncrementMTAUsage()? };
    let _ = MTA.set(cookie.0 as usize);
    Ok(())
}

/// Shows kurrilo's standalone dark-theme folder-zip prompt and waits for the user's choice.
/// Returns `Some(true)` for `.zip`, `Some(false)` for unpacked, or `None` on Cancel / window close.
fn ask_folder_zip(hwnd: isize, host: &str, folder: &str, size: String, files: usize) -> Option<bool> {
    crate::drag_dialog::ask(HWND(hwnd as _), host, folder, size, files)
}

/// Checks that `%TEMP%`'s drive has at least `needed + 64 MiB` free bytes before fetching.
fn check_temp_space(dir: &Path, needed: u64) -> Result<(), String> {
    let parent = dir.parent().unwrap_or(dir);
    let mut avail = 0u64;
    // SAFETY: valid null-terminated UTF-16 path and output pointer.
    let ok = unsafe { GetDiskFreeSpaceExW(&HSTRING::from(parent.as_os_str()), Some(&mut avail), None, None) };
    if ok.is_ok() && avail < needed.saturating_add(64 * 1024 * 1024) {
        return Err(format!(
            "Not enough free space in TEMP ({} needed, {} free)",
            copy::size(needed),
            copy::size(avail)
        ));
    }
    Ok(())
}

/// Data object for remote file/folder drag-out: delegates drag-image and text formats to `inner`, and resolves
/// `CFSTR_FILEDESCRIPTORW` + `CFSTR_FILECONTENTS` lazily on drop (on Explorer's async background thread).
#[implement(IDataObject, IDataObjectAsyncCapability, Agile = false)]
struct RemoteData {
    inner: AgileReference<IDataObject>,
    hwnd: isize,
    host: String,
    path: String,
    herdr: Option<Herdr>,
    max_bytes: u64,
    folder_zip: DragFolderZip,
    dropped: Arc<AtomicBool>,
    async_mode: AtomicBool,
    in_operation: AtomicBool,
    dir: Arc<TempDir>,
    resolved: Mutex<Option<Option<Vec<DescriptorItem>>>>,
    fmt_desc: u16,
    fmt_contents: u16,
}

impl RemoteData {
    fn resolve(&self) -> Option<Vec<DescriptorItem>> {
        let mut guard = self.resolved.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(cached) = guard.as_ref() {
            return cached.as_ref().map(|items| {
                items
                    .iter()
                    .map(|i| DescriptorItem {
                        win_name: i.win_name.clone(),
                        is_dir: i.is_dir,
                        size: i.size,
                        local_path: i.local_path.clone(),
                    })
                    .collect()
            });
        }
        let fetched = self.fetch_all();
        post_progress(self.hwnd, None);
        match fetched {
            Ok((items, label)) => {
                COPIED
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((label, self.host.clone()));
                // SAFETY: posting to a window that may already be gone only fails, which is harmless.
                let _ = unsafe { PostMessageW(Some(HWND(self.hwnd as _)), WM_GOT, WPARAM(0), LPARAM(0)) };
                let out: Vec<DescriptorItem> = items
                    .iter()
                    .map(|i| DescriptorItem {
                        win_name: i.win_name.clone(),
                        is_dir: i.is_dir,
                        size: i.size,
                        local_path: i.local_path.clone(),
                    })
                    .collect();
                *guard = Some(Some(items));
                Some(out)
            }
            Err(why) => {
                if !why.is_empty() {
                    FAILED.lock().unwrap_or_else(PoisonError::into_inner).push(why);
                    // SAFETY: posting to a window that may already be gone only fails, which is harmless.
                    let _ = unsafe { PostMessageW(Some(HWND(self.hwnd as _)), WM_GOT, WPARAM(0), LPARAM(0)) };
                }
                *guard = Some(None);
                None
            }
        }
    }

    fn fetch_all(&self) -> Result<(Vec<DescriptorItem>, String), String> {
        let sftp = crate::copy::sftp().ok_or("Windows' OpenSSH client isn't installed")?;
        let failed = |e: std::io::Error| format!("kurrilo couldn't start the copy: {e}");
        post_progress(self.hwnd, Some(None));
        crate::copy::elsewhere(&self.host)?;
        let path = match &self.herdr {
            Some((screen, cells)) => crate::herdr::path(&self.host, &self.path, screen, *cells)?,
            None => self.path.clone(),
        };
        if rdrag::has_ssh_segment(&path) {
            return Err("Files inside .ssh can't be dragged out".into());
        }
        let root_name = name(&path);
        let nonce = crate::win::secret().ok_or("kurrilo couldn't start the copy")?[..16].to_string();
        let cmd = rdrag::preflight_command(&path, &nonce);
        let out = crate::herdr::ssh_query(&self.host, &cmd, PREFLIGHT_LIMIT)?;
        let preflight = rdrag::parse_preflight(&out, &nonce, root_name, self.max_bytes).map_err(|e| {
            if e == "That remote file or folder doesn't exist" {
                format!("Not found: {path} — if in sudo, exit sudo or drag full path")
            } else {
                e
            }
        })?;

        std::fs::create_dir(&self.dir.0).map_err(failed)?;
        let stop = Arc::new((AtomicBool::new(false), Mutex::new(None)));
        let done_signal = Arc::new((Mutex::new(false), Condvar::new()));
        let limit = stop.clone();
        let limit_done = done_signal.clone();
        std::thread::spawn(move || {
            let (lock, cvar) = &*limit_done;
            let guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
            let (finished, _) = cvar
                .wait_timeout_while(guard, LIMIT, |done| !*done)
                .unwrap_or_else(PoisonError::into_inner);
            if !*finished {
                let mut job = limit.1.lock().unwrap_or_else(PoisonError::into_inner);
                limit.0.store(true, Ordering::Relaxed);
                job.take();
            }
        });
        struct WakeOnDrop(Arc<(Mutex<bool>, Condvar)>);
        impl Drop for WakeOnDrop {
            fn drop(&mut self) {
                let (lock, cvar) = &*self.0;
                *lock.lock().unwrap_or_else(PoisonError::into_inner) = true;
                cvar.notify_all();
            }
        }
        let _wake = WakeOnDrop(done_signal);

        match preflight {
            Preflight::File { size } => {
                check_temp_space(&self.dir.0, size)?;
                let lines = copy::get_progress(&path, &self.dir.0.to_string_lossy())
                    .ok_or("The file's path is too long to fetch")?;
                let hwnd = self.hwnd;
                match crate::copy::one(&sftp, &self.host, &lines, 0, &stop, &|pct| {
                    post_progress(hwnd, Some(pct));
                }) {
                    Ok(true) => {}
                    Ok(false) => return Err("It took longer than 10 minutes".into()),
                    Err(why) => return Err(why),
                }
                let local = self.dir.0.join(root_name);
                let actual = std::fs::metadata(&local).map_err(failed)?.len();
                if actual > self.max_bytes {
                    return Err(format!(
                        "File exceeded limit of {} during transfer",
                        copy::size(self.max_bytes)
                    ));
                }
                stamp_motw(&local)?;
                Ok((
                    vec![DescriptorItem {
                        win_name: root_name.to_string(),
                        is_dir: false,
                        size: actual,
                        local_path: Some(local),
                    }],
                    root_name.to_string(),
                ))
            }
            Preflight::Folder {
                entries,
                total_bytes,
                file_count,
                suggest_zip,
            } => {
                let can_zip = total_bytes <= rdrag::MAX_ZIP32_BYTES;
                let as_zip = match self.folder_zip {
                    DragFolderZip::Always if can_zip => true,
                    DragFolderZip::Always => {
                        return Err(format!(
                            "Folder is {} (exceeds 4 GB .zip limit; change Zip dragged folders to Never zip in Settings)",
                            copy::size(total_bytes)
                        ));
                    }
                    DragFolderZip::Never => false,
                    DragFolderZip::Ask if suggest_zip && can_zip => {
                        match ask_folder_zip(self.hwnd, &self.host, root_name, copy::size(total_bytes), file_count) {
                            Some(zip) => zip,
                            None => return Err(String::new()),
                        }
                    }
                    DragFolderZip::Ask => false,
                };

                let needed = if as_zip {
                    total_bytes.saturating_mul(2)
                } else {
                    total_bytes
                };
                check_temp_space(&self.dir.0, needed)?;

                let local_root = self.dir.0.join(root_name);
                std::fs::create_dir(&local_root).map_err(failed)?;
                for entry in &entries {
                    if entry.is_dir {
                        let sub = local_root.join(entry.rel.replace('/', "\\"));
                        std::fs::create_dir_all(&sub).map_err(failed)?;
                    }
                }

                let mut done_bytes = 0u64;
                let mut done_files = 0usize;
                let mut actual_total = 0u64;
                let hwnd = self.hwnd;
                for entry in &entries {
                    if entry.is_dir {
                        continue;
                    }
                    let remote_file = format!("{}/{}", path.trim_end_matches('/'), entry.rel);
                    let local_file = local_root.join(entry.rel.replace('/', "\\"));
                    if let Some(parent) = local_file.parent() {
                        std::fs::create_dir_all(parent).map_err(failed)?;
                    }
                    let lines = copy::get_file(&remote_file, &local_file.to_string_lossy())
                        .ok_or("A path inside the folder is too long to fetch")?;
                    let base_bytes = done_bytes;
                    let entry_size = entry.size;
                    let base_files = done_files;
                    match crate::copy::one(&sftp, &self.host, &lines, 0, &stop, &|file_pct| {
                        let cur = base_bytes + entry_size.saturating_mul(u64::from(file_pct.unwrap_or(0))) / 100;
                        let overall = cur
                            .saturating_mul(100)
                            .checked_div(total_bytes)
                            .or_else(|| (base_files * 100).checked_div(file_count).map(|p| p as u64))
                            .map_or(100, |p| p.min(100) as u8);
                        post_progress(hwnd, Some(Some(overall)));
                    }) {
                        Ok(true) => {}
                        Ok(false) => return Err("It took longer than 10 minutes".into()),
                        Err(why) => return Err(why),
                    }
                    let actual = std::fs::metadata(&local_file).map_err(failed)?.len();
                    actual_total = actual_total.saturating_add(actual);
                    if actual_total > self.max_bytes {
                        return Err(format!(
                            "Folder exceeded limit of {} during transfer",
                            copy::size(self.max_bytes)
                        ));
                    }
                    done_bytes = done_bytes.saturating_add(entry.size);
                    done_files += 1;
                    let overall = done_bytes
                        .saturating_mul(100)
                        .checked_div(total_bytes)
                        .map_or(100, |p| p.min(100) as u8);
                    post_progress(hwnd, Some(Some(overall)));
                }

                if as_zip {
                    let zip_name = format!("{root_name}.zip");
                    let zip_path = self.dir.0.join(&zip_name);
                    let zip_size =
                        rdrag::write_zip_from_dir(root_name, &entries, &local_root, &zip_path, self.max_bytes)
                            .map_err(failed)?;
                    stamp_motw(&zip_path)?;
                    Ok((
                        vec![DescriptorItem {
                            win_name: zip_name.clone(),
                            is_dir: false,
                            size: zip_size,
                            local_path: Some(zip_path),
                        }],
                        zip_name,
                    ))
                } else {
                    let mut items = Vec::with_capacity(1 + entries.len());
                    items.push(DescriptorItem {
                        win_name: root_name.to_string(),
                        is_dir: true,
                        size: 0,
                        local_path: Some(local_root.clone()),
                    });
                    for entry in &entries {
                        let win_rel = entry.rel.replace('/', "\\");
                        let win_name = format!("{root_name}\\{win_rel}");
                        if entry.is_dir {
                            items.push(DescriptorItem {
                                win_name,
                                is_dir: true,
                                size: 0,
                                local_path: None,
                            });
                        } else {
                            let local = local_root.join(&win_rel);
                            let sz = std::fs::metadata(&local).map_err(failed)?.len();
                            stamp_motw(&local)?;
                            items.push(DescriptorItem {
                                win_name,
                                is_dir: false,
                                size: sz,
                                local_path: Some(local),
                            });
                        }
                    }
                    let label = format!("{root_name} ({file_count} files)");
                    Ok((items, label))
                }
            }
        }
    }
}

impl IDataObjectAsyncCapability_Impl for RemoteData_Impl {
    fn SetAsyncMode(&self, fdoopasync: BOOL) -> windows::core::Result<()> {
        self.async_mode.store(fdoopasync.as_bool(), Ordering::Release);
        Ok(())
    }

    fn GetAsyncMode(&self) -> windows::core::Result<BOOL> {
        Ok(BOOL::from(self.async_mode.load(Ordering::Acquire)))
    }

    fn StartOperation(&self, _: Ref<windows::Win32::System::Com::IBindCtx>) -> windows::core::Result<()> {
        self.in_operation.store(true, Ordering::Release);
        Ok(())
    }

    fn InOperation(&self) -> windows::core::Result<BOOL> {
        Ok(BOOL::from(self.in_operation.load(Ordering::Acquire)))
    }

    fn EndOperation(
        &self,
        _: HRESULT,
        _: Ref<windows::Win32::System::Com::IBindCtx>,
        _: u32,
    ) -> windows::core::Result<()> {
        self.in_operation.store(false, Ordering::Release);
        Ok(())
    }
}

impl IDataObject_Impl for RemoteData_Impl {
    fn GetData(&self, format: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        if format.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: non-null caller pointer checked above.
        let fmt = unsafe { &*format };
        if fmt.cfFormat == CF_HDROP.0 && (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0 {
            if !self.dropped.load(Ordering::Acquire) {
                return Err(ERROR_CANCELLED.into());
            }
            let items = self
                .resolve()
                .ok_or_else(|| windows::core::Error::from(ERROR_CANCELLED))?;
            let root = items
                .first()
                .and_then(|i| i.local_path.as_deref())
                .ok_or_else(|| windows::core::Error::from(ERROR_CANCELLED))?;
            // Non-async CF_HDROP targets (browsers, editors) may read the path shortly after Drop() returns.
            if !self.in_operation.load(Ordering::Acquire) {
                let keep = self.dir.clone();
                let _ = std::thread::Builder::new().name("drag-keep".into()).spawn(move || {
                    std::thread::sleep(Duration::from_secs(30));
                    drop(keep);
                });
            }
            return build_hdrop_hglobal(root);
        }
        if fmt.cfFormat == self.fmt_desc && (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0 {
            if !self.dropped.load(Ordering::Acquire) {
                return Err(ERROR_CANCELLED.into());
            }
            let items = self
                .resolve()
                .ok_or_else(|| windows::core::Error::from(ERROR_CANCELLED))?;
            return build_descriptor_hglobal(&items);
        }
        if fmt.cfFormat == self.fmt_contents && (fmt.tymed & TYMED_ISTREAM.0 as u32) != 0 {
            if !self.dropped.load(Ordering::Acquire) {
                return Err(ERROR_CANCELLED.into());
            }
            let idx = usize::try_from(fmt.lindex).map_err(|_| windows::core::Error::from(DV_E_LINDEX))?;
            let items = self
                .resolve()
                .ok_or_else(|| windows::core::Error::from(ERROR_CANCELLED))?;
            let item = items.get(idx).ok_or_else(|| windows::core::Error::from(DV_E_LINDEX))?;
            if item.is_dir {
                return Err(DV_E_LINDEX.into());
            }
            let path = item
                .local_path
                .as_ref()
                .ok_or_else(|| windows::core::Error::from(DV_E_LINDEX))?;
            let file = std::fs::File::open(path).map_err(|_| windows::core::Error::from(STG_E_READFAULT))?;
            let stream: IStream = LocalStream {
                file: Mutex::new((file, item.size)),
                _dir: self.dir.clone(),
            }
            .into();
            return Ok(STGMEDIUM {
                tymed: TYMED_ISTREAM.0 as u32,
                u: STGMEDIUM_0 {
                    pstm: ManuallyDrop::new(Some(stream)),
                },
                pUnkForRelease: ManuallyDrop::new(None),
            });
        }
        let inner = self.inner.resolve()?;
        // SAFETY: delegating other formats (CF_UNICODETEXT, ZoneIdentifier, DragImageBits) to apartment-safe inner proxy.
        unsafe { inner.GetData(format) }
    }

    fn GetDataHere(&self, format: *const FORMATETC, medium: *mut STGMEDIUM) -> windows::core::Result<()> {
        let inner = self.inner.resolve()?;
        // SAFETY: apartment-safe COM delegation.
        unsafe { inner.GetDataHere(format, medium) }
    }

    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        if format.is_null() {
            return E_POINTER;
        }
        // SAFETY: non-null caller pointer checked above.
        let fmt = unsafe { &*format };
        if fmt.cfFormat == CF_HDROP.0 && (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0 {
            return S_OK;
        }
        if fmt.cfFormat == self.fmt_desc && (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0 {
            return S_OK;
        }
        if fmt.cfFormat == self.fmt_contents && (fmt.tymed & TYMED_ISTREAM.0 as u32) != 0 {
            return S_OK;
        }
        match self.inner.resolve() {
            // SAFETY: apartment-safe COM delegation.
            Ok(inner) => unsafe { inner.QueryGetData(format) },
            Err(e) => e.code(),
        }
    }

    fn GetCanonicalFormatEtc(&self, format_in: *const FORMATETC, format_out: *mut FORMATETC) -> HRESULT {
        match self.inner.resolve() {
            // SAFETY: apartment-safe COM delegation.
            Ok(inner) => unsafe { inner.GetCanonicalFormatEtc(format_in, format_out) },
            Err(e) => e.code(),
        }
    }

    fn SetData(&self, format: *const FORMATETC, medium: *const STGMEDIUM, release: BOOL) -> windows::core::Result<()> {
        let inner = self.inner.resolve()?;
        // SAFETY: apartment-safe COM delegation (allows IDragSourceHelper::InitializeFromBitmap to attach drag image).
        unsafe { inner.SetData(format, medium, release.as_bool()) }
    }

    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let fmts = [
            formatetc(CF_HDROP.0, -1),
            formatetc(CF_UNICODETEXT.0, -1),
            formatetc(format(w!("ZoneIdentifier")), -1),
        ];
        // SAFETY: valid slice of FORMATETC structs for standard shell enumerator.
        unsafe { SHCreateStdEnumFmtEtc(&fmts) }
    }

    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> windows::core::Result<u32> {
        Err(E_NOTIMPL.into())
    }

    fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(E_NOTIMPL.into())
    }
}

/// Writes NTFS Mark-of-the-Web (`Zone.Identifier` ADS with `ZoneId=3`, Internet zone) on a remotely fetched file
/// so Windows Explorer's `CF_HDROP` copy preserves the stream without popping a "from this website" prompt (DECISIONS N).
fn stamp_motw(path: &Path) -> Result<(), String> {
    let mut ads = path.as_os_str().to_os_string();
    ads.push(":Zone.Identifier");
    std::fs::write(Path::new(&ads), b"[ZoneTransfer]\r\nZoneId=3\r\n")
        .map_err(|e| format!("Could not tag downloaded file: {e}"))
}

/// Builds a `CF_HDROP` (`DROPFILES` + double-NUL-terminated UTF-16 path) `STGMEDIUM` for Explorer's async copy.
fn build_hdrop_hglobal(path: &Path) -> windows::core::Result<STGMEDIUM> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    wide.push(0);
    let header_bytes = size_of::<DROPFILES>();
    let total = wide
        .len()
        .checked_mul(2)
        .and_then(|b| header_bytes.checked_add(b))
        .ok_or_else(|| windows::core::Error::from(E_OUTOFMEMORY))?;
    // SAFETY: GlobalAlloc + writing DROPFILES header and double-NUL UTF-16 path within allocated bounds.
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, total)?;
        let ptr = GlobalLock(mem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(Some(mem));
            return Err(E_OUTOFMEMORY.into());
        }
        let header = DROPFILES {
            pFiles: header_bytes as u32,
            pt: Default::default(),
            fNC: BOOL(0),
            fWide: BOOL(1),
        };
        std::ptr::write_unaligned(ptr.cast::<DROPFILES>(), header);
        std::ptr::copy_nonoverlapping(wide.as_ptr().cast::<u8>(), ptr.add(header_bytes), wide.len() * 2);
        let _ = GlobalUnlock(mem);
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: mem },
            pUnkForRelease: ManuallyDrop::new(None),
        })
    }
}

/// Builds a packed `HGLOBAL` containing `FILEGROUPDESCRIPTORW` (`cItems` + `N * FILEDESCRIPTORW`).
fn build_descriptor_hglobal(items: &[DescriptorItem]) -> windows::core::Result<STGMEDIUM> {
    let count = u32::try_from(items.len()).map_err(|_| windows::core::Error::from(E_OUTOFMEMORY))?;
    let total_size = size_of::<u32>()
        .checked_add(items.len().saturating_mul(size_of::<FILEDESCRIPTORW>()))
        .ok_or_else(|| windows::core::Error::from(E_OUTOFMEMORY))?;
    // SAFETY: GlobalAlloc + writing packed u32 + N FILEDESCRIPTORW structs within exact allocated bounds.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, total_size)?;
        let base = GlobalLock(memory).cast::<u8>();
        if base.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(windows::core::Error::from_thread());
        }
        std::ptr::write_unaligned(base.cast::<u32>(), count);
        let mut cursor = base.add(size_of::<u32>());
        for item in items {
            let mut file_name = [0u16; 260];
            for (to, from) in file_name.iter_mut().take(259).zip(item.win_name.encode_utf16()) {
                *to = from;
            }
            let fd = if item.is_dir {
                FILEDESCRIPTORW {
                    dwFlags: FD_UNICODE.0 as u32 | FD_PROGRESSUI.0 as u32 | FD_ATTRIBUTES.0 as u32,
                    dwFileAttributes: FILE_ATTRIBUTE_DIRECTORY.0,
                    cFileName: file_name,
                    ..Default::default()
                }
            } else {
                FILEDESCRIPTORW {
                    dwFlags: FD_UNICODE.0 as u32
                        | FD_PROGRESSUI.0 as u32
                        | FD_ATTRIBUTES.0 as u32
                        | FD_FILESIZE.0 as u32,
                    dwFileAttributes: FILE_ATTRIBUTE_NORMAL.0,
                    nFileSizeHigh: (item.size >> 32) as u32,
                    nFileSizeLow: item.size as u32,
                    cFileName: file_name,
                    ..Default::default()
                }
            };
            std::ptr::write_unaligned(cursor.cast::<FILEDESCRIPTORW>(), fd);
            cursor = cursor.add(size_of::<FILEDESCRIPTORW>());
        }
        let _ = GlobalUnlock(memory);
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory },
            pUnkForRelease: ManuallyDrop::new(None),
        })
    }
}

/// Read-only `IStream` over a locally fetched temp file. `file` is declared before `_dir` so the handle closes
/// before `TempDir::drop` deletes the folder.
#[implement(IStream)]
struct LocalStream {
    file: Mutex<(std::fs::File, u64)>,
    _dir: Arc<TempDir>,
}

impl ISequentialStream_Impl for LocalStream_Impl {
    fn Read(&self, to: *mut c_void, n: u32, read: *mut u32) -> HRESULT {
        if to.is_null() {
            return if n > 0 { STG_E_INVALIDPOINTER } else { S_OK };
        }
        let mut guard = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: non-null caller buffer of `n` bytes.
        let buf = unsafe { std::slice::from_raw_parts_mut(to.cast::<u8>(), n as usize) };
        match guard.0.read(buf) {
            Ok(got) => {
                if !read.is_null() {
                    // SAFETY: caller's out-pointer.
                    unsafe { *read = got as u32 };
                }
                if got == 0 && n > 0 { S_FALSE } else { S_OK }
            }
            Err(_) => STG_E_READFAULT,
        }
    }

    fn Write(&self, _: *const c_void, _: u32, _: *mut u32) -> HRESULT {
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for LocalStream_Impl {
    fn Seek(&self, by: i64, from: STREAM_SEEK, to: *mut u64) -> windows::core::Result<()> {
        let pos = match from {
            STREAM_SEEK_SET => SeekFrom::Start(by as u64),
            STREAM_SEEK_CUR => SeekFrom::Current(by),
            _ => SeekFrom::End(by),
        };
        let mut guard = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let at = guard
            .0
            .seek(pos)
            .map_err(|_| windows::core::Error::from(STG_E_INVALIDFUNCTION))?;
        if !to.is_null() {
            // SAFETY: caller's out-pointer.
            unsafe { *to = at };
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> windows::core::Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }

    fn CopyTo(&self, to: Ref<IStream>, most: u64, read: *mut u64, written: *mut u64) -> windows::core::Result<()> {
        let to = to.ok()?;
        let (mut got, mut put) = (0u64, 0u64);
        let mut guard = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let mut buffer = vec![0u8; 64 << 10];
        while got < most {
            let n = guard
                .0
                .read(&mut buffer[..(most - got).min(64 << 10) as usize])
                .map_err(|_| windows::core::Error::from(STG_E_READFAULT))?;
            if n == 0 {
                break;
            }
            got += n as u64;
            let mut wrote = 0;
            // SAFETY: `n` bytes of `buffer` and valid out-pointer `wrote`.
            unsafe { to.Write(buffer.as_ptr().cast(), n as u32, Some(&mut wrote)) }.ok()?;
            put += u64::from(wrote);
            if wrote as usize != n {
                return Err(STG_E_MEDIUMFULL.into());
            }
        }
        // SAFETY: caller's optional out-pointers.
        unsafe {
            if !read.is_null() {
                *read = got;
            }
            if !written.is_null() {
                *written = put;
            }
        }
        Ok(())
    }

    fn Commit(&self, _: &STGC) -> windows::core::Result<()> {
        Ok(())
    }

    fn Revert(&self) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Stat(&self, stat: *mut STATSTG, flags: &STATFLAG) -> windows::core::Result<()> {
        if stat.is_null() {
            return Err(E_POINTER.into());
        }
        let guard = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let pwcs_name = if *flags == STATFLAG_NONAME {
            PWSTR::null()
        } else {
            let empty = [0u16];
            // SAFETY: CoTaskMemAlloc for COM-owned name string.
            let mem = unsafe { CoTaskMemAlloc(size_of::<u16>()) }.cast::<u16>();
            if mem.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            // SAFETY: single u16 NUL terminator.
            unsafe { std::ptr::copy_nonoverlapping(empty.as_ptr(), mem, 1) };
            PWSTR(mem)
        };
        // SAFETY: non-null caller pointer checked above.
        unsafe {
            *stat = STATSTG {
                pwcsName: pwcs_name,
                r#type: STGTY_STREAM.0 as u32,
                cbSize: guard.1,
                ..Default::default()
            };
        }
        Ok(())
    }

    fn Clone(&self) -> windows::core::Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}

/// The last step of another computer's path: a name `name_ok` passed.
fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn format(name: PCWSTR) -> u16 {
    // SAFETY: a constant string.
    unsafe { RegisterClipboardFormatW(name) as u16 }
}

fn formatetc(format: u16, lindex: i32) -> FORMATETC {
    FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

/// Puts `bytes` on `data` as `format`, in memory the data object owns once it takes it.
unsafe fn set(data: &IDataObject, format: u16, bytes: &[u8], lindex: i32) -> windows::core::Result<()> {
    // SAFETY: memory of our own, sized for `bytes`; freed here unless SetData took it.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let to = GlobalLock(memory).cast::<u8>();
        if to.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(windows::core::Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
        let _ = GlobalUnlock(memory);
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory },
            pUnkForRelease: ManuallyDrop::new(None),
        };
        data.SetData(&formatetc(format, lindex), &medium, true)
            .inspect_err(|_| {
                let _ = GlobalFree(Some(memory));
            })
    }
}

/// Removes stale `kurrilo-get-*` and `kurrilo-paste-*` temp folders left behind by an earlier crash.
pub(crate) fn sweep() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .path()
            .symlink_metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|e| e > LIMIT));
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if old && (name.starts_with("kurrilo-get-") || name.starts_with("kurrilo-paste-")) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Gives the drag an image of `words` on one line, in the window's colours and the system's message font, beside the
/// cursor; the shell takes the bitmap.
unsafe fn image(hwnd: HWND, data: &IDataObject, words: &str, ellipsis: DRAW_TEXT_FORMAT) -> windows::core::Result<()> {
    // SAFETY: GDI resources created, used and freed on this thread; the bitmap goes to the shell on Ok.
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96);
        let px = |dips: f32| (dips * dpi as f32 / 96.0).round() as i32;
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        let font = SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            metrics.cbSize,
            Some((&raw mut metrics).cast()),
            0,
            dpi,
        )
        .ok()
        .map(|()| CreateFontIndirectW(&metrics.lfMessageFont));
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            if let Some(f) = font {
                let _ = DeleteObject(f.into());
            }
            return Err(E_FAIL.into());
        }
        let previous_font = font.map(|f| SelectObject(dc, f.into()));
        let mut wide: Vec<u16> = words.encode_utf16().collect();
        let (pad_x, pad_y, max_w) = (px(12.0), px(7.0), px(340.0));
        let mut box_ = RECT::default();
        let flags = DT_SINGLELINE | DT_NOPREFIX;
        DrawTextW(dc, &mut wide, &mut box_, flags | DT_CALCRECT);
        let width = (box_.right + pad_x * 2).min(max_w).max(px(40.0));
        let height = (box_.bottom + pad_y * 2).max(px(28.0));

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut pixels, None, 0)?;
        let previous_bitmap = SelectObject(dc, bitmap.into());
        let len = width as usize * height as usize;
        // #282C34 behind, a 1-pixel #4CC2FF edge, white words.
        let slice = std::slice::from_raw_parts_mut(pixels.cast::<u32>(), len);
        for y in 0..height as usize {
            for x in 0..width as usize {
                let edge = x == 0 || y == 0 || x + 1 == width as usize || y + 1 == height as usize;
                slice[y * width as usize + x] = if edge { 0xFF4CC2FF } else { 0xFF282C34 };
            }
        }
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FFFFFF));
        let mut text_rect = RECT {
            left: pad_x,
            top: 0,
            right: width - pad_x,
            bottom: height,
        };
        DrawTextW(dc, &mut wide, &mut text_rect, flags | DT_VCENTER | ellipsis);
        let _ = GdiFlush();
        for p in slice {
            *p |= 0xFF00_0000;
        }
        SelectObject(dc, previous_bitmap);
        if let Some(prev) = previous_font {
            SelectObject(dc, prev);
        }
        let _ = DeleteDC(dc);
        if let Some(f) = font {
            let _ = DeleteObject(f.into());
        }
        let helper: IDragSourceHelper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)?;
        let drag_image = SHDRAGIMAGE {
            sizeDragImage: SIZE { cx: width, cy: height },
            ptOffset: POINT {
                x: -px(16.0),
                y: height / 2,
            },
            hbmpDragImage: bitmap,
            crColorKey: COLORREF(0),
        };
        if let Err(e) = helper.InitializeFromBitmap(&drag_image, data) {
            let _ = DeleteObject(bitmap.into());
            return Err(e);
        }
        Ok(())
    }
}

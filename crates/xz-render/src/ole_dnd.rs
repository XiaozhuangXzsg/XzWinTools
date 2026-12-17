//! Native Windows OLE Drag-and-Drop (`IDropTarget` + `DoDragDrop`) for the Dynamic Island
//! File Shelf. Enables hover-expanded "松开鼠标暂放文件" drop-zone feedback while dragging
//! files over the Notch/Capsule AND dragging staged files back out into external apps.

use std::{
    cell::Cell,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr,
    sync::{Arc, Mutex},
};
use windows::{
    core::{implement, w, Error, Result, HRESULT},
    Win32::{
        Foundation::{
            GlobalFree, BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS,
            DV_E_FORMATETC, E_NOTIMPL, E_POINTER, HGLOBAL, HWND, LPARAM, POINTL, S_FALSE, S_OK,
            WPARAM,
        },
        System::{
            Com::{
                IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumFORMATETC_Impl,
                IEnumSTATDATA, DATADIR_GET, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0,
                TYMED_HGLOBAL,
            },
            DataExchange::RegisterClipboardFormatW,
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT},
            Ole::{
                DoDragDrop, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl,
                RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_HDROP, DROPEFFECT,
                DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
            },
            SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
        },
        UI::{
            Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, VK_SHIFT},
            Shell::{DragQueryFileW, DROPFILES, HDROP},
            WindowsAndMessaging::{PostMessageW, WM_APP},
        },
    },
};

pub(crate) const WM_OLE_DND_NOTIFY: u32 = WM_APP + 42;

#[derive(Clone, Debug)]
pub(crate) enum OleDropEvent {
    Enter,
    Leave,
    Drop(Vec<PathBuf>),
}

pub(crate) struct OleDropGuard {
    hwnd: HWND,
    queue: Arc<Mutex<Vec<OleDropEvent>>>,
}

impl OleDropGuard {
    /// Registers an OLE `IDropTarget` on `hwnd` (caller thread MUST have called `OleInitialize`).
    pub(crate) fn register(hwnd: HWND) -> Result<Self> {
        let queue = Arc::new(Mutex::new(Vec::new()));
        let target: IDropTarget = IslandDropTarget {
            hwnd,
            queue: queue.clone(),
            accepting: Cell::new(false),
        }
        .into();
        unsafe { RegisterDragDrop(hwnd, &target)? };
        Ok(Self { hwnd, queue })
    }

    pub(crate) fn drain(&self) -> Vec<OleDropEvent> {
        self.queue
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }
}

impl Drop for OleDropGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(self.hwnd);
        }
    }
}

fn hdrop_format() -> FORMATETC {
    global_format(CF_HDROP.0)
}

fn global_format(format: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: format,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn has_hdrop(data: Option<&IDataObject>) -> bool {
    let Some(obj) = data else {
        return false;
    };
    let fmt = hdrop_format();
    unsafe { obj.QueryGetData(&fmt).is_ok() }
}

fn extract_hdrop_paths(data: Option<&IDataObject>) -> Vec<PathBuf> {
    let Some(obj) = data else {
        return Vec::new();
    };
    let fmt = hdrop_format();
    let Ok(mut medium) = (unsafe { obj.GetData(&fmt) }) else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    unsafe {
        if medium.tymed == windows::Win32::System::Com::TYMED_HGLOBAL.0 as u32 {
            let hdrop = HDROP(medium.u.hGlobal.0);
            if !hdrop.0.is_null() {
                let count = DragQueryFileW(hdrop, u32::MAX, None).min(xz_core::SHELF_LIMIT as u32);
                for index in 0..count {
                    let len = DragQueryFileW(hdrop, index, None) as usize;
                    if len == 0 {
                        continue;
                    }
                    let mut wide = vec![0u16; len + 1];
                    let read = DragQueryFileW(hdrop, index, Some(&mut wide)) as usize;
                    if read > 0 {
                        paths.push(PathBuf::from(String::from_utf16_lossy(&wide[..read])));
                    }
                }
            }
        }
        ReleaseStgMedium(&mut medium);
    }
    paths
}

#[implement(IDropTarget)]
struct IslandDropTarget {
    hwnd: HWND,
    queue: Arc<Mutex<Vec<OleDropEvent>>>,
    accepting: Cell<bool>,
}

impl IslandDropTarget {
    fn emit(&self, event: OleDropEvent) {
        if let Ok(mut q) = self.queue.lock() {
            q.push(event);
        }
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_OLE_DND_NOTIFY, WPARAM(0), LPARAM(0));
        }
    }
}

impl IDropTarget_Impl for IslandDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let ok = !SELF_DRAG_ACTIVE.get() && has_hdrop(pdataobj);
        self.accepting.set(ok);
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            }
        }
        if ok {
            self.emit(OleDropEvent::Enter);
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = if self.accepting.get() {
                    DROPEFFECT_COPY
                } else {
                    DROPEFFECT_NONE
                };
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if self.accepting.replace(false) {
            self.emit(OleDropEvent::Leave);
        }
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.accepting.set(false);
        if SELF_DRAG_ACTIVE.get() {
            if !pdweffect.is_null() {
                unsafe { *pdweffect = DROPEFFECT_NONE };
            }
            return Ok(());
        }
        let paths = extract_hdrop_paths(pdataobj);
        let ok = !paths.is_empty();
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            }
        }
        if ok {
            self.emit(OleDropEvent::Drop(paths));
        } else {
            self.emit(OleDropEvent::Leave);
        }
        Ok(())
    }
}

// ============================================================================
// Outgoing OLE File Drag (`DoDragDrop` with standard `CF_HDROP`)
// ============================================================================

thread_local! {
    static SELF_DRAG_ACTIVE: Cell<bool> = const { Cell::new(false) };
}

struct SelfDragGuard;

impl Drop for SelfDragGuard {
    fn drop(&mut self) {
        SELF_DRAG_ACTIVE.set(false);
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct DragOutOutcome {
    pub dropped: bool,
    pub moved: bool,
}

#[implement(IDropSource)]
struct FileDropSource;

impl IDropSource_Impl for FileDropSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
            return DRAGDROP_S_DROP;
        }
        S_OK
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[implement(IDataObject)]
struct FileDropDataObject {
    paths: Vec<PathBuf>,
    preferred_format: Option<u16>,
    prefer_move: bool,
}

fn alloc_global(bytes: usize, fill: impl FnOnce(*mut u8)) -> Result<HGLOBAL> {
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes)?;
        let locked = GlobalLock(handle);
        if locked.is_null() {
            let error = Error::from_win32();
            let _ = GlobalFree(handle);
            return Err(error);
        }
        fill(locked.cast());
        let _ = GlobalUnlock(handle);
        Ok(handle)
    }
}

impl FileDropDataObject {
    fn alloc_hdrop(&self) -> Result<HGLOBAL> {
        let mut wide: Vec<u16> = Vec::new();
        for path in &self.paths {
            wide.extend(path.as_os_str().encode_wide());
            wide.push(0);
        }
        wide.push(0); // Double NUL terminator required by DROPFILES
        let header_size = size_of::<DROPFILES>();
        let path_bytes = std::mem::size_of_val(wide.as_slice());
        alloc_global(header_size + path_bytes, |locked| unsafe {
            let df = locked.cast::<DROPFILES>();
            (*df).pFiles = header_size as u32;
            (*df).fWide = BOOL(1);
            ptr::copy_nonoverlapping(
                wide.as_ptr().cast::<u8>(),
                locked.add(header_size),
                path_bytes,
            );
        })
    }

    fn alloc_preferred_effect(&self) -> Result<HGLOBAL> {
        let effect = if self.prefer_move {
            DROPEFFECT_MOVE
        } else {
            DROPEFFECT_COPY
        };
        alloc_global(size_of::<u32>(), |locked| unsafe {
            locked.cast::<u32>().write(effect.0);
        })
    }
}

#[implement(IEnumFORMATETC)]
struct FormatEtcEnum {
    formats: Vec<FORMATETC>,
    cursor: Cell<usize>,
}

impl IEnumFORMATETC_Impl for FormatEtcEnum_Impl {
    fn Next(&self, celt: u32, rgelt: *mut FORMATETC, pceltfetched: *mut u32) -> HRESULT {
        if !pceltfetched.is_null() {
            unsafe { *pceltfetched = 0 };
        }
        if celt == 0 {
            return S_OK;
        }
        if rgelt.is_null() || (celt != 1 && pceltfetched.is_null()) {
            return E_POINTER;
        }

        let start = self.cursor.get();
        let count = (self.formats.len() - start).min(celt as usize);
        // Both formats have null target-device pointers, so a shallow copy is sufficient.
        unsafe {
            ptr::copy_nonoverlapping(self.formats.as_ptr().add(start), rgelt, count);
            if !pceltfetched.is_null() {
                *pceltfetched = count as u32;
            }
        }
        self.cursor.set(start + count);
        if count == celt as usize {
            S_OK
        } else {
            S_FALSE
        }
    }

    fn Skip(&self, celt: u32) -> Result<()> {
        let start = self.cursor.get();
        let count = (self.formats.len() - start).min(celt as usize);
        self.cursor.set(start + count);
        if count == celt as usize {
            Ok(())
        } else {
            Err(Error::from_hresult(S_FALSE))
        }
    }

    fn Reset(&self) -> Result<()> {
        self.cursor.set(0);
        Ok(())
    }

    fn Clone(&self) -> Result<IEnumFORMATETC> {
        Ok(FormatEtcEnum {
            formats: self.formats.clone(),
            cursor: Cell::new(self.cursor.get()),
        }
        .into())
    }
}

impl IDataObject_Impl for FileDropDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> Result<STGMEDIUM> {
        if self.QueryGetData(pformatetcin) != S_OK {
            return Err(Error::from_hresult(DV_E_FORMATETC));
        }
        let hglobal = if unsafe { (*pformatetcin).cfFormat } == CF_HDROP.0 {
            self.alloc_hdrop()?
        } else {
            self.alloc_preferred_effect()?
        };
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: hglobal },
            pUnkForRelease: std::mem::ManuallyDrop::new(None),
        })
    }

    fn GetDataHere(&self, _pformatetcin: *const FORMATETC, _pmedium: *mut STGMEDIUM) -> Result<()> {
        Err(Error::from_hresult(E_NOTIMPL))
    }

    fn QueryGetData(&self, pformatetcin: *const FORMATETC) -> HRESULT {
        if pformatetcin.is_null() {
            return DV_E_FORMATETC;
        }
        let fmt = unsafe { &*pformatetcin };
        if (fmt.cfFormat == CF_HDROP.0 || Some(fmt.cfFormat) == self.preferred_format)
            && fmt.dwAspect == DVASPECT_CONTENT.0
            && (fmt.tymed & (TYMED_HGLOBAL.0 as u32)) != 0
        {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetCanonicalFormatEtc(
        &self,
        _pformatectin: *const FORMATETC,
        pformatetcout: *mut FORMATETC,
    ) -> HRESULT {
        if !pformatetcout.is_null() {
            unsafe {
                (*pformatetcout).ptd = ptr::null_mut();
            }
        }
        S_FALSE
    }

    fn SetData(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *const STGMEDIUM,
        _frelease: BOOL,
    ) -> Result<()> {
        Err(Error::from_hresult(E_NOTIMPL))
    }

    fn EnumFormatEtc(&self, dwdirection: u32) -> Result<IEnumFORMATETC> {
        if dwdirection != DATADIR_GET.0 as u32 {
            return Err(Error::from_hresult(E_NOTIMPL));
        }
        let mut formats = vec![hdrop_format()];
        if let Some(format) = self.preferred_format {
            formats.push(global_format(format));
        }
        Ok(FormatEtcEnum {
            formats,
            cursor: Cell::new(0),
        }
        .into())
    }

    fn DAdvise(
        &self,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _padvsink: Option<&IAdviseSink>,
    ) -> Result<u32> {
        Err(Error::from_hresult(E_NOTIMPL))
    }

    fn DUnadvise(&self, _dwconnection: u32) -> Result<()> {
        Err(Error::from_hresult(E_NOTIMPL))
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(Error::from_hresult(E_NOTIMPL))
    }
}

/// Initiates a native Windows OLE file drag-out from the File Shelf to any external app
/// (Explorer, Desktop, WeChat, browser upload dropzone, etc.).
pub(crate) fn start_file_drag_out(paths: &[PathBuf]) -> DragOutOutcome {
    if paths.is_empty() || SELF_DRAG_ACTIVE.replace(true) {
        return DragOutOutcome::default();
    }
    let _drag = SelfDragGuard;
    let (prefer_move, preferred_format) = unsafe {
        let _ = ReleaseCapture();
        let prefer_move = GetKeyState(VK_SHIFT.0 as i32) < 0;
        let format = RegisterClipboardFormatW(w!("Preferred DropEffect")) as u16;
        (prefer_move, (format != 0).then_some(format))
    };
    let data_obj: IDataObject = FileDropDataObject {
        paths: paths.to_vec(),
        preferred_format,
        prefer_move,
    }
    .into();
    let drop_src: IDropSource = FileDropSource.into();
    let mut effect = DROPEFFECT_NONE;
    let hr = unsafe {
        DoDragDrop(
            &data_obj,
            &drop_src,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
            &mut effect,
        )
    };
    DragOutOutcome {
        dropped: hr == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE,
        moved: hr == DRAGDROP_S_DROP && (effect.0 & DROPEFFECT_MOVE.0) != 0,
    }
}

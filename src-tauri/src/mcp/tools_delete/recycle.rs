// 职责：通过 Windows Shell 将已核验的原件移入系统回收站。
// 输入：已固定父级内的绝对路径与源文件句柄。
// 输出：仅接受 Shell 确认创建了回收站条目的删除结果。
use std::{
    ffi::OsString,
    fs::File,
    mem::MaybeUninit,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use windows::{
    core::{implement, Error, Ref, Result as WinResult, HRESULT, PCWSTR},
    Win32::{
        Foundation::E_ABORT,
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        },
        UI::Shell::{
            FileOperation, IFileOperation, IFileOperationProgressSink,
            IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName,
            FOFX_EARLYFAILURE, FOFX_NOCOPYHOOKS, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO,
            FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_NO_CONNECTED_ELEMENTS, FOF_SILENT,
            SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
        },
    },
};
use windows_sys::Win32::Storage::FileSystem::GetFileInformationByHandle;

use crate::models::IpcError;

use super::disk::open_file;

pub(super) fn recycle(path: &Path, original: &File) -> Result<(), IpcError> {
    let identity = file_id(original)?;
    recycle_item(path, identity).map_err(|error| {
        IpcError::new(
            "mcp_recycle_failed",
            format!(
                "Windows 未确认将原件移入系统回收站 ({:#010X})。",
                error.code().0 as u32
            ),
        )
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileId {
    volume: u32,
    index_high: u32,
    index_low: u32,
}

fn file_id(file: &File) -> std::io::Result<FileId> {
    let mut info = MaybeUninit::uninit();
    // SAFETY: the file and output buffer are live for this call.
    let succeeded = unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) };
    if succeeded == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the call above filled the output buffer.
    let info = unsafe { info.assume_init() };
    Ok(FileId {
        volume: info.dwVolumeSerialNumber,
        index_high: info.nFileIndexHigh,
        index_low: info.nFileIndexLow,
    })
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: this guard exists only after successful COM initialization on this thread.
        unsafe { CoUninitialize() };
    }
}

fn recycle_item(path: &Path, identity: FileId) -> WinResult<()> {
    let shell_path = crate::external::shell_path(path);
    let wide: Vec<u16> = shell_path.as_os_str().encode_wide().chain([0]).collect();
    let completed = Arc::new(Mutex::new(None));
    // SAFETY: this runs synchronously on the writer thread. The strings and COM callback
    // remain live for the complete operation, and interfaces drop before the apartment.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
        let _apartment = Apartment;
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
        op.SetOperationFlags(
            FOFX_RECYCLEONDELETE
                | FOF_ALLOWUNDO
                | FOF_SILENT
                | FOF_NOCONFIRMATION
                | FOF_NOERRORUI
                | FOFX_EARLYFAILURE
                | FOFX_NOCOPYHOOKS
                | FOF_NO_CONNECTED_ELEMENTS,
        )?;
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)?;
        if !matches_source(&item, path)? {
            return Err(E_ABORT.into());
        }
        let sink: IFileOperationProgressSink = Progress {
            path: path.to_path_buf(),
            source_id: identity,
            completed: Arc::clone(&completed),
        }
        .into();
        op.DeleteItem(&item, &sink)?;
        let performed = op.PerformOperations();
        let outcome = completed.lock().map_err(|_| Error::from(E_ABORT))?.take();
        if let Some(outcome) = outcome {
            return outcome;
        }
        performed?;
        Err(E_ABORT.into())
    }
}

fn matches_source(item: &IShellItem, path: &Path) -> WinResult<bool> {
    use crate::media::paths::path_key;
    // SAFETY: GetDisplayName transfers ownership of a terminated COM string to the caller.
    let shell_path = unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        if name.is_null() {
            return Err(E_ABORT.into());
        }
        let path = OsString::from_wide(name.as_wide());
        CoTaskMemFree(Some(name.0.cast()));
        path
    };
    let expected = path_key(path).map_err(|_| Error::from(E_ABORT))?;
    Ok(path_key(Path::new(&shell_path)).is_ok_and(|actual| actual == expected))
}

#[implement(IFileOperationProgressSink)]
struct Progress {
    path: PathBuf,
    source_id: FileId,
    completed: Arc<Mutex<Option<WinResult<()>>>>,
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Progress_Impl {
    fn PreDeleteItem(&self, flags: u32, item: Ref<IShellItem>) -> WinResult<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0
            || !matches_source(item.ok()?, &self.path)?
        {
            return Err(E_ABORT.into());
        }
        let identity = open_file(&self.path, false).and_then(|file| file_id(&file));
        if identity.ok() != Some(self.source_id) {
            return Err(E_ABORT.into());
        }
        Ok(())
    }

    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        result: HRESULT,
        recycled: Ref<IShellItem>,
    ) -> WinResult<()> {
        let mut completed = self.completed.lock().map_err(|_| Error::from(E_ABORT))?;
        *completed = Some(result.ok().and_then(|_| recycled.ok().map(|_| ())));
        Ok(())
    }

    fn StartOperations(&self) -> WinResult<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> WinResult<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Err(E_ABORT.into())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> WinResult<()> {
        Err(E_ABORT.into())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> WinResult<()> {
        Err(E_ABORT.into())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Err(E_ABORT.into())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> WinResult<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> WinResult<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> WinResult<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> WinResult<()> {
        Ok(())
    }
}

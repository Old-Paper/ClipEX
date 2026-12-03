// 职责：启动并持有低优先级的 Windows Sidecar 进程树。
// 输入：可信绝对可执行路径、参数及显式应用退出信号。
// 输出：可轮询的根进程及 stdout 管道；关闭 Job 时回收整棵进程树。
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::mem::{size_of, size_of_val};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::path::Path;
use std::process::ExitStatus;
use std::ptr::{null, null_mut};
use std::sync::{LazyLock, Mutex, MutexGuard};

use super::job_args::{filtered_environment, push_arg};
use windows_sys::Win32::Foundation::{
    DuplicateHandle, SetHandleInformation, DUPLICATE_SAME_ACCESS, GENERIC_READ, GENERIC_WRITE,
    HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetCurrentProcess, GetExitCodeProcess,
    InitializeProcThreadAttributeList, SetPriorityClass, UpdateProcThreadAttribute,
    WaitForSingleObject, BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT,
    EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

#[derive(Default)]
struct Jobs {
    stopping: bool,
    handles: HashMap<usize, OwnedHandle>,
}

static JOBS: LazyLock<Mutex<Jobs>> = LazyLock::new(Mutex::default);

fn jobs() -> MutexGuard<'static, Jobs> {
    JOBS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn lower_priority() -> io::Result<()> {
    // SAFETY: the pseudo-handle denotes this process and must not be closed.
    success(unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) })
}

/// Final app shutdown only. Prevents new spawns and closes every registered Job.
pub fn stop_all() {
    let mut jobs = jobs();
    jobs.stopping = true;
    jobs.handles.clear();
}

pub struct JobChild {
    // The process handle remains usable for status after the registry closes the Job.
    process: OwnedHandle,
    job_key: usize,
    pub stdout: Option<File>,
}

impl JobChild {
    pub fn try_wait(&self) -> io::Result<Option<ExitStatus>> {
        let process = self.process.as_raw_handle();
        // SAFETY: process is owned and valid; waiting is nonblocking.
        match unsafe { WaitForSingleObject(process, 0) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                let mut code = 0;
                // SAFETY: process is valid and code has room for one DWORD.
                success(unsafe { GetExitCodeProcess(process, &mut code) })?;
                Ok(Some(ExitStatus::from_raw(code)))
            }
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub fn kill(&self) {
        // Job closure kills the root and descendants without waiting on pipe EOF.
        jobs().handles.remove(&self.job_key);
    }
}

impl Drop for JobChild {
    fn drop(&mut self) {
        self.kill();
    }
}

pub fn spawn(
    executable: &Path,
    args: impl IntoIterator<Item = impl AsRef<OsStr>>,
) -> io::Result<JobChild> {
    spawn_with_input(executable, args, None)
}

pub(crate) fn spawn_with_input(
    executable: &Path,
    args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    source: Option<&File>,
) -> io::Result<JobChild> {
    if !executable.is_absolute() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "relative path"));
    }
    let mut command = Vec::new();
    push_arg(&mut command, executable.as_os_str())?;
    for arg in args {
        command.push(b' ' as u16);
        push_arg(&mut command, arg.as_ref())?;
    }
    command.push(0);
    let program: Vec<_> = executable.as_os_str().encode_wide().chain([0]).collect();
    let environment = filtered_environment()?;
    let mut jobs = jobs();
    if jobs.stopping {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "app exiting"));
    }
    // SAFETY: null security attributes create an unnamed, non-inheritable Job.
    let job = unsafe { own(CreateJobObjectW(null(), null())) }?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: limits is initialized and the size and information class match.
    success(unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&limits) as u32,
        )
    })?;
    let (stdout, output, null_io) = child_io()?;
    let job_list = [job.as_raw_handle()];
    let input = source.map(inheritable).transpose()?;
    let mut inherited = vec![output.as_raw_handle(), null_io.as_raw_handle()];
    if let Some(input) = &input {
        inherited.push(input.as_raw_handle());
    }
    let mut storage = Vec::new();
    let mut bytes = 0;
    // SAFETY: null list queries the size; backing storage stays aligned and live.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes) };
    storage.resize(bytes.div_ceil(size_of::<usize>()), 0usize);
    let list = storage.as_mut_ptr().cast();
    // SAFETY: storage covers the required byte count and both arrays outlive the list.
    success(unsafe { InitializeProcThreadAttributeList(list, 2, 0, &mut bytes) })?;
    let result = (|| {
        for (key, handles) in [
            (PROC_THREAD_ATTRIBUTE_JOB_LIST, job_list.as_slice()),
            (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, inherited.as_slice()),
        ] {
            // SAFETY: list was initialized and values remain live through CreateProcessW.
            success(unsafe {
                UpdateProcThreadAttribute(
                    list,
                    0,
                    key as usize,
                    handles.as_ptr().cast(),
                    size_of_val(handles),
                    null_mut(),
                    null(),
                )
            })?;
        }
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of_val(&startup) as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = *inherited.last().expect("NUL or input handle");
        startup.StartupInfo.hStdOutput = inherited[0];
        startup.StartupInfo.hStdError = inherited[1];
        startup.lpAttributeList = list;
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: all pointers remain live; no user code can run without Job association.
        success(unsafe {
            CreateProcessW(
                program.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_UNICODE_ENVIRONMENT
                    | CREATE_NO_WINDOW
                    | BELOW_NORMAL_PRIORITY_CLASS,
                environment.as_ptr().cast(),
                null(),
                &startup.StartupInfo,
                &mut info,
            )
        })?;
        // SAFETY: success returned new, uniquely owned process and thread handles.
        unsafe {
            drop(OwnedHandle::from_raw_handle(info.hThread));
            Ok::<_, io::Error>(OwnedHandle::from_raw_handle(info.hProcess))
        }
    })();
    // SAFETY: list initialized once and is deleted before freeing the storage and arrays.
    unsafe { DeleteProcThreadAttributeList(list) };
    let process = result?;
    // Live process handles are unique, including after exit until the handle is closed.
    let job_key = process.as_raw_handle() as usize;
    jobs.handles.insert(job_key, job);
    Ok(JobChild {
        process,
        job_key,
        stdout: Some(stdout),
    })
}

fn inheritable(file: &File) -> io::Result<OwnedHandle> {
    let mut handle = null_mut();
    // SAFETY: file is live and DuplicateHandle initializes its independent owned handle.
    unsafe {
        let me = GetCurrentProcess();
        success(DuplicateHandle(
            me,
            file.as_raw_handle(),
            me,
            &mut handle,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        ))?;
        own(handle)
    }
}

fn child_io() -> io::Result<(File, OwnedHandle, OwnedHandle)> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 1,
    };
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: valid output pointers and initialized attributes; ownership transfers on success.
    success(unsafe { CreatePipe(&mut read, &mut write, &attributes, 0) })?;
    let (read, write) = unsafe {
        (
            File::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    };
    // SAFETY: only change the inheritance bit on the live parent read handle.
    success(unsafe { SetHandleInformation(read.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) })?;
    // SAFETY: a NUL-terminated device name and valid security attributes.
    let null_io = unsafe {
        own(CreateFileW(
            [78u16, 85, 76, 0].as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            &attributes,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        ))
    }?;
    Ok((read, write, null_io))
}

// Caller transfers a valid raw handle, or passes the failure sentinel from a Win32 API.
unsafe fn own(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }
}

fn success(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

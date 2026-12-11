// 职责：核对 Windows 回收站中的精确测试条目并回收测试残留。
// 输入：位于隔离临时库中的原文件绝对路径。
// 输出：原路径匹配的回收站文件及仅针对该条目的清理。
use std::{
    fs, io,
    mem::size_of,
    os::windows::{
        fs::MetadataExt,
        io::{FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null_mut, NonNull},
};

use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::ConvertSidToStringSidW, GetTokenInformation, TokenUser, TOKEN_QUERY,
        TOKEN_USER,
    },
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

pub(super) struct RecycledFile {
    original: String,
    directories: [PathBuf; 2],
}

impl RecycledFile {
    pub(super) fn new(fixture: &Path, relative: &str) -> io::Result<Self> {
        let fixture = fixture.canonicalize()?;
        assert!(fixture
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("clipex-"));
        let mut components = fixture.components();
        let Some(Component::Prefix(volume)) = components.next() else {
            panic!("expected a local Windows volume: {fixture:?}");
        };
        let Prefix::VerbatimDisk(letter) = volume.kind() else {
            panic!("expected a local drive: {fixture:?}");
        };
        let recycle = PathBuf::from(format!("{}:\\$Recycle.Bin", char::from(letter)));
        let user_bin = recycle.join(current_sid()?);
        let original = fixture.join("library").join(relative).canonicalize()?;
        assert!(
            original.starts_with(&fixture),
            "recycle test escaped its fixture"
        );
        let original = original
            .to_str()
            .unwrap()
            .strip_prefix(r"\\?\")
            .unwrap()
            .to_owned();
        Ok(Self {
            original,
            directories: [recycle, user_bin],
        })
    }

    pub(super) fn assert_payload(&self, expected: &[u8]) {
        let entries = self.entries().unwrap();
        assert_eq!(
            entries.len(),
            1,
            "expected one recycle entry for {}",
            self.original
        );
        assert_eq!(fs::read(&entries[0].1).unwrap(), expected);
    }

    pub(super) fn assert_absent(&self) {
        assert!(
            self.entries().unwrap().is_empty(),
            "unexpected recycle entry for {}",
            self.original
        );
    }

    pub(super) fn cleanup(&self) -> io::Result<()> {
        for (info, data) in self.entries()? {
            fs::remove_file(data)?;
            fs::remove_file(info)?;
        }
        Ok(())
    }

    fn entries(&self) -> io::Result<Vec<(PathBuf, PathBuf)>> {
        for dir in &self.directories {
            match fs::symlink_metadata(dir) {
                Ok(meta) if meta.is_dir() && !is_reparse(&meta) => (),
                Ok(_) => return Err(io::Error::other("unexpected recycle-bin directory type")),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
                Err(error) => return Err(error),
            }
        }
        let mut matching = Vec::new();
        let dir = &self.directories[1];
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(suffix) = name.to_str().and_then(|name| name.strip_prefix("$I")) else {
                continue;
            };
            if !suffix.to_ascii_lowercase().ends_with(".mp3") {
                continue;
            }
            let info = entry.path();
            let meta = fs::symlink_metadata(&info)?;
            if !meta.is_file() || is_reparse(&meta) || meta.len() > 128 * 1024 {
                continue;
            }
            if original_path(&fs::read(&info)?).as_deref() != Some(self.original.as_str()) {
                continue;
            }
            let data = dir.join(format!("$R{suffix}"));
            let meta = fs::symlink_metadata(&data)?;
            if !meta.is_file() || is_reparse(&meta) {
                return Err(io::Error::other("unexpected recycle payload type"));
            }
            matching.push((info, data));
        }
        Ok(matching)
    }
}

impl Drop for RecycledFile {
    fn drop(&mut self) {
        if let Err(error) = self.cleanup() {
            eprintln!(
                "failed to clean recycle entry for {}: {error}",
                self.original
            );
        }
    }
}

fn is_reparse(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

fn original_path(info: &[u8]) -> Option<String> {
    let version = u64::from_le_bytes(info.get(..8)?.try_into().ok()?);
    let bytes = match version {
        1 => info.get(24..)?,
        2 => {
            let size = u32::from_le_bytes(info.get(24..28)?.try_into().ok()?) as usize;
            info.get(28..28 + size.checked_mul(2)?)?
        }
        _ => return None,
    };
    let wide: Vec<_> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|unit| *unit != 0)
        .collect();
    let path = String::from_utf16(&wide).ok()?;
    Some(path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned())
}

fn current_sid() -> io::Result<String> {
    // SAFETY: the token handle and API-allocated SID string are closed by their owners.
    unsafe {
        let mut handle = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) == 0 {
            return Err(io::Error::last_os_error());
        }
        let _token = OwnedHandle::from_raw_handle(handle);
        let mut size = 0;
        GetTokenInformation(handle, TokenUser, null_mut(), 0, &mut size);
        if size < size_of::<TOKEN_USER>() as u32 {
            return Err(io::Error::last_os_error());
        }
        let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        if GetTokenInformation(
            handle,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let text = NonNull::new(text).expect("SID string returned by Windows");
        let count = (0..).take_while(|&i| *text.as_ptr().add(i) != 0).count();
        let result = String::from_utf16(std::slice::from_raw_parts(text.as_ptr(), count));
        LocalFree(text.as_ptr().cast());
        result.map_err(io::Error::other)
    }
}

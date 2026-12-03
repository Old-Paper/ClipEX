// 职责：构造 Windows Sidecar 的命令行和私有环境块。
// 输入：UTF-16 参数和系统环境快照。
// 输出：符合 CRT 解析规则的参数，以及仅供对应 Sidecar 的私有环境。
use std::{cell::RefCell, ffi::OsStr, io, os::windows::ffi::OsStrExt};
use windows_sys::Win32::System::Environment::{FreeEnvironmentStringsW, GetEnvironmentStringsW};
use zeroize::Zeroizing;

struct RcloneEnv {
    http: Option<String>,
    https: Option<String>,
    config_pass: Option<Zeroizing<String>>,
}

thread_local! {
    static RCLONE_ENV: RefCell<Option<RcloneEnv>> = const { RefCell::new(None) };
}

pub(crate) fn with_rclone_env<T>(
    http: Option<&str>,
    https: Option<&str>,
    config_pass: Option<&str>,
    spawn: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<RcloneEnv>);
    impl Drop for Restore {
        fn drop(&mut self) {
            RCLONE_ENV.with(|slot| slot.replace(self.0.take()));
        }
    }

    let env = RcloneEnv {
        http: http.map(str::to_owned),
        https: https.map(str::to_owned),
        config_pass: config_pass.map(|value| Zeroizing::new(value.to_owned())),
    };
    // The frozen Job builds and copies its environment synchronously in the calling thread.
    let _restore = Restore(RCLONE_ENV.with(|slot| slot.replace(Some(env))));
    spawn()
}

pub(super) fn push_arg(command: &mut Vec<u16>, arg: &OsStr) -> io::Result<()> {
    // Quote for the Windows CRT parser, doubling backslashes before quotes or the closing quote.
    command.push(b'"' as u16);
    let mut slashes = 0;
    for ch in arg.encode_wide() {
        if ch == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "NUL in argument",
            ));
        }
        if ch == b'\\' as u16 {
            slashes += 1;
            continue;
        }
        if ch == b'"' as u16 {
            slashes = 2 * slashes + 1;
        }
        command.extend(std::iter::repeat_n(b'\\' as u16, slashes));
        command.push(ch);
        slashes = 0;
    }
    command.extend(std::iter::repeat_n(b'\\' as u16, 2 * slashes));
    command.push(b'"' as u16);
    Ok(())
}

pub(super) fn filtered_environment() -> io::Result<Zeroizing<Vec<u16>>> {
    RCLONE_ENV.with(|slot| environment(slot.borrow().as_ref()))
}

fn environment(rclone: Option<&RcloneEnv>) -> io::Result<Zeroizing<Vec<u16>>> {
    // SAFETY: Windows returns a snapshot with NUL-terminated entries and a final NUL.
    unsafe {
        let block = GetEnvironmentStringsW();
        if block.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut entries = Vec::new();
        let mut start = block;
        while *start != 0 {
            let mut len = 0;
            while *start.add(len) != 0 {
                len += 1;
            }
            let entry = std::slice::from_raw_parts(start, len);
            // FFREPORT can request writes without -report. Windows names are case-insensitive.
            let overridden = rclone.is_some() && overrides_rclone_env(entry);
            if !overridden && !has_prefix(entry, b"FFREPORT=") {
                entries.push(Zeroizing::new(entry.to_vec()));
            }
            start = start.add(len + 1);
        }
        FreeEnvironmentStringsW(block);
        if let Some(rclone) = rclone {
            for (key, value) in [
                ("HTTP_PROXY", rclone.http.as_deref()),
                ("HTTPS_PROXY", rclone.https.as_deref()),
                ("NO_PROXY", Some("localhost,127.0.0.0/8,::1")),
                ("RCLONE_ASK_PASSWORD", Some("false")),
                (
                    "RCLONE_CONFIG_PASS",
                    rclone.config_pass.as_ref().map(|secret| secret.as_str()),
                ),
            ] {
                if let Some(value) = value {
                    entries.push(Zeroizing::new(
                        key.encode_utf16()
                            .chain([b'=' as u16])
                            .chain(value.encode_utf16())
                            .collect(),
                    ));
                }
            }
            // The snapshot is sorted; restore order after inserting the overrides.
            entries.sort_by_cached_key(|entry| {
                entry
                    .iter()
                    .skip(1)
                    .position(|c| *c == b'=' as u16)
                    .map(|offset| String::from_utf16_lossy(&entry[..=offset]).to_uppercase())
                    .unwrap_or_default()
            });
        }
        let mut result = Zeroizing::new(Vec::new());
        for entry in entries {
            result.extend_from_slice(&entry);
            result.push(0);
        }
        let len = (result.len() + 1).max(2);
        result.resize(len, 0);
        Ok(result)
    }
}

fn overrides_rclone_env(entry: &[u16]) -> bool {
    [
        b"RCLONE_".as_slice(),
        // Rclone honors its internal key-file override before RCLONE_CONFIG_PASS.
        b"_RCLONE_",
        b"HTTP_PROXY=",
        b"HTTPS_PROXY=",
        b"ALL_PROXY=",
        b"NO_PROXY=",
    ]
    .into_iter()
    .any(|key| has_prefix(entry, key))
}

fn has_prefix(entry: &[u16], key: &[u8]) -> bool {
    entry.get(..key.len()).is_some_and(|prefix| {
        prefix.iter().zip(key).all(|(&wide, &ascii)| {
            wide == ascii as u16 || wide == ascii.to_ascii_lowercase() as u16
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rclone_environment_uses_only_resolved_proxy_routes() {
        use crate::network_proxy::ResolvedProxy;
        for route in [
            ResolvedProxy::manual("http://127.0.0.1:17890").unwrap(),
            ResolvedProxy::direct(),
        ] {
            let (http, https) = route.child_proxies();
            let block = with_rclone_env(http, https, None, filtered_environment).unwrap();
            let entries: Vec<_> = block
                .split(|unit| *unit == 0)
                .map(String::from_utf16_lossy)
                .collect();
            let values = |key: &str| {
                entries
                    .iter()
                    .filter_map(|entry| {
                        let (name, value) = entry.split_once('=')?;
                        name.eq_ignore_ascii_case(key).then_some(value)
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(values("HTTP_PROXY"), http.into_iter().collect::<Vec<_>>());
            assert_eq!(values("HTTPS_PROXY"), https.into_iter().collect::<Vec<_>>());
            assert_eq!(values("NO_PROXY"), ["localhost,127.0.0.0/8,::1"]);
            assert_eq!(values("RCLONE_ASK_PASSWORD"), ["false"]);
            assert!(values("ALL_PROXY").is_empty());
        }
    }

    #[test]
    fn inherited_rclone_credentials_and_prompt_override_are_removed_case_insensitively() {
        for entry in [
            r"_RCLONE_CONFIG_KEY_FILE=C:\synthetic marker.txt",
            r"_Rclone_Config_Key_File=C:\synthetic marker.txt",
            "RCLONE_CONFIG_PASS=synthetic-inherited-password",
        ] {
            assert!(overrides_rclone_env(
                &entry.encode_utf16().collect::<Vec<_>>()
            ));
        }
        assert!(!overrides_rclone_env(
            &"CLIP_EX=_RCLONE_CONFIG_KEY_FILE=synthetic-marker"
                .encode_utf16()
                .collect::<Vec<_>>()
        ));
    }
}

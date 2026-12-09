//! Windows desktop integration: per-user autostart, elevation status, and
//! Windows Defender Firewall settings shortcut.

use std::{ffi::OsStr, os::windows::ffi::OsStrExt, process::Command};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::{
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ, RegCloseKey,
                RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    },
    core::{PCWSTR, w},
};

const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE_NAME: PCWSTR = w!("CrossDesk");

/// Returns whether CrossDesk is registered in the current user's Windows Run key.
pub fn is_autostart_enabled() -> bool {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, Some(0), KEY_READ, &mut key)
            != ERROR_SUCCESS
        {
            return false;
        }
        let status = RegQueryValueExW(key, RUN_VALUE_NAME, None, None, None, None);
        let _ = RegCloseKey(key);
        status == ERROR_SUCCESS
    }
}

/// Adds or removes the current executable from the per-user Windows Run key,
/// matching `scripts/windows-autostart.ps1`.
pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    let exe_value = if enabled {
        let exe =
            std::env::current_exe().map_err(|error| format!("无法获取当前程序路径：{error}"))?;
        let quoted = format!("\"{}\"", exe.display());
        let wide: Vec<u16> = OsStr::new(&quoted)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        Some(wide)
    } else {
        None
    };

    unsafe {
        let mut key = HKEY::default();
        let open = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            Some(0),
            KEY_SET_VALUE,
            &mut key,
        );
        if open != ERROR_SUCCESS {
            return Err(format!(
                "无法打开 Windows 启动项注册表（错误码 {}）",
                open.0
            ));
        }

        let result = if let Some(wide) = exe_value {
            let bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
            let status = RegSetValueExW(key, RUN_VALUE_NAME, Some(0), REG_SZ, Some(bytes));
            if status == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!("写入开机自启动失败（错误码 {}）", status.0))
            }
        } else {
            let status = RegDeleteValueW(key, RUN_VALUE_NAME);
            if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!("取消开机自启动失败（错误码 {}）", status.0))
            }
        };

        let _ = RegCloseKey(key);
        result
    }
}

/// Returns true when the current process is running with elevated (Administrator) privileges.
pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

/// Opens Windows Defender Firewall in Control Panel so the user can allow
/// CrossDesk UDP/TCP ports.
pub fn open_firewall_settings() {
    if let Err(error) = Command::new("control.exe")
        .args(["/name", "Microsoft.WindowsFirewall"])
        .spawn()
    {
        log::warn!("failed to open Windows Firewall settings: {error}");
    }
}

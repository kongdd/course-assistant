//! Ask Windows to elevate this same executable. No arguments or secrets from the caller are forwarded.
use std::{env, mem::size_of, os::windows::ffi::OsStrExt, path::Path, ptr};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_CANCELLED, GetLastError},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::{
            Shell::{IsUserAnAdmin, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW, SW_SHOWNORMAL},
        },
    },
    core::w,
};

/// True only in a process which already has effective administrator membership.
pub fn ready(exe: &Path) -> Result<bool, &'static str> {
    if unsafe { IsUserAnAdmin() } != 0 {
        return Ok(true);
    }
    let failed = "未获得管理员权限，未启动课程网络。请联系教师检查系统策略，再双击重试。";
    let mut message = failed;
    if !env::args_os().skip(1).any(|a| a == "--uac-requested") {
        let path: Vec<_> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            if CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0 {
                let mut info = SHELLEXECUTEINFOW {
                    cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                    fMask: SEE_MASK_NOASYNC,
                    lpVerb: w!("runas"),
                    lpFile: path.as_ptr(),
                    lpParameters: w!("--uac-requested"),
                    nShow: SW_SHOWNORMAL,
                    ..Default::default()
                };
                let ok = ShellExecuteExW(&mut info) != 0;
                if !ok && GetLastError() == ERROR_CANCELLED {
                    message = "已取消管理员授权，未启动课程网络。要加入课程，请重新双击并在 Windows 提示中同意。";
                }
                CoUninitialize();
                if ok {
                    return Ok(false); // The elevated copy alone acquires the lock and starts EasyTier.
                }
            }
        }
    }
    let text: Vec<_> = message.encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            text.as_ptr(),
            w!("课程助手"),
            MB_OK | MB_ICONINFORMATION,
        )
    };
    Err(message)
}

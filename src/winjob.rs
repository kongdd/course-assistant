//! Call `supervise` before spawning any children, and retain its guard for the
//! launcher's lifetime. Dropping the guard terminates the job, including the
//! launcher itself; the handle is private and cannot be inherited by children.

use std::{io, mem::size_of, ptr};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        Threading::GetCurrentProcess,
    },
};

/// Owns the sole, non-inheritable handle to the launcher's job.
#[must_use = "keep the guard alive until launcher termination"]
pub struct JobGuard(HANDLE);

impl Drop for JobGuard {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Put the current process in a kill-on-close job before starting children.
/// Assignment can fail if an existing job disallows nesting; callers must not
/// start children on error.
pub fn supervise() -> io::Result<()> {
    unsafe {
        // Null security attributes make the handle non-inheritable; an unnamed
        // job cannot be opened by name by another process.
        let handle = CreateJobObjectW(ptr::null(), ptr::null());
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let guard = JobGuard(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if AssignProcessToJobObject(handle, GetCurrentProcess()) == 0 {
            return Err(io::Error::last_os_error());
        }
        // Keep this process-owned handle until Windows closes it on termination.
        // Closing it earlier would kill the parent before its normal exit path.
        std::mem::forget(guard);
        Ok(())
    }
}

use std::net::Ipv4Addr;

pub const TEACHER: Ipv4Addr = Ipv4Addr::new(10, 144, 77, 1);
#[cfg(windows)]
pub const ADAPTER: &str = "CourseAssistant";

#[cfg(any(windows, test))]
fn owns_lease(index: u32, mut owners: impl Iterator<Item = (u32, bool)>) -> bool {
    index != 0 && owners.next() == Some((index, true)) && owners.next().is_none()
}

#[cfg(windows)]
fn assigned_once(src: u32, index: u32) -> bool {
    use std::{ptr, slice};
    use windows_sys::Win32::{NetworkManagement::IpHelper::*, Networking::WinSock::*};
    let mut table = ptr::null_mut();
    // Windows owns the allocation and reports its flexible-array length.
    unsafe {
        if GetUnicastIpAddressTable(AF_INET, &mut table) != 0 || table.is_null() {
            return false;
        }
        let len = (*table).NumEntries as usize;
        let rows = slice::from_raw_parts(
            ptr::addr_of!((*table).Table).cast::<MIB_UNICASTIPADDRESS_ROW>(),
            len,
        );
        let owners = rows
            .iter()
            .filter(|row| {
                row.Address.si_family == AF_INET && row.Address.Ipv4.sin_addr.S_un.S_addr == src
            })
            .map(|row| (row.InterfaceIndex, row.DadState == IpDadStatePreferred));
        let ok = owns_lease(index, owners);
        FreeMibTable(table.cast());
        ok
    }
}

#[cfg(windows)]
pub fn reachable(source: Ipv4Addr) -> bool {
    use std::{mem::size_of_val, ptr};
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE, NetworkManagement::IpHelper::*,
        NetworkManagement::Ndis::NET_LUID_LH,
    };
    let alias: Vec<u16> = ADAPTER.encode_utf16().chain(Some(0)).collect();
    let src = u32::from_ne_bytes(source.octets());
    let dst = u32::from_ne_bytes(TEACHER.octets());
    let mut luid = NET_LUID_LH::default();
    let mut index = 0;
    let mut route = 0;
    // Verify that the lease belongs to our named Wintun interface, *and* that
    // normal traffic to the teacher takes it. Never fall back to unbound ping.
    unsafe {
        if ConvertInterfaceAliasToLuid(alias.as_ptr(), &mut luid) != 0
            || ConvertInterfaceLuidToIndex(&luid, &mut index) != 0
            || !assigned_once(src, index)
            || GetBestInterface(dst, &mut route) != 0
            || route != index
        {
            return false;
        }
        let handle = IcmpCreateFile();
        if handle == INVALID_HANDLE_VALUE {
            return false;
        }
        // Word-aligned storage for header, echoed payload and ICMP error data.
        let mut reply = [0usize; 32];
        let data = b"course";
        let n = IcmpSendEcho2Ex(
            handle,
            ptr::null_mut(),
            None,
            ptr::null(),
            src,
            dst,
            data.as_ptr().cast(),
            data.len() as u16,
            ptr::null(),
            reply.as_mut_ptr().cast(),
            size_of_val(&reply) as u32,
            900,
        );
        IcmpCloseHandle(handle);
        let echo = &*reply.as_ptr().cast::<ICMP_ECHO_REPLY>();
        n > 0
            && echo.Status == 0
            && echo.Address == dst
            && assigned_once(src, index)
            && GetBestInterface(dst, &mut route) == 0
            && route == index
    }
}

#[cfg(target_os = "macos")]
pub fn reachable(source: Ipv4Addr) -> bool {
    use std::process::Command;
    let Ok(route) = Command::new("/sbin/route")
        .args(["-n", "get", &TEACHER.to_string()])
        .output()
    else {
        return false;
    };
    let text = String::from_utf8_lossy(&route.stdout);
    let Some(iface) = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("interface: "))
    else {
        return false;
    };
    if !route.status.success()
        || !iface
            .strip_prefix("utun")
            .is_some_and(|n| n.parse::<u32>().is_ok())
    {
        return false;
    }
    let ip = source.to_string();
    let Ok(info) = Command::new("/sbin/ifconfig").arg(iface).output() else {
        return false;
    };
    if !info.status.success()
        || !String::from_utf8_lossy(&info.stdout)
            .lines()
            .any(|l| l.split_whitespace().take(2).eq(["inet", &ip]))
    {
        return false;
    }
    Command::new("/sbin/ping")
        .args([
            "-b",
            iface,
            "-S",
            &ip,
            "-c",
            "1",
            "-W",
            "900",
            "-t",
            "2",
            &TEACHER.to_string(),
        ])
        .output()
        .is_ok_and(|o| o.status.success())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn reachable(_: Ipv4Addr) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::owns_lease;

    #[test]
    fn source_address_must_be_preferred_and_unique_on_the_course_interface() {
        let expected = 7;
        assert!(owns_lease(expected, [(7, true)].into_iter()));
        for owners in [
            &[][..],
            &[(8, true)],
            &[(7, false)],
            &[(7, true), (8, true)],
            &[(7, true), (8, false)],
        ] {
            assert!(!owns_lease(expected, owners.iter().copied()));
        }
    }
}

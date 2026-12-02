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

#[cfg(any(target_os = "macos", test))]
fn mac_course_route(text: &str) -> Option<&str> {
    let mut routes = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("interface:").map(str::trim));
    let iface = routes.next()?;
    let suffix = iface.strip_prefix("utun")?;
    (!suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) && routes.next().is_none())
        .then_some(iface)
}

#[cfg(any(target_os = "macos", test))]
fn mac_source_owner(text: &str, iface: &str, ip: &str) -> bool {
    let mut current = "";
    let mut seen = false;
    for line in text.lines() {
        if line.starts_with([' ', '\t']) {
            if line.split_whitespace().take(2).eq(["inet", ip]) {
                if seen || current != iface {
                    return false;
                }
                seen = true;
            }
        } else {
            current = line.split_once(':').map_or("", |(name, _)| name);
        }
    }
    seen
}

#[cfg(target_os = "macos")]
fn mac_path(ip: &str) -> Option<String> {
    use std::process::Command;
    let route = Command::new("/sbin/route")
        .args(["-n", "get", &TEACHER.to_string()])
        .output()
        .ok()?;
    if !route.status.success() {
        return None;
    }
    let iface = mac_course_route(std::str::from_utf8(&route.stdout).ok()?)?;
    let info = Command::new("/sbin/ifconfig")
        .args(["-a", "inet"])
        .output()
        .ok()?;
    (info.status.success() && mac_source_owner(std::str::from_utf8(&info.stdout).ok()?, iface, ip))
        .then(|| iface.to_owned())
}

#[cfg(target_os = "macos")]
pub fn reachable(source: Ipv4Addr) -> bool {
    use std::process::Command;
    let ip = source.to_string();
    let Some(iface) = mac_path(&ip) else {
        return false;
    };
    Command::new("/sbin/ping")
        .args([
            "-b",
            &iface,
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
        && mac_path(&ip).as_deref() == Some(iface.as_str())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn reachable(_: Ipv4Addr) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::{mac_course_route, mac_source_owner, owns_lease};

    #[test]
    fn mac_rejects_wrong_routes_and_duplicate_local_addresses() {
        let (iface, ip) = ("utun7", "10.144.77.3");
        assert_eq!(
            mac_course_route("   route to: 10.144.77.1\n  interface: utun7\n"),
            Some(iface)
        );
        for route in [
            "",
            "interface: en0",
            "interface: utun-7",
            "interface: utun7\ninterface: utun8",
        ] {
            assert_eq!(mac_course_route(route), None);
        }
        let rows = "utun7: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST> mtu 1400\n\tinet 10.144.77.3 --> 10.144.77.3 netmask 0xffffff00\n";
        assert!(mac_source_owner(rows, iface, ip));
        assert!(!mac_source_owner(rows, "utun8", ip));
        assert!(!mac_source_owner(
            &format!("{rows}en0: flags=1<UP>\n\tinet {ip} netmask 0xffffff00\n"),
            iface,
            ip
        ));
        assert!(!mac_source_owner("\tinet 10.144.77.3\n", iface, ip));
    }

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

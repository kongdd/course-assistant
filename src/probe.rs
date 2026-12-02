use std::net::Ipv4Addr;

pub const TEACHER: Ipv4Addr = Ipv4Addr::new(10, 144, 77, 1);
#[cfg(windows)]
pub const ADAPTER: &str = "CourseAssistant";

#[cfg(windows)]
pub fn reachable(source: Ipv4Addr) -> bool {
    use std::{mem::size_of_val, ptr};
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE, NetworkManagement::IpHelper::*, Networking::WinSock::*,
    };
    let alias: Vec<u16> = ADAPTER.encode_utf16().chain(Some(0)).collect();
    let src = u32::from_ne_bytes(source.octets());
    let dst = u32::from_ne_bytes(TEACHER.octets());
    let mut row = MIB_UNICASTIPADDRESS_ROW::default();
    let mut index = 0;
    let mut route = 0;
    // Verify that the lease belongs to our named Wintun interface, *and* that
    // normal traffic to the teacher takes it. Never fall back to unbound ping.
    unsafe {
        InitializeUnicastIpAddressEntry(&mut row);
        row.Address.Ipv4 = SOCKADDR_IN {
            sin_family: AF_INET,
            sin_addr: IN_ADDR {
                S_un: IN_ADDR_0 { S_addr: src },
            },
            ..Default::default()
        };
        if ConvertInterfaceAliasToLuid(alias.as_ptr(), &mut row.InterfaceLuid) != 0
            || ConvertInterfaceLuidToIndex(&row.InterfaceLuid, &mut index) != 0
            || GetUnicastIpAddressEntry(&mut row) != 0
            || row.DadState != IpDadStatePreferred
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
            && GetUnicastIpAddressEntry(&mut row) == 0
            && row.DadState == IpDadStatePreferred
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

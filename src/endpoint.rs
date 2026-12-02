use std::net::Ipv6Addr;

pub fn validate_url(value: &str, peer: bool) -> Result<(), &'static str> {
    let bad = if peer {
        "节点地址无效"
    } else {
        "课程服务地址无效"
    };
    let uri: ureq::http::Uri = value.parse().map_err(|_| bad)?;
    let authority = uri.authority().ok_or(bad)?;
    let raw = authority.as_str();
    if raw.contains('@') || value.contains(['#', '\\']) || uri.query().is_some() {
        return Err(bad);
    }
    let host = authority.host();
    if host.is_empty() {
        return Err(bad);
    }
    let suffix = if host.starts_with('[') {
        host.strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .and_then(|h| h.parse::<Ipv6Addr>().ok())
            .ok_or(bad)?;
        raw.strip_prefix(host).ok_or(bad)?
    } else {
        if !host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-')
        {
            return Err(bad);
        }
        raw.strip_prefix(host).ok_or(bad)?
    };
    if !suffix.is_empty() {
        let port = suffix.strip_prefix(':').ok_or(bad)?;
        if port.is_empty()
            || !port.bytes().all(|c| c.is_ascii_digit())
            || port.parse::<u16>().ok().filter(|p| *p != 0).is_none()
        {
            return Err(bad);
        }
    } else if peer {
        return Err(bad);
    }
    if peer {
        if !matches!(uri.scheme_str(), Some("tcp" | "udp")) || !matches!(uri.path(), "" | "/") {
            return Err(bad);
        }
    } else if uri.scheme_str() != Some("https")
        && !(uri.scheme_str() == Some("http") && host == "localhost")
    {
        return Err("课程服务必须使用 HTTPS（本机开发除外）");
    }
    Ok(())
}

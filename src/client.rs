use std::{
    fs,
    io::{self, Read},
    path::Path,
    time::Duration,
};

// Only the teacher-provisioned package may supply a private CA. A downloaded
// enrollment JSON never supplies trust roots or disables hostname checks.
pub fn agent(dir: &Path, url: &str) -> Result<ureq::Agent, &'static str> {
    use ureq::tls::{Certificate, RootCerts, TlsConfig};
    let mut config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .max_redirects(0);
    if url.starts_with("http://") {
        config = config.proxy(None); // Never send a localhost development bearer via an external proxy.
    }
    match fs::File::open(dir.join("course-ca.pem")) {
        Ok(file) => {
            if !url.starts_with("https://") {
                return Err("课程 CA 只能用于 HTTPS");
            }
            let mut pem = Vec::new();
            file.take(16_385)
                .read_to_end(&mut pem)
                .map_err(|_| "无法读取课程 CA")?;
            if pem.len() > 16_384 {
                return Err("课程 CA 文件过大");
            }
            let cert = Certificate::from_pem(&pem).map_err(|_| "课程 CA 格式无效")?;
            config = config.tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::new_with_certs(&[cert]))
                    .build(),
            );
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(_) => return Err("无法读取课程 CA"),
    }
    Ok(config.build().into())
}

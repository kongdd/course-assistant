use serde::{Deserialize, Serialize};
use std::{env, path::Path, process::Command};

/// Start course tools without inheriting other meshes, config files or classroom tokens.
/// Keep OS profile/temp paths for the runtime and driver; supply course settings separately.
pub fn course_tool(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.env_clear();
    for key in [
        "SystemRoot",
        "SystemDrive",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
        "HOME",
        "TMPDIR",
        "LANG",
        "LC_ALL",
    ] {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
    #[cfg(windows)]
    if let Some(root) = env::var_os("SystemRoot") {
        let root = Path::new(&root);
        if let Ok(path) = env::join_paths([root.join("System32"), root.into()]) {
            cmd.env("PATH", path);
        }
    }
    #[cfg(unix)]
    cmd.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
    cmd
}

/// Student bundles contain a credential OR a legacy test password, never both.
#[derive(Serialize, Deserialize)]
pub struct NetworkAuth {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network_secret: Option<String>,
}

impl NetworkAuth {
    pub fn validate(&self) -> Result<(), &'static str> {
        match (&self.credential, &self.network_secret) {
            (Some(s), None) | (None, Some(s)) if !s.trim().is_empty() => Ok(()),
            _ => Err("必须且只能配置独立凭证或旧版测试口令之一"),
        }
    }

    pub fn configure(&self, core: &mut Command) -> Result<(), &'static str> {
        self.validate()?;
        // An inherited admin password must never turn a credential login into an admin login.
        core.env_remove("ET_NETWORK_SECRET")
            .env_remove("ET_CREDENTIAL");
        if let Some(key) = &self.credential {
            core.arg("--secure-mode").env("ET_CREDENTIAL", key);
        } else if let Some(key) = &self.network_secret {
            core.env("ET_NETWORK_SECRET", key);
        }
        Ok(())
    }
}

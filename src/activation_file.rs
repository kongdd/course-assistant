use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};
use uuid::Uuid;

const HEADER: &str = "COURSE-ACTIVATION/1";
const INVALID: &str = "个人激活文件无效，请从课堂页面重新下载";

#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activation {
    pub api: String,
    pub activation: Uuid,
}

impl Activation {
    fn parse(text: &str) -> Result<Self, &'static str> {
        let mut lines = text.lines();
        if lines.next() != Some(HEADER) {
            return Err(INVALID);
        }
        let api = lines.next().ok_or(INVALID)?;
        let activation = lines
            .next()
            .and_then(|s| s.parse::<Uuid>().ok())
            .filter(|id| id.get_version_num() == 4)
            .ok_or(INVALID)?;
        if lines.next().is_some() {
            return Err(INVALID);
        }
        course_assistant::endpoint::validate_url(api, false)?;
        Ok(Self {
            api: api.to_owned(),
            activation,
        })
    }

    pub fn read(path: &Path) -> Result<Option<Self>, &'static str> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("无法读取个人激活文件"),
        };
        let mut text = String::new();
        file.take(4097)
            .read_to_string(&mut text)
            .map_err(|_| INVALID)?;
        if text.len() > 4096 {
            return Err(INVALID);
        }
        Self::parse(&text).map(Some)
    }

    #[cfg(any(windows, test))]
    pub fn save(&self, path: &Path) -> io::Result<()> {
        use io::Write;
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        writeln!(file, "{HEADER}\n{}\n{}", self.api, self.activation)?;
        file.persist(path).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(windows)]
pub fn choose() -> Result<Activation, &'static str> {
    use std::{
        ffi::OsString,
        mem::size_of,
        os::windows::ffi::{OsStrExt, OsStringExt},
        path::PathBuf,
    };
    use windows_sys::{Win32::UI::Controls::Dialogs::*, core::w};

    let downloads = dirs::download_dir().map(|p| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    });
    let mut path = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: w!("课堂激活文件 (*.course)\0*.course\0"),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrInitialDir: downloads.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
        lpstrTitle: w!("选择从课堂页面下载的个人激活文件"),
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_DONTADDTORECENT,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return Err(if unsafe { CommDlgExtendedError() } == 0 {
            "未选择激活文件"
        } else {
            "无法打开激活文件选择窗口，请联系老师"
        });
    }
    let end = path.iter().position(|&u| u == 0).ok_or(INVALID)?;
    let path = PathBuf::from(OsString::from_wide(&path[..end]));
    Activation::read(&path)?.ok_or("找不到所选激活文件，请重新下载")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_activation_can_be_reopened_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cached.course");
        assert!(Activation::read(&path).unwrap().is_none());
        for _ in 0..2 {
            let id = Uuid::new_v4();
            let activation =
                Activation::parse(&format!("{HEADER}\nhttps://class.example\n{id}")).unwrap();
            activation.save(&path).unwrap();
            assert_eq!(Activation::read(&path).unwrap().unwrap().activation, id);
        }
    }

    #[test]
    fn accepts_only_versioned_personal_activation_text() {
        let id = Uuid::new_v4();
        let input = format!("{HEADER}\nhttps://class.example\n{id}\n");
        let activation = Activation::parse(&input.replace('\n', "\r\n")).unwrap();
        assert_eq!(activation.api, "https://class.example");
        assert_eq!(activation.activation, id);
        for invalid in [
            input.replace(HEADER, "COURSE-ACTIVATION/2"),
            input.replace("https://", "http://"),
            input.replace("class.example", "class.example?token=secret"),
            input.replace(&id.to_string(), "not-a-token"),
            format!("{input}extra\n"),
            format!(r#"{{"api":"https://class.example","activation":"{id}"}}"#),
        ] {
            assert!(Activation::parse(&invalid).is_err());
        }
    }
}

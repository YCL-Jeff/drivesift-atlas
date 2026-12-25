//! 使用者設定，存成 %APPDATA%\drivesift-atlas\settings.txt（每行「名稱=值」）。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::UI::Shell;

pub const DUP_SIZES: [u64; 4] = [100 << 10, 1 << 20, 10 << 20, 100 << 20];

/// 語言與外觀：Auto 代表跟隨 Windows
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lang {
    Auto,
    Zh,
    En,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Theme {
    Auto,
    Light,
    Dark,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub lang: Lang,
    pub theme: Theme,
    /// 只記使用者改過的磁碟；沒記錄的依預設（本機掃描、雲端不掃描），新接上的硬碟才不會被漏掉
    pub drives: BTreeMap<String, bool>,
    /// None 代表「文件」資料夾
    pub export: Option<PathBuf>,
    pub auto_scan: bool,
    pub dup_min: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { lang: Lang::Auto, theme: Theme::Auto, drives: BTreeMap::new(), export: None, auto_scan: false, dup_min: 1 << 20 }
    }
}

impl Lang {
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "zh" => Lang::Zh,
            "en" => Lang::En,
            _ => Lang::Auto,
        }
    }
}

impl Theme {
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "light" => Theme::Light,
            "dark" => Theme::Dark,
            _ => Theme::Auto,
        }
    }
}

fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join(env!("CARGO_PKG_NAME")))
}

impl Settings {
    pub fn load() -> Self {
        let Some(dir) = folder() else { return Self::default() };
        if let Ok(s) = std::fs::read_to_string(dir.join("settings.txt")) {
            return Self::parse(&s);
        }
        // 0.1.0 只記語言
        let lang = std::fs::read_to_string(dir.join("lang.txt")).map_or(Lang::Auto, |s| Lang::parse(&s));
        Settings { lang, ..Default::default() }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = folder().ok_or(std::io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("settings.txt"), self.text())
    }

    /// 看不懂的行或值一律略過，採用預設值
    fn parse(s: &str) -> Self {
        let mut o = Self::default();
        for (k, v) in s.lines().filter_map(|l| l.split_once('=')) {
            match k {
                "lang" => o.lang = Lang::parse(v),
                "theme" => o.theme = Theme::parse(v),
                "export" if !v.is_empty() => o.export = Some(v.into()),
                "auto_scan" => o.auto_scan = v == "true",
                "dup_min" => o.dup_min = v.parse().ok().filter(|n| DUP_SIZES.contains(n)).unwrap_or(o.dup_min),
                _ => {
                    if let Some(d) = k.strip_prefix("drive.") {
                        o.drives.insert(d.into(), v == "true");
                    }
                }
            }
        }
        o
    }

    fn text(&self) -> String {
        let lang = match self.lang {
            Lang::Auto => "auto",
            Lang::Zh => "zh",
            Lang::En => "en",
        };
        let theme = match self.theme {
            Theme::Auto => "auto",
            Theme::Light => "light",
            Theme::Dark => "dark",
        };
        let mut s = format!("lang={lang}\ntheme={theme}\nauto_scan={}\ndup_min={}\n", self.auto_scan, self.dup_min);
        if let Some(p) = &self.export {
            s.push_str(&format!("export={}\n", p.display()));
        }
        for (d, on) in &self.drives {
            s.push_str(&format!("drive.{d}={on}\n"));
        }
        s
    }

    pub fn drive_on(&self, d: &crate::scan::Drive) -> bool {
        self.drives.get(&d.path).copied().unwrap_or(!d.virtual_drive)
    }

    pub fn export_dir(&self) -> PathBuf {
        self.export.clone().unwrap_or_else(|| documents().join("DriveSift Atlas"))
    }
}

/// 「文件」資料夾；可能已被 OneDrive 移到別處，所以要問 Windows
fn documents() -> PathBuf {
    let mut p = std::ptr::null_mut();
    unsafe {
        let ok = Shell::SHGetKnownFolderPath(&Shell::FOLDERID_Documents, 0, std::ptr::null_mut(), &mut p) == 0;
        let path = (ok && !p.is_null()).then(|| {
            let len = (0..).take_while(|i| *p.add(*i) != 0).count();
            PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)))
        });
        CoTaskMemFree(p as _);
        path.unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Documents"))
    }
}

/// 開啟 Windows 的選擇資料夾視窗。在另一個執行緒執行，主視窗不會卡住
pub fn pick_folder(title: &str) -> Receiver<Option<PathBuf>> {
    let (tx, rx) = channel();
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    std::thread::spawn(move || unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut info: Shell::BROWSEINFOW = std::mem::zeroed();
        info.lpszTitle = title.as_ptr();
        info.ulFlags = Shell::BIF_RETURNONLYFSDIRS | Shell::BIF_NEWDIALOGSTYLE;
        let id = Shell::SHBrowseForFolderW(&info);
        let mut buf = [0u16; 1024];
        let ok = !id.is_null() && Shell::SHGetPathFromIDListEx(id, buf.as_mut_ptr(), buf.len() as u32, 0) != 0;
        CoTaskMemFree(id as _);
        CoUninitialize();
        let len = buf.iter().position(|c| *c == 0).unwrap_or(0);
        let _ = tx.send((ok && len > 0).then(|| String::from_utf16_lossy(&buf[..len]).into()));
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_round_trip_and_bad_input() {
        let s = Settings {
            lang: Lang::En,
            theme: Theme::Dark,
            drives: [("D:".to_string(), false), ("G:".to_string(), true)].into(),
            export: Some(r"D:\匯出=備份".into()),
            auto_scan: true,
            dup_min: 10 << 20,
        };
        assert_eq!(Settings::parse(&s.text()), s);
        assert_eq!(Settings::parse("lang=fr\ntheme=\ndup_min=7\nexport=\n???\nauto_scan=yes"), Settings::default());
    }

    #[test]
    fn new_drives_follow_the_default() {
        let drive = |p: &str, v| crate::scan::Drive { path: p.into(), virtual_drive: v, ..Default::default() };
        let s = Settings { drives: [("D:".to_string(), false)].into(), ..Default::default() };
        assert!(!s.drive_on(&drive("D:", false)));
        assert!(s.drive_on(&drive("E:", false)));
        assert!(!s.drive_on(&drive("G:", true)));
        assert!(documents().is_absolute());
    }
}

//! 介面語言：繁體中文與英文。預設跟隨 Windows，手動切換後會記住。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static EN: AtomicBool = AtomicBool::new(false);

pub fn en() -> bool {
    EN.load(Relaxed)
}

pub fn t(zh: &'static str, english: &'static str) -> &'static str {
    if en() { english } else { zh }
}

/// 兩種語言各自一個格式字串：tr!("{n} 個", "{n} files")
#[macro_export]
macro_rules! tr {
    ($zh:literal, $en:literal $(, $a:expr)* $(,)?) => {
        if $crate::lang::en() { format!($en $(, $a)*) } else { format!($zh $(, $a)*) }
    };
}

fn file() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join(env!("CARGO_PKG_NAME")).join("lang.txt"))
}

/// arg：命令列指定的語言，優先且不寫入設定
pub fn init(arg: Option<&str>) {
    let saved = file().and_then(|f| std::fs::read_to_string(f).ok());
    let en = match arg.or(saved.as_deref().map(str::trim)) {
        Some("en") => true,
        Some("zh") => false,
        // 主要語言代碼 0x04 為中文
        _ => unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() & 0x3FF != 0x04 },
    };
    EN.store(en, Relaxed);
}

pub fn toggle() {
    let en = !EN.fetch_xor(true, Relaxed);
    if let Some(f) = file() {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, if en { "en" } else { "zh" });
    }
}

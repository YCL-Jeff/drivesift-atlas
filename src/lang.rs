//! 介面語言：繁體中文與英文。預設跟隨 Windows，可在設定中指定。

use crate::settings::Lang;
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

pub fn set(l: Lang) {
    let en = match l {
        Lang::En => true,
        Lang::Zh => false,
        // 主要語言代碼 0x04 為中文
        Lang::Auto => unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() & 0x3FF != 0x04 },
    };
    EN.store(en, Relaxed);
}

//! 分類規則：先看資料夾情境（遊戲、系統、快取…），沒有情境才看副檔名。
//! 這樣遊戲貼圖不會被算成照片，AppData 裡的圖示也不會。

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Cat {
    Photo, Video, Audio, Doc, Data, Design, Game, Ai, Dev, Vm,
    Installer, Archive, Program, AppData, Chat, Cache, Backup, System, Recycle, Other,
}

pub const N: usize = 20;
/// 資料夾沒有特定情境，改由副檔名決定
pub const NO_CTX: u8 = 255;

pub struct Info {
    /// 只用來在測試中確認順序與 Cat 一致
    #[cfg_attr(not(test), allow(dead_code))]
    pub cat: Cat,
    pub name: &'static str,
    pub hint: &'static str,
    pub name_en: &'static str,
    pub hint_en: &'static str,
    pub rgb: [u8; 3],
    /// 屬於使用者自己的資料，值得比對重複；系統、程式、遊戲的重複檔不該動
    pub personal: bool,
}

const fn i(
    cat: Cat,
    [name, hint, name_en, hint_en]: [&'static str; 4],
    rgb: [u8; 3],
    personal: bool,
) -> Info {
    Info { cat, name, hint, name_en, hint_en, rgb, personal }
}

impl Info {
    pub fn label(&self) -> &'static str {
        crate::lang::t(self.name, self.name_en)
    }
    pub fn tip(&self) -> &'static str {
        crate::lang::t(self.hint, self.hint_en)
    }
}

pub const CATS: [Info; N] = [
    i(Cat::Photo, ["照片圖片", "jpg、png、heic、RAW 等", "Photos", "jpg, png, heic, RAW"], [255, 183, 77], true),
    i(Cat::Video, ["影片", "mp4、mkv、mov 等", "Videos", "mp4, mkv, mov"], [239, 108, 96], true),
    i(Cat::Audio, ["音樂音訊", "flac、mp3、dsf 等", "Music & audio", "flac, mp3, dsf"], [186, 120, 235], true),
    i(Cat::Doc, ["文件", "pdf、Office、筆記、電子書", "Documents", "PDF, Office, notes, e-books"], [100, 181, 246], true),
    i(Cat::Data, ["資料檔", "csv、json、資料庫、log", "Data files", "csv, json, databases, logs"], [77, 182, 172], true),
    i(Cat::Design, ["設計與 3D", "psd、stl、3mf、CAD、blend", "Design & 3D", "psd, stl, 3mf, CAD, blend"], [240, 128, 180], true),
    i(Cat::Game, ["遊戲", "Steam、GOG、Riot 與獨立遊戲資料夾", "Games", "Steam, GOG, Riot and standalone games"], [129, 199, 100], false),
    i(Cat::Ai, ["AI 模型", "Ollama、Hugging Face、gguf、safetensors", "AI models", "Ollama, Hugging Face, gguf, safetensors"], [255, 213, 79], true),
    i(Cat::Dev, ["開發環境與程式碼", "SDK、node_modules、.git、原始碼", "Development", "SDKs, node_modules, .git, source code"], [121, 134, 230], false),
    i(Cat::Vm, ["虛擬機與容器", "WSL、Docker 的 vhdx、vmdk", "VMs & containers", "WSL and Docker vhdx, vmdk"], [77, 208, 225], true),
    i(Cat::Installer, ["安裝檔與映像檔", "exe、msi、iso、apk", "Installers & images", "exe, msi, iso, apk"], [200, 160, 120], true),
    i(Cat::Archive, ["壓縮檔", "zip、7z、rar", "Archives", "zip, 7z, rar"], [170, 190, 90], true),
    i(Cat::Program, ["應用程式", "Program Files 與已安裝軟體", "Applications", "Program Files and installed software"], [144, 164, 184], false),
    i(Cat::AppData, ["應用程式資料", "AppData、ProgramData 的設定與資料", "App data", "Settings and data in AppData, ProgramData"], [120, 144, 156], false),
    i(Cat::Chat, ["通訊軟體", "LINE、WhatsApp、Discord、Teams", "Messaging", "LINE, WhatsApp, Discord, Teams"], [72, 200, 140], false),
    i(Cat::Cache, ["快取與暫存", "Temp、瀏覽器快取、著色器快取", "Cache & temp", "Temp, browser and shader caches"], [175, 145, 135], false),
    i(Cat::Backup, ["備份", "iPhone 備份、Windows 映像備份", "Backups", "iPhone and Windows image backups"], [150, 200, 220], false),
    i(Cat::System, ["Windows 系統", "Windows、分頁檔、驅動程式", "Windows system", "Windows, page file, drivers"], [92, 140, 200], false),
    i(Cat::Recycle, ["資源回收筒", "已刪除但仍佔空間", "Recycle Bin", "Deleted but still using space"], [205, 100, 130], false),
    i(Cat::Other, ["其他", "無法判斷的類型", "Other", "Unrecognised types"], [125, 125, 135], true),
];

pub fn info(c: u8) -> &'static Info {
    &CATS[c as usize]
}

/// 決定子資料夾的情境。depth：磁碟根目錄的下一層為 1。name、parent 需為小寫。
pub fn dir_ctx(ctx: u8, depth: u8, name: &str, parent: &str) -> u8 {
    const SYSTEM: u8 = Cat::System as u8;
    const RECYCLE: u8 = Cat::Recycle as u8;
    const GAME: u8 = Cat::Game as u8;
    const AI: u8 = Cat::Ai as u8;
    const CHAT: u8 = Cat::Chat as u8;
    const BACKUP: u8 = Cat::Backup as u8;
    const APPDATA: u8 = Cat::AppData as u8;
    const PROGRAM: u8 = Cat::Program as u8;
    const CACHE: u8 = Cat::Cache as u8;
    const DEV: u8 = Cat::Dev as u8;

    if depth == 1 {
        match name {
            "$recycle.bin" => return RECYCLE,
            "windows" | "windows.old" | "$windows.~bt" | "$windows.~ws" | "$winreagent" | "$extend" | "esd"
            | "recovery" | "perflogs" | "system volume information" | "inetpub" | "boot" | "efi"
            | "msocache" | "amd" | "nvidia" | "intel" => return SYSTEM,
            "program files" | "program files (x86)" | "windowsapps" => return PROGRAM,
            "programdata" => return APPDATA,
            "xboxgames" => return GAME,
            _ => {}
        }
        if name.starts_with("python3") {
            return DEV;
        }
    }
    match ctx {
        SYSTEM => {
            let cache = (name == "temp" && parent == "windows")
                || (name == "download" && parent == "softwaredistribution");
            return if cache { CACHE } else { SYSTEM };
        }
        RECYCLE | GAME | AI | CHAT | BACKUP => return ctx,
        CACHE => {
            let ai = matches!(name, "huggingface" | "lm-studio" | "torch" | "whisper");
            return if ai && parent == ".cache" { AI } else { CACHE };
        }
        _ => {}
    }
    match name {
        "steamapps" | "riot games" | "epic games" | "saved games" => return GAME,
        "game" | "games" if depth <= 2 || parent == "gog galaxy" || parent == "ubisoft game launcher" => {
            return GAME
        }
        ".ollama" | ".lmstudio" => return AI,
        "mobilesync" | "windowsimagebackup" | "filehistory" => return BACKUP,
        "node_modules" | ".git" | ".cargo" | ".rustup" | ".gradle" | ".m2" | ".nuget" | ".npm"
        | ".vscode" | ".cursor" | ".android" | ".conda" | ".pyenv" | "venv" | ".venv" | "site-packages"
        | "__pycache__" | "anaconda3" | "miniconda3" | "jetbrains" | "microsoft visual studio"
        | "windows kits" | "nvidia gpu computing toolkit" | "altera_lite" | "segger" | "nodejs" => {
            return DEV
        }
        "sdk" if parent == "android" => return DEV,
        "pkg" if parent == "go" => return DEV,
        ".cache" | "npm-cache" => return CACHE,
        "appdata" => return APPDATA,
        _ => {}
    }
    if ctx == APPDATA || ctx == PROGRAM {
        match name {
            "temp" | "tmp" | "cache" | "caches" | "code cache" | "gpucache" | "cachestorage" | "inetcache"
            | "shadercache" | "dxcache" | "glcache" | "d3dscache" | "crashdumps" | "package cache"
            | "cacheddata" | "drivefs" | "cache2" => return CACHE,
            "programs" if parent == "local" => return PROGRAM,
            _ => {}
        }
    }
    if ctx == APPDATA && matches!(parent, "local" | "roaming" | "locallow" | "packages") {
        const APPS: [&str; 7] = ["line", "discord", "slack", "telegram desktop", "zoom", "wechat", "tencent"];
        if APPS.contains(&name) || name.contains("whatsapp") || name.starts_with("msteams") {
            return CHAT;
        }
    }
    ctx
}

/// 從資料夾內容辨識遊戲（Unity、Unreal、Ren'Py），用來找出沒裝在 Steam 底下的遊戲。
pub fn looks_like_game<'a>(entries: impl Iterator<Item = &'a str>) -> bool {
    for e in entries {
        if e == "unityplayer.dll" || e == "manifest_nonufsfiles_win64.txt" || e == "renpy" || e.ends_with("-win64-shipping.exe") {
            return true;
        }
    }
    false
}

const AI_EXT: &[&str] = &["gguf", "ggml", "safetensors", "ckpt", "onnx", "pt", "pth", "tflite", "mlmodel"];
const VM_EXT: &[&str] = &["vhdx", "vhd", "vmdk", "vdi", "qcow2", "ova"];

pub fn file_cat(ctx: u8, depth: u8, name_lower: &str, size: u64) -> u8 {
    // $ 開頭的是 NTFS 自己的檔案（$MFT、$LogFile），只有 MFT 直讀看得到
    if depth == 0 && name_lower.starts_with('$') {
        return Cat::System as u8;
    }
    if depth == 0 && matches!(name_lower, "pagefile.sys" | "hiberfil.sys" | "swapfile.sys" | "bootmgr" | "dumpstack.log.tmp") {
        return Cat::System as u8;
    }
    let ext = match name_lower.rfind('.') {
        Some(p) if p > 0 => &name_lower[p + 1..],
        _ => "",
    };
    let soft = ctx == NO_CTX || ctx == Cat::Program as u8 || ctx == Cat::AppData as u8 || ctx == Cat::Dev as u8;
    if !soft {
        return ctx;
    }
    if VM_EXT.contains(&ext) {
        return Cat::Vm as u8;
    }
    // 套件內常附小型測試模型，10 MB 以上才算真正的模型
    if AI_EXT.contains(&ext) && size >= 10 << 20 {
        return Cat::Ai as u8;
    }
    if ctx != NO_CTX {
        return ctx;
    }
    ext_cat(ext, size) as u8
}

fn ext_cat(ext: &str, size: u64) -> Cat {
    match ext {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "heic" | "heif" | "avif" | "tif" | "tiff" | "dng"
        | "cr2" | "cr3" | "nef" | "arw" | "raf" | "orf" | "rw2" | "jfif" | "insp" => Cat::Photo,
        "mp4" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "m4v" | "flv" | "mts" | "m2ts" | "mpg" | "mpeg"
        | "3gp" | "vob" | "rmvb" | "insv" => Cat::Video,
        // .ts 可能是 TypeScript 或影片串流，用大小區分
        "ts" if size > 5 << 20 => Cat::Video,
        "mp3" | "flac" | "wav" | "m4a" | "aac" | "ogg" | "opus" | "wma" | "ape" | "alac" | "dsf" | "dff"
        | "aiff" | "aif" | "mid" | "midi" | "wv" | "cue" | "lrc" => Cat::Audio,
        "pdf" | "doc" | "docx" | "dotx" | "xls" | "xlsx" | "xlsm" | "ppt" | "pptx" | "odt" | "ods" | "odp"
        | "rtf" | "txt" | "md" | "epub" | "mobi" | "azw3" | "one" | "pages" | "numbers" | "key" | "eml"
        | "msg" | "pst" | "ost" | "srt" | "ass" | "tex" | "chm" => Cat::Doc,
        "csv" | "tsv" | "json" | "jsonl" | "xml" | "yaml" | "yml" | "db" | "sqlite" | "sqlite3" | "mdb"
        | "accdb" | "parquet" | "npy" | "npz" | "h5" | "mat" | "log" | "pcap" | "pcapng" | "sql" => Cat::Data,
        "psd" | "psb" | "ai" | "indd" | "xd" | "fig" | "sketch" | "svg" | "eps" | "stl" | "3mf" | "obj"
        | "fbx" | "glb" | "gltf" | "blend" | "step" | "stp" | "dwg" | "dxf" | "f3d" | "scad" | "gcode"
        | "sldprt" | "sldasm" | "prproj" | "aep" | "vrm" | "ttf" | "otf" => Cat::Design,
        "py" | "js" | "mjs" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "cs" | "rs" | "go" | "java"
        | "kt" | "swift" | "html" | "css" | "scss" | "ipynb" | "sh" | "ps1" | "bat" | "cmd" | "vue" | "php"
        | "lua" | "v" | "vhd" | "sln" | "vcxproj" | "toml" | "lock" | "map" | "pdb" | "lib" | "o" | "a"
        | "whl" | "wasm" => Cat::Dev,
        "exe" | "msi" | "msix" | "msixbundle" | "appx" | "iso" | "img" | "apk" | "ipa" | "cab" | "dmg"
        | "wim" | "esd" => Cat::Installer,
        "zip" | "7z" | "rar" | "gz" | "tgz" | "xz" | "bz2" | "tar" | "zst" | "001" => Cat::Archive,
        "dll" | "sys" | "ocx" | "vst3" => Cat::Program,
        "tmp" | "crdownload" | "part" | "dmp" => Cat::Cache,
        "bak" | "gho" | "tib" | "mrimg" => Cat::Backup,
        "pak" | "ucas" | "utoc" | "assets" | "ress" | "rpa" | "vpk" | "sav" => Cat::Game,
        _ => Cat::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 用完整路徑模擬掃描時逐層判斷
    fn cat(path: &str, size: u64) -> Cat {
        let low = path.to_lowercase();
        let parts: Vec<&str> = low.split('\\').collect();
        let (mut ctx, mut parent) = (NO_CTX, "");
        for (k, d) in parts[1..parts.len() - 1].iter().enumerate() {
            ctx = dir_ctx(ctx, k as u8 + 1, d, parent);
            parent = d;
        }
        info(file_cat(ctx, parts.len() as u8 - 2, parts[parts.len() - 1], size)).cat
    }

    #[test]
    fn table_order_matches_enum() {
        for (k, c) in CATS.iter().enumerate() {
            assert_eq!(c.cat as usize, k);
        }
    }

    #[test]
    fn classifies_by_context_then_extension() {
        let mb = 1 << 20;
        for (p, s, want) in [
            (r"C:\Users\a\Pictures\x.JPG", mb, Cat::Photo),
            (r"F:\Data\Jeff\旅行\x.heic", mb, Cat::Photo),
            (r"C:\Program Files (x86)\Steam\steamapps\common\G\tex.png", mb, Cat::Game),
            (r"C:\Program Files (x86)\GOG Galaxy\Games\C\a.archive", mb, Cat::Game),
            (r"C:\Users\a\Saved Games\Riot Games\L\a.wad", mb, Cat::Game),
            (r"F:\Game\Foo\movie.mp4", mb, Cat::Game),
            (r"C:\Users\a\.ollama\models\blobs\sha256-1", mb, Cat::Ai),
            (r"C:\Users\a\.cache\huggingface\hub\b", mb, Cat::Ai),
            (r"C:\Users\a\.cache\other\b.png", mb, Cat::Cache),
            (r"F:\m\q.gguf", 100 * mb, Cat::Ai),
            (r"C:\Users\a\AppData\Local\Docker\wsl\d.vhdx", mb, Cat::Vm),
            (r"C:\Users\a\AppData\Local\LINE\Data\x.jpg", mb, Cat::Chat),
            (r"C:\Users\a\AppData\Local\Temp\x.zip", mb, Cat::Cache),
            (r"C:\Users\a\AppData\Local\Foo\icon.png", mb, Cat::AppData),
            (r"C:\Users\a\AppData\Local\Programs\cursor\c.exe", mb, Cat::Program),
            (r"C:\Windows\System32\x.dll", mb, Cat::System),
            (r"C:\Windows\Temp\x.log", mb, Cat::Cache),
            (r"C:\pagefile.sys", mb, Cat::System),
            (r"C:\$Recycle.Bin\S-1\x.jpg", mb, Cat::Recycle),
            (r"C:\p\node_modules\z\logo.png", mb, Cat::Dev),
            (r"C:\p\src\a.ts", 1000, Cat::Dev),
            (r"F:\v\a.ts", 100 * mb, Cat::Video),
            (r"F:\Music\a.flac", mb, Cat::Audio),
            (r"C:\Users\a\Downloads\setup.exe", mb, Cat::Installer),
            (r"C:\Users\a\Documents\.gitignore", 10, Cat::Other),
        ] {
            assert_eq!(cat(p, s), want, "{p}");
        }
    }

    #[test]
    fn detects_loose_games() {
        assert!(looks_like_game(["a.exe", "unityplayer.dll"].into_iter()));
        assert!(!looks_like_game(["a.exe", "readme.txt"].into_iter()));
    }
}

//! 模擬資料（--demo）：全部虛構，不讀取任何磁碟。用於截圖與試用。

use crate::classify::{self, NO_CTX};
use crate::dup::{self, Dups, Group};
use crate::scan::{Dir, Drive, File, Index, NO_PARENT};
use std::collections::HashMap;

const GB: u64 = 1 << 30;
const MB: u64 = 1 << 20;

pub fn drives() -> Vec<Drive> {
    [("C:", "System", 931, 745), ("D:", "Media", 1863, 1190), ("E:", "Archive", 931, 560)]
        .into_iter()
        .map(|(p, l, total, used)| Drive { path: p.into(), label: l.into(), total: total * GB, used: used * GB, ntfs: true, virtual_drive: false })
        .collect()
}

/// (資料夾, 檔名樣式, 檔案數, 總大小 MB)；檔名中的 # 會換成流水號
const DATA: &[(&str, &str, u32, u64)] = &[
    (r"C:\Users\alex\Pictures\2023 Iceland", "IMG_#.jpg", 1240, 9_800),
    (r"C:\Users\alex\Pictures\Screenshots", "Screenshot #.png", 860, 1_900),
    (r"C:\Users\alex\Downloads\Phone photos", "IMG_#.heic", 640, 2_100),
    (r"D:\Photos\2022 Kyoto", "DSC0#.arw", 2100, 58_000),
    (r"D:\Photos\2023 Iceland", "IMG_#.jpg", 1240, 9_800),
    (r"D:\Photos\2024 Lisbon", "DSC1#.arw", 1480, 41_000),
    (r"E:\Old laptop backup\Pictures", "IMG_#.jpg", 3200, 22_400),
    (r"D:\Videos\Drone", "DJI_#.mp4", 210, 486_000),
    (r"D:\Videos\Family", "MVI_#.mov", 160, 214_000),
    (r"C:\Users\alex\Videos\Captures", "Capture #.mp4", 48, 61_000),
    (r"E:\Video projects\Travel film", "Render v#.mp4", 22, 132_000),
    (r"D:\Music\Lossless", "Track #.flac", 5200, 168_000),
    (r"C:\Users\alex\Music", "Song #.mp3", 900, 8_200),
    (r"C:\Users\alex\Documents\Work", "Report #.docx", 420, 1_600),
    (r"C:\Users\alex\Documents\Manuals", "Manual #.pdf", 310, 4_300),
    (r"E:\Old laptop backup\Documents", "Report #.docx", 420, 1_600),
    (r"C:\Users\alex\Documents\Datasets", "sensor-#.csv", 130, 12_400),
    (r"D:\3D prints", "Bracket #.3mf", 240, 5_600),
    (r"C:\Program Files (x86)\Steam\steamapps\common\Sample Racer", "track#.pak", 90, 118_000),
    (r"C:\Program Files (x86)\Steam\steamapps\common\Star Colony", "level#.pak", 60, 74_000),
    (r"D:\SteamLibrary\steamapps\common\Open World Demo", "world#.pak", 140, 162_000),
    (r"D:\SteamLibrary\steamapps\common\Pixel Farm", "data#.pak", 40, 3_200),
    (r"C:\Users\alex\.ollama\models\blobs", "sha256-#", 14, 96_000),
    (r"C:\Users\alex\.cache\huggingface\hub", "model-#.safetensors", 26, 71_000),
    (r"E:\Models", "llm-#.gguf", 9, 58_000),
    (r"C:\Users\alex\source\web-app\node_modules", "chunk#.js", 48000, 3_900),
    (r"C:\Users\alex\.cargo\registry", "crate#.rs", 21000, 6_800),
    (r"C:\Users\alex\AppData\Local\Docker\wsl", "docker_data#.vhdx", 1, 88_000),
    (r"E:\Virtual machines", "ubuntu-#.vhdx", 3, 94_000),
    (r"C:\Users\alex\Downloads", "Setup #.exe", 74, 21_000),
    (r"E:\ISO", "image-#.iso", 18, 79_000),
    (r"C:\Users\alex\Downloads", "archive-#.zip", 120, 34_000),
    (r"E:\Old laptop backup", "backup-#.7z", 40, 146_000),
    (r"C:\Program Files\Creative Suite", "module#.dll", 5200, 38_000),
    (r"C:\Users\alex\AppData\Roaming\Editor", "state#.bin", 9000, 26_000),
    (r"C:\Users\alex\AppData\Local\Discord", "media#.bin", 4200, 7_400),
    (r"C:\Users\alex\AppData\Local\Temp", "tmp#.tmp", 15000, 31_000),
    (r"C:\Windows\WinSxS", "component#.dll", 60000, 34_000),
    (r"C:\Windows\System32", "system#.dll", 18000, 21_000),
    (r"C:\$Recycle.Bin\S-1-5-21", "$R#.mp4", 60, 18_000),
    (r"D:\$Recycle.Bin\S-1-5-21", "$R#.mov", 12, 27_000),
    (r"E:\Misc", "blob#.bin", 300, 9_000),
];

fn dir(ix: &mut Index, seen: &mut HashMap<String, (u32, u8)>, path: &str) -> (u32, u8) {
    let low = path.to_lowercase();
    if let Some(d) = seen.get(&low) {
        return *d;
    }
    let (up, name) = path.rsplit_once('\\').unwrap();
    let (parent, ctx) = dir(ix, seen, up);
    let above = up.rsplit('\\').next().unwrap().to_lowercase();
    let (root, depth) = (ix.dirs[parent as usize].root, ix.dirs[parent as usize].depth + 1);
    let ctx = classify::dir_ctx(ctx, depth, &name.to_lowercase(), if depth == 1 { "" } else { &above });
    let (name_off, name_len) = ix.add_name(name);
    let id = ix.dirs.len() as u32;
    ix.dirs.push(Dir { parent, name_off, name_len, depth, root });
    seen.insert(low, (id, ctx));
    (id, ctx)
}

pub fn index() -> Index {
    let mut ix = Index { roots: drives(), seconds: 2.4, fast: vec![true; 3], ..Default::default() };
    let mut seen = HashMap::new();
    for r in 0..ix.roots.len() {
        let p = ix.roots[r].path.clone();
        let (name_off, name_len) = ix.add_name(&p);
        ix.dirs.push(Dir { parent: NO_PARENT, name_off, name_len, depth: 0, root: r as u8 });
        seen.insert(p.to_lowercase(), (r as u32, NO_CTX));
    }
    for (path, pattern, n, mb) in DATA {
        let (d, ctx) = dir(&mut ix, &mut seen, path);
        let depth = ix.dirs[d as usize].depth;
        let mean = mb * MB / *n as u64;
        for i in 0..*n {
            // 固定的假亂數：同樣式同編號的檔案大小相同，才能示範重複檔
            let k = (i as u64 * 7919 + 13) % 1000;
            let size = mean * (500 + k) / 1000;
            let name = pattern.replace('#', &format!("{:04}", i + 1));
            let (name_off, name_len) = ix.add_name(&name);
            let cat = classify::file_cat(ctx, depth, &name.to_lowercase(), size);
            let mtime = 1_640_000_000 + (k as u32 * 86_400) % 110_000_000;
            ix.files.push(File { size, name_off, mtime, dir: d, name_len, cat });
        }
    }
    ix
}

pub fn dups(ix: &Index, want: &[bool], drives: &[bool], min: u64) -> Dups {
    let mut same: HashMap<(String, u64), Vec<u32>> = HashMap::new();
    for (i, f) in ix.files.iter().enumerate() {
        let i = i as u32;
        if f.size >= min && want[f.cat as usize] && drives[ix.file_root(i) as usize] {
            same.entry((ix.file_name(i).into(), f.size)).or_default().push(i);
        }
    }
    let groups = same.into_iter().filter(|(_, v)| v.len() > 1).map(|((_, size), files)| Group::new(ix, size, files)).collect();
    dup::finish(ix, groups, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view;

    #[test]
    fn demo_covers_every_category_except_backup() {
        let ix = index();
        let s = view::sums(&ix);
        for c in 0..classify::N {
            let n: u64 = s.iter().map(|r| r[c].1).sum();
            assert_eq!(n == 0, c == classify::Cat::Backup as usize, "{}", classify::CATS[c].name);
        }
        for (r, d) in ix.roots.iter().enumerate() {
            assert!(s[r].iter().map(|c| c.0).sum::<u64>() <= d.used, "{}", d.path);
        }
        let d = dups(&ix, &[true; classify::N], &[true; 3], 1);
        assert!(d.groups.iter().any(|g| g.cross_drive));
    }
}

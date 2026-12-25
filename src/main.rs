#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
mod classify;
mod demo;
mod dup;
mod lang;
mod mft;
mod scan;
mod settings;
mod view;

use eframe::egui;

/// 參數（一般使用不需要）：
///   --scan C: F:           開啟後直接掃描
///   --report 檔案 C: F:    不開視窗，把分類統計寫入文字檔；加 --dups 一併比對重複檔
///   --demo                 使用虛構資料，不讀取磁碟
///   --lang zh|en、--theme light|dark   只影響這次，不改設定
///   --settings             開啟時顯示設定
///   --cat 編號 --tab 編號  指定開啟時的分類與檢視
fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let drives = || args.iter().filter(|a| a.len() == 2 && a.ends_with(':')).cloned().collect::<Vec<_>>();
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let demo = args.iter().any(|a| a == "--demo");
    // 模擬模式不讀也不寫個人設定，畫面才不會出現真實路徑
    let settings = if demo { Default::default() } else { settings::Settings::load() };
    lang::set(opt("--lang").map_or(settings.lang, |l| settings::Lang::parse(&l)));
    if let Some(path) = opt("--report") {
        let _ = std::fs::write(path, report(&drives(), args.iter().any(|a| a == "--dups")));
        return Ok(());
    }
    let start = app::Start {
        scan: if args.iter().any(|a| a == "--scan") { drives() } else { vec![] },
        cat: opt("--cat").and_then(|s| s.parse().ok()).filter(|c| *c < classify::N),
        tab: opt("--tab").and_then(|s| s.parse().ok()).unwrap_or(0),
        demo,
        theme: opt("--theme").map(|t| settings::Theme::parse(&t)),
        show_settings: args.iter().any(|a| a == "--settings"),
        settings,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1080.0, 740.0]).with_min_inner_size([820.0, 520.0]).with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native("DriveSift Atlas", options, Box::new(|cc| Ok(Box::new(app::App::new(cc, start)))))
}

/// 圖示：三條容量條，直接畫出來，不需附圖檔
fn icon() -> egui::IconData {
    let mut rgba = vec![0u8; 64 * 64 * 4];
    let bars = [(12, 30, 50, [48, 176, 199]), (28, 44, 56, [255, 149, 0]), (44, 22, 40, [175, 82, 222])];
    for y in 0..64usize {
        for x in 0..64usize {
            let (dx, dy) = (12usize.saturating_sub(x.min(63 - x)), 12usize.saturating_sub(y.min(63 - y)));
            if dx * dx + dy * dy > 144 {
                continue;
            }
            let mut c = [28, 28, 30];
            for (top, split, end, rgb) in bars {
                if (top..top + 9).contains(&y) && (10..end).contains(&x) {
                    c = if x < split { rgb } else { [142, 142, 147] };
                }
            }
            rgba[(y * 64 + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    egui::IconData { rgba, width: 64, height: 64 }
}

fn report(drives: &[String], dups: bool) -> String {
    use std::fmt::Write;
    let roots = drives.iter().filter_map(|p| scan::drive_info(p)).collect();
    let ix = scan::scan(roots, &Default::default());
    let sums = view::sums(&ix);
    let mut o = String::new();
    let gb = |b: u64| b as f64 / (1u64 << 30) as f64;
    let _ = writeln!(o, "{} files, {} dirs, {:.1}s, denied {}", ix.files.len(), ix.dirs.len(), ix.seconds, ix.denied.len());
    for (r, d) in ix.roots.iter().enumerate() {
        let total = sums[r].iter().map(|s| s.0).sum();
        let _ = writeln!(o, "{} mft={} used {:.1} GB, scanned {:.1} GB", d.path, ix.fast[r], gb(d.used), gb(total));
        for (c, s) in sums[r].iter().enumerate() {
            let _ = writeln!(o, "  {:>8.1} GB {:>8}  {}", gb(s.0), s.1, classify::CATS[c].name);
        }
    }
    if dups {
        let start = std::time::Instant::now();
        let want: Vec<bool> = classify::CATS.iter().map(|c| c.personal).collect();
        let d = dup::find(&ix, &want, &vec![true; ix.roots.len()], 1 << 20, &Default::default());
        let waste = d.groups.iter().map(|g| g.waste()).sum();
        let cross = d.groups.iter().filter(|g| g.cross_drive).count();
        let _ = writeln!(o, "duplicates: {} groups ({cross} cross-drive), {:.1} GB, {:.1}s, unreadable {}", d.groups.len(), gb(waste), start.elapsed().as_secs_f32(), d.unreadable);
        for g in d.groups.iter().take(40) {
            let paths: Vec<_> = g.files.iter().map(|f| ix.file_path(*f)).collect();
            let _ = writeln!(o, "{}\t{}", g.size, paths.join("\t"));
        }
    }
    o
}

//! 視窗介面。唯讀：只顯示、開啟所在資料夾、複製路徑、匯出清單。

use crate::classify::{self, CATS, N};
use crate::scan::{self, Drive, Index};
use crate::settings::{self, Lang, Settings, Theme};
use crate::view::{self, Place, Tree};
use crate::lang::{self, t};
use crate::{demo, dup, tr, view::FileQuery};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Rect, RichText, Sense, Ui, UiBuilder, Vec2};
use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

const ROW: f32 = 34.0;
const TALL: f32 = 46.0;

pub struct Start {
    pub scan: Vec<String>,
    pub cat: Option<usize>,
    pub tab: usize,
    pub demo: bool,
    pub theme: Option<Theme>,
    pub show_settings: bool,
    pub settings: Settings,
}

struct Scanning {
    prog: Arc<scan::Progress>,
    rx: Receiver<Index>,
}

struct Comparing {
    prog: Arc<dup::Progress>,
    rx: Receiver<dup::Dups>,
}

#[derive(Clone, Copy, PartialEq)]
enum Reach {
    All,
    Cross,
    Same,
}

#[derive(Clone, Copy)]
enum DupRow {
    Head(u32),
    File(u32, u32),
    Pair(u32),
}

/// 依目前勾選算好的畫面資料
#[derive(Default)]
struct View {
    tree: Option<Tree>,
    places: Vec<Place>,
    files: Vec<u32>,
    file_total: usize,
    file_bytes: u64,
    dup_rows: Vec<DupRow>,
    dup_groups: usize,
    dup_waste: u64,
}

pub struct App {
    drives: Vec<Drive>,
    drive_on: Vec<bool>,
    cat_on: [bool; N],
    sel: Option<usize>,
    tab: usize,
    scanning: Option<Scanning>,
    index: Option<Arc<Index>>,
    sums: Vec<[(u64, u64); N]>,
    view: View,
    dirty: bool,
    open: HashSet<u32>,
    folder: Option<(u32, bool)>,
    search: String,
    comparing: Option<Comparing>,
    dups: Option<dup::Dups>,
    dup_min: u64,
    risky: bool,
    reach: Reach,
    pairs: bool,
    admin: bool,
    note: String,
    /// 模擬資料模式：不碰真實磁碟
    demo: bool,
    settings: Settings,
    show_settings: bool,
    picking: Option<Receiver<Option<std::path::PathBuf>>>,
}

fn size(b: u64) -> String {
    if b == 0 {
        return "0".into();
    }
    let b = b as f64;
    let (v, u) = if b >= (1u64 << 40) as f64 {
        (b / (1u64 << 40) as f64, "TB")
    } else if b >= (1u64 << 30) as f64 {
        (b / (1u64 << 30) as f64, "GB")
    } else if b >= (1u64 << 20) as f64 {
        (b / (1u64 << 20) as f64, "MB")
    } else {
        (b / 1024.0, "KB")
    };
    if u == "TB" { format!("{v:.2} {u}") } else { format!("{v:.1} {u}") }
}

fn num(n: u64) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(',');
        }
        o.push(c);
    }
    o
}

/// Unix 秒轉成日期（UTC，僅供辨識）
fn date(t: u32) -> String {
    if t == 0 {
        return "—".into();
    }
    let z = t as i64 / 86400 + 719468;
    let era = z / 146097;
    let doe = z % 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y}-{m:02}-{:02}", doy - (153 * mp + 2) / 5 + 1)
}

fn color(c: usize) -> Color32 {
    let [r, g, b] = CATS[c].rgb;
    Color32::from_rgb(r, g, b)
}

/// 在檔案總管選取檔案，或直接開啟資料夾
fn reveal(path: &str, select: bool) {
    let arg = if select { format!("/select,\"{path}\"") } else { format!("\"{path}\"") };
    let _ = std::process::Command::new("explorer.exe").raw_arg(arg).spawn();
}

fn is_admin() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

/// 以系統管理員身分重新開啟自己；使用者拒絕授權時回傳 false
fn relaunch_as_admin(drives: &[String]) -> bool {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let Ok(exe) = std::env::current_exe() else { return false };
    let (verb, exe, args) = (wide("runas"), wide(&exe.to_string_lossy()), wide(&format!("--scan {}", drives.join(" "))));
    let nil = std::ptr::null_mut();
    let r = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(nil, verb.as_ptr(), exe.as_ptr(), args.as_ptr(), std::ptr::null(), 1)
    };
    r as usize > 32
}

fn style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut names = vec![];
    // 依序補字：英數、繁中、日文、簡中。只讀系統字型，不隨程式散布
    for f in ["segoeui.ttf", "msjh.ttc", "msgothic.ttc", "msyh.ttc"] {
        if let Ok(b) = std::fs::read(format!(r"C:\Windows\Fonts\{f}")) {
            // 字型整個執行期間都要用；給靜態參照可避免 egui 再複製一份
            fonts.font_data.insert(f.into(), Arc::new(egui::FontData::from_static(Box::leak(b.into_boxed_slice()))));
            names.push(f.to_string());
        }
    }
    for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let list = fonts.families.entry(fam).or_default();
        let old = std::mem::take(list);
        list.extend(names.iter().cloned().chain(old));
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::ThemePreference::System);
    for (theme, dark) in [(egui::Theme::Light, false), (egui::Theme::Dark, true)] {
        let g = Color32::from_gray;
        let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        let accent = if dark { Color32::from_rgb(10, 132, 255) } else { Color32::from_rgb(0, 122, 255) };
        v.panel_fill = if dark { g(30) } else { g(255) };
        v.window_fill = if dark { g(44) } else { g(255) };
        v.faint_bg_color = if dark { g(44) } else { Color32::from_rgb(242, 242, 247) };
        v.extreme_bg_color = if dark { g(44) } else { Color32::from_rgb(242, 242, 247) };
        v.selection.bg_fill = if dark { Color32::from_rgb(20, 72, 130) } else { Color32::from_rgb(204, 228, 255) };
        v.selection.stroke.color = accent;
        v.hyperlink_color = accent;
        let text = if dark { g(235) } else { g(28) };
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = 6.into();
            w.fg_stroke.color = text;
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke.color = if dark { g(58) } else { g(225) };
        for (w, d, l) in [(&mut v.widgets.inactive, 62, 233), (&mut v.widgets.hovered, 76, 222), (&mut v.widgets.active, 90, 210)] {
            w.weak_bg_fill = g(if dark { d } else { l });
            w.bg_fill = w.weak_bg_fill;
            w.bg_stroke = egui::Stroke::NONE;
        }
        ctx.set_visuals_of(theme, v);
    }
    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles = [(Heading, 28.0), (Body, 14.0), (Button, 13.5), (Small, 12.0), (Monospace, 13.0)]
            .into_iter()
            .map(|(t, z)| (t, FontId::proportional(z)))
            .collect();
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(10.0, 4.0);
        s.interaction.selectable_labels = false;
    });
}

fn weak(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_gray(160) } else { Color32::from_gray(105) }
}

fn muted(ui: &Ui, s: impl Into<String>) -> RichText {
    RichText::new(s).color(weak(ui)).size(13.0)
}

/// 清單的一列：右側固定資訊先排，左側文字過長時截斷
fn row(ui: &mut Ui, h: f32, on: bool, right: impl FnOnce(&mut Ui), left: impl FnOnce(&mut Ui)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        if on {
            ui.painter().rect_filled(rect, 6.0, v.selection.bg_fill);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, 6.0, v.faint_bg_color);
        }
        let inner = rect.shrink2(Vec2::new(8.0, 0.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)), |ui| {
            right(ui);
            ui.with_layout(Layout::left_to_right(Align::Center), left);
        });
    }
    resp
}

fn dot(ui: &mut Ui, c: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().rect_filled(r, 3.0, c);
}

/// 勾選框：勾選時填滿強調色，未勾選時有清楚的外框
fn check(ui: &mut Ui, on: &mut bool, text: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.into(), FontId::proportional(14.0), ui.visuals().text_color());
    let w = if text.is_empty() { 16.0 } else { 22.0 + galley.size().x };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *on, text));
    let b = Rect::from_center_size(rect.left_center() + Vec2::new(8.0, 0.0), Vec2::splat(15.0));
    let p = ui.painter();
    if *on {
        p.rect_filled(b, 4.0, ui.visuals().hyperlink_color);
        let pts = [(-3.5, 0.0), (-1.0, 3.0), (3.5, -3.0)].map(|(x, y)| b.center() + Vec2::new(x, y));
        p.add(egui::Shape::line(pts.to_vec(), egui::Stroke::new(1.8_f32, Color32::WHITE)));
    } else {
        p.rect_stroke(b, 4.0, egui::Stroke::new(1.2_f32, weak(ui)), egui::StrokeKind::Inside);
    }
    if resp.has_focus() {
        p.rect_stroke(b.expand(2.0), 5.0, egui::Stroke::new(1.5_f32, ui.visuals().hyperlink_color), egui::StrokeKind::Outside);
    }
    let y = rect.center().y - galley.size().y / 2.0;
    p.galley(egui::pos2(rect.left() + 22.0, y), galley, ui.visuals().text_color());
    resp
}

/// 磁碟標籤
fn badge(ui: &mut Ui, s: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(22.0, 18.0), Sense::hover());
    let v = ui.visuals();
    let (fill, fg) = (v.widgets.inactive.weak_bg_fill, v.widgets.inactive.fg_stroke.color);
    ui.painter().rect_filled(r, 4.0, fill);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, s.trim_end_matches(':'), FontId::proportional(12.0), fg);
}

fn fixed(ui: &mut Ui, w: f32, text: RichText) {
    ui.allocate_ui_with_layout(Vec2::new(w, 20.0), Layout::right_to_left(Align::Center), |ui| {
        ui.set_min_width(w);
        ui.label(text);
    });
}

/// 名稱一行、路徑一行
fn two_lines(ui: &mut Ui, top: RichText, below: &str) {
    let c = weak(ui);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.add_space(4.0);
        ui.add(egui::Label::new(top).truncate());
        ui.add(egui::Label::new(RichText::new(below).size(12.0).color(c)).truncate());
    });
}

fn path_menu(resp: &egui::Response, path: &str, select: bool) {
    resp.context_menu(|ui| {
        if ui.button(t("開啟所在位置", "Show in Explorer")).clicked() {
            reveal(path, select);
            ui.close_menu();
        }
        if ui.button(t("複製路徑", "Copy path")).clicked() {
            ui.ctx().copy_text(path.to_string());
            ui.close_menu();
        }
    });
}

fn set_theme(ctx: &egui::Context, theme: Theme) {
    ctx.set_theme(match theme {
        Theme::Auto => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        Theme::Dark => egui::ThemePreference::Dark,
    });
}

/// 單選：一排按鈕，選中的填滿強調色
fn choice<T: PartialEq + Copy>(ui: &mut Ui, cur: &mut T, items: &[(T, &str)]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (v, label) in items {
            let on = *cur == *v;
            let mut text = RichText::new(*label);
            let mut b = egui::Button::new(text.clone());
            if on {
                text = text.color(Color32::WHITE);
                b = egui::Button::new(text).fill(ui.visuals().hyperlink_color);
            }
            let r = ui.add(b);
            r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, *label));
            if r.clicked() {
                *cur = *v;
            }
        }
    });
}

fn segmented(ui: &mut Ui, items: &[&str], cur: &mut usize) -> bool {
    let mut changed = false;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::hover());
    let (bg, on) = (ui.visuals().faint_bg_color, ui.visuals().widgets.inactive.weak_bg_fill);
    let on = if ui.visuals().dark_mode { on } else { Color32::WHITE };
    let fg = ui.visuals().widgets.inactive.fg_stroke.color;
    ui.painter().rect_filled(rect, 8.0, bg);
    let w = rect.width() / items.len() as f32;
    for (i, t) in items.iter().enumerate() {
        let r = Rect::from_min_size(rect.min + Vec2::new(w * i as f32, 0.0), Vec2::new(w, 32.0));
        let resp = ui.interact(r, ui.id().with(("seg", i)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, *cur == i, *t));
        if *cur == i {
            let line = ui.visuals().widgets.noninteractive.bg_stroke;
            ui.painter().rect(r.shrink(3.0), 6.0, on, line, egui::StrokeKind::Inside);
        }
        ui.painter().text(r.center(), Align2::CENTER_CENTER, t, FontId::proportional(13.5), fg);
        if resp.clicked() {
            *cur = i;
            changed = true;
        }
    }
    changed
}

impl App {
    pub fn new(cc: &eframe::CreationContext, start: Start) -> Self {
        style(&cc.egui_ctx);
        set_theme(&cc.egui_ctx, start.theme.unwrap_or(start.settings.theme));
        let drives = if start.demo { demo::drives() } else { scan::list_drives() };
        let drive_on = drives
            .iter()
            .map(|d| if start.scan.is_empty() { start.settings.drive_on(d) } else { start.scan.contains(&d.path) })
            .collect();
        let mut app = App {
            drives,
            drive_on,
            cat_on: [true; N],
            sel: start.cat,
            tab: start.tab.min(2),
            scanning: None,
            index: None,
            sums: vec![],
            view: View::default(),
            dirty: false,
            open: HashSet::new(),
            folder: None,
            search: String::new(),
            comparing: None,
            dups: None,
            dup_min: start.settings.dup_min,
            risky: false,
            reach: Reach::All,
            pairs: false,
            admin: is_admin(),
            note: String::new(),
            demo: start.demo,
            settings: start.settings,
            show_settings: start.show_settings,
            picking: None,
        };
        if start.demo || !start.scan.is_empty() || app.settings.auto_scan {
            app.start_scan();
        }
        app
    }

    fn chosen(&self) -> Vec<Drive> {
        self.drives.iter().zip(&self.drive_on).filter(|(_, on)| **on).map(|(d, _)| d.clone()).collect()
    }

    fn start_scan(&mut self) {
        if self.demo {
            let (tx, rx) = channel();
            let _ = tx.send(demo::index());
            self.scanning = Some(Scanning { prog: Default::default(), rx });
            return;
        }
        // 重新讀取容量，避免顯示舊的剩餘空間
        let roots: Vec<Drive> = self.chosen().iter().filter_map(|d| scan::drive_info(&d.path)).collect();
        if roots.is_empty() {
            self.note = t("請至少勾選一個磁碟", "Select at least one drive").into();
            return;
        }
        self.stop_compare();
        self.note.clear();
        let prog = Arc::new(scan::Progress::default());
        let (tx, rx) = channel();
        let p = prog.clone();
        std::thread::spawn(move || {
            let _ = tx.send(scan::scan(roots, &p));
        });
        self.scanning = Some(Scanning { prog, rx });
    }

    fn stop_compare(&mut self) {
        if let Some(c) = self.comparing.take() {
            c.prog.cancel.store(true, Relaxed);
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(s) = &self.scanning {
            if let Ok(ix) = s.rx.try_recv() {
                let cancelled = s.prog.cancel.load(Relaxed);
                self.scanning = None;
                if cancelled {
                    self.note = t("已取消掃描", "Scan cancelled").into();
                } else {
                    for r in &ix.roots {
                        if let Some(d) = self.drives.iter_mut().find(|d| d.path == r.path) {
                            *d = r.clone();
                        }
                    }
                    self.sums = view::sums(&ix);
                    self.index = Some(Arc::new(ix));
                    self.dups = None;
                    self.folder = None;
                    self.open.clear();
                    self.dirty = true;
                    if self.demo {
                        let ix = self.index.clone().unwrap();
                        self.start_compare(&ix);
                    }
                }
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some(c) = &self.comparing {
            if let Ok(d) = c.rx.try_recv() {
                let cancelled = c.prog.cancel.load(Relaxed);
                self.comparing = None;
                if !cancelled {
                    self.dups = Some(d);
                    self.dirty = true;
                }
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// 已掃描的第 r 個磁碟目前是否勾選
    fn root_on(&self, ix: &Index) -> Vec<bool> {
        ix.roots.iter().map(|r| self.drives.iter().position(|d| d.path == r.path).is_some_and(|i| self.drive_on[i])).collect()
    }

    fn cats(&self) -> [bool; N] {
        match self.sel {
            Some(c) => std::array::from_fn(|i| i == c),
            None => self.cat_on,
        }
    }

    fn cat_bytes(&self, c: usize, on: &[bool]) -> (u64, u64) {
        self.sums.iter().zip(on).filter(|(_, o)| **o).fold((0, 0), |a, (s, _)| (a.0 + s[c].0, a.1 + s[c].1))
    }

    fn rebuild(&mut self) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let Some(ix) = self.index.clone() else { return };
        let (cats, on) = (self.cats(), self.root_on(&ix));
        let mut v = View::default();
        match self.tab {
            0 => {
                let t = Tree::new(&ix, &cats, &on);
                v.places = t.places(&ix, self.sel.is_some_and(view::is_game));
                v.tree = Some(t);
            }
            1 => {
                let q = FileQuery { cats: &cats, drives: &on, folder: self.folder, search: &self.search };
                (v.files, v.file_total, v.file_bytes) = view::files(&ix, &q);
            }
            _ => {
                if let Some(d) = &self.dups {
                    let reach = |cross: bool| match self.reach {
                        Reach::All => true,
                        Reach::Cross => cross,
                        Reach::Same => !cross,
                    };
                    // 內容相同的檔案可能分屬不同分類；任一份符合就整組顯示，才看得到跨分類的重複
                    let shown = |f: &u32| cats[ix.files[*f as usize].cat as usize] && on[ix.file_root(*f) as usize];
                    if self.pairs {
                        for (i, p) in d.pairs.iter().enumerate() {
                            let (a, b) = (ix.dirs[p.a as usize].root, ix.dirs[p.b as usize].root);
                            if reach(a != b) && (on[a as usize] || on[b as usize]) {
                                v.dup_rows.push(DupRow::Pair(i as u32));
                            }
                        }
                    } else {
                        for (i, g) in d.groups.iter().enumerate() {
                            if reach(g.cross_drive) && g.files.iter().any(shown) {
                                v.dup_groups += 1;
                                v.dup_waste += g.waste();
                                v.dup_rows.push(DupRow::Head(i as u32));
                                v.dup_rows.extend(g.files.iter().map(|f| DupRow::File(i as u32, *f)));
                            }
                        }
                    }
                }
            }
        }
        self.view = v;
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            if ui.button(t("設定", "Settings")).clicked() {
                self.show_settings = true;
            }
            ui.with_layout(Layout::top_down(Align::Min), |ui| self.categories(ui));
        });
    }

    /// 設定視窗：改了立即生效並儲存
    fn settings_ui(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.picking {
            match rx.try_recv() {
                Ok(p) => {
                    self.picking = None;
                    if p.is_some() {
                        self.settings.export = p;
                        self.save_settings();
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.picking = None,
                Err(_) => ctx.request_repaint_after(Duration::from_millis(100)),
            }
        }
        if !self.show_settings {
            return;
        }
        let old = self.settings.clone();
        let mut close = false;
        let modal = egui::Modal::new("settings".into()).show(ctx, |ui| {
            ui.set_width(500.0);
            ui.add_space(4.0);
            ui.label(RichText::new(t("設定", "Settings")).size(20.0).strong());
            ui.add_space(8.0);
            let s = &mut self.settings;
            egui::Grid::new("grid").num_columns(2).min_col_width(150.0).spacing(Vec2::new(16.0, 14.0)).show(ui, |ui| {
                ui.label(t("語言", "Language"));
                let auto = t("跟隨 Windows", "Match Windows");
                choice(ui, &mut s.lang, &[(Lang::Auto, auto), (Lang::Zh, "繁體中文"), (Lang::En, "English")]);
                ui.end_row();
                ui.label(t("外觀", "Appearance"));
                choice(ui, &mut s.theme, &[(Theme::Auto, auto), (Theme::Light, t("淺色", "Light")), (Theme::Dark, t("深色", "Dark"))]);
                ui.end_row();
                ui.label(t("預設掃描的磁碟", "Drives to scan by default"));
                ui.horizontal_wrapped(|ui| {
                    for d in &self.drives {
                        let mut on = s.drive_on(d);
                        if check(ui, &mut on, &d.path).on_hover_text(&d.label).changed() {
                            s.drives.insert(d.path.clone(), on);
                        }
                    }
                });
                ui.end_row();
                ui.label(t("開啟時自動掃描", "Scan on launch"));
                check(ui, &mut s.auto_scan, t("使用一般掃描", "Uses the normal scan"));
                ui.end_row();
                ui.label(t("重複檔最小大小", "Smallest duplicate"));
                let sizes: Vec<_> = settings::DUP_SIZES.iter().map(|m| (*m, size(*m))).collect();
                choice(ui, &mut s.dup_min, &sizes.iter().map(|(m, l)| (*m, l.as_str())).collect::<Vec<_>>());
                ui.end_row();
                ui.label(t("匯出位置", "Export folder"));
                ui.vertical(|ui| {
                    let dir = if self.demo { r"C:\Users\alex\Documents\DriveSift Atlas".into() } else { s.export_dir().display().to_string() };
                    ui.add(egui::Label::new(muted(ui, &dir)).truncate()).on_hover_text(&dir);
                    if ui.add_enabled(self.picking.is_none(), egui::Button::new(t("選擇資料夾…", "Choose folder…"))).clicked() {
                        self.picking = Some(settings::pick_folder(t("選擇匯出 CSV 的資料夾", "Choose a folder for CSV exports")));
                    }
                });
                ui.end_row();
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button(t("恢復預設值", "Restore defaults")).clicked() {
                    *s = Settings::default();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let accent = ui.visuals().hyperlink_color;
                    let done = egui::Button::new(RichText::new(t("完成", "Done")).color(Color32::WHITE)).fill(accent);
                    close = ui.add(done).clicked();
                });
            });
        });
        if close || (modal.should_close() && self.picking.is_none()) {
            self.show_settings = false;
        }
        if old != self.settings {
            if old.lang != self.settings.lang {
                lang::set(self.settings.lang);
            }
            if old.theme != self.settings.theme {
                set_theme(ctx, self.settings.theme);
            }
            if old.dup_min != self.settings.dup_min {
                self.dup_min = self.settings.dup_min;
            }
            // 已有掃描結果時，不動使用者目前的磁碟篩選
            if old.drives != self.settings.drives && self.index.is_none() && self.scanning.is_none() {
                self.drive_on = self.drives.iter().map(|d| self.settings.drive_on(d)).collect();
            }
            self.save_settings();
            ctx.request_repaint();
        }
    }

    fn save_settings(&mut self) {
        if self.demo {
            return;
        }
        if let Err(e) = self.settings.save() {
            self.note = tr!("設定無法儲存：{e}", "Settings could not be saved: {e}");
        }
    }

    fn categories(&mut self, ui: &mut Ui) {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(muted(ui, t("分類", "Categories")));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button(t("全不選", "None")).clicked() {
                    self.cat_on = [false; N];
                    self.sel = None;
                    self.dirty = true;
                }
                if ui.small_button(t("全選", "All")).clicked() {
                    self.cat_on = [true; N];
                    self.dirty = true;
                }
            });
        });
        let on = self.index.clone().map(|ix| self.root_on(&ix)).unwrap_or_default();
        let ready = self.index.is_some();
        let all: u64 = (0..N).filter(|c| self.cat_on[*c]).map(|c| self.cat_bytes(c, &on).0).sum();
        let show = |ui: &Ui, b: u64| muted(ui, if ready { size(b) } else { String::new() });
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let sum = show(ui, all);
            if row(ui, 28.0, self.sel.is_none(), |ui| { ui.label(sum); }, |ui| { ui.label(t("全部", "All")); }).clicked() {
                self.sel = None;
                self.dirty = true;
            }
            let mut order: Vec<usize> = (0..N).collect();
            if ready {
                order.sort_by_key(|c| std::cmp::Reverse(self.cat_bytes(*c, &on).0));
            }
            for c in order {
                let t = show(ui, self.cat_bytes(c, &on).0);
                let mut tick = self.cat_on[c];
                let r = row(ui, 28.0, self.sel == Some(c), |ui| { ui.label(t); }, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if check(ui, &mut tick, "").changed() {
                        self.cat_on[c] = tick;
                        if !tick && self.sel == Some(c) {
                            self.sel = None;
                        }
                        self.dirty = true;
                    }
                    dot(ui, color(c));
                    ui.add(egui::Label::new(CATS[c].label()).truncate());
                })
                .on_hover_text(CATS[c].tip());
                if r.clicked() {
                    self.pick(c);
                }
            }
        });
    }

    fn pick(&mut self, c: usize) {
        self.cat_on[c] = true;
        self.sel = Some(c);
        self.folder = None;
        self.dirty = true;
    }

    /// 每個磁碟一條容量條，全長等於該磁碟總容量
    fn bars(&mut self, ui: &mut Ui) {
        let cats = self.cats();
        let mut click = None;
        for i in 0..self.drives.len() {
            let d = &self.drives[i];
            let root = self.index.as_ref().and_then(|ix| ix.roots.iter().position(|r| r.path == d.path));
            ui.horizontal(|ui| {
                let label = d.path.clone();
                // 字母寬度不同，固定寬度讓各條左緣對齊
                let slot = ui.allocate_ui_with_layout(Vec2::new(42.0, 20.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_width(42.0);
                    check(ui, &mut self.drive_on[i], &label)
                });
                if slot.inner.on_hover_text(&d.label).changed() {
                    self.dirty = true;
                }
                let info = match root {
                    Some(_) => tr!("剩 {} / {}", "{} free of {}", size(d.total - d.used), size(d.total)),
                    None if d.virtual_drive => t("雲端磁碟，預設不掃描", "Cloud drive, off by default").into(),
                    None => tr!("尚未掃描 · 剩 {}", "Not scanned · {} free", size(d.total - d.used)),
                };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    fixed(ui, 170.0, muted(ui, info));
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.0), Sense::hover());
                    let v = ui.visuals();
                    let (bg, used) = (v.faint_bg_color, v.widgets.hovered.weak_bg_fill);
                    ui.painter().rect_filled(rect, 5.0, bg);
                    if d.total == 0 {
                        return;
                    }
                    let px = |b: u64| (b as f64 / d.total as f64) as f32 * rect.width();
                    // 灰底：已使用但未勾選或讀不到的部分
                    let w = px(d.used).min(rect.width());
                    ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(w, 16.0)), 5.0, used);
                    let Some(r) = root.filter(|_| self.drive_on[i]) else { return };
                    let mut segs: Vec<usize> = (0..N).filter(|c| cats[*c] && self.sums[r][*c].0 > 0).collect();
                    segs.sort_by_key(|c| std::cmp::Reverse(self.sums[r][*c].0));
                    let mut x = rect.left();
                    for (k, c) in segs.into_iter().enumerate() {
                        let w = px(self.sums[r][c].0);
                        let s = Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(w, 16.0)).intersect(rect);
                        x += w;
                        if w < 0.5 {
                            continue;
                        }
                        let left = if k == 0 { 5 } else { 0 };
                        let round = egui::CornerRadius { nw: left, sw: left, ne: 0, se: 0 };
                        let gap = Rect::from_min_max(s.min, egui::pos2((s.right() - 1.0).max(s.left() + 0.5), s.bottom()));
                        ui.painter().rect_filled(gap, round, color(c));
                        let resp = ui.interact(s, ui.id().with(("bar", i, c)), Sense::click());
                        if resp.on_hover_text(format!("{} {}", CATS[c].label(), size(self.sums[r][c].0))).clicked() {
                            click = Some(c);
                        }
                    }
                });
            });
        }
        if let Some(c) = click {
            self.pick(c);
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                let on = self.index.clone().map(|ix| self.root_on(&ix)).unwrap_or_default();
                let cats = self.cats();
                let (b, n) = (0..N).filter(|c| cats[*c]).map(|c| self.cat_bytes(c, &on)).fold((0, 0), |a, s| (a.0 + s.0, a.1 + s.1));
                let title = match self.sel {
                    Some(c) => CATS[c].label().to_string(),
                    None => tr!("已勾選 {} 類", "{} categories ticked", self.cat_on.iter().filter(|c| **c).count()),
                };
                if self.index.is_some() {
                    ui.label(muted(ui, tr!("{title} · 跨磁碟合計 · {} 個檔案", "{title} · across drives · {} files", num(n))));
                    ui.label(RichText::new(size(b)).size(28.0).strong());
                } else {
                    ui.label(muted(ui, t("跨磁碟資料總覽", "Your data across every drive")));
                    ui.label(RichText::new("DriveSift Atlas").size(28.0).strong());
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if self.index.is_some() && self.scanning.is_none() {
                    if ui.button(t("重新掃描", "Rescan")).clicked() {
                        self.start_scan();
                    }
                    if ui.button(t("匯出 CSV", "Export CSV")).on_hover_text(t("匯出目前的清單", "Export the current list")).clicked() {
                        self.export();
                    }
                }
            });
        });
    }

    fn welcome(&mut self, ui: &mut Ui) {
        ui.add_space(24.0);
        let ntfs = self.chosen().iter().any(|d| d.ntfs);
        ui.label(t("勾選上方要分析的磁碟，然後開始掃描。只會讀取檔案清單，不會修改任何資料。", "Tick the drives to analyse above, then start. Files are only listed, never changed."));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let accent = ui.visuals().hyperlink_color;
            let main = egui::Button::new(RichText::new(t("開始掃描", "Start scan")).color(Color32::WHITE)).fill(accent).min_size(Vec2::new(110.0, 32.0));
            if ui.add(main).clicked() {
                self.start_scan();
            }
            if !self.admin && ntfs {
                let b = egui::Button::new(t("快速掃描（系統管理員）", "Fast scan (administrator)")).min_size(Vec2::new(0.0, 32.0));
                if ui.add(b).on_hover_text(t("直接讀取 NTFS 主檔案表。Windows 會先詢問你是否允許", "Reads the NTFS master file table directly. Windows will ask for permission first")).clicked() {
                    let d: Vec<String> = self.chosen().into_iter().map(|d| d.path).collect();
                    if relaunch_as_admin(&d) {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    } else {
                        self.note = t("沒有取得授權，可改用一般掃描", "Permission not granted. You can still use the normal scan").into();
                    }
                }
            }
        });
        if self.admin && ntfs {
            ui.label(muted(ui, t("目前是系統管理員模式，NTFS 磁碟會用快速掃描", "Running as administrator: NTFS drives use the fast scan")));
        }
    }

    fn scanning_ui(&mut self, ui: &mut Ui) {
        let Some(s) = &self.scanning else { return };
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(tr!("掃描中：{} 個檔案", "Scanning: {} files", num(s.prog.files.load(Relaxed))));
            if ui.button(t("取消", "Cancel")).clicked() {
                s.prog.cancel.store(true, Relaxed);
            }
        });
    }

    fn places_ui(&mut self, ui: &mut Ui, ix: &Index) {
        if self.sel.is_none() {
            return self.overview(ui, ix);
        }
        let Some(tree) = &self.view.tree else { return };
        ui.label(muted(ui, tr!("散落在 {} 個位置。點一下展開子資料夾，按「檔案」看路徑", "Found in {} places. Click to expand folders, or press Files to list paths", self.view.places.len())));
        // 攤平成清單，才能只畫看得到的列
        let mut rows: Vec<(usize, Place)> = vec![];
        let mut stack: Vec<(usize, Place)> = self.view.places.iter().rev().map(|p| (0, *p)).collect();
        while let Some((lv, p)) = stack.pop() {
            rows.push((lv, p));
            if !p.direct && self.open.contains(&p.dir) {
                stack.extend(tree.children(p.dir).into_iter().rev().map(|c| (lv + 1, c)));
            }
        }
        let total = self.view.places.iter().map(|p| p.bytes).sum::<u64>().max(1);
        let c = color(self.sel.unwrap_or(0));
        let (mut toggle, mut files) = (None, None);
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, rows.len(), |ui, range| {
            for (lv, p) in &rows[range] {
                let path = ix.dir_path(p.dir);
                let name = match (lv, p.direct) {
                    (0, true) => tr!("{path}（只含這一層）", "{path} (this level)"),
                    (0, false) => path.clone(),
                    _ => ix.dir_name(p.dir).to_string(),
                };
                let kids = !p.direct && !tree.children(p.dir).is_empty();
                let r = row(ui, ROW, false, |ui| {
                    if ui.small_button(t("開啟", "Open")).on_hover_text(t("在檔案總管開啟", "Open in Explorer")).clicked() {
                        reveal(&path, false);
                    }
                    if ui.small_button(t("檔案", "Files")).on_hover_text(t("列出這裡的檔案", "List the files in here")).clicked() {
                        files = Some((p.dir, p.direct));
                    }
                    fixed(ui, 76.0, RichText::new(size(p.bytes)));
                    fixed(ui, 70.0, muted(ui, tr!("{} 個", "{} files", num(p.count as u64))));
                    let (bar, _) = ui.allocate_exact_size(Vec2::new(70.0, 6.0), Sense::hover());
                    ui.painter().rect_filled(bar, 3.0, ui.visuals().widgets.inactive.weak_bg_fill);
                    let w = (p.bytes as f64 / total as f64) as f32 * 70.0;
                    ui.painter().rect_filled(Rect::from_min_size(bar.min, Vec2::new(w.max(1.0), 6.0)), 3.0, c);
                }, |ui| {
                    ui.add_space(*lv as f32 * 18.0);
                    arrow(ui, kids, self.open.contains(&p.dir));
                    if *lv == 0 {
                        badge(ui, &ix.roots[ix.dirs[p.dir as usize].root as usize].path);
                    }
                    ui.add(egui::Label::new(name).truncate());
                });
                path_menu(&r, &path, false);
                if r.on_hover_text(&path).clicked() && kids {
                    toggle = Some(p.dir);
                }
            }
        });
        if let Some(d) = toggle {
            if !self.open.remove(&d) {
                self.open.insert(d);
            }
        }
        if files.is_some() {
            self.folder = files;
            self.search.clear();
            self.tab = 1;
            self.dirty = true;
        }
    }

    /// 「全部」時先看哪一類最佔空間，點進去才列路徑
    fn overview(&mut self, ui: &mut Ui, ix: &Index) {
        let on = self.root_on(ix);
        let mut v: Vec<(usize, u64, u64)> = (0..N).filter(|c| self.cat_on[*c]).map(|c| { let s = self.cat_bytes(c, &on); (c, s.0, s.1) }).filter(|s| s.2 > 0).collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.1));
        if v.is_empty() {
            ui.label(muted(ui, t("沒有資料。請勾選左側分類與上方磁碟", "Nothing to show. Tick categories on the left and drives above")));
            return;
        }
        let total = v.iter().map(|s| s.1).sum::<u64>().max(1);
        ui.label(muted(ui, t("點分類查看資料散落在哪些資料夾", "Pick a category to see which folders it is scattered across")));
        let mut go = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (c, b, n) in v {
                let r = row(ui, ROW, false, |ui| {
                    fixed(ui, 76.0, RichText::new(size(b)));
                    fixed(ui, 48.0, muted(ui, format!("{:.1}%", b as f64 * 100.0 / total as f64)));
                    fixed(ui, 100.0, muted(ui, tr!("{} 個", "{} files", num(n))));
                }, |ui| {
                    dot(ui, color(c));
                    ui.label(CATS[c].label());
                    for (r, s) in self.sums.iter().enumerate() {
                        if on[r] && s[c].1 > 0 {
                            badge(ui, &ix.roots[r].path);
                        }
                    }
                    ui.add(egui::Label::new(muted(ui, CATS[c].tip())).truncate());
                });
                if r.clicked() {
                    go = Some(c);
                }
            }
        });
        if let Some(c) = go {
            self.pick(c);
        }
    }

    fn files_ui(&mut self, ui: &mut Ui, ix: &Index) {
        ui.horizontal(|ui| {
            let e = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(t("搜尋檔名或資料夾，按 Enter", "Search name or folder, press Enter")).desired_width(260.0));
            if e.lost_focus() {
                self.dirty = true;
            }
            if let Some((d, direct)) = self.folder {
                let only = tr!("只看 {}{}  ×", "Only {}{}  ×", ix.dir_path(d), if direct { t("（這一層）", " (this level)") } else { "" });
                if ui.add(egui::Button::new(only).truncate()).on_hover_text(t("清除資料夾條件", "Clear the folder filter")).clicked() {
                    self.folder = None;
                    self.dirty = true;
                }
            }
        });
        let v = &self.view;
        let cap = if v.file_total > v.files.len() { tr!("，只列最大的 {} 個", ", showing the largest {}", num(v.files.len() as u64)) } else { String::new() };
        ui.label(muted(ui, tr!("{} 個檔案，共 {}{cap}", "{} files, {}{cap}", num(v.file_total as u64), size(v.file_bytes))));
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, TALL, v.files.len(), |ui, range| {
            for f in &v.files[range] {
                file_row(ui, ix, *f, 0.0, true);
            }
        });
    }

    fn dups_ui(&mut self, ui: &mut Ui, ix: &Arc<Index>) {
        if let Some(c) = &self.comparing {
            let (done, total) = (c.prog.done.load(Relaxed), c.prog.total.load(Relaxed));
            let full = c.prog.stage.load(Relaxed) == 1;
            let text = if full { tr!("完整比對 {} / {}", "Comparing content {} / {}", size(done), size(total)) } else { tr!("初步篩選 {} / {} 個檔案", "Pre-checking {} / {} files", num(done), num(total)) };
            ui.add_space(8.0);
            ui.add(egui::ProgressBar::new(if total == 0 { 0.0 } else { (done as f64 / total as f64) as f32 }).text(text));
            if ui.button(t("取消", "Cancel")).clicked() {
                self.stop_compare();
            }
            return;
        }
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("min").selected_text(tr!("{} 以上", "{} or larger", size(self.dup_min))).width(110.0).show_ui(ui, |ui| {
                for m in settings::DUP_SIZES {
                    ui.selectable_value(&mut self.dup_min, m, tr!("{} 以上", "{} or larger", size(m)));
                }
            });
            check(ui, &mut self.risky, t("包含系統、程式與遊戲檔", "Include system, app and game files")).on_hover_text(t("這些檔案重複多半是正常的，刪除可能讓程式壞掉", "Duplicates here are usually intentional; deleting them can break programs"));
            if ui.button(if self.dups.is_some() { t("重新比對", "Compare again") } else { t("開始比對", "Find duplicates") }).clicked() {
                self.start_compare(ix);
            }
            if self.dups.is_some() {
                ui.separator();
                let old = (self.reach, self.pairs);
                let name = |r| match r { Reach::All => t("全部", "All"), Reach::Cross => t("只看跨磁碟", "Across drives"), Reach::Same => t("只看同磁碟", "Same drive") };
                egui::ComboBox::from_id_salt("reach").selected_text(name(self.reach)).width(100.0).show_ui(ui, |ui| {
                    for r in [Reach::All, Reach::Cross, Reach::Same] {
                        ui.selectable_value(&mut self.reach, r, name(r));
                    }
                });
                check(ui, &mut self.pairs, t("依資料夾", "By folder")).on_hover_text(t("列出彼此重複最多的兩個資料夾，適合找整包複製過的照片", "Lists folder pairs that share the most files, handy for copied photo folders"));
                self.dirty |= old != (self.reach, self.pairs);
            }
        });
        let Some(d) = &self.dups else {
            ui.label(muted(ui, t("比對所有已勾選的分類與磁碟。完整內容相同才會列入；檔案多時需要一些時間。", "Compares every ticked category and drive. Only files with identical content are listed; this can take a while.")));
            return;
        };
        let v = &self.view;
        let skipped = if d.unreadable > 0 { tr!(" · {} 個檔案無法讀取", " · {} files unreadable", num(d.unreadable)) } else { String::new() };
        let head = if self.pairs { tr!("{} 組資料夾有重複檔{skipped}", "{} folder pairs share files{skipped}", num(v.dup_rows.len() as u64)) } else { tr!("{} 組重複，各留一份可省 {}{skipped}", "{} sets of duplicates, keeping one of each frees {}{skipped}", num(v.dup_groups as u64), size(v.dup_waste)) };
        ui.label(muted(ui, head));
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, TALL, v.dup_rows.len(), |ui, range| {
            for r in &v.dup_rows[range] {
                match *r {
                    DupRow::Head(g) => {
                        let g = &d.groups[g as usize];
                        let f = g.files[0];
                        row(ui, TALL, false, |ui| {
                            ui.label(RichText::new(tr!("可省 {}", "Frees {}", size(g.waste()))).strong());
                        }, |ui| {
                            dot(ui, color(ix.files[f as usize].cat as usize));
                            let place = if g.cross_drive { t("跨磁碟", "Across drives") } else { t("同一磁碟", "Same drive") };
                            two_lines(ui, RichText::new(ix.file_name(f)).strong(), &tr!("{} 份 · 每份 {} · {place}", "{} copies · {} each · {place}", g.files.len(), size(g.size)));
                        });
                    }
                    DupRow::File(_, f) => file_row(ui, ix, f, 22.0, false),
                    DupRow::Pair(p) => {
                        let p = &d.pairs[p as usize];
                        let (a, b) = (ix.dir_path(p.a), ix.dir_path(p.b));
                        let resp = row(ui, TALL, false, |ui| {
                            if ui.small_button(t("開啟兩者", "Open both")).clicked() {
                                reveal(&a, false);
                                reveal(&b, false);
                            }
                            fixed(ui, 76.0, RichText::new(size(p.bytes)));
                            fixed(ui, 80.0, muted(ui, tr!("{} 個相同", "{} identical", num(p.files as u64))));
                        }, |ui| two_lines(ui, RichText::new(&a), &b));
                        resp.on_hover_text(format!("{a}\n{b}"));
                    }
                }
            }
        });
    }

    fn start_compare(&mut self, ix: &Arc<Index>) {
        let on = self.root_on(ix);
        let want: Vec<bool> = (0..N).map(|c| self.cat_on[c] && (self.risky || CATS[c].personal)).collect();
        let prog = Arc::new(dup::Progress::default());
        let (tx, rx) = channel();
        let (p, ix, min) = (prog.clone(), ix.clone(), self.dup_min);
        let demo = self.demo;
        std::thread::spawn(move || {
            let d = if demo { demo::dups(&ix, &want, &on, min) } else { dup::find(&ix, &want, &on, min, &p) };
            let _ = tx.send(d);
        });
        self.dups = None;
        self.view.dup_rows.clear();
        self.comparing = Some(Comparing { prog, rx });
    }

    fn export(&mut self) {
        let Some(ix) = &self.index else { return };
        let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        let cat = |f: u32| classify::info(ix.files[f as usize].cat).label();
        let mut o = String::from("\u{FEFF}"); // 讓 Excel 正確辨識 UTF-8
        let v = &self.view;
        let what = match self.tab {
            0 if self.sel.is_none() => {
                o.push_str(t("磁碟,分類,位元組,檔案數\n", "Drive,Category,Bytes,Files\n"));
                for (r, s) in self.sums.iter().enumerate() {
                    for c in (0..N).filter(|c| self.cat_on[*c]) {
                        o.push_str(&format!("{},{},{},{}\n", ix.roots[r].path, CATS[c].label(), s[c].0, s[c].1));
                    }
                }
                t("分類", "Categories")
            }
            0 => {
                o.push_str(t("路徑,位元組,檔案數,只含這一層\n", "Path,Bytes,Files,This level only\n"));
                for p in &v.places {
                    o.push_str(&format!("{},{},{},{}\n", q(&ix.dir_path(p.dir)), p.bytes, p.count, p.direct));
                }
                t("位置", "Places")
            }
            1 => {
                o.push_str(t("路徑,分類,位元組,修改日期\n", "Path,Category,Bytes,Modified\n"));
                for f in &v.files {
                    let r = &ix.files[*f as usize];
                    o.push_str(&format!("{},{},{},{}\n", q(&ix.file_path(*f)), cat(*f), r.size, date(r.mtime)));
                }
                t("檔案", "Files")
            }
            _ => {
                let Some(d) = &self.dups else {
                    self.note = t("請先比對重複檔", "Find duplicates first").into();
                    return;
                };
                o.push_str(t("組別,路徑,分類,位元組\n", "Group,Path,Category,Bytes\n"));
                for r in &v.dup_rows {
                    match *r {
                        DupRow::File(g, f) => o.push_str(&format!("{},{},{},{}\n", g + 1, q(&ix.file_path(f)), cat(f), ix.files[f as usize].size)),
                        DupRow::Pair(i) => {
                            let p = &d.pairs[i as usize];
                            for x in [p.a, p.b] {
                                o.push_str(&format!("{},{},{},{}\n", i + 1, q(&ix.dir_path(x)), t("資料夾", "Folder"), p.bytes));
                            }
                        }
                        DupRow::Head(_) => {}
                    }
                }
                t("重複檔", "Duplicates")
            }
        };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        if self.demo {
            self.note = t("模擬模式不匯出檔案", "Export is off in demo mode").into();
            return;
        }
        let dir = self.settings.export_dir();
        let path = dir.join(format!("{what}-{}-{now}.csv", date(now as u32)));
        self.note = match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, o)) {
            Ok(_) => {
                reveal(&path.to_string_lossy(), true);
                tr!("已匯出 {}", "Exported {}", path.display())
            }
            Err(e) => tr!("匯出失敗：{e}", "Export failed: {e}"),
        };
    }

    fn footer(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(muted(ui, if self.demo { t("唯讀 · 模擬資料", "Read-only · demo data") } else { t("唯讀", "Read-only") }));
            if !self.note.is_empty() {
                ui.label(RichText::new(&self.note).size(13.0));
            }
            let Some(ix) = self.index.as_ref().filter(|_| !self.demo) else { return };
            let fast = ix.roots.iter().zip(&ix.fast).map(|(r, f)| format!("{} {}", r.path, if *f { t("MFT 直讀", "MFT") } else { t("一般列舉", "listing") })).collect::<Vec<_>>().join(", ");
            ui.label(muted(ui, tr!("· {:.1} 秒（{fast}）", "· {:.1} s ({fast})", ix.seconds)));
            if !ix.denied.is_empty() {
                let mut list = ix.denied.iter().take(15).cloned().collect::<Vec<_>>().join("\n");
                list.push_str(t("\n…權限不足，未計入", "\n… no permission, not counted"));
                ui.label(muted(ui, tr!("· {} 個資料夾讀不到", "· {} folders unreadable", num(ix.denied.len() as u64)))).on_hover_text(list);
            }
            let (n, b) = ix.cloud.values().fold((0, 0), |a, c| (a.0 + c.0, a.1 + c.1));
            if n > 0 {
                ui.label(muted(ui, tr!("· {} 個檔案只在雲端（{}，未計入）", "· {} cloud-only files ({}, not counted)", num(n), size(b))));
            }
        });
    }
}

fn arrow(ui: &mut Ui, has: bool, open: bool) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    if has {
        let c = r.center();
        let p = if open { [(-4.0, -2.0), (4.0, -2.0), (0.0, 3.0)] } else { [(-2.0, -4.0), (3.0, 0.0), (-2.0, 4.0)] };
        let pts = p.iter().map(|(x, y)| c + Vec2::new(*x, *y)).collect();
        ui.painter().add(egui::Shape::convex_polygon(pts, weak(ui), egui::Stroke::NONE));
    }
}

fn file_row(ui: &mut Ui, ix: &Index, f: u32, indent: f32, with_dot: bool) {
    let r = &ix.files[f as usize];
    let path = ix.file_path(f);
    let resp = row(ui, TALL, false, |ui| {
        if ui.small_button(t("開啟位置", "Show")).clicked() {
            reveal(&path, true);
        }
        fixed(ui, 80.0, RichText::new(size(r.size)));
        fixed(ui, 84.0, muted(ui, date(r.mtime)));
    }, |ui| {
        ui.add_space(indent);
        if with_dot {
            dot(ui, color(r.cat as usize));
        }
        badge(ui, &ix.roots[ix.file_root(f) as usize].path);
        two_lines(ui, RichText::new(ix.file_name(f)), &ix.dir_path(r.dir));
    });
    path_menu(&resp, &path, true);
    if resp.double_clicked() {
        reveal(&path, true);
    }
    resp.on_hover_text(format!("{path}\n{}", CATS[r.cat as usize].label()));
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll(ctx);
        self.settings_ui(ctx);
        self.rebuild();
        let side = egui::Frame::new().fill(ctx.style().visuals.faint_bg_color).inner_margin(10);
        egui::SidePanel::left("cats").frame(side).exact_width(268.0).resizable(false).show_separator_line(false).show(ctx, |ui| self.sidebar(ui));
        let pad = egui::Frame::new().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin::symmetric(20, 8));
        egui::TopBottomPanel::bottom("foot").frame(pad).show_separator_line(false).show(ctx, |ui| self.footer(ui));
        let pad = egui::Frame::new().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin { left: 20, right: 20, top: 16, bottom: 0 });
        egui::CentralPanel::default().frame(pad).show(ctx, |ui| {
            self.header(ui);
            ui.add_space(4.0);
            self.bars(ui);
            if self.scanning.is_some() {
                return self.scanning_ui(ui);
            }
            let Some(ix) = self.index.clone() else { return self.welcome(ui) };
            ui.add_space(8.0);
            if segmented(ui, &[t("位置", "Places"), t("檔案", "Files"), t("重複檔", "Duplicates")], &mut self.tab) {
                self.dirty = true;
            }
            // 切換後先重算再畫，避免閃過舊清單
            self.rebuild();
            match self.tab {
                0 => self.places_ui(ui, &ix),
                1 => self.files_ui(ui, &ix),
                _ => self.dups_ui(ui, &ix),
            }
        });
        if self.dirty {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_numbers_and_dates() {
        assert_eq!(num(2544645), "2,544,645");
        assert_eq!(size(1536 << 20), "1.5 GB");
        assert_eq!(size(2 << 40), "2.00 TB");
        assert_eq!(date(1735689600), "2025-01-01");
        assert_eq!(date(1709164800), "2024-02-29");
    }
}

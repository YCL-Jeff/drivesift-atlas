//! 多執行緒掃描。只列目錄，不開啟檔案內容，也不寫入任何東西。

use crate::classify::{self, NO_CTX};
use std::collections::BTreeMap;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::{Instant, UNIX_EPOCH};
use windows_sys::Win32::Storage::FileSystem as fs;

pub const NO_PARENT: u32 = u32::MAX;

#[derive(Clone, Copy)]
pub struct Dir {
    pub parent: u32,
    pub(crate) name_off: u32,
    pub(crate) name_len: u16,
    pub depth: u8,
    pub root: u8,
}

/// 24 bytes；檔名集中放在 Index::names，百萬檔案也只佔百來 MB
#[derive(Clone, Copy)]
pub struct File {
    pub size: u64,
    pub(crate) name_off: u32,
    pub mtime: u32,
    pub dir: u32,
    pub(crate) name_len: u16,
    pub cat: u8,
}

#[derive(Clone, Default)]
pub struct Drive {
    /// 例如 "C:"；測試時可為任意資料夾
    pub path: String,
    pub label: String,
    pub total: u64,
    pub used: u64,
    pub ntfs: bool,
    /// Google Drive 之類的虛擬磁碟：讀內容會觸發下載，不做重複比對
    pub virtual_drive: bool,
}

#[derive(Default)]
pub struct Index {
    pub dirs: Vec<Dir>,
    pub files: Vec<File>,
    pub(crate) names: Vec<u8>,
    pub roots: Vec<Drive>,
    pub denied: Vec<String>,
    /// 只在雲端、沒佔本機空間的檔案（OneDrive 等）：類別 -> (數量, 位元組)
    pub cloud: BTreeMap<u8, (u64, u64)>,
    pub seconds: f32,
    /// 每個磁碟是否以 MFT 直讀完成
    pub fast: Vec<bool>,
}

impl Index {
    pub(crate) fn add_name(&mut self, s: &str) -> (u32, u16) {
        let off = self.names.len() as u32;
        self.names.extend_from_slice(s.as_bytes());
        (off, s.len() as u16)
    }
    pub(crate) fn name(&self, off: u32, len: u16) -> &str {
        std::str::from_utf8(&self.names[off as usize..off as usize + len as usize]).unwrap_or("?")
    }
    pub fn dir_name(&self, d: u32) -> &str {
        let d = &self.dirs[d as usize];
        self.name(d.name_off, d.name_len)
    }
    pub fn file_name(&self, f: u32) -> &str {
        let f = &self.files[f as usize];
        self.name(f.name_off, f.name_len)
    }
    pub fn dir_path(&self, d: u32) -> String {
        let mut parts = vec![];
        let mut cur = d;
        while cur != NO_PARENT {
            parts.push(self.dir_name(cur));
            cur = self.dirs[cur as usize].parent;
        }
        parts.reverse();
        if parts.len() == 1 { format!("{}\\", parts[0]) } else { parts.join("\\") }
    }
    pub fn file_path(&self, f: u32) -> String {
        let mut p = self.dir_path(self.files[f as usize].dir);
        if !p.ends_with('\\') {
            p.push('\\');
        }
        p.push_str(self.file_name(f));
        p
    }
    pub fn file_root(&self, f: u32) -> u8 {
        self.dirs[self.files[f as usize].dir as usize].root
    }
}

/// 加上 \\?\ 前綴才能處理超過 260 字元的路徑
pub fn long(p: &str) -> PathBuf {
    PathBuf::from(format!(r"\\?\{p}"))
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

pub fn list_drives() -> Vec<Drive> {
    let mask = unsafe { fs::GetLogicalDrives() };
    (0..26u8).filter(|b| mask >> b & 1 == 1).filter_map(|b| drive_info(&format!("{}:", (b'A' + b) as char))).collect()
}

pub fn drive_info(path: &str) -> Option<Drive> {
    let root = wide(Path::new(&format!("{path}\\")));
    let (mut total, mut free, mut label) = (0u64, 0u64, [0u16; 128]);
    let mut kind = [0u16; 32];
    unsafe {
        if !matches!(fs::GetDriveTypeW(root.as_ptr()), 2 | 3) {
            return None; // 只列本機固定與抽取式磁碟
        }
        if fs::GetDiskFreeSpaceExW(root.as_ptr(), std::ptr::null_mut(), &mut total, &mut free) == 0 {
            return None;
        }
        let nil = std::ptr::null_mut();
        fs::GetVolumeInformationW(root.as_ptr(), label.as_mut_ptr(), 128, nil, nil, nil, kind.as_mut_ptr(), 32);
    }
    let end = label.iter().position(|c| *c == 0).unwrap_or(0);
    let label = String::from_utf16_lossy(&label[..end]);
    let virtual_drive = label.to_lowercase().contains("google drive")
        || Path::new(&format!("{path}\\My Drive")).exists()
        || Path::new(&format!("{path}\\.shortcut-targets-by-id")).exists();
    let ntfs = String::from_utf16_lossy(&kind).starts_with("NTFS");
    Some(Drive { path: path.into(), label, ntfs, total, used: total - free, virtual_drive })
}

#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

struct Job {
    path: PathBuf,
    id: u32,
    ctx: u8,
    depth: u8,
    root: u8,
    name: String,
}

struct Queue {
    jobs: Vec<Job>,
    /// 尚未處理完的工作數（含執行中）；歸零代表掃完
    pending: usize,
}

const ATTR_COMPRESSED_OR_SPARSE: u32 = 0x800 | 0x200;
pub(crate) const ATTR_CLOUD_ONLY: u32 = 0x1000 | 0x40000 | 0x400000;

pub fn scan(roots: Vec<Drive>, prog: &Progress) -> Index {
    let start = Instant::now();
    let mut index = Index::default();
    for (r, d) in roots.iter().enumerate() {
        let (name_off, name_len) = index.add_name(&d.path);
        index.dirs.push(Dir { parent: NO_PARENT, name_off, name_len, depth: 0, root: r as u8 });
    }
    index.roots = roots;
    let mut jobs = vec![];
    for r in 0..index.roots.len() {
        let fast = index.roots[r].ntfs && crate::mft::load(&mut index, r as u8, prog).is_ok();
        index.fast.push(fast);
        if !fast {
            let path = long(&format!("{}\\", index.roots[r].path));
            jobs.push(Job { path, id: r as u32, ctx: NO_CTX, depth: 0, root: r as u8, name: String::new() });
        }
    }
    let index = Mutex::new(index);
    let queue = Mutex::new(Queue { pending: jobs.len(), jobs });
    let wake = Condvar::new();
    // 保留兩個執行緒給系統，避免掃描時電腦卡頓
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(2).clamp(2, 12));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let job = {
                    let mut q = queue.lock().unwrap();
                    loop {
                        if q.pending == 0 || prog.cancel.load(Relaxed) {
                            wake.notify_all();
                            return;
                        }
                        if let Some(j) = q.jobs.pop() {
                            break j;
                        }
                        q = wake.wait(q).unwrap();
                    }
                };
                let children = read_one(job, &index, prog);
                let mut q = queue.lock().unwrap();
                q.pending = q.pending - 1 + children.len();
                q.jobs.extend(children);
                wake.notify_all();
            });
        }
    });
    let mut index = index.into_inner().unwrap();
    index.seconds = start.elapsed().as_secs_f32();
    index
}

fn display(p: &Path) -> String {
    p.to_string_lossy().trim_start_matches(r"\\?\").to_string()
}

fn read_one(mut job: Job, index: &Mutex<Index>, prog: &Progress) -> Vec<Job> {
    let rd = match std::fs::read_dir(&job.path) {
        Ok(rd) => rd,
        Err(_) => {
            index.lock().unwrap().denied.push(display(&job.path));
            return vec![];
        }
    };
    // Windows 列目錄時已附帶大小與日期，metadata() 不需額外磁碟存取
    let entries: Vec<_> = rd
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let name = e.file_name().to_string_lossy().into_owned();
            let low = name.to_lowercase();
            // is_symlink 含 junction：略過以免重複計算；OneDrive 資料夾不屬於此類，會正常掃描
            (!m.file_type().is_symlink()).then_some((name, low, m, e))
        })
        .collect();
    if matches!(job.ctx, NO_CTX) && classify::looks_like_game(entries.iter().map(|e| e.1.as_str())) {
        job.ctx = classify::Cat::Game as u8;
    }

    let (mut files, mut dirs, mut cloud) = (vec![], vec![], vec![]);
    let mut bytes = 0;
    for (name, low, m, e) in entries {
        if m.is_dir() {
            let ctx = classify::dir_ctx(job.ctx, job.depth.saturating_add(1), &low, &job.name);
            dirs.push((name, low, ctx, e.path()));
            continue;
        }
        let (mut size, attr) = (m.len(), m.file_attributes());
        let cat = classify::file_cat(job.ctx, job.depth, &low, size);
        if attr & ATTR_CLOUD_ONLY != 0 {
            cloud.push((cat, size));
            continue;
        }
        if attr & ATTR_COMPRESSED_OR_SPARSE != 0 {
            size = size_on_disk(&e.path()).unwrap_or(size);
        }
        let mtime = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as u32);
        bytes += size;
        files.push((name, size, mtime, cat));
    }
    prog.files.fetch_add(files.len() as u64, Relaxed);
    prog.bytes.fetch_add(bytes, Relaxed);

    let mut ix = index.lock().unwrap();
    for (cat, size) in cloud {
        let c = ix.cloud.entry(cat).or_default();
        c.0 += 1;
        c.1 += size;
    }
    for (name, size, mtime, cat) in files {
        let (name_off, name_len) = ix.add_name(&name);
        ix.files.push(File { size, name_off, mtime, dir: job.id, name_len, cat });
    }
    dirs.into_iter()
        .map(|(name, low, ctx, path)| {
            let (name_off, name_len) = ix.add_name(&name);
            let (id, depth) = (ix.dirs.len() as u32, job.depth.saturating_add(1));
            ix.dirs.push(Dir { parent: job.id, name_off, name_len, depth, root: job.root });
            Job { path, id, ctx, depth, root: job.root, name: low }
        })
        .collect()
}

/// 稀疏檔與壓縮檔（WSL、Docker 的 vhdx 常見）取實際佔用大小
fn size_on_disk(p: &Path) -> Option<u64> {
    let w = wide(p);
    let mut high = 0u32;
    let low = unsafe { fs::GetCompressedFileSizeW(w.as_ptr(), &mut high) };
    if low == u32::MAX && std::io::Error::last_os_error().raw_os_error() != Some(0) {
        return None;
    }
    Some((high as u64) << 32 | low as u64)
}

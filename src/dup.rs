//! 重複檔比對：大小相同 -> 頭尾各 16 KB 相同 -> 完整內容 BLAKE3 相同。
//! 只有完整內容一致才列為重複。

use crate::scan::{long, Index};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};

const EDGE: u64 = 16 * 1024;

#[derive(Default)]
pub struct Progress {
    pub stage: AtomicUsize,
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

pub struct Group {
    pub size: u64,
    pub files: Vec<u32>,
    pub cross_drive: bool,
}

impl Group {
    pub fn new(ix: &Index, size: u64, mut files: Vec<u32>) -> Self {
        files.sort_unstable();
        let r0 = ix.file_root(files[0]);
        let cross_drive = files.iter().any(|f| ix.file_root(*f) != r0);
        Group { size, files, cross_drive }
    }
    pub fn waste(&self) -> u64 {
        self.size * (self.files.len() as u64 - 1)
    }
}

pub struct FolderPair {
    pub a: u32,
    pub b: u32,
    pub files: u32,
    pub bytes: u64,
}

pub struct Dups {
    pub groups: Vec<Group>,
    pub pairs: Vec<FolderPair>,
    pub unreadable: u64,
}

/// want：要比對的類別；drives：要比對的磁碟；min：最小檔案大小
pub fn find(ix: &Index, want: &[bool], drives: &[bool], min: u64, prog: &Progress) -> Dups {
    let mut by_size: HashMap<u64, Vec<u32>> = HashMap::new();
    for (i, f) in ix.files.iter().enumerate() {
        let root = ix.file_root(i as u32) as usize;
        if f.size >= min.max(1) && want[f.cat as usize] && drives[root] && !ix.roots[root].virtual_drive {
            by_size.entry(f.size).or_default().push(i as u32);
        }
    }
    let cand: Vec<u32> = by_size.into_values().filter(|v| v.len() > 1).flatten().collect();

    // 第一階段：頭尾比對，順便取得檔案識別碼，排除硬連結（同一份資料的不同名稱）
    prog.total.store(cand.len() as u64, Relaxed);
    let bad = AtomicU64::new(0);
    let quick = parallel(&cand, prog, |&f| {
        let r = edge_hash(ix, f);
        prog.done.fetch_add(1, Relaxed);
        if r.is_none() {
            bad.fetch_add(1, Relaxed);
        }
        r.map(|(h, id)| (f, h, id))
    });
    let mut groups: HashMap<(u64, [u8; 32]), HashMap<(u32, u64), u32>> = HashMap::new();
    for (f, h, id) in quick {
        let g = groups.entry((ix.files[f as usize].size, h)).or_default();
        let e = g.entry(id).or_insert(f);
        *e = (*e).min(f);
    }
    let cand: Vec<u32> = groups.into_values().filter(|g| g.len() > 1).flat_map(|g| g.into_values()).collect();

    // 第二階段：完整內容
    prog.done.store(0, Relaxed);
    prog.total.store(cand.iter().map(|f| ix.files[*f as usize].size).sum(), Relaxed);
    prog.stage.store(1, Relaxed);
    let full = parallel(&cand, prog, |&f| {
        let r = full_hash(ix, f, prog);
        if r.is_none() {
            bad.fetch_add(1, Relaxed);
        }
        r.map(|h| (f, h))
    });
    let mut same: HashMap<(u64, [u8; 32]), Vec<u32>> = HashMap::new();
    for (f, h) in full {
        same.entry((ix.files[f as usize].size, h)).or_default().push(f);
    }
    let groups = same.into_iter().filter(|(_, v)| v.len() > 1).map(|((size, _), files)| Group::new(ix, size, files)).collect();
    finish(ix, groups, bad.into_inner())
}

/// 依可省空間排序，並統計資料夾配對
pub fn finish(ix: &Index, mut groups: Vec<Group>, unreadable: u64) -> Dups {
    groups.sort_unstable_by_key(|g| (std::cmp::Reverse(g.waste()), g.files[0]));
    let pairs = folder_pairs(ix, &groups);
    Dups { groups, pairs, unreadable }
}

/// 哪兩個資料夾彼此重複最多：找「整包複製過」的照片資料夾
fn folder_pairs(ix: &Index, groups: &[Group]) -> Vec<FolderPair> {
    let mut m: HashMap<(u32, u32), (u32, u64)> = HashMap::new();
    for g in groups {
        let mut dirs: Vec<u32> = g.files.iter().map(|f| ix.files[*f as usize].dir).collect();
        dirs.sort_unstable();
        dirs.dedup();
        dirs.truncate(12); // 避免同一檔案散落上百處時組合爆量
        for (i, a) in dirs.iter().enumerate() {
            for b in &dirs[i + 1..] {
                let e = m.entry((*a, *b)).or_default();
                e.0 += 1;
                e.1 += g.size;
            }
        }
    }
    let mut v: Vec<_> = m.into_iter().map(|((a, b), (files, bytes))| FolderPair { a, b, files, bytes }).collect();
    v.sort_unstable_by_key(|p| (std::cmp::Reverse(p.bytes), p.a, p.b));
    v
}

fn parallel<T: Sync, R: Send>(items: &[T], prog: &Progress, f: impl Fn(&T) -> Option<R> + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                let mut local = vec![];
                while !prog.cancel.load(Relaxed) {
                    let Some(it) = items.get(next.fetch_add(1, Relaxed)) else { break };
                    local.extend(f(it));
                }
                out.lock().unwrap().extend(local);
            });
        }
    });
    out.into_inner().unwrap()
}

fn edge_hash(ix: &Index, f: u32) -> Option<([u8; 32], (u32, u64))> {
    let size = ix.files[f as usize].size;
    let mut file = File::open(long(&ix.file_path(f))).ok()?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) } == 0 {
        return None;
    }
    let id = (info.dwVolumeSerialNumber, (info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64);
    let mut buf = vec![];
    file.by_ref().take(EDGE).read_to_end(&mut buf).ok()?;
    if size > EDGE {
        file.seek(SeekFrom::Start(size.saturating_sub(EDGE).max(EDGE))).ok()?;
        file.take(EDGE).read_to_end(&mut buf).ok()?;
    }
    Some((*blake3::hash(&buf).as_bytes(), id))
}

fn full_hash(ix: &Index, f: u32, prog: &Progress) -> Option<[u8; 32]> {
    let mut file = File::open(long(&ix.file_path(f))).ok()?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if prog.cancel.load(Relaxed) {
            return None;
        }
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        prog.done.fetch_add(n as u64, Relaxed);
    }
    Some(*h.finalize().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{self, Drive};

    #[test]
    fn finds_only_true_duplicates_across_folders() {
        let root = std::env::temp_dir().join(format!("drivesift-test-{}", std::process::id()));
        for d in ["a", "b", "c"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let mut data = vec![7u8; 200_000];
        std::fs::write(root.join("a/1.jpg"), &data).unwrap();
        std::fs::write(root.join("b/改名.jpg"), &data).unwrap();
        // 硬連結是同一份資料，不可算成重複
        std::fs::hard_link(root.join("a/1.jpg"), root.join("c/link.jpg")).unwrap();
        // 大小與頭尾都相同，只有中段不同：必須靠完整比對排除
        data[100_000] = 8;
        std::fs::write(root.join("c/almost.jpg"), &data).unwrap();

        let drive = Drive { path: root.to_string_lossy().into(), ..Default::default() };
        let ix = scan::scan(vec![drive], &Default::default());
        assert_eq!(ix.files.len(), 4);
        let d = find(&ix, &[true; crate::classify::N], &[true], 1, &Default::default());
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(d.unreadable, 0);
        assert_eq!(d.groups.len(), 1);
        assert_eq!(d.groups[0].files.len(), 2);
        assert_eq!(d.groups[0].waste(), 200_000);
        assert!(d.groups[0].files.iter().any(|f| ix.file_name(*f) == "改名.jpg"));
        assert!(d.groups[0].files.iter().all(|f| ix.file_name(*f) != "almost.jpg"));
        assert_eq!(d.pairs.len(), 1);
    }
}

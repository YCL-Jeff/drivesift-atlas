//! 把掃描結果整理成畫面要用的資料；只在勾選或分類改變時重算。

use crate::classify::{Cat, N};
use crate::scan::{Index, NO_PARENT};

pub const FILE_LIMIT: usize = 20_000;

/// 每個磁碟、每個分類的（位元組, 檔案數）
pub fn sums(ix: &Index) -> Vec<[(u64, u64); N]> {
    let mut v = vec![[(0, 0); N]; ix.roots.len()];
    for f in &ix.files {
        let s = &mut v[ix.dirs[f.dir as usize].root as usize][f.cat as usize];
        s.0 += f.size;
        s.1 += 1;
    }
    v
}

#[derive(Clone, Copy)]
pub struct Place {
    pub dir: u32,
    pub bytes: u64,
    pub count: u32,
    /// 只計這一層的檔案，不含子資料夾
    pub direct: bool,
}

/// 選定分類在每個資料夾的累計大小
pub struct Tree {
    bytes: Vec<u64>,
    count: Vec<u32>,
    own: Vec<(u64, u32)>,
    start: Vec<u32>,
    kids: Vec<u32>,
}

impl Tree {
    pub fn new(ix: &Index, cats: &[bool; N], drives: &[bool]) -> Self {
        let n = ix.dirs.len();
        let mut own = vec![(0u64, 0u32); n];
        for f in &ix.files {
            if cats[f.cat as usize] && drives[ix.dirs[f.dir as usize].root as usize] {
                let o = &mut own[f.dir as usize];
                o.0 += f.size;
                o.1 += 1;
            }
        }
        let mut bytes: Vec<u64> = own.iter().map(|o| o.0).collect();
        let mut count: Vec<u32> = own.iter().map(|o| o.1).collect();
        // 父資料夾的編號一定比子資料夾小，由後往前加總即可
        let mut start = vec![0u32; n + 1];
        for d in (0..n).rev() {
            let p = ix.dirs[d].parent;
            if p != NO_PARENT && count[d] > 0 {
                bytes[p as usize] += bytes[d];
                count[p as usize] += count[d];
                start[p as usize + 1] += 1;
            }
        }
        for i in 1..=n {
            start[i] += start[i - 1];
        }
        let mut fill = start.clone();
        let mut kids = vec![0; start[n] as usize];
        for d in 0..n {
            let p = ix.dirs[d].parent;
            if p != NO_PARENT && count[d] > 0 {
                kids[fill[p as usize] as usize] = d as u32;
                fill[p as usize] += 1;
            }
        }
        Tree { bytes, count, own, start, kids }
    }

    fn place(&self, dir: u32) -> Place {
        Place { dir, bytes: self.bytes[dir as usize], count: self.count[dir as usize], direct: false }
    }

    pub fn children(&self, dir: u32) -> Vec<Place> {
        let (a, b) = (self.start[dir as usize] as usize, self.start[dir as usize + 1] as usize);
        let mut v: Vec<_> = self.kids[a..b].iter().map(|k| self.place(*k)).collect();
        v.sort_unstable_by_key(|p| (std::cmp::Reverse(p.bytes), p.dir));
        v
    }

    /// 找出資料「散落在哪些資料夾」：Users、Downloads 這類容器往下拆，其餘停在有意義的一層
    pub fn places(&self, ix: &Index, split_top: bool) -> Vec<Place> {
        let mut out = vec![];
        let mut stack: Vec<u32> = (0..ix.roots.len() as u32).filter(|r| self.count[*r as usize] > 0).collect();
        while let Some(d) = stack.pop() {
            let i = d as usize;
            let kids = &self.kids[self.start[i] as usize..self.start[i + 1] as usize];
            let (own_bytes, own_count) = self.own[i];
            let depth = ix.dirs[i].depth;
            let split = !kids.is_empty()
                && (container(ix, d)
                    || (split_top && depth == 1)
                    || (own_count == 0 && (kids.len() == 1 || (kids.len() <= 12 && depth <= 6))));
            if !split {
                out.push(self.place(d));
                continue;
            }
            if own_count > 0 {
                out.push(Place { dir: d, bytes: own_bytes, count: own_count, direct: true });
            }
            stack.extend(kids);
        }
        out.sort_unstable_by_key(|p| (std::cmp::Reverse(p.bytes), p.dir));
        out
    }
}

fn container(ix: &Index, d: u32) -> bool {
    let dir = &ix.dirs[d as usize];
    if dir.depth == 0 {
        return true;
    }
    let name = ix.dir_name(d).to_lowercase();
    let user_home = dir.depth == 2 && ix.dir_name(dir.parent).eq_ignore_ascii_case("users");
    user_home
        || matches!(
            name.as_str(),
            "users" | "appdata" | "local" | "locallow" | "roaming" | "onedrive" | "documents" | "desktop" | "文件"
                | "桌面" | "program files" | "program files (x86)" | "programdata" | "steam" | "steamlibrary"
                | "steamapps" | "common" | "saved games" | "riot games" | "gog galaxy" | "games" | "packages"
        )
}

pub struct FileQuery<'a> {
    pub cats: &'a [bool; N],
    pub drives: &'a [bool],
    /// 限定資料夾；true 表示只含這一層
    pub folder: Option<(u32, bool)>,
    pub search: &'a str,
}

/// 由大到小的檔案清單，最多 FILE_LIMIT 筆；回傳（清單, 符合總數, 符合總大小）
pub fn files(ix: &Index, q: &FileQuery) -> (Vec<u32>, usize, u64) {
    let mut inside = vec![q.folder.is_none(); ix.dirs.len()];
    if let Some((dir, direct)) = q.folder {
        inside[dir as usize] = true;
        for d in dir as usize + 1..ix.dirs.len() {
            let p = ix.dirs[d].parent;
            inside[d] = !direct && p != NO_PARENT && inside[p as usize];
        }
    }
    let term = q.search.trim().to_lowercase();
    // 資料夾名稱符合時，底下的檔案都算符合
    let mut hit = vec![term.is_empty(); ix.dirs.len()];
    if !term.is_empty() {
        for d in 0..ix.dirs.len() {
            let p = ix.dirs[d].parent;
            hit[d] = (p != NO_PARENT && hit[p as usize]) || ix.dir_name(d as u32).to_lowercase().contains(&term);
        }
    }
    let mut v = vec![];
    let mut bytes = 0;
    for (i, f) in ix.files.iter().enumerate() {
        let d = f.dir as usize;
        if q.cats[f.cat as usize]
            && inside[d]
            && q.drives[ix.dirs[d].root as usize]
            && (hit[d] || ix.file_name(i as u32).to_lowercase().contains(&term))
        {
            v.push(i as u32);
            bytes += f.size;
        }
    }
    let total = v.len();
    let key = |i: &u32| (std::cmp::Reverse(ix.files[*i as usize].size), *i);
    if total > FILE_LIMIT {
        v.select_nth_unstable_by_key(FILE_LIMIT, key);
        v.truncate(FILE_LIMIT);
    }
    v.sort_unstable_by_key(key);
    (v, total, bytes)
}

pub fn is_game(c: usize) -> bool {
    c == Cat::Game as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{scan, Drive};

    #[test]
    fn places_and_files_cover_every_byte() {
        let root = std::env::temp_dir().join(format!("drivesift-view-{}", std::process::id()));
        for (p, n) in [("Users/me/Pictures/trip/a.jpg", 300), ("Users/me/Desktop/b.jpg", 20), ("Photos/2020/c.jpg", 100), ("Photos/d.jpg", 5), ("Photos/note.txt", 9)] {
            let p = root.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![0; n]).unwrap();
        }
        let ix = scan(vec![Drive { path: root.to_string_lossy().into(), ..Default::default() }], &Default::default());
        std::fs::remove_dir_all(&root).unwrap();
        let mut cats = [false; N];
        cats[Cat::Photo as usize] = true;
        let t = Tree::new(&ix, &cats, &[true]);
        let places = t.places(&ix, false);
        assert_eq!(places.iter().map(|p| p.bytes).sum::<u64>(), 425);
        assert_eq!(places.iter().map(|p| p.count).sum::<u32>(), 4);
        assert!(ix.dir_path(places[0].dir).ends_with("trip"));
        let photos = places.iter().find(|p| ix.dir_name(p.dir) == "Photos").unwrap();
        assert_eq!((photos.bytes, photos.direct), (105, false));
        let q = |folder, search| files(&ix, &FileQuery { cats: &cats, drives: &[true], folder, search });
        assert_eq!(q(None, "").1, 4);
        assert_eq!(q(Some((photos.dir, false)), "").2, 105);
        assert_eq!(q(Some((photos.dir, true)), "").2, 5);
        assert_eq!(q(None, "TRIP").2, 300);
        assert_eq!(sums(&ix)[0][Cat::Doc as usize], (9, 1));
    }
}

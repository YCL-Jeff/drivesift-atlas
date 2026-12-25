//! 直接讀取 NTFS 的主檔案表（$MFT），一次取得整顆磁碟的檔案清單。
//! 需要系統管理員權限；以唯讀方式開啟磁碟區，不寫入。任何一步不符預期就回傳錯誤，改用一般列舉。

use crate::classify::{self, Cat, NO_CTX};
use crate::scan::{Dir, File as Rec, Index, Progress, ATTR_CLOUD_ONLY};
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

const ROOT: usize = 5;
const CHUNK: u64 = 4 << 20;
type Res<T> = Result<T, String>;

fn u16_at(b: &[u8], o: usize) -> usize {
    b.get(o..o + 2).map_or(0, |s| u16::from_le_bytes(s.try_into().unwrap()) as usize)
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(0, |s| u32::from_le_bytes(s.try_into().unwrap()))
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 8).map_or(0, |s| u64::from_le_bytes(s.try_into().unwrap()))
}

/// 還原每個磁區結尾被置換的兩個位元組；不一致代表記錄毀損或正在寫入
fn fixup(r: &mut [u8]) -> bool {
    if r.get(..4) != Some(b"FILE") {
        return false;
    }
    let (off, count) = (u16_at(r, 4), u16_at(r, 6));
    if count == 0 || off + count * 2 > r.len() || (count - 1) * 512 > r.len() {
        return false;
    }
    let tag = [r[off], r[off + 1]];
    for i in 1..count {
        let end = i * 512 - 2;
        if r[end..end + 2] != tag {
            return false;
        }
        r[end] = r[off + i * 2];
        r[end + 1] = r[off + i * 2 + 1];
    }
    true
}

struct Attr<'a> {
    kind: u32,
    raw: &'a [u8],
}

impl<'a> Attr<'a> {
    fn nonresident(&self) -> bool {
        self.raw[8] != 0
    }
    fn value(&self) -> &'a [u8] {
        let (len, off) = (u32_at(self.raw, 16) as usize, u16_at(self.raw, 20));
        self.raw.get(off..off.saturating_add(len)).unwrap_or(&[])
    }
    fn name_is(&self, want: &str) -> bool {
        let (n, off) = (self.raw[9] as usize, u16_at(self.raw, 10));
        n == want.len() && want.bytes().enumerate().all(|(i, c)| u16_at(self.raw, off + i * 2) == c as usize)
    }
    /// 資料區段：(起始叢集, 叢集數)；稀疏段的起始為 None
    fn runs(&self) -> Vec<(Option<u64>, u64)> {
        let mut out = vec![];
        let (mut p, mut lcn) = (u16_at(self.raw, 32), 0i64);
        while let Some(&h) = self.raw.get(p) {
            let (ln, on) = ((h & 15) as usize, (h >> 4) as usize);
            if h == 0 || ln == 0 || ln > 8 || on > 8 || p + 1 + ln + on > self.raw.len() {
                break;
            }
            let num = |s: &[u8]| s.iter().rev().fold(0u64, |a, b| a << 8 | *b as u64);
            let len = num(&self.raw[p + 1..p + 1 + ln]);
            if on == 0 {
                out.push((None, len));
            } else {
                let shift = 64 - on as u32 * 8;
                lcn += ((num(&self.raw[p + 1 + ln..p + 1 + ln + on]) << shift) as i64) >> shift;
                out.push((Some(lcn as u64), len));
            }
            p += 1 + ln + on;
        }
        out
    }
}

fn attrs(r: &[u8]) -> impl Iterator<Item = Attr<'_>> {
    let mut o = u16_at(r, 20);
    std::iter::from_fn(move || {
        let (kind, len) = (u32_at(r, o), u32_at(r, o + 4) as usize);
        if kind == u32::MAX || len < 24 || o + len > r.len() {
            return None;
        }
        let raw = &r[o..o + len];
        o += len;
        Some(Attr { kind, raw })
    })
}

#[derive(Clone, Copy, Default)]
struct Slot {
    size: u64,
    parent: u32,
    name_off: u32,
    mtime: u32,
    attr: u32,
    name_len: u16,
    flags: u8,
}
const IN_USE: u8 = 1;
const DIR: u8 = 2;
const SIZED: u8 = 4;

/// 解析一筆記錄，回傳（所屬的基底記錄編號, 內容）。檔名附加到 names。
fn parse(r: &[u8], num: u32, names: &mut Vec<u8>) -> Option<(u32, Slot)> {
    let flags = u16_at(r, 22);
    if flags & 1 == 0 {
        return None;
    }
    let base = (u64_at(r, 32) & 0xFFFF_FFFF_FFFF) as u32;
    let mut s = Slot::default();
    if base == 0 {
        s.flags = IN_USE | if flags & 2 != 0 { DIR } else { 0 };
    }
    let mut wof = 0;
    for a in attrs(r) {
        match a.kind {
            0x10 => {
                let v = a.value();
                // FILETIME（1601 年起的 100 ns）轉 Unix 秒
                s.mtime = (u64_at(v, 8) / 10_000_000).saturating_sub(11_644_473_600) as u32;
                s.attr = u32_at(v, 32);
            }
            // 命名空間 2 是 DOS 8.3 短檔名，略過。硬連結只取第一個名稱，大小因此只算一次
            0x30 if s.name_len == 0 => {
                let v = a.value();
                if v.len() < 66 || v[65] == 2 {
                    continue;
                }
                let units = (0..v[64] as usize).map(|i| u16_at(v, 66 + i * 2) as u16);
                s.parent = (u64_at(v, 0) & 0xFFFF_FFFF_FFFF) as u32;
                s.name_off = names.len() as u32;
                let mut b = [0; 4];
                for c in char::decode_utf16(units) {
                    names.extend_from_slice(c.unwrap_or('\u{FFFD}').encode_utf8(&mut b).as_bytes());
                }
                s.name_len = (names.len() - s.name_off as usize) as u16;
            }
            0x80 if a.raw[9] == 0 => {
                if !a.nonresident() {
                    s.size = u32_at(a.raw, 16) as u64;
                } else if u64_at(a.raw, 16) == 0 {
                    // 稀疏或壓縮檔取實際佔用大小
                    let packed = u16_at(a.raw, 12) & 0x80FF != 0 && a.raw.len() >= 72;
                    s.size = u64_at(a.raw, if packed { 64 } else { 48 });
                } else {
                    continue;
                }
                s.flags |= SIZED;
            }
            0x80 if a.nonresident() && u64_at(a.raw, 16) == 0 && a.name_is("WofCompressedData") => {
                wof = u64_at(a.raw, 48);
            }
            _ => {}
        }
    }
    if wof > 0 {
        s.size = wof;
        s.flags |= SIZED;
    }
    Some((if base == 0 { num } else { base }, s))
}

struct Volume {
    file: File,
    cluster: u64,
    record: usize,
}

impl Volume {
    fn read(&self, off: u64, buf: &mut [u8]) -> Res<()> {
        let mut done = 0;
        while done < buf.len() {
            match self.file.seek_read(&mut buf[done..], off + done as u64) {
                Ok(0) => return Err("讀到磁碟區結尾".into()),
                Ok(n) => done += n,
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(())
    }
    /// 由 $MFT 區段表找出某筆記錄
    fn record(&self, runs: &[(u64, u64)], num: u64) -> Res<Vec<u8>> {
        let mut skip = num * self.record as u64;
        for (lcn, len) in runs {
            let bytes = len * self.cluster;
            if skip < bytes {
                // 磁碟區讀取必須對齊磁區，故讀整個叢集
                let mut c = vec![0; self.cluster as usize];
                self.read(lcn * self.cluster + skip / self.cluster * self.cluster, &mut c)?;
                let o = (skip % self.cluster) as usize;
                let mut r = c[o..o + self.record].to_vec();
                return if fixup(&mut r) { Ok(r) } else { Err("MFT 記錄毀損".into()) };
            }
            skip -= bytes;
        }
        Err("MFT 區段表不完整".into())
    }
}

fn solid(a: &Attr) -> Res<Vec<(u64, u64)>> {
    a.runs().into_iter().map(|(l, n)| l.map(|l| (l, n)).ok_or("MFT 區段異常".into())).collect()
}

/// 取得 $MFT 本身的位置。MFT 破碎時，區段表會分散在延伸記錄中
fn mft_runs(v: &Volume, first: u64) -> Res<Vec<(u64, u64)>> {
    let rec = v.record(&[(first, 16.max(v.record as u64 * 16 / v.cluster))], 0)?;
    let data = attrs(&rec).find(|a| a.kind == 0x80 && a.raw[9] == 0 && a.nonresident()).ok_or("找不到 $MFT 資料")?;
    let need = u64_at(data.raw, 48);
    let mut runs = solid(&data)?;
    if let Some(list) = attrs(&rec).find(|a| a.kind == 0x20) {
        let mut bytes = vec![];
        if list.nonresident() {
            for (l, n) in solid(&list)? {
                let mut b = vec![0; (n * v.cluster) as usize];
                v.read(l * v.cluster, &mut b)?;
                bytes.extend(b);
            }
            bytes.truncate(u64_at(list.raw, 48) as usize);
        } else {
            bytes = list.value().to_vec();
        }
        let mut o = 0;
        while o + 26 <= bytes.len() {
            let len = u16_at(&bytes, o + 4);
            if len == 0 {
                break;
            }
            let (kind, vcn) = (u32_at(&bytes, o), u64_at(&bytes, o + 8));
            let num = u64_at(&bytes, o + 16) & 0xFFFF_FFFF_FFFF;
            if kind == 0x80 && num != 0 {
                let r = v.record(&runs, num)?;
                for a in attrs(&r).filter(|a| a.kind == 0x80 && a.nonresident() && u64_at(a.raw, 16) == vcn) {
                    runs.extend(solid(&a)?);
                }
            }
            o += len;
        }
    }
    if runs.iter().map(|r| r.1).sum::<u64>() * v.cluster < need {
        return Err("$MFT 區段表不完整".into());
    }
    Ok(runs)
}

/// 將整顆 NTFS 磁碟載入 ix 的第 root 個磁碟
pub fn load(ix: &mut Index, root: u8, prog: &Progress) -> Res<()> {
    let file = File::open(format!(r"\\.\{}", ix.roots[root as usize].path)).map_err(|e| e.to_string())?;
    let mut v = Volume { file, cluster: 0, record: 0 };
    let mut boot = [0u8; 4096];
    v.read(0, &mut boot)?;
    if &boot[3..7] != b"NTFS" {
        return Err("不是 NTFS".into());
    }
    let per = boot[13] as u64;
    v.cluster = u16_at(&boot, 11) as u64 * if per > 128 { 1 << (256 - per) } else { per };
    let r = boot[64] as i8;
    v.record = if r < 0 { 1 << -(r as i32) } else { r as usize * v.cluster as usize };
    if v.record < 1024 || v.record as u64 > v.cluster || v.cluster > CHUNK {
        return Err("不支援的叢集大小".into());
    }
    let runs = mft_runs(&v, u64_at(&boot, 48))?;

    // 切成 4 MB 區塊平行讀取與解析
    let (mut chunks, mut num) = (vec![], 0u64);
    for (lcn, len) in runs {
        let (mut off, mut left) = (lcn * v.cluster, len * v.cluster);
        while left > 0 {
            let n = left.min(CHUNK);
            chunks.push((off, n as usize, num));
            off += n;
            left -= n;
            num += n / v.record as u64;
        }
    }
    let table = Mutex::new((vec![Slot::default(); num as usize], std::mem::take(&mut ix.names), None::<String>));
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                let mut buf = vec![0u8; CHUNK as usize];
                while let Some(&(off, len, first)) = chunks.get(next.fetch_add(1, Relaxed)) {
                    if prog.cancel.load(Relaxed) {
                        return;
                    }
                    if let Err(e) = v.read(off, &mut buf[..len]) {
                        table.lock().unwrap().2 = Some(e);
                        return;
                    }
                    let (mut names, mut out) = (vec![], vec![]);
                    for (i, r) in buf[..len].chunks_exact_mut(v.record).enumerate() {
                        if fixup(r) {
                            out.extend(parse(r, first as u32 + i as u32, &mut names));
                        }
                    }
                    prog.files.fetch_add(out.len() as u64, Relaxed);
                    let mut t = table.lock().unwrap();
                    let shift = t.1.len() as u32;
                    t.1.extend(names);
                    for (base, s) in out {
                        if let Some(d) = t.0.get_mut(base as usize) {
                            merge(d, s, shift);
                        }
                    }
                }
            });
        }
    });
    let (slots, names, err) = table.into_inner().unwrap();
    ix.names = names;
    if let Some(e) = err {
        return Err(e);
    }
    if slots.get(ROOT).map_or(true, |s| s.flags & DIR == 0) && !prog.cancel.load(Relaxed) {
        return Err("找不到根目錄".into());
    }
    build(ix, root, &slots, prog);
    Ok(())
}

/// 檔案屬性太多時會拆成數筆記錄，讀取順序不固定，所以逐欄合併
fn merge(d: &mut Slot, s: Slot, shift: u32) {
    if s.flags & IN_USE != 0 {
        d.mtime = s.mtime;
        d.attr = s.attr;
    }
    if d.name_len == 0 && s.name_len > 0 {
        (d.parent, d.name_off, d.name_len) = (s.parent, s.name_off + shift, s.name_len);
    }
    if d.flags & SIZED == 0 && s.flags & SIZED != 0 {
        d.size = s.size;
    }
    d.flags |= s.flags;
}

fn build(ix: &mut Index, root: u8, slots: &[Slot], prog: &Progress) {
    let low = |ix: &Index, s: &Slot| ix.name(s.name_off, s.name_len).to_lowercase();
    let is = |s: &Slot, dir: bool| s.flags & IN_USE != 0 && (s.flags & DIR != 0) == dir && s.name_len > 0;
    let valid = |s: &Slot| (s.parent as usize) < slots.len();

    // 每個資料夾的子資料夾（CSR 排列），並標記含有遊戲引擎特徵檔的資料夾
    let mut game = vec![false; slots.len()];
    let mut start = vec![0u32; slots.len() + 1];
    for (i, s) in slots.iter().enumerate().filter(|(_, s)| valid(s)) {
        if is(s, true) && i != ROOT {
            start[s.parent as usize + 1] += 1;
        }
        if (is(s, true) || is(s, false)) && classify::looks_like_game([low(ix, s).as_str()].into_iter()) {
            game[s.parent as usize] = true;
        }
    }
    for i in 1..start.len() {
        start[i] += start[i - 1];
    }
    let mut fill = start.clone();
    let mut kids = vec![0u32; start[slots.len()] as usize];
    for (i, s) in slots.iter().enumerate().filter(|(i, s)| valid(s) && is(s, true) && *i != ROOT) {
        let f = &mut fill[s.parent as usize];
        kids[*f as usize] = i as u32;
        *f += 1;
    }

    // 由根目錄往下展開，保證父資料夾一定排在子資料夾之前
    let mut map = vec![u32::MAX; slots.len()];
    let mut ctx = vec![NO_CTX; slots.len()];
    map[ROOT] = root as u32;
    let mut queue = vec![ROOT as u32];
    let mut q = 0;
    while q < queue.len() {
        let p = queue[q] as usize;
        q += 1;
        let depth = ix.dirs[map[p] as usize].depth;
        let pname = if p == ROOT { String::new() } else { low(ix, &slots[p]) };
        for &k in &kids[start[p] as usize..start[p + 1] as usize] {
            let s = &slots[k as usize];
            if map[k as usize] != u32::MAX {
                continue;
            }
            let mut c = classify::dir_ctx(ctx[p], depth.saturating_add(1), &low(ix, s), &pname);
            if c == NO_CTX && game[k as usize] {
                c = Cat::Game as u8;
            }
            ctx[k as usize] = c;
            map[k as usize] = ix.dirs.len() as u32;
            ix.dirs.push(Dir {
                parent: map[p],
                name_off: s.name_off,
                name_len: s.name_len,
                depth: depth.saturating_add(1),
                root,
            });
            queue.push(k);
        }
    }
    for s in slots.iter().filter(|s| is(s, false) && valid(s) && map[s.parent as usize] != u32::MAX) {
        let (dir, c) = (map[s.parent as usize], ctx[s.parent as usize]);
        let cat = classify::file_cat(c, ix.dirs[dir as usize].depth, &low(ix, s), s.size);
        if s.attr & ATTR_CLOUD_ONLY != 0 {
            let e = ix.cloud.entry(cat).or_default();
            e.0 += 1;
            e.1 += s.size;
            continue;
        }
        prog.bytes.fetch_add(s.size, Relaxed);
        ix.files.push(Rec { size: s.size, name_off: s.name_off, mtime: s.mtime, dir, name_len: s.name_len, cat });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_data_runs_with_negative_offsets_and_holes() {
        let mut raw = vec![0u8; 32];
        raw.extend([34, 0]); // 區段表位移
        raw.extend([0x21, 0x18, 0x34, 0x56, 0x11, 0x08, 0xF0, 0x01, 0x05, 0x00]);
        let a = Attr { kind: 0x80, raw: &raw };
        assert_eq!(a.runs(), vec![(Some(0x5634), 0x18), (Some(0x5624), 8), (None, 5)]);
    }

    #[test]
    fn parses_record_and_checks_fixup() {
        let mut r = vec![0u8; 1024];
        r[..4].copy_from_slice(b"FILE");
        r[4] = 48; // 更新序號陣列
        r[6] = 3;
        r[20] = 56; // 第一個屬性
        r[22] = 1; // 使用中的檔案
        r[48..54].copy_from_slice(&[1, 0, 0xAA, 0xBB, 0xCC, 0xDD]);
        let mut attr = |o: usize, kind: u32, val: &[u8]| {
            let len = (24 + val.len() + 7) & !7;
            r[o..o + 4].copy_from_slice(&kind.to_le_bytes());
            r[o + 4..o + 8].copy_from_slice(&(len as u32).to_le_bytes());
            r[o + 16..o + 20].copy_from_slice(&(val.len() as u32).to_le_bytes());
            r[o + 20] = 24;
            r[o + 24..o + 24 + val.len()].copy_from_slice(val);
            o + len
        };
        let mut name = vec![0u8; 66];
        name[0] = 5;
        name[64] = 2;
        name.extend("照a".encode_utf16().flat_map(|u| u.to_le_bytes()));
        let o = attr(56, 0x30, &name);
        let o = attr(o, 0x80, &[9; 11]);
        r[o..o + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        for end in [510, 1022] {
            r[end..end + 2].copy_from_slice(&[1, 0]);
        }
        let mut torn = r.clone();
        torn[1022] = 9;
        assert!(!fixup(&mut torn));
        assert!(fixup(&mut r));
        assert_eq!((r[510], r[1023]), (0xAA, 0xDD));
        let mut names = vec![];
        let (num, s) = parse(&r, 77, &mut names).unwrap();
        assert_eq!((num, s.parent, s.size, names.as_slice()), (77, 5, 11, "照a".as_bytes()));
    }
}

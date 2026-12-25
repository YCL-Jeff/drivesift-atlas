# DriveSift Atlas

**English** | [繁體中文](#繁體中文)

See what kind of data fills your drives, which folders it is scattered across, and what exists twice. One view for every drive.

A native Windows app written in Rust. Single `.exe` of about 4.5 MB: no installer, no browser, no network access. **Read-only: it never moves or deletes files.**

![Overview of every category across three drives](docs/overview-en.png)

*All screenshots use built-in demo data (`--demo`). No real files are shown.*

## What it does

- **Sorts files into 20 categories**: photos, videos, music, documents, games, AI models, VMs, installers, caches, Windows system and more.
- **Treats all drives as one**: one capacity bar per drive on top, one merged list below, each row tagged with its drive.
- **Shows where data is scattered**: pick Photos to see every folder that holds photos, on any drive.
- **Finds duplicates across drives and categories**: files count as duplicates only when their full contents match.
- **English and Traditional Chinese**, light and dark mode.

### Where a category is scattered

![Photo folders found on three drives](docs/places-en.png)

### Duplicates across drives

![Duplicate photos found on two drives](docs/duplicates-en.png)

### Settings

![Settings page](docs/settings-en.png)

Open **Settings** at the bottom left. Changes apply at once and are remembered: language, appearance, drives to scan by default, scan on launch, smallest duplicate size and the folder for CSV exports (`Documents\DriveSift Atlas` by default).

## Download

Get `drivesift-atlas.exe` from the [latest release](https://github.com/YCL-Jeff/drivesift-atlas/releases/latest) and run it. Requires 64-bit Windows 10 or 11.

The file is not code-signed, so Windows SmartScreen may warn you the first time. Compare its SHA-256 with `SHA256SUMS.txt` in the release, or build it yourself.

## Build from source

Requires Windows 10 or 11, [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools.

```powershell
git clone https://github.com/YCL-Jeff/drivesift-atlas.git
cd drivesift-atlas
cargo run --release
```

To try it without scanning anything:

```powershell
cargo run --release -- --demo
```

## How it scans

| | Fast scan | Normal scan |
|---|---|---|
| Method | Reads the NTFS master file table (`$MFT`) directly | Lists folders with multiple threads |
| Needs administrator | Yes | No |
| File systems | NTFS | Any, including exFAT |
| 2.3–2.5 million files on one test PC | 5.1 s | 39–80 s |

These are a few runs on one machine with an NTFS system drive and a small exFAT drive, not a controlled benchmark. The exFAT drive used the normal method throughout. Repeat scans are faster because Windows caches folder data. If the fast scan is not possible, the app falls back to the normal scan.

## How it classifies

Location is checked first, then the file extension. A `.png` inside a Steam game counts as Games, not Photos. Games outside a launcher are recognised by their engine files (Unity, Unreal, Ren'Py). Anything unknown goes to Other.

## How it finds duplicates

1. Group files by size.
2. Compare the first and last 16 KB.
3. Compare a BLAKE3 hash of the full contents.

Hard links are not reported, because they take no extra space. System, app and game files are skipped unless you include them: duplicates there are usually intentional.

## Limits

- Sizes are file sizes, so the total is lower than the used space Windows reports.
- A normal scan cannot read protected folders. The footer shows how many were skipped.
- Cloud-only files (OneDrive placeholders) are counted separately and never downloaded.
- The file list shows the 20,000 largest matches.
- A duplicate can be a deliberate backup, or belong to an app such as Ollama or Zotero. Check before you delete anything.

## Command line

| Option | Effect |
|---|---|
| `--demo` | Use made-up data; no drive is read |
| `--scan C: D:` | Start scanning these drives at launch |
| `--report out.txt C: D:` | Write a summary to a text file without opening a window |
| `--dups` | With `--report`, also compare duplicates |
| `--lang en` / `--lang zh` | Interface language, for this launch only |
| `--theme light` / `--theme dark` | Light or dark mode, for this launch only |
| `--settings` | Open the settings page at launch |

## License

[MIT](LICENSE). The release includes `THIRD-PARTY-LICENSES.txt` for the bundled libraries and fonts.

---

## 繁體中文

[English](#drivesift-atlas) | **繁體中文**

一個畫面看完所有硬碟：空間被哪類資料佔用、同類資料散落在哪些資料夾、哪些檔案重複。

以 Rust 編寫的 Windows 原生程式，單一 `.exe` 約 4.5 MB，免安裝、不用瀏覽器、不連網。**唯讀，不會搬移或刪除任何檔案。**

![三個磁碟的分類總覽](docs/overview-zh.png)

*所有截圖都使用內建的模擬資料（`--demo`），不含任何真實檔案。*

### 功能

- **自動分成 20 類**：照片、影片、音樂、文件、遊戲、AI 模型、虛擬機、安裝檔、快取、Windows 系統等。
- **跨槽合併檢視**：上方每個磁碟一條容量條，下方是合併的清單，每筆標示所在磁碟。
- **找出散落的資料**：點「照片圖片」，就列出各磁碟中所有放照片的資料夾。
- **跨磁碟、跨分類找重複檔**：完整內容相同才算重複。
- **繁體中文與英文介面**，支援淺色與深色模式。

#### 同類資料散落在哪裡

![三個磁碟上的照片資料夾](docs/places-zh.png)

#### 跨磁碟的重複檔

![兩個磁碟上的重複照片](docs/duplicates-zh.png)

#### 設定

![設定頁](docs/settings-zh.png)

按左下角「設定」開啟，改了立即生效並會記住：語言、外觀、預設掃描的磁碟、開啟時自動掃描、重複檔最小大小，以及 CSV 匯出位置（預設為「文件」裡的 `DriveSift Atlas` 資料夾）。

### 下載

到[最新版本](https://github.com/YCL-Jeff/drivesift-atlas/releases/latest)下載 `drivesift-atlas.exe`，直接執行。需要 64 位元 Windows 10 或 11。

程式沒有數位簽章，第一次執行時 Windows SmartScreen 可能會警告。可以用發布頁的 `SHA256SUMS.txt` 核對 SHA-256，或自行編譯。

### 從原始碼編譯

需要 Windows 10 或 11、[Rust](https://rustup.rs) 與 Visual Studio C++ Build Tools。

```powershell
git clone https://github.com/YCL-Jeff/drivesift-atlas.git
cd drivesift-atlas
cargo run --release
```

不掃描磁碟，只用模擬資料試用：

```powershell
cargo run --release -- --demo
```

### 掃描方式

| | 快速掃描 | 一般掃描 |
|---|---|---|
| 方法 | 直接讀取 NTFS 主檔案表（`$MFT`） | 多執行緒逐層列出資料夾 |
| 需要系統管理員 | 是 | 否 |
| 檔案系統 | NTFS | 皆可，包含 exFAT |
| 同一台測試電腦，約 230～250 萬個檔案 | 5.1 秒 | 39～80 秒 |

以上是在一台電腦上跑幾次的結果（一個 NTFS 系統碟加一個檔案較少的 exFAT 磁碟），不是嚴謹的效能評測。exFAT 磁碟一律用一般掃描。重複掃描會較快，因為 Windows 會快取資料夾資訊。無法使用快速掃描時，會自動改用一般掃描。

### 分類方式

先看檔案所在位置，再看副檔名。例如 Steam 遊戲裡的 `.png` 算「遊戲」，不算「照片圖片」。不在遊戲平台底下的遊戲，靠引擎檔案辨識（Unity、Unreal、Ren'Py）。無法判斷的歸到「其他」。

### 重複檔比對方式

1. 依檔案大小分組。
2. 比對開頭與結尾各 16 KB。
3. 比對完整內容的 BLAKE3 雜湊值。

硬連結不佔額外空間，所以不列入。系統、應用程式與遊戲檔預設略過，因為這些重複多半是正常的，可自行勾選納入。

### 限制

- 統計的是檔案大小，合計會低於 Windows 顯示的已用空間。
- 一般掃描讀不到受保護的資料夾，頁尾會顯示略過的數量。
- 只存在雲端的檔案（OneDrive 等）另外計算，不會觸發下載。
- 檔案清單只列出符合條件中最大的 20,000 個。
- 重複檔可能是刻意留的備份，也可能由 Ollama、Zotero 等程式管理，刪除前請先確認。

### 命令列參數

| 參數 | 作用 |
|---|---|
| `--demo` | 使用虛構資料，不讀取磁碟 |
| `--scan C: D:` | 開啟後直接掃描指定磁碟 |
| `--report out.txt C: D:` | 不開視窗，把統計寫入文字檔 |
| `--dups` | 搭配 `--report`，一併比對重複檔 |
| `--lang en`／`--lang zh` | 介面語言，只影響這次開啟 |
| `--theme light`／`--theme dark` | 淺色或深色，只影響這次開啟 |
| `--settings` | 開啟時顯示設定頁 |

### 授權

[MIT](LICENSE)。使用到的函式庫與字型授權列在發布頁的 `THIRD-PARTY-LICENSES.txt`。

# DriveSift Atlas

**English** | [繁體中文](README.zh-TW.md)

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
| `--lang en` / `--lang zh` | Interface language |
| `--theme light` / `--theme dark` | Override the Windows theme |

## License

[MIT](LICENSE). The release includes `THIRD-PARTY-LICENSES.txt` for the bundled libraries and fonts.

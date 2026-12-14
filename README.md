# diskhog

**Find out what is eating your disk space.** A fast, read-only disk usage
analyzer for the terminal that also tells you *what* the big folders are and
*whether* it is safe to clean them up.

[한국어 README](README.ko.md)

> **Personal project.** I built this for my own use and share it as is.
> You're welcome to use it, but I may not answer issues or pull requests.

```
diskhog  C:\
  Drive     410 GB of 476 GB used (86%) · 65.1 GB free  ██████████▍·
  Scanned   398 GB in 917,466 files, 279,330 folders · 27.1 s

Biggest items (top 30)
  398 GB  100%  ██████████  C:\
  139 GB   35%  ███▌······  ├─ Program Files (x86)
  126 GB   32%  ███▏······  │  └─ Steam
  109 GB   27%  ██▊·······  │     └─ common ◀ CHECK · Installed games
  120 GB   30%  ███·······  ├─ Users
 42.3 GB   11%  █·········  │     │  └─ docker_data.vhdx ◀ CHECK · Virtual disks (WSL, Docker…
 10.4 GB    3%  ▎·········  │     │  └─ Temp ◀ SAFE · Temporary files
 12.7 GB    3%  ▍·········  ├─ hiberfil.sys ◀ SYSTEM · Hibernation file

Cleanup candidates (known space hogs)
  [SAFE]   10.4 GB  Temporary files
                  C:\Users\me\AppData\Local\Temp   10.4 GB
                  → Settings > System > Storage > Temporary files, or delete what is inside %TEMP% …
  [SYSTEM] 12.7 GB  Hibernation file
                  → Run `powercfg /h off` in an admin terminal to remove it …

  [SAFE] items alone add up to about 18.1 GB.
```

## Features

- **Fast.** Folders are scanned in parallel; a full 400 GB Windows drive with
  ~900,000 files takes about 30 seconds on an NVMe SSD.
- **Real size on disk.** Sizes are what the files actually take on the disk:
  rounded up to the cluster size, smaller for NTFS-compressed, sparse and
  CompactOS files, and **zero for cloud placeholders** (OneDrive "online-only"
  files), which list a size but don't use your disk. `--apparent` shows
  logical sizes instead.
- **Nothing counted twice.** Junctions and symlinks are never followed, so
  `C:\Users\All Users` and friends don't inflate the total. On Linux and macOS
  hard links are counted once.
- **Drills down for you.** The tree shows the N biggest items wherever they are,
  so the path from `C:\` to the 40 GB file is on one screen.
- **Knows the usual suspects.** 30+ rules recognise temp folders, browser and
  app caches, Windows Update leftovers, `hiberfil.sys`, WSL/Docker virtual
  disks, `node_modules`, Rust `target`, package manager caches, game libraries,
  iPhone backups, KakaoTalk downloads and more. Each one is labelled:

  | Label | Meaning |
  |---|---|
  | `SAFE` | Cache, temp or build output. Recreated automatically. |
  | `CHECK` | Probably your own data (games, downloads, VMs). Look first. |
  | `SYSTEM` | Belongs to Windows. Never delete by hand; use the tool named. |

  App-owned copies are skipped: the `node_modules` of an installed program or
  WSL's own `system.vhd` are not suggested for cleanup.
- **Read-only.** diskhog never deletes, moves or opens your files for
  writing. Cloud placeholders are never opened, so nothing gets downloaded.
- **English and Korean.** Picked from the system language, or `--lang en|ko`.

## Install

With [Rust](https://rustup.rs) installed:

```sh
cargo install --git https://github.com/jeonghun917/diskhog
```

From a local copy of this repository, `cargo install --path .` works too.

## Usage

```sh
diskhog C:                 # scan the whole C: drive
diskhog                    # scan the current folder
diskhog C:\Users -n 50     # 50 lines in the tree
diskhog . --depth 2        # at most two levels deep
diskhog --drives           # free space of every drive
```

Run it from an administrator terminal to also see folders that need admin
rights (System Restore points, other users' profiles).

| Option | |
|---|---|
| `-n, --lines <N>` | Lines in the tree of biggest items (default 30) |
| `-d, --depth <N>` | Deepest folder level shown in the tree |
| `-f, --files <N>` | How many of the biggest files to list (default 15, `0` hides) |
| `--apparent` | Logical sizes instead of size on disk |
| `--no-hints` | Don't show cleanup candidates |
| `--hint-min <SIZE>` | Hide cleanup groups smaller than this (default `100MB`) |
| `--min-file <SIZE>` | Files at least this big appear on their own in the tree (default `1MB`) |
| `--drives` | List drives with free space |
| `--lang <en\|ko>` | Output language (also `DISKHOG_LANG`) |
| `-j, --threads <N>` | Scanning threads (default: number of CPUs) |
| `--cross-fs` | Unix: also scan file systems mounted below the path |
| `--no-progress` | No live progress line |

## How sizes are measured

| Platform | Size on disk |
|---|---|
| Windows | File size rounded up to the volume's cluster size. For compressed, sparse and CompactOS (WOF) files, `GetCompressedFileSizeW`. Cloud placeholders (`RECALL_ON_DATA_ACCESS`, `RECALL_ON_OPEN`, `OFFLINE`) count as 0. |
| Linux, macOS | Allocated blocks (`st_blocks × 512`). |

The size of a folder is the size of the files below it; folder entries
themselves are not counted. When a whole drive is scanned, diskhog compares
the total with the drive's used space and tells you how much it could not see.

## Limitations

- **Hard links on Windows are counted once per link.** Telling them apart
  needs a file handle per file, which would make the scan several times
  slower. This mostly affects `C:\Windows\WinSxS`, which therefore looks
  bigger than it really is (the hint says so).
- Folders you have no permission to read are skipped and counted in the notes.
- diskhog walks the directory tree like Explorer does. Tools that read the NTFS
  master file table directly (WizTree) are faster but need administrator rights.

## Adding a rule

Rules live in [`src/rules.rs`](src/rules.rs). A rule is a list of path
patterns, a safety level and a title and advice in English and Korean:

```rust
Rule {
    id: "shader-cache",
    safety: Safe,
    target: Dir,
    patterns: &["**/AppData/Local/NVIDIA/DXCache", "**/steamapps/shadercache"],
    check: Check::None,
    exclude: &[],
    title: ["GPU shader cache", "그래픽 셰이더 캐시"],
    advice: ["Rebuilt automatically …", "자동으로 다시 만들어져요 …"],
},
```

`/a/b` is anchored at the root of the volume, `**/a/b` matches anywhere and
`*` matches any text inside one path component. Run `cargo test` afterwards:
a test checks that every rule is well formed.

## License

[MIT](LICENSE)

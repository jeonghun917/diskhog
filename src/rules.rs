//! Known space hogs: where they live, whether they are safe to clean, and how.
//!
//! Pattern syntax (matched case-insensitively against path components):
//! * `/a/b`    – anchored at the root of the volume (`C:\a\b`, `/a/b`)
//! * `**/a/b`  – `a/b` at the end of the path, anywhere on the volume
//! * `*` inside a component matches any text (`OneDrive - *`, `*.vhdx`)
//!
//! An `exclude` pattern skips matches anywhere inside it: `/Program Files`
//! excludes everything below `C:\Program Files`, `**/.cache` everything
//! below any `.cache` folder.
//!
//! Text is `[English, 한국어]`.

/// How safe it is to clean something up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Safety {
    /// Cache, temp or build output: recreated automatically when needed.
    Safe,
    /// Probably your own data: look before you delete.
    Review,
    /// Belongs to Windows: never delete by hand, use the tool named.
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Dir,
    File,
}

/// Extra condition checked on disk for generic names such as `target`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    None,
    /// A file with this name exists next to the matched directory.
    Sibling(&'static str),
    /// A file with this name exists inside the matched directory.
    Inside(&'static str),
}

#[derive(Debug)]
pub struct Rule {
    pub id: &'static str,
    pub safety: Safety,
    pub target: Target,
    pub patterns: &'static [&'static str],
    pub check: Check,
    /// Locations where a match is ignored.
    pub exclude: &'static [&'static str],
    pub title: [&'static str; 2],
    pub advice: [&'static str; 2],
}

use Check::{Inside, Sibling};
use Safety::{Review, Safe, System};
use Target::{Dir, File};

/// Where programs keep their own files. A `node_modules`, `.venv` or `.iso`
/// in here belongs to an installed app, not to the user: deleting it would
/// break that app.
const APP_DIRS: &[&str] = &[
    "/Program Files",
    "/Program Files (x86)",
    "/ProgramData",
    "/Windows",
    "/Users/*/AppData",
    "**/.cache",
    "**/.vscode",
    "**/.cursor",
    "**/.nvm",
    "/usr",
    "/opt",
    "/Applications",
    "**/Library/Application Support",
];

/// Windows and installed programs. Virtual disks in here are part of the
/// program (e.g. WSL's own `system.vhd`), not user data.
const PROGRAM_DIRS: &[&str] = &["/Program Files", "/Program Files (x86)", "/Windows"];

pub static RULES: &[Rule] = &[
    // ---------------------------------------------------------------- Windows system
    Rule {
        id: "hibernation",
        safety: System,
        target: File,
        patterns: &["/hiberfil.sys"],
        check: Check::None,
        exclude: &[],
        title: ["Hibernation file", "최대 절전 모드 파일"],
        advice: [
            "Run `powercfg /h off` in an admin terminal to remove it (turns off hibernation and Fast Startup). Don't delete it by hand.",
            "관리자 터미널에서 `powercfg /h off` 를 실행하면 사라져요 (최대 절전·빠른 시작이 꺼짐). 직접 지우지 마세요.",
        ],
    },
    Rule {
        id: "pagefile",
        safety: System,
        target: File,
        patterns: &["/pagefile.sys", "/swapfile.sys"],
        check: Check::None,
        exclude: &[],
        title: ["Page file (virtual memory)", "페이지 파일 (가상 메모리)"],
        advice: [
            "Managed by Windows. Resize it in System Properties > Advanced > Performance > Virtual memory. Don't delete it.",
            "Windows가 관리해요. 시스템 속성 > 고급 > 성능 > 가상 메모리에서 크기를 조절하세요. 직접 지우지 마세요.",
        ],
    },
    Rule {
        id: "winsxs",
        safety: System,
        target: Dir,
        patterns: &["/Windows/WinSxS"],
        check: Check::None,
        exclude: &[],
        title: ["Windows component store (WinSxS)", "Windows 구성 요소 저장소 (WinSxS)"],
        advice: [
            "Many files are hard links shared with System32, so the real size is smaller than shown. Clean up with `Dism /Online /Cleanup-Image /StartComponentCleanup` (admin). Never delete by hand.",
            "System32와 하드 링크로 공유되는 파일이 많아 실제 크기는 표시보다 작아요. 관리자 터미널에서 `Dism /Online /Cleanup-Image /StartComponentCleanup` 로 정리하세요. 직접 삭제 금지.",
        ],
    },
    Rule {
        id: "windows-old",
        safety: System,
        target: Dir,
        patterns: &["/Windows.old", "/$WINDOWS.~BT", "/$WINDOWS.~WS", "/ESD"],
        check: Check::None,
        exclude: &[],
        title: ["Previous Windows installation / upgrade files", "이전 Windows 설치·업그레이드 파일"],
        advice: [
            "Remove with Settings > System > Storage > Temporary files > 'Previous Windows installation(s)'. Afterwards you can't roll back.",
            "설정 > 시스템 > 저장소 > 임시 파일 > '이전 Windows 설치'로 지우세요. 지우면 이전 버전으로 되돌릴 수 없어요.",
        ],
    },
    Rule {
        id: "windows-update",
        safety: Safe,
        target: Dir,
        patterns: &[
            "/Windows/SoftwareDistribution/Download",
            "/Windows/ServiceProfiles/NetworkService/AppData/Local/Microsoft/Windows/DeliveryOptimization",
        ],
        check: Check::None,
        exclude: &[],
        title: ["Windows Update download cache", "Windows 업데이트 다운로드 캐시"],
        advice: [
            "Settings > System > Storage > Temporary files > 'Windows Update Cleanup' and 'Delivery Optimization Files'.",
            "설정 > 시스템 > 저장소 > 임시 파일 > 'Windows 업데이트 정리', '전송 최적화 파일'을 선택해 지우세요.",
        ],
    },
    Rule {
        id: "installer-cache",
        safety: System,
        target: Dir,
        patterns: &["/Windows/Installer", "/ProgramData/Package Cache"],
        check: Check::None,
        exclude: &[],
        title: ["Installer caches (MSI, Visual Studio…)", "설치 프로그램 캐시 (MSI, Visual Studio 등)"],
        advice: [
            "Needed to repair and uninstall programs. Don't delete files here; uninstall programs you no longer use instead.",
            "프로그램 복구·제거에 필요해요. 직접 지우지 말고 안 쓰는 프로그램을 제거하세요.",
        ],
    },
    Rule {
        id: "restore-points",
        safety: System,
        target: Dir,
        patterns: &["/System Volume Information"],
        check: Check::None,
        exclude: &[],
        title: ["System Restore points (shadow copies)", "시스템 복원 지점 (섀도 복사본)"],
        advice: [
            "Lower 'Max Usage' in Control Panel > System > System Protection > Configure.",
            "제어판 > 시스템 > 시스템 보호 > 구성에서 '최대 사용량'을 줄이세요.",
        ],
    },
    Rule {
        id: "search-index",
        safety: System,
        target: Dir,
        patterns: &["/ProgramData/Microsoft/Search/Data"],
        check: Check::None,
        exclude: &[],
        title: ["Windows Search index", "Windows 검색 색인"],
        advice: [
            "Rebuild it or index fewer places in Settings > Privacy & security > Searching Windows.",
            "설정 > 개인 정보 및 보안 > Windows 검색에서 색인을 다시 만들거나 색인 위치를 줄이세요.",
        ],
    },
    // ---------------------------------------------------------------- safe to clean
    Rule {
        id: "recycle-bin",
        safety: Safe,
        target: Dir,
        patterns: &["/$Recycle.Bin", "**/.Trash", "**/.local/share/Trash"],
        check: Check::None,
        exclude: &[],
        title: ["Recycle Bin", "휴지통"],
        advice: ["Empty the Recycle Bin.", "휴지통을 비우세요."],
    },
    Rule {
        id: "temp",
        safety: Safe,
        target: Dir,
        patterns: &["/Windows/Temp", "**/AppData/Local/Temp", "/var/tmp"],
        check: Check::None,
        exclude: &[],
        title: ["Temporary files", "임시 파일"],
        advice: [
            "Settings > System > Storage > Temporary files, or delete what is inside %TEMP% (skip files in use).",
            "설정 > 시스템 > 저장소 > 임시 파일, 또는 Win+R > %temp% 폴더 안 내용을 지우세요 (사용 중인 파일은 건너뛰기).",
        ],
    },
    Rule {
        id: "crash-dumps",
        safety: Safe,
        target: Dir,
        patterns: &[
            "/Windows/Minidump",
            "/Windows/LiveKernelReports",
            "**/AppData/Local/CrashDumps",
            "/ProgramData/Microsoft/Windows/WER",
            "**/AppData/Local/Microsoft/Windows/WER",
        ],
        check: Check::None,
        exclude: &[],
        title: ["Crash dumps and error reports", "오류 덤프·오류 보고서"],
        advice: [
            "Safe to delete unless you are investigating a crash. Disk Cleanup > 'Clean up system files' removes them too.",
            "충돌 원인을 분석 중이 아니면 지워도 돼요. 디스크 정리 > '시스템 파일 정리'로도 지울 수 있어요.",
        ],
    },
    Rule {
        id: "memory-dump",
        safety: Safe,
        target: File,
        patterns: &["/Windows/MEMORY.DMP"],
        check: Check::None,
        exclude: &[],
        title: ["Full memory dump (MEMORY.DMP)", "전체 메모리 덤프 (MEMORY.DMP)"],
        advice: [
            "Left by a blue screen. Delete it with Disk Cleanup > 'System error memory dump files'.",
            "블루스크린 때 생긴 파일이에요. 디스크 정리 > '시스템 오류 메모리 덤프 파일'로 지우세요.",
        ],
    },
    Rule {
        id: "windows-logs",
        safety: Safe,
        target: Dir,
        patterns: &["/Windows/Logs/CBS", "/var/log/journal"],
        check: Check::None,
        exclude: &[],
        title: ["System logs", "시스템 로그"],
        advice: [
            "Old .log/.cab files can be deleted (Linux: `journalctl --vacuum-size=200M`).",
            "오래된 .log/.cab 파일은 지워도 돼요 (리눅스: `journalctl --vacuum-size=200M`).",
        ],
    },
    Rule {
        id: "shader-cache",
        safety: Safe,
        target: Dir,
        patterns: &[
            "**/AppData/Local/NVIDIA/DXCache",
            "**/AppData/Local/NVIDIA/GLCache",
            "**/AppData/Local/D3DSCache",
            "**/AppData/Local/AMD/DxCache",
            "**/AppData/Local/AMD/DxcCache",
            "**/AppData/Local/AMD/GLCache",
            "**/steamapps/shadercache",
        ],
        check: Check::None,
        exclude: &[],
        title: ["GPU shader cache", "그래픽 셰이더 캐시"],
        advice: [
            "Rebuilt automatically (a game may stutter briefly the first time). Disk Cleanup > 'DirectX Shader Cache'.",
            "자동으로 다시 만들어져요 (처음 게임을 켤 때 잠깐 끊길 수 있음). 디스크 정리 > 'DirectX 셰이더 캐시'.",
        ],
    },
    Rule {
        id: "driver-leftovers",
        safety: Safe,
        target: Dir,
        patterns: &["/NVIDIA", "/AMD", "/ProgramData/NVIDIA Corporation/Downloader"],
        check: Check::None,
        exclude: &[],
        title: ["Graphics driver installer leftovers", "그래픽 드라이버 설치 잔여물"],
        advice: [
            "Unpacked or downloaded driver installers. Safe to delete once the driver is installed.",
            "압축 해제됐거나 내려받은 드라이버 설치 파일이에요. 드라이버 설치가 끝났다면 지워도 돼요.",
        ],
    },
    Rule {
        id: "browser-cache",
        safety: Safe,
        target: Dir,
        patterns: &[
            "**/AppData/Local/Google/Chrome/User Data/*/Cache",
            "**/AppData/Local/Google/Chrome/User Data/*/Code Cache",
            "**/AppData/Local/Google/Chrome/User Data/*/Service Worker/CacheStorage",
            "**/AppData/Local/Microsoft/Edge/User Data/*/Cache",
            "**/AppData/Local/Microsoft/Edge/User Data/*/Code Cache",
            "**/AppData/Local/Microsoft/Edge/User Data/*/Service Worker/CacheStorage",
            "**/AppData/Local/Naver/Naver Whale/User Data/*/Cache",
            "**/AppData/Local/Naver/Naver Whale/User Data/*/Code Cache",
            "**/AppData/Local/Naver/Naver Whale/User Data/*/Service Worker/CacheStorage",
            "**/AppData/Local/BraveSoftware/Brave-Browser/User Data/*/Cache",
            "**/AppData/Local/BraveSoftware/Brave-Browser/User Data/*/Service Worker/CacheStorage",
            "**/AppData/Local/Mozilla/Firefox/Profiles/*/cache2",
            "**/.cache/google-chrome",
            "**/.cache/mozilla",
        ],
        check: Check::None,
        exclude: &[],
        title: ["Browser cache", "브라우저 캐시"],
        advice: [
            "Clear it in the browser: Ctrl+Shift+Delete > 'Cached images and files'.",
            "브라우저에서 Ctrl+Shift+Delete > '캐시된 이미지 및 파일'을 삭제하세요.",
        ],
    },
    Rule {
        id: "app-cache",
        safety: Safe,
        target: Dir,
        patterns: &[
            "**/AppData/Roaming/discord/Cache",
            "**/AppData/Roaming/Slack/Cache",
            "**/AppData/Roaming/Code/Cache",
            "**/AppData/Roaming/Code/CachedData",
            "**/AppData/Roaming/Microsoft/Teams/Cache",
            "**/AppData/Local/Packages/MSTeams_*/LocalCache",
            "**/AppData/Local/Spotify/Storage",
            "**/AppData/Local/Packages/SpotifyAB.SpotifyMusic_*/LocalCache",
            "**/AppData/Local/JetBrains/*/caches",
            "**/AppData/Roaming/Adobe/Common/Media Cache Files",
            "**/AppData/Roaming/Adobe/Common/Media Cache",
            "**/AppData/Local/Microsoft/Windows/INetCache",
            "**/AppData/Local/Microsoft/Windows/Explorer",
            "**/Library/Caches",
            "**/Library/Developer/Xcode/DerivedData",
        ],
        check: Check::None,
        exclude: &[],
        title: [
            "App caches (Discord, Slack, VS Code, Teams, Adobe, thumbnails…)",
            "앱 캐시 (디스코드, 슬랙, VS Code, Teams, Adobe, 썸네일 등)",
        ],
        advice: [
            "Quit the app, then delete the folder; it is rebuilt automatically.",
            "앱을 끈 뒤 폴더를 지우면 자동으로 다시 만들어져요.",
        ],
    },
    // ---------------------------------------------------------------- developer
    Rule {
        id: "node-modules",
        safety: Safe,
        target: Dir,
        patterns: &["**/node_modules"],
        check: Sibling("package.json"),
        exclude: APP_DIRS,
        title: ["node_modules (JavaScript dependencies)", "node_modules (자바스크립트 의존성)"],
        advice: [
            "Restored by `npm install`. Remove them from projects you aren't working on (`npx npkill` makes it easy).",
            "`npm install` 로 다시 설치돼요. 안 쓰는 프로젝트의 것은 지워도 돼요 (`npx npkill` 이 편해요).",
        ],
    },
    Rule {
        id: "rust-target",
        safety: Safe,
        target: Dir,
        patterns: &["**/target"],
        check: Sibling("Cargo.toml"),
        exclude: &[],
        title: ["Rust build output (target)", "Rust 빌드 결과물 (target)"],
        advice: [
            "Run `cargo clean` in the project; it is rebuilt on the next build.",
            "프로젝트에서 `cargo clean` 을 실행하세요. 다음 빌드 때 다시 생겨요.",
        ],
    },
    Rule {
        id: "python-venv",
        safety: Safe,
        target: Dir,
        patterns: &["**/.venv", "**/venv"],
        check: Inside("pyvenv.cfg"),
        exclude: APP_DIRS,
        title: ["Python virtual environments", "파이썬 가상환경"],
        advice: [
            "Can be recreated from requirements. Remove the ones of old projects.",
            "requirements 로 다시 만들 수 있어요. 안 쓰는 프로젝트의 것은 지워도 돼요.",
        ],
    },
    Rule {
        id: "package-cache",
        safety: Safe,
        target: Dir,
        patterns: &[
            "**/.cargo/registry",
            "**/.gradle/caches",
            "**/.m2/repository",
            "**/.nuget/packages",
            "**/AppData/Local/npm-cache",
            "**/.npm/_cacache",
            "**/AppData/Local/Yarn/Cache",
            "**/AppData/Local/pnpm/store",
            "**/AppData/Local/pip/cache",
            "**/AppData/Local/uv/cache",
            "**/AppData/Local/go-build",
            "**/go/pkg/mod",
            "**/.cache/pip",
            "**/.cache/uv",
            "**/.cache/yarn",
            "**/.cache/go-build",
            "/var/cache/apt/archives",
        ],
        check: Check::None,
        exclude: &[],
        title: [
            "Package manager caches (npm, pip, cargo, gradle, NuGet…)",
            "패키지 매니저 캐시 (npm, pip, cargo, gradle, NuGet 등)",
        ],
        advice: [
            "Downloaded again when needed. Use each tool's command: `npm cache clean --force`, `pip cache purge`, `dotnet nuget locals all --clear`…",
            "필요하면 다시 받아져요. 각 도구 명령으로 정리하세요: `npm cache clean --force`, `pip cache purge`, `dotnet nuget locals all --clear` 등.",
        ],
    },
    Rule {
        id: "toolchains",
        safety: Review,
        target: Dir,
        patterns: &[
            "**/.rustup/toolchains",
            "**/AppData/Local/Android/Sdk/system-images",
            "**/.android/avd",
            "**/Library/Developer/CoreSimulator",
        ],
        check: Check::None,
        exclude: &[],
        title: ["SDKs, toolchains and emulators", "SDK·툴체인·에뮬레이터"],
        advice: [
            "Remove versions you no longer use: `rustup toolchain uninstall <name>`, Android Studio > Device Manager / SDK Manager.",
            "안 쓰는 버전을 지우세요: `rustup toolchain uninstall <이름>`, Android Studio > Device Manager / SDK Manager.",
        ],
    },
    Rule {
        id: "ai-models",
        safety: Review,
        target: Dir,
        patterns: &["**/.cache/huggingface", "**/.ollama/models", "**/.lmstudio/models", "**/.cache/lm-studio/models"],
        check: Check::None,
        exclude: &[],
        title: ["AI model files (Hugging Face, Ollama, LM Studio)", "AI 모델 파일 (Hugging Face, Ollama, LM Studio)"],
        advice: [
            "Delete models you don't use: `ollama rm <model>`, `huggingface-cli delete-cache`.",
            "안 쓰는 모델은 지우세요: `ollama rm <모델>`, `huggingface-cli delete-cache`.",
        ],
    },
    Rule {
        id: "docker-linux",
        safety: Review,
        target: Dir,
        patterns: &["/var/lib/docker", "/var/lib/snapd"],
        check: Check::None,
        exclude: &[],
        title: ["Docker / Snap data", "Docker / Snap 데이터"],
        advice: [
            "Clean up with `docker system prune` and remove old snap revisions.",
            "`docker system prune` 으로 정리하고 오래된 snap 리비전을 지우세요.",
        ],
    },
    // ---------------------------------------------------------------- your files
    Rule {
        id: "virtual-disks",
        safety: Review,
        target: File,
        patterns: &["**/*.vhdx", "**/*.vhd", "**/*.vmdk", "**/*.vdi", "**/*.qcow2"],
        check: Check::None,
        exclude: PROGRAM_DIRS,
        title: ["Virtual disks (WSL, Docker, virtual machines)", "가상 디스크 (WSL, Docker, 가상 머신)"],
        advice: [
            "They grow but rarely shrink. Clean up inside (e.g. `docker system prune`), then compact (`wsl --manage <distro> --set-sparse true`, or Optimize-VHD).",
            "커지기만 하고 잘 줄지 않아요. 안을 정리한 뒤(예: `docker system prune`) 압축하세요 (`wsl --manage <배포판> --set-sparse true` 또는 Optimize-VHD).",
        ],
    },
    Rule {
        id: "disk-images",
        safety: Review,
        target: File,
        patterns: &["**/*.iso"],
        check: Check::None,
        exclude: APP_DIRS,
        title: ["Disk images (.iso)", "디스크 이미지 (.iso)"],
        advice: [
            "Installer images you already used can usually be deleted.",
            "이미 쓴 설치 이미지라면 대부분 지워도 괜찮아요.",
        ],
    },
    Rule {
        id: "downloads",
        safety: Review,
        target: Dir,
        patterns: &["/Users/*/Downloads", "/home/*/Downloads"],
        check: Check::None,
        exclude: &[],
        title: ["Downloads folder", "다운로드 폴더"],
        advice: [
            "Installers (.exe/.msi) you already ran, archives and videos are usually safe to remove.",
            "이미 설치한 설치 파일(.exe/.msi), 압축 파일, 동영상은 대부분 지워도 돼요.",
        ],
    },
    Rule {
        id: "kakaotalk",
        safety: Review,
        target: Dir,
        patterns: &["/Users/*/Documents/카카오톡 받은 파일"],
        check: Check::None,
        exclude: &[],
        title: ["KakaoTalk received files", "카카오톡 받은 파일"],
        advice: [
            "Files received in KakaoTalk chats. Delete the ones you no longer need.",
            "카톡으로 받은 파일들이에요. 필요 없는 건 지워도 돼요.",
        ],
    },
    Rule {
        id: "recordings",
        safety: Review,
        target: Dir,
        patterns: &["/Users/*/Videos/Captures", "/Users/*/Documents/Zoom"],
        check: Check::None,
        exclude: &[],
        title: ["Screen and meeting recordings", "화면·회의 녹화 파일"],
        advice: [
            "Move them to an external drive or the cloud, or delete old ones.",
            "외장 드라이브나 클라우드로 옮기거나 오래된 것은 지우세요.",
        ],
    },
    Rule {
        id: "phone-backups",
        safety: Review,
        target: Dir,
        patterns: &[
            "**/Apple/MobileSync/Backup",
            "**/AppData/Roaming/Apple Computer/MobileSync/Backup",
            "**/Library/Application Support/MobileSync/Backup",
        ],
        check: Check::None,
        exclude: &[],
        title: ["iPhone / iPad backups", "아이폰·아이패드 백업"],
        advice: [
            "Delete old backups in iTunes / Apple Devices > Settings > Devices (or Backups).",
            "iTunes(또는 Apple 기기 앱) > 설정 > 기기(백업)에서 오래된 백업을 지우세요.",
        ],
    },
    Rule {
        id: "games",
        safety: Review,
        target: Dir,
        patterns: &["**/steamapps/common", "/Program Files/Epic Games", "/XboxGames", "/Riot Games"],
        check: Check::None,
        exclude: &[],
        title: ["Installed games", "설치된 게임"],
        advice: [
            "Uninstall games you don't play from their launcher (Steam: Library > Manage > Uninstall).",
            "안 하는 게임은 런처에서 제거하세요 (Steam: 라이브러리 > 관리 > 제거).",
        ],
    },
    Rule {
        id: "cloud-sync",
        safety: Review,
        target: Dir,
        patterns: &["/Users/*/OneDrive", "/Users/*/OneDrive - *", "**/AppData/Local/Google/DriveFS"],
        check: Check::None,
        exclude: &[],
        title: [
            "Cloud drive files kept on this PC (OneDrive, Google Drive)",
            "이 PC에 저장된 클라우드 파일 (OneDrive, Google Drive)",
        ],
        advice: [
            "OneDrive: right-click > 'Free up space'. Google Drive: turn off 'Available offline' or move its cache in settings. Files stay in the cloud.",
            "OneDrive: 폴더 우클릭 > '공간 확보'. Google Drive: '오프라인 사용' 해제 또는 설정에서 캐시 위치 변경. 파일은 클라우드에 남아요.",
        ],
    },
];

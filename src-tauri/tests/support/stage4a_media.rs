// 职责：合成真实编码的测试素材，并从临时挂载索引取得素材 UUID。
// 输入：PATH 中的 FFmpeg/FFprobe 与测试专用临时目录。
// 输出：四种播放分流样本、取消压力样本及像素格式检查。
use clipex_lib::{
    cancel::CancelToken,
    media::scan_root,
    models::{AssetCardQuery, ScanSummary},
    state::AppState,
};
use std::{
    env,
    ffi::OsString,
    fs,
    io::Read,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

pub const DIRECT: &str = "direct.mp4";
pub const DAMAGED: &str = "damaged.mp4";
pub const REMUX: &str = "remux.mkv";
pub const PRORES: &str = "prores.mov";
pub const HEVC: &str = "hevc.mp4";
pub const STRESS: &str = "stress.mov";

pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

impl Tools {
    pub fn find() -> Self {
        Self {
            ffmpeg: find("ffmpeg"),
            ffprobe: find("ffprobe"),
        }
    }

    pub fn encode(&self, path: &Path, source: &str, opts: &[&str]) {
        let mut args = argv(&[
            "-nostdin",
            "-hide_banner",
            "-v",
            "error",
            "-filter_threads",
            "1",
            "-f",
            "lavfi",
            "-i",
            source,
        ]);
        args.extend(argv(opts));
        args.extend(argv(&["-threads:v", "2"]));
        args.push(local_file(path));
        run(&self.ffmpeg, &args);
        assert!(fs::metadata(path).unwrap().len() > 24, "{path:?}");
    }

    pub fn stream_property(&self, path: &Path, stream: &str, property: &str) -> String {
        let mut args = argv(&[
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-select_streams",
            stream,
            "-show_entries",
            &format!("stream={property}"),
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            "-i",
        ]);
        args.push(local_file(path));
        String::from_utf8(run(&self.ffprobe, &args))
            .unwrap()
            .trim()
            .into()
    }
}

pub struct Library {
    pub state: AppState,
    pub scan: ScanSummary,
    pub root: PathBuf,
    pub tools: Tools,
    _temp: tempfile::TempDir,
}

impl Library {
    pub fn new(fixtures: &[&str]) -> Self {
        let tools = Tools::find();
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("media");
        fs::create_dir(&root).unwrap();
        for name in fixtures {
            let path = root.join(name);
            let source = "testsrc2=size=160x90:rate=24:duration=2";
            match *name {
                DIRECT | DAMAGED => {
                    tools.encode(
                        &path,
                        source,
                        &[
                            "-c:v",
                            "libx264",
                            "-pix_fmt",
                            "yuv420p",
                            "-movflags",
                            "+faststart",
                        ],
                    );
                    if *name == DAMAGED {
                        // Keep the first box's header, but truncate the real MP4 before moov.
                        fs::File::options()
                            .write(true)
                            .open(&path)
                            .unwrap()
                            .set_len(8)
                            .unwrap();
                    }
                }
                REMUX => tools.encode(
                    &path,
                    source,
                    &[
                        "-f",
                        "lavfi",
                        "-i",
                        "sine=frequency=440:sample_rate=48000:duration=2",
                        "-c:v",
                        "libx264",
                        "-pix_fmt",
                        "yuv420p",
                        "-c:a",
                        "pcm_s16le",
                        "-shortest",
                    ],
                ),
                PRORES => tools.encode(
                    &path,
                    source,
                    &[
                        "-c:v",
                        "prores_ks",
                        "-profile:v",
                        "2",
                        "-pix_fmt",
                        "yuv422p10le",
                    ],
                ),
                HEVC => tools.encode(
                    &path,
                    source,
                    &[
                        "-c:v",
                        "libx265",
                        "-preset",
                        "ultrafast",
                        "-pix_fmt",
                        "yuv422p10le",
                        "-profile:v",
                        "main422-10",
                        "-x265-params",
                        "pools=none:frame-threads=1:log-level=error",
                        "-tag:v",
                        "hvc1",
                        "-movflags",
                        "+faststart",
                    ],
                ),
                STRESS => tools.encode(
                    &path,
                    "testsrc2=size=960x540:rate=30:duration=16",
                    &[
                        "-c:v",
                        "prores_ks",
                        "-profile:v",
                        "1",
                        "-pix_fmt",
                        "yuv422p10le",
                    ],
                ),
                _ => panic!("unknown video fixture: {name}"),
            }
        }
        let state = AppState::open(base.join("app"), None).unwrap();
        let mount = state.db.add_root(&root, &state.data_dir).unwrap();
        let scan = scan_root(&state, &mount.root_id, false, &CancelToken::new()).unwrap();
        assert!(scan.complete, "{scan:?}");
        Self {
            state,
            scan,
            root,
            tools,
            _temp: temp,
        }
    }

    pub fn id(&self, name: &str) -> Uuid {
        let card = self
            .state
            .db
            .list_asset_cards(AssetCardQuery {
                limit: 20,
                ..Default::default()
            })
            .unwrap()
            .items
            .into_iter()
            .find(|entry| entry.file_name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("missing online fixture: {name}"));
        Uuid::parse_str(&card.asset_id).unwrap()
    }
}

fn find(name: &str) -> PathBuf {
    let basename = format!("{name}{}", env::consts::EXE_SUFFIX);
    let banner = format!("{name} version ");
    let path = env::var_os("PATH").expect("PATH must include the configured FFmpeg tools");
    env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| {
            let exe = dir.join(&basename).canonicalize().ok()?;
            exe.is_file().then_some(exe)
        })
        .map(|exe| {
            assert!(
                run(&exe, &argv(&["-version"])).starts_with(banner.as_bytes()),
                "{exe:?}"
            );
            exe
        })
        .unwrap_or_else(|| panic!("{basename} not found in absolute PATH directories"))
}

fn argv(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn local_file(path: &Path) -> OsString {
    assert!(path.is_absolute());
    let mut arg = OsString::from("file:");
    arg.push(path);
    arg
}

fn run(exe: &Path, args: &[OsString]) -> Vec<u8> {
    #[cfg(windows)]
    let (child, mut stdout) = {
        let mut child = clipex_lib::guard::job::spawn(exe, args).unwrap();
        let stdout = child.stdout.take().unwrap();
        (child, stdout)
    };
    #[cfg(not(windows))]
    let (mut child, mut stdout) = {
        use std::process::{Command, Stdio};
        let mut child = Command::new(exe)
            .args(args)
            .env_remove("FFREPORT")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        (child, stdout)
    };
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        (&mut stdout)
            .take(64 * 1024)
            .read_to_end(&mut data)
            .unwrap();
        data
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("{exe:?} timed out: {args:?}");
        }
        thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success(), "{exe:?} returned {status}: {args:?}");
    reader.join().unwrap()
}

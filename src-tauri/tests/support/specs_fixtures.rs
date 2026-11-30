// 职责：合成 STEP 12-A 的真实音视频、静帧与不完整媒体。
// 输入：隔离测试素材目录及 PATH 中的本机 FFmpeg。
// 输出：离线规格/LUFS 样本；通过有界 Windows Job 生成。
use super::{still, DAMAGED, HEADER, LOUD, PNG, QUIET, SILENT, VIDEO};
use clipex_lib::guard::job;
use std::{
    env,
    ffi::OsString,
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

pub(super) fn make_samples(root: &Path) {
    still::write_fixtures(root);
    for (name, amplitude) in [(LOUD, "0.501187"), (QUIET, "0.050119"), (SILENT, "0")] {
        let x = format!("aevalsrc={amplitude}*sin(2*PI*1000*t)|{amplitude}*sin(2*PI*1000*t):s=48000:d=2:c=stereo");
        encode(root, name, &["-f", "lavfi", "-i", &x, "-c:a", "pcm_s16le"]);
    }
    encode(
        root,
        VIDEO,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=160x90:r=25:d=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-threads",
            "1",
            "-movflags",
            "+faststart",
        ],
    );
    encode(
        root,
        PNG,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=red@0.4:s=16x16,format=rgba",
            "-frames:v",
            "1",
            "-c:v",
            "png",
            "-threads",
            "1",
            "-update",
            "1",
        ],
    );
    let png = fs::read(root.join(PNG)).unwrap();
    fs::write(root.join(HEADER), &png[..33]).unwrap();
    fs::write(root.join(DAMAGED), b"\x89PNG\r\n\x1a\n").unwrap();
}

fn encode(root: &Path, name: &str, options: &[&str]) {
    let path = env::var_os("PATH").unwrap();
    let ffmpeg = env::split_paths(&path)
        .filter(|entry| entry.is_absolute())
        .find_map(|entry| entry.join("ffmpeg.exe").canonicalize().ok())
        .expect("FFmpeg must be installed and on PATH");
    let mut args: Vec<OsString> = [
        "-nostdin",
        "-hide_banner",
        "-v",
        "error",
        "-filter_threads",
        "1",
    ]
    .into_iter()
    .chain(options.iter().copied())
    .map(Into::into)
    .collect();
    let mut path = OsString::from("file:");
    path.push(root.join(name));
    args.push(path);
    let child = job::spawn(&ffmpeg, &args).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "could not generate {name}: {status}");
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("FFmpeg fixture generator timed out: {name}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

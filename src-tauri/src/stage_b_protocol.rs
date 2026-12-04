// 职责：在已隔离的 Stage B 专用构建中，从进程内驱动真实 WebView2 验收。
// 输入：通过启动校验的临时根、主窗口和单一顺序请求文件。
// 输出：本地 CDP 应答及受关注的控制台事件，无监听端口或正式 IPC。
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tauri::WebviewWindow;
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, CoTaskMemPWSTR,
    DevToolsProtocolEventReceivedEventHandler, Microsoft::Web::WebView2::Win32::ICoreWebView2,
};
use windows::core::{PCWSTR, PWSTR};

const EVENTS: &[&str] = &[
    "Runtime.exceptionThrown",
    "Runtime.consoleAPICalled",
    "Log.entryAdded",
    "Audits.issueAdded",
];
const METHODS: &[&str] = &[
    "Runtime.enable",
    "Runtime.evaluate",
    "Log.enable",
    "Audits.enable",
    "Page.enable",
    "Page.addScriptToEvaluateOnNewDocument",
    "Page.captureScreenshot",
    "Input.dispatchMouseEvent",
    "Input.dispatchKeyEvent",
    "Emulation.setDeviceMetricsOverride",
    "Emulation.clearDeviceMetricsOverride",
];
const MAX_REQUEST: u64 = 65_536;
const MAX_EVENTS: usize = 256;
type Events = Arc<Mutex<Vec<Value>>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    seq: u32,
    method: String,
    params: Value,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn subscribe(view: &ICoreWebView2, events: &Events) -> windows::core::Result<u32> {
    let mut pid = 0;
    unsafe { view.BrowserProcessId(&mut pid)? };
    for &name in EVENTS {
        let event_name = wide(name);
        let events = events.clone();
        let handler =
            DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut raw = PWSTR::null();
                    let result = unsafe { args.ParameterObjectAsJson(&mut raw) };
                    let owned = CoTaskMemPWSTR::from(raw);
                    result?;
                    let mut queue = events.lock().unwrap();
                    if queue.len() < MAX_EVENTS {
                        let params =
                            serde_json::from_str(&owned.to_string()).unwrap_or(Value::Null);
                        queue.push(json!({"method": name, "params": params}));
                    } else if queue.len() == MAX_EVENTS {
                        queue.push(json!({"method": "overflow"}));
                    }
                }
                Ok(())
            }));
        unsafe {
            let receiver = view.GetDevToolsProtocolEventReceiver(PCWSTR(event_name.as_ptr()))?;
            let mut token = 0;
            receiver.add_DevToolsProtocolEventReceived(&handler, &mut token)?;
        }
    }
    Ok(pid)
}

fn identity(window: &WebviewWindow, events: Events) -> Result<Value, String> {
    let (send, recv) = mpsc::channel();
    window
        .with_webview(move |platform| {
            let result = unsafe { platform.controller().CoreWebView2() }
                .and_then(|view| subscribe(&view, &events))
                .map_err(|e| e.to_string());
            let _ = send.send(result);
        })
        .map_err(|e| e.to_string())?;
    let browser_pid = recv
        .recv_timeout(Duration::from_secs(10))
        .map_err(|e| e.to_string())??;
    Ok(json!({"appPid": std::process::id(), "browserPid": browser_pid}))
}

fn native(window: &WebviewWindow, request: Request) -> Result<Value, String> {
    if !METHODS.contains(&request.method.as_str()) || !request.params.is_object() {
        return Err("Unsupported Stage B diagnostic request".into());
    }
    let method = wide(&request.method);
    let params = wide(&request.params.to_string());
    let (send, recv) = mpsc::channel();
    window
        .with_webview(move |platform| {
            let completed = send.clone();
            let callback = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                move |status, text| {
                    let result = status
                        .map_err(|e| e.to_string())
                        .and_then(|()| serde_json::from_str(&text).map_err(|e| e.to_string()));
                    let _ = completed.send(result);
                    Ok(())
                },
            ));
            let result = unsafe {
                platform.controller().CoreWebView2().and_then(|view| {
                    view.CallDevToolsProtocolMethod(
                        PCWSTR(method.as_ptr()),
                        PCWSTR(params.as_ptr()),
                        &callback,
                    )
                })
            };
            if let Err(e) = result {
                let _ = send.send(Err(e.to_string()));
            }
        })
        .map_err(|e| e.to_string())?;
    recv.recv_timeout(Duration::from_secs(10))
        .map_err(|e| e.to_string())?
}

fn ordinary(path: &Path, directory: bool) -> io::Result<()> {
    let info = fs::symlink_metadata(path)?;
    if crate::media::paths::is_reparse_point(&info)
        || !(if directory {
            info.is_dir()
        } else {
            info.is_file()
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid Stage B channel entry",
        ));
    }
    Ok(())
}

fn publish(dir: &Path, temp: &str, target: &str, value: &Value) -> io::Result<()> {
    ordinary(dir, true)?;
    let path = dir.join(temp);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    file.write_all(&serde_json::to_vec(value)?)?;
    drop(file);
    fs::rename(path, dir.join(target))
}

fn take_request(path: &Path, seq: u32) -> io::Result<Request> {
    ordinary(path, false)?;
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_REQUEST + 1)
        .read_to_end(&mut bytes)?;
    fs::remove_file(path)?;
    let request: Request = serde_json::from_slice(&bytes)?;
    if bytes.len() as u64 > MAX_REQUEST || request.seq != seq {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid Stage B request bounds",
        ));
    }
    Ok(request)
}

fn run(window: WebviewWindow, root: PathBuf, channel: PathBuf) -> io::Result<()> {
    let events = Events::default();
    let info = identity(&window, events.clone()).map_err(io::Error::other)?;
    publish(&channel, "ready-new", "ready", &info)?;
    let request_path = channel.join("request");
    let deadline = Instant::now() + Duration::from_secs(175);
    for seq in 1..=2000 {
        let request = loop {
            if root.join("stop-job").exists() || Instant::now() >= deadline {
                return Ok(());
            }
            ordinary(&root, true)?;
            ordinary(&channel, true)?;
            match take_request(&request_path, seq) {
                Ok(request) => break request,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(e) => return Err(e),
            }
        };
        let result = native(&window, request);
        let events = std::mem::take(&mut *events.lock().unwrap());
        let reply = match result {
            Ok(result) => json!({"seq": seq, "result": result, "events": events}),
            Err(error) => json!({"seq": seq, "error": error, "events": events}),
        };
        publish(&channel, "response-new", "response", &reply)?;
    }
    Ok(())
}

pub(crate) fn start(window: WebviewWindow, root: &Path) -> io::Result<()> {
    ordinary(root, true)?;
    let channel = root.join("stage-b-protocol");
    fs::create_dir(&channel)?;
    let root = root.to_owned();
    thread::Builder::new()
        .name("stage-b-protocol".into())
        .spawn(move || {
            if let Err(e) = run(window, root, channel.clone()) {
                let _ = publish(&channel, "failed-new", "failed", &json!(e.to_string()));
            }
        })?;
    Ok(())
}

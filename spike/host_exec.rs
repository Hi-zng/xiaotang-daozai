//! 插件宿主能力 host.exec：同步运行本地命令并返回 stdout。
//! 仅当插件声明 capability "host.exec" 且 settings.txt 里 plugin_exec=1 时注入。
//! JS 用法：const r = JSON.parse(host.exec("D:\\Everything\\es.exe", JSON.stringify(["-n","8","关键词"])));
//! 返回 JSON 字符串：{ok, code, stdout, stderr}，stdout 上限 64 KiB，超时 2.5 秒杀进程。

use std::{
    io::Read,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const EXEC_TIMEOUT: Duration = Duration::from_millis(2500);
const OUT_LIMIT: usize = 64 * 1024;

pub(super) fn exec_enabled() -> bool {
    // 与 model.rs 相同的 settings.txt kv 读取方式的最小版
    let path = crate::model::config_dir().join("settings.txt");
    std::fs::read_to_string(path)
        .map(|text| {
            text.lines().any(|line| {
                line.split_once('=')
                    .is_some_and(|(k, v)| k.trim() == "plugin_exec" && v.trim() == "1")
            })
        })
        .unwrap_or(false)
}

pub(super) fn host_exec(cmd: String, args_json: String) -> String {
    let args: Vec<String> = serde_json::from_str(&args_json).unwrap_or_default();
    let result = run(&cmd, &args);
    serde_json::json!({
        "ok": result.0 == 0,
        "code": result.0,
        "stdout": result.1,
        "stderr": result.2,
    })
    .to_string()
}

fn run(cmd: &str, args: &[String]) -> (i32, String, String) {
    let mut command = Command::new(cmd);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return (-1, String::new(), e.to_string()),
    };
    let deadline = Instant::now() + EXEC_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = Vec::new();
                let mut err = Vec::new();
                if let Some(mut s) = child.stdout.take() {
                    let _ = s.by_ref().take(OUT_LIMIT as u64).read_to_end(&mut out);
                }
                if let Some(mut s) = child.stderr.take() {
                    let _ = s.by_ref().take(4096).read_to_end(&mut err);
                }
                return (
                    status.code().unwrap_or(-1),
                    String::from_utf8_lossy(&out).into_owned(),
                    String::from_utf8_lossy(&err).into_owned(),
                );
            }
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                return (-2, String::new(), "命令超时".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => return (-1, String::new(), e.to_string()),
        }
    }
}

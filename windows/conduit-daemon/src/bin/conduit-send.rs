#![windows_subsystem = "windows"]

use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            show_in_control_ui(&message);
            ExitCode::FAILURE
        }
    }
}

fn parse_args<I>(args: I) -> Result<(Option<String>, Vec<PathBuf>), String>
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    let mut iter = args.into_iter();
    let mut to: Option<String> = None;
    let mut files = Vec::new();
    while let Some(arg) = iter.next() {
        if arg == "--to" {
            let target = iter
                .next()
                .ok_or_else(|| "Missing target device after --to.".to_string())?
                .to_string_lossy()
                .trim()
                .to_owned();
            if !target.is_empty() {
                to = Some(target);
            }
        } else {
            files.push(PathBuf::from(arg));
        }
    }
    Ok((to, files))
}

fn run() -> Result<(), String> {
    let (to, files) = parse_args(std::env::args_os().skip(1))?;
    let first = files
        .first()
        .cloned()
        .ok_or_else(|| "Explorer did not provide a file or folder to send.".to_string())?;
    let daemon = std::env::current_exe()
        .map_err(|e| format!("Could not locate Conduit: {e}"))?
        .with_file_name("conduit-daemon.exe");
    let mut progress = |_: u64, _: u64| {};
    let mut error = invoke_send_many(&daemon, to.as_deref(), &files, &mut progress).err();

    // Explorer can invoke this helper before the sign-in daemon has finished creating its
    // control pipe. Only that pre-request failure is safe to retry: once the resident daemon has
    // accepted a file path, retrying could create a duplicate on the phone.
    if error.as_deref().is_some_and(is_control_plane_unavailable) {
        let _ = Command::new(&daemon)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        for _ in 0..4 {
            thread::sleep(Duration::from_millis(250));
            match invoke_send_many(&daemon, to.as_deref(), &files, &mut progress) {
                Ok(()) => {
                    error = None;
                    break;
                }
                Err(next) => {
                    if !is_control_plane_unavailable(&next) {
                        error = Some(next);
                        break;
                    }
                    error = Some(next);
                }
            }
        }
    }

    match error {
        None => Ok(()),
        Some(reason) => Err(send_error(&first, &reason)),
    }
}

fn invoke_send_many(
    daemon: &Path,
    to: Option<&str>,
    files: &[PathBuf],
    on_progress: &mut impl FnMut(u64, u64),
) -> Result<(), String> {
    let mut cmd = Command::new(daemon);
    cmd.arg("send");
    if let Some(target) = to {
        cmd.arg("--to").arg(target);
    }
    for path in files {
        cmd.arg(path);
    }
    let mut child = cmd
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start {}: {e}", daemon.display()))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Could not read Conduit send progress.".to_string())?;
    let mut normal_stdout = String::new();
    for line in BufReader::new(stdout).lines() {
        let line = line.map_err(|e| format!("Could not read Conduit send progress: {e}"))?;
        if let Some((transferred, total)) = parse_progress_line(&line) {
            on_progress(transferred, total);
        } else {
            if !normal_stdout.is_empty() {
                normal_stdout.push('\n');
            }
            normal_stdout.push_str(&line);
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Could not wait for {}: {e}", daemon.display()))?;
    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = normal_stdout.trim().to_string();
    let raw = if !stderr.is_empty() { stderr } else { stdout };
    if raw.is_empty() {
        return Err(format!("The send helper exited with {}.", output.status));
    }
    Err(clean_error(&raw))
}

fn parse_progress_line(line: &str) -> Option<(u64, u64)> {
    let rest = line.strip_prefix("PROGRESS ")?;
    let mut fields = rest.split_whitespace();
    let transferred = fields.next()?.parse().ok()?;
    let total = fields.next()?.parse().ok()?;
    (fields.next().is_none()).then_some((transferred, total))
}

fn clean_error(raw: &str) -> String {
    let mut value = raw.trim().to_string();
    if let Some(rest) = value.strip_prefix("Error: ") {
        value = rest.trim().to_string();
    }
    value
}

fn is_control_plane_unavailable(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    error.contains("opening the conduit local control pipe")
        || error.contains("conduit daemon is not accepting local requests")
}

fn send_error(file: &Path, reason: &str) -> String {
    let name = file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.display().to_string());
    format!("Couldn’t send {name}: {reason}")
}

fn show_in_control_ui(message: &str) {
    let Ok(ui) = std::env::current_exe().map(|path| control_ui_path(&path)) else {
        return;
    };
    if !ui.is_file() {
        return;
    }
    let _ = Command::new(ui)
        .arg("--send-error")
        .arg(message)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn control_ui_path(helper: &Path) -> PathBuf {
    // Explorer errors belong in the native desktop, never in a retired frontend
    // or the Share Target host. Do not search arbitrary parent directories.
    helper.with_file_name("conduit-desktop.exe")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_errors_always_target_the_native_sibling() {
        let helper = Path::new(r"C:\Scoop\apps\conduit\current\conduit-send.exe");
        assert_eq!(
            control_ui_path(helper),
            helper.with_file_name("conduit-desktop.exe")
        );
    }

    #[test]
    fn stale_frontends_cannot_override_the_native_shell_target() {
        let dir = std::env::temp_dir().join(format!(
            "conduit-native-shell-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("conduit-nova.exe"), []).unwrap();
        std::fs::write(dir.join("conduit-share-target.exe"), []).unwrap();
        let helper = dir.join("conduit-send.exe");
        assert_eq!(control_ui_path(&helper), dir.join("conduit-desktop.exe"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extracts_the_real_daemon_error_instead_of_a_generic_link_hint() {
        assert_eq!(
            clean_error("Error: phone did not publish the file: Downloads provider refused x\r\n"),
            "phone did not publish the file: Downloads provider refused x"
        );
    }

    #[test]
    fn only_pre_request_control_failures_are_retryable() {
        assert!(is_control_plane_unavailable(
            "opening the Conduit local control pipe: The system cannot find the file specified. (os error 2)"
        ));
        assert!(!is_control_plane_unavailable(
            "the Conduit session ended before the phone confirmed the file"
        ));
        assert!(!is_control_plane_unavailable(
            "phone did not publish the file: no storage"
        ));
    }

    #[test]
    fn progress_lines_are_strict() {
        assert_eq!(parse_progress_line("PROGRESS 512 1024"), Some((512, 1024)));
        assert_eq!(parse_progress_line("PROGRESS 1"), None);
        assert_eq!(parse_progress_line("sent 1 2"), None);
    }
}

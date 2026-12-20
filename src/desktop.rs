//! Friendlier behaviour when pixelift is started from the file manager
//! (double-click, or files dropped onto the exe) instead of a terminal.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;

/// True when pixelift owns its console window, which on Windows means it was
/// started by double-clicking or dropping files on the exe. In a terminal the
/// shell shares the console, so this is false there.
pub fn started_from_explorer() -> bool {
    owns_console() && io::stdin().is_terminal()
}

#[cfg(windows)]
fn owns_console() -> bool {
    unsafe extern "system" {
        fn GetConsoleProcessList(process_list: *mut u32, count: u32) -> u32;
    }
    let mut ids = [0u32; 4];
    // SAFETY: the buffer really holds `ids.len()` entries.
    let attached = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) };
    attached == 1
}

#[cfg(not(windows))]
fn owns_console() -> bool {
    false
}

/// Starts the desktop app (`pixelift-gui`) if it sits next to this exe.
pub fn launch_gui() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let gui = exe.with_file_name(format!("pixelift-gui{}", std::env::consts::EXE_SUFFIX));
    gui.is_file() && std::process::Command::new(gui).spawn().is_ok()
}

/// Keeps the window open so the results can be read.
pub fn pause() {
    print!("\nPress Enter to close...");
    let _ = io::stdout().flush();
    let _ = io::stdin().lock().read_line(&mut String::new());
}

/// Prints `prompt` and reads one trimmed line; `None` at end of input.
pub fn read_line(input: &mut impl BufRead, prompt: &str) -> Option<String> {
    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match input.read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_string()),
    }
}

/// Splits paths dropped into a console window. Windows wraps paths that
/// contain spaces in double quotes and separates several files with spaces.
pub fn split_paths(line: &str) -> Vec<String> {
    let line = line.trim();
    // A single path typed without quotes may contain spaces.
    let whole = line.trim_matches('"');
    if !whole.is_empty() && Path::new(whole).exists() {
        return vec![whole.to_string()];
    }
    let mut paths = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    paths.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        paths.push(current);
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_dropped_paths() {
        assert_eq!(
            split_paths(r#""C:\My Pics\a.png" C:\b.gif   "D:\c d\e.jpg""#),
            vec![r"C:\My Pics\a.png", r"C:\b.gif", r"D:\c d\e.jpg"]
        );
        assert!(split_paths("   ").is_empty());
    }
}

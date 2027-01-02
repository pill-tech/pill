//! The web view that is never shown (`src/offstage.rs`), as the real `WKWebView` it is on a Mac: WebKit compiles its rules,
//! the app's own script draws in it, and the most there may be holds nothing up (`platform::real`).
//!
//! No test harness of its own (`harness = false`): WebKit is the main thread's alone, and Rust's gives every test another.
//! Linux's twin is run among the shell's own tests (`src/downloads/linux.rs`). On a Mac with someone signed in:
//!
//!   node pill/client/app/tools/offstage-frame.mjs /tmp/frame.js
//!   PILL_TEST_OFFSTAGE_FRAME=/tmp/frame.js cargo test --locked --test offstage_macos

#[cfg(not(target_os = "macos"))]
fn main() {}

/// The shell's module itself. What it asks of the rest of the shell is below, and only the app's commands use it.
#[cfg(target_os = "macos")]
#[allow(dead_code, unused_imports, unused_macros)]
#[path = "../src/offstage.rs"]
mod offstage;

#[cfg(target_os = "macos")]
mod notify {
    pub const MAIN: &str = "main";
}

#[cfg(target_os = "macos")]
mod windows {
    pub const POPOUT_GLOB: &str = "pop-*";

    pub fn is_allowed_caller(_label: &str, _url: &tauri::Url, _port: u16) -> bool {
        false
    }
}

#[cfg(target_os = "macos")]
mod script {
    pub fn origin(port: u16) -> String {
        format!("http://127.0.0.1:{port}")
    }
}

#[cfg(target_os = "macos")]
mod files_native {
    /// What `btoa` wrote, read back; the shell's own, with its refusals, has tests where it is.
    pub fn decode_b64(text: &str, most: usize) -> Result<Vec<u8>, String> {
        const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut value = [None; 256];
        LETTERS.iter().zip(0u32..).for_each(|(&letter, v)| value[usize::from(letter)] = Some(v));
        let (mut out, mut held, mut bits) = (Vec::with_capacity(text.len() * 3 / 4), 0u32, 0);
        for letter in text.trim_end_matches('=').bytes() {
            held = held << 6 | value[usize::from(letter)].ok_or("not base64")?;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((held >> bits) as u8);
            }
        }
        if out.len() > most { Err("too large".to_owned()) } else { Ok(out) }
    }
}

#[cfg(target_os = "macos")]
struct Shell {
    workspace: Workspace,
}
#[cfg(target_os = "macos")]
struct Workspace;
#[cfg(target_os = "macos")]
struct Page {
    port: u16,
}
#[cfg(target_os = "macos")]
impl Workspace {
    fn page(&self) -> Option<Page> {
        None
    }
}

#[cfg(target_os = "macos")]
fn main() {
    // Asked for its tests by a runner: it is one, and lists none.
    if std::env::args().any(|arg| arg == "--list") {
        return;
    }
    offstage::platform::real::the_rules_compile_and_the_apps_own_script_draws();
    eprintln!("offstage_macos: passed");
}

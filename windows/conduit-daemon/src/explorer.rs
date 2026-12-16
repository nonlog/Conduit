//! Per-user Explorer context-menu integration.
//!
//! This is deliberately registry-only and non-resident. Explorer starts the tiny GUI-subsystem
//! `conduit-send.exe` helper only when the user invokes the verb; the helper launches the existing
//! `send` CLI without a console, waits for the phone's publication result, then exits.

use anyhow::{Context, Result};
use std::ptr::null;
use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

const VERB_KEY: &str = r"Software\Classes\*\shell\Conduit.SendToPhone";
const COMMAND_KEY: &str = r"Software\Classes\*\shell\Conduit.SendToPhone\command";
const DIR_VERB_KEY: &str = r"Software\Classes\Directory\shell\Conduit.SendToPhone";
const DIR_COMMAND_KEY: &str = r"Software\Classes\Directory\shell\Conduit.SendToPhone\command";
const VERB_LABEL: &str = "Send with Conduit";

pub fn install() -> Result<String> {
    let peers = crate::config_dir()
        .ok()
        .map(|d| crate::pairing::peers(&d))
        .unwrap_or_default();
    install_for_peers(&peers)
}

pub fn sync_for_peers(peers: &[crate::pairing::PairedPeer]) -> Result<bool> {
    if windows_registry::CURRENT_USER.open(VERB_KEY).is_err() {
        return Ok(false);
    }
    install_for_peers(peers)?;
    Ok(true)
}

pub fn install_for_peers(peers: &[crate::pairing::PairedPeer]) -> Result<String> {
    let exe = std::env::current_exe().context("finding the Conduit executable")?;
    let helper = exe.with_file_name("conduit-send.exe");
    if !helper.is_file() {
        anyhow::bail!(
            "{} is missing; build/install conduit-send.exe beside the daemon first",
            helper.display()
        );
    }
    let helper_str = helper.to_string_lossy().into_owned();
    let command = command_for(&helper_str);
    let icon_spec = icon_spec_for(&exe);

    for (verb_key, cmd_key) in [(VERB_KEY, COMMAND_KEY), (DIR_VERB_KEY, DIR_COMMAND_KEY)] {
        if windows_registry::CURRENT_USER.open(verb_key).is_ok() {
            let _ = windows_registry::CURRENT_USER.remove_tree(verb_key);
        }
        let verb = windows_registry::CURRENT_USER
            .create(verb_key)
            .context("creating the Conduit Explorer verb")?;
        verb.set_string("Icon", &icon_spec)?;
        verb.set_string("MultiSelectModel", "Player")?;
        if peers.len() >= 2 {
            verb.set_string("MUIVerb", VERB_LABEL)?;
            verb.set_string("SubCommands", "")?;
            for (idx, peer) in peers.iter().take(8).enumerate() {
                let label = if peer.name.trim().is_empty() {
                    peer.id.chars().take(12).collect::<String>()
                } else {
                    peer.name.trim().to_owned()
                };
                let sub_key = format!("{verb_key}\\shell\\{idx:02}_peer");
                let sub_cmd_key = format!("{sub_key}\\command");
                let sub = windows_registry::CURRENT_USER.create(&sub_key)?;
                sub.set_string("MUIVerb", &label)?;
                sub.set_string("Icon", &icon_spec)?;
                let sub_cmd = format!("\"{helper_str}\" --to \"{}\" \"%1\"", peer.id);
                windows_registry::CURRENT_USER
                    .create(&sub_cmd_key)?
                    .set_string("", &sub_cmd)?;
            }
        } else {
            verb.set_string("", VERB_LABEL)?;
            windows_registry::CURRENT_USER
                .create(cmd_key)?
                .set_string("", &command)?;
        }
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null()) };
    Ok(command)
}

pub fn remove() -> Result<bool> {
    let mut removed = false;
    for key in [VERB_KEY, DIR_VERB_KEY] {
        if windows_registry::CURRENT_USER.open(key).is_ok() {
            windows_registry::CURRENT_USER
                .remove_tree(key)
                .context("removing the Conduit Explorer verb")?;
            removed = true;
        }
    }
    Ok(removed)
}

pub fn status() -> Option<String> {
    windows_registry::CURRENT_USER
        .open(COMMAND_KEY)
        .ok()?
        .get_string("")
        .ok()
}

/// Refreshes only the Explorer icon for an already-installed verb. This is called from the
/// daemon's existing blocked tray window when Windows announces a theme change; it creates no
/// watcher, timer or additional resident worker.
pub fn refresh_icon() -> Result<bool> {
    let exe = std::env::current_exe().context("finding the Conduit executable")?;
    let wanted = icon_spec_for(&exe);
    let mut changed = false;
    for key in [VERB_KEY, DIR_VERB_KEY] {
        let Ok(verb) = windows_registry::CURRENT_USER.open(key) else {
            continue;
        };
        if verb.get_string("Icon").ok().as_deref() != Some(wanted.as_str()) {
            verb.set_string("Icon", &wanted)?;
            changed = true;
        }
    }
    if changed {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null()) };
    }
    Ok(changed)
}

fn themed_icon(exe: &std::path::Path) -> std::path::PathBuf {
    let light = windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .ok()
        // Explorer context menus follow the app theme, not the taskbar/system theme. These two
        // settings may intentionally differ, so using SystemUsesLightTheme makes a black glyph
        // disappear inside a dark Explorer menu.
        .and_then(|key| {
            key.get_u32("AppsUseLightTheme")
                .ok()
                .or_else(|| key.get_u32("SystemUsesLightTheme").ok())
        })
        .unwrap_or(1)
        != 0;
    // Explorer's modern context menu has a smaller visual slot than the taskbar/notification
    // surfaces. Prefer the dedicated filled Fluent asset there so the mark reads at the same
    // apparent size as neighbouring shell commands without changing Conduit's app/tray identity.
    let explorer = exe.with_file_name(if light {
        "conduit-explorer-light.ico"
    } else {
        "conduit-explorer-dark.ico"
    });
    if explorer.is_file() {
        return explorer;
    }
    let themed = exe.with_file_name(if light {
        "conduit-icon-light.ico"
    } else {
        "conduit-icon-dark.ico"
    });
    if themed.is_file() {
        themed
    } else {
        exe.with_file_name("conduit-icon.ico")
    }
}

fn icon_spec_for(exe: &std::path::Path) -> String {
    let icon = themed_icon(exe);
    if icon.is_file() {
        format!("\"{}\",0", icon.to_string_lossy())
    } else {
        format!("\"{}\",0", exe.to_string_lossy())
    }
}

fn command_for(helper: &str) -> String {
    // Windows filenames cannot contain a double quote, so the classic shell `%1` substitution is
    // safe when both executable and file are quoted. Apostrophes are ordinary argv characters and
    // never pass through a scripting language.
    format!("\"{helper}\" \"%1\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_command_is_plain_argv_not_a_script() {
        let command = command_for(r"C:\Apps\Conduit's tools\conduit-send.exe");
        assert!(command.starts_with(r#""C:\Apps\Conduit's tools\conduit-send.exe""#));
        assert!(command.ends_with("\"%1\""));
        assert!(!command.contains("powershell"));
    }

    #[test]
    fn explorer_verb_uses_the_short_product_label() {
        assert_eq!(VERB_LABEL, "Send with Conduit");
    }
}

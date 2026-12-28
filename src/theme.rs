//! Window theme: automatic (the system's), light or dark.
//!
//! The terminal mode uses none of this: its colors are those of the terminal
//! itself.

use crate::language::t;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Theme {
    #[default]
    Automatic,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Automatic, Theme::Light, Theme::Dark];

    pub fn name(self) -> &'static str {
        match self {
            Theme::Automatic => t("Automatic", "Automático"),
            Theme::Light => t("Light", "Claro"),
            Theme::Dark => t("Dark", "Escuro"),
        }
    }

    /// How the theme is written in the settings file.
    pub fn code(self) -> &'static str {
        match self {
            Theme::Automatic => "auto",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    pub fn from_code(code: &str) -> Option<Theme> {
        Theme::ALL.into_iter().find(|t| t.code() == code)
    }
}

/// Is the system using the dark theme? None if there is no way to know.
#[cfg(windows)]
pub fn system_dark() -> Option<bool> {
    use windows_sys::w;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    let mut light = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the texts are zero-terminated and `light` has the stated size.
    let error = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut light).cast(),
            &mut size,
        )
    };
    (error == 0).then_some(light == 0)
}

/// Is the system using the dark theme? None if there is no way to know.
///
/// On Linux the answer comes from the desktop portal (GNOME, KDE and others)
/// or, failing that, from the GNOME settings. It may take a while, so do not
/// call it in the thread that draws the window.
#[cfg(not(windows))]
pub fn system_dark() -> Option<bool> {
    use std::process::{Command, Stdio};

    let ask = |program: &str, args: &[&str]| {
        let output = Command::new(program).args(args).stderr(Stdio::null()).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    };
    let portal = ask(
        "gdbus",
        &[
            "call",
            "--session",
            "--timeout",
            "3",
            "--dest",
            "org.freedesktop.portal.Desktop",
            "--object-path",
            "/org/freedesktop/portal/desktop",
            "--method",
            "org.freedesktop.portal.Settings.Read",
            "org.freedesktop.appearance",
            "color-scheme",
        ],
    );
    portal.and_then(|reply| parse_portal(&reply)).or_else(|| {
        let gnome = ask("gsettings", &["get", "org.gnome.desktop.interface", "color-scheme"])?;
        Some(gnome.contains("dark"))
    })
}

/// The reply looks like `(<<uint32 1>>,)`: 1 is dark, 2 is light and 0 is no
/// preference, which in practice means light.
#[cfg(not(windows))]
fn parse_portal(reply: &str) -> Option<bool> {
    let number = reply.split("uint32 ").nth(1)?;
    let number: String = number.chars().take_while(char::is_ascii_digit).collect();
    Some(number.parse::<u32>().ok()? == 1)
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn understands_the_portal_reply() {
        assert_eq!(parse_portal("(<<uint32 1>>,)\n"), Some(true));
        assert_eq!(parse_portal("(<<uint32 2>>,)"), Some(false));
        assert_eq!(parse_portal("(<uint32 0>,)"), Some(false));
        assert_eq!(parse_portal("erro"), None);
    }
}

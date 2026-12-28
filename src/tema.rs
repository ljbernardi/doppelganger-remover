//! Tema da janela: automático (o do sistema), claro ou escuro.
//!
//! O modo terminal não usa nada disto: ali as cores são as do próprio terminal.

use crate::idioma::t;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tema {
    #[default]
    Automatico,
    Claro,
    Escuro,
}

impl Tema {
    pub const TODOS: [Tema; 3] = [Tema::Automatico, Tema::Claro, Tema::Escuro];

    pub fn nome(self) -> &'static str {
        match self {
            Tema::Automatico => t("Automatic", "Automático"),
            Tema::Claro => t("Light", "Claro"),
            Tema::Escuro => t("Dark", "Escuro"),
        }
    }

    /// Como o tema é gravado no arquivo de configurações.
    pub fn codigo(self) -> &'static str {
        match self {
            Tema::Automatico => "auto",
            Tema::Claro => "light",
            Tema::Escuro => "dark",
        }
    }

    pub fn de_codigo(codigo: &str) -> Option<Tema> {
        Tema::TODOS.into_iter().find(|t| t.codigo() == codigo)
    }
}

/// O sistema está usando o tema escuro? None se não der para saber.
#[cfg(windows)]
pub fn sistema_escuro() -> Option<bool> {
    use windows_sys::w;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    let mut claro = 1u32;
    let mut tamanho = size_of::<u32>() as u32;
    // SAFETY: os textos terminam em zero e `claro` tem o tamanho informado.
    let erro = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut claro).cast(),
            &mut tamanho,
        )
    };
    (erro == 0).then_some(claro == 0)
}

/// O sistema está usando o tema escuro? None se não der para saber.
///
/// No Linux a resposta vem do portal do ambiente gráfico (GNOME, KDE e outros)
/// ou, na falta dele, da configuração do GNOME. Pode demorar, então não chame
/// na thread que desenha a janela.
#[cfg(not(windows))]
pub fn sistema_escuro() -> Option<bool> {
    use std::process::{Command, Stdio};

    let perguntar = |programa: &str, argumentos: &[&str]| {
        let saida = Command::new(programa).args(argumentos).stderr(Stdio::null()).output().ok()?;
        saida.status.success().then(|| String::from_utf8_lossy(&saida.stdout).into_owned())
    };
    let portal = perguntar(
        "gdbus",
        &[
            "call", "--session", "--timeout", "3",
            "--dest", "org.freedesktop.portal.Desktop",
            "--object-path", "/org/freedesktop/portal/desktop",
            "--method", "org.freedesktop.portal.Settings.Read",
            "org.freedesktop.appearance", "color-scheme",
        ],
    );
    portal
        .and_then(|resposta| interpretar_portal(&resposta))
        .or_else(|| {
            let gnome = perguntar("gsettings", &["get", "org.gnome.desktop.interface", "color-scheme"])?;
            Some(gnome.contains("dark"))
        })
}

/// A resposta é como `(<<uint32 1>>,)`: 1 é escuro, 2 é claro e 0, sem
/// preferência, que na prática é o claro.
#[cfg(not(windows))]
fn interpretar_portal(resposta: &str) -> Option<bool> {
    let numero = resposta.split("uint32 ").nth(1)?;
    let numero: String = numero.chars().take_while(char::is_ascii_digit).collect();
    Some(numero.parse::<u32>().ok()? == 1)
}

#[cfg(all(test, not(windows)))]
mod testes {
    use super::*;

    #[test]
    fn entende_a_resposta_do_portal() {
        assert_eq!(interpretar_portal("(<<uint32 1>>,)\n"), Some(true));
        assert_eq!(interpretar_portal("(<<uint32 2>>,)"), Some(false));
        assert_eq!(interpretar_portal("(<uint32 0>,)"), Some(false));
        assert_eq!(interpretar_portal("erro"), None);
    }
}

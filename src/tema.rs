//! Tema da janela: automático (o do sistema), claro ou escuro.
//!
//! A escolha fica gravada em um arquivo pequeno na pasta de configurações do
//! usuário e vale para as próximas aberturas. O modo terminal não usa nada
//! disto: ali as cores são as do próprio terminal.

use std::fs;
use std::path::{Path, PathBuf};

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
            Tema::Automatico => "Automático",
            Tema::Claro => "Claro",
            Tema::Escuro => "Escuro",
        }
    }

    fn codigo(self) -> &'static str {
        match self {
            Tema::Automatico => "automatico",
            Tema::Claro => "claro",
            Tema::Escuro => "escuro",
        }
    }

    /// Lê a escolha gravada. Sem arquivo, ou com texto estranho, é automático.
    pub fn ler(arquivo: &Path) -> Tema {
        let texto = fs::read_to_string(arquivo).unwrap_or_default();
        Tema::TODOS.into_iter().find(|t| t.codigo() == texto.trim()).unwrap_or_default()
    }

    pub fn gravar(self, arquivo: &Path) -> std::io::Result<()> {
        if let Some(pasta) = arquivo.parent() {
            fs::create_dir_all(pasta)?;
        }
        fs::write(arquivo, self.codigo())
    }
}

/// Nome que o programa tinha até a versão 2.1.
const COMANDO_ANTIGO: &str = "duplicados";

/// O tema escolhido, inclusive se foi gravado com o nome antigo do programa.
pub fn salvo() -> Tema {
    configuracoes().map(|base| ler_salvo(&base)).unwrap_or_default()
}

fn ler_salvo(base: &Path) -> Tema {
    let atual = arquivo_em(base, crate::COMANDO);
    if atual.exists() { Tema::ler(&atual) } else { Tema::ler(&arquivo_em(base, COMANDO_ANTIGO)) }
}

/// Onde gravar a escolha.
pub fn arquivo() -> Option<PathBuf> {
    Some(arquivo_em(&configuracoes()?, crate::COMANDO))
}

/// `%APPDATA%\doppel-remover\tema.txt` ou `~/.config/doppel-remover/tema.txt`.
fn arquivo_em(base: &Path, comando: &str) -> PathBuf {
    base.join(comando).join("tema.txt")
}

fn configuracoes() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::home_dir().map(|casa| casa.join(".config")))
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

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn grava_e_le_a_escolha() {
        let pasta = tempfile::tempdir().unwrap();
        let arquivo = pasta.path().join("nova").join("tema.txt");
        assert_eq!(Tema::ler(&arquivo), Tema::Automatico);
        for tema in Tema::TODOS {
            tema.gravar(&arquivo).unwrap();
            assert_eq!(Tema::ler(&arquivo), tema);
        }
        fs::write(&arquivo, "roxo").unwrap();
        assert_eq!(Tema::ler(&arquivo), Tema::Automatico);
    }

    #[test]
    fn aproveita_o_tema_gravado_com_o_nome_antigo() {
        let base = tempfile::tempdir().unwrap();
        assert_eq!(ler_salvo(base.path()), Tema::Automatico);
        Tema::Escuro.gravar(&arquivo_em(base.path(), "duplicados")).unwrap();
        assert_eq!(ler_salvo(base.path()), Tema::Escuro);
        Tema::Claro.gravar(&arquivo_em(base.path(), "doppel-remover")).unwrap();
        assert_eq!(ler_salvo(base.path()), Tema::Claro);
    }

    #[cfg(not(windows))]
    #[test]
    fn entende_a_resposta_do_portal() {
        assert_eq!(interpretar_portal("(<<uint32 1>>,)\n"), Some(true));
        assert_eq!(interpretar_portal("(<<uint32 2>>,)"), Some(false));
        assert_eq!(interpretar_portal("(<uint32 0>,)"), Some(false));
        assert_eq!(interpretar_portal("erro"), None);
    }
}

//! Configurações do programa, gravadas em um arquivo de texto.
//!
//! As duas telas montam o menu de configurações a partir de [`Ajuste`]. Para
//! acrescentar uma opção:
//! 1. crie o campo em [`Configuracoes`], com leitura e gravação;
//! 2. crie o item em [`Ajuste`] e responda por ele nos métodos abaixo.
//!
//! Não é preciso mexer no desenho da janela nem no do terminal.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::idioma::{self, t, Idioma};
use crate::tema::Tema;

/// Nomes de pasta usados até hoje, do mais novo para o mais antigo. Até a versão
/// 2.2 havia só o tema, em um arquivo próprio.
const PASTAS_DO_TEMA: [&str; 2] = [crate::COMANDO, "duplicados"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Configuracoes {
    pub idioma: Idioma,
    pub tema: Tema,
    /// Linhas que esta versão não conhece. São devolvidas ao gravar, para uma
    /// versão antiga não apagar as opções de uma mais nova.
    outras: Vec<String>,
    /// None: não grava (nos testes e se o sistema não disser onde gravar).
    arquivo: Option<PathBuf>,
}

/// Item do menu de configurações.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ajuste {
    Idioma,
    Tema,
}

impl Ajuste {
    pub const TODOS: [Ajuste; 2] = [Ajuste::Idioma, Ajuste::Tema];

    pub fn titulo(self) -> &'static str {
        match self {
            Ajuste::Idioma => t("Language", "Idioma"),
            Ajuste::Tema => t("Window theme", "Tema da janela"),
        }
    }

    /// Nomes das escolhas possíveis.
    pub fn opcoes(self) -> Vec<&'static str> {
        match self {
            Ajuste::Idioma => Idioma::TODOS.map(Idioma::nome).to_vec(),
            Ajuste::Tema => Tema::TODOS.map(Tema::nome).to_vec(),
        }
    }
}

impl Configuracoes {
    /// Lê as configurações da pessoa e passa a usar o idioma escolhido.
    pub fn carregar() -> Configuracoes {
        let config = pasta_do_usuario().map(|base| Self::ler(&base)).unwrap_or_default();
        idioma::usar(config.idioma);
        config
    }

    /// `base` é a pasta de configurações do usuário. Arquivo ausente ou valor
    /// desconhecido vira o padrão.
    pub fn ler(base: &Path) -> Configuracoes {
        let arquivo = base.join(crate::COMANDO).join("settings.txt");
        let texto = fs::read_to_string(&arquivo).unwrap_or_default();
        let mut config = Configuracoes { arquivo: Some(arquivo), ..Default::default() };
        let mut tema = None;
        for linha in texto.lines() {
            let (chave, valor) = linha.split_once('=').unwrap_or((linha, ""));
            let valor = valor.trim();
            match chave.trim() {
                "language" => {
                    let achado = Idioma::TODOS.into_iter().find(|i| i.codigo() == valor);
                    config.idioma = achado.unwrap_or_default();
                }
                "theme" => tema = Some(Tema::de_codigo(valor).unwrap_or_default()),
                "" => {}
                _ => config.outras.push(linha.to_string()),
            }
        }
        config.tema = tema.or_else(|| tema_antigo(base)).unwrap_or_default();
        config
    }

    fn gravar(&self) -> io::Result<()> {
        let Some(arquivo) = &self.arquivo else { return Ok(()) };
        if let Some(pasta) = arquivo.parent() {
            fs::create_dir_all(pasta)?;
        }
        let mut texto =
            format!("language = {}\ntheme = {}\n", self.idioma.codigo(), self.tema.codigo());
        for linha in &self.outras {
            texto.push_str(linha);
            texto.push('\n');
        }
        fs::write(arquivo, texto)
    }

    /// Posição da escolha atual em [`Ajuste::opcoes`].
    pub fn escolhida(&self, ajuste: Ajuste) -> usize {
        let posicao = match ajuste {
            Ajuste::Idioma => Idioma::TODOS.iter().position(|i| *i == self.idioma),
            Ajuste::Tema => Tema::TODOS.iter().position(|t| *t == self.tema),
        };
        posicao.unwrap_or(0)
    }

    /// Muda uma opção, já valendo, e grava.
    pub fn escolher(&mut self, ajuste: Ajuste, opcao: usize) -> io::Result<()> {
        match ajuste {
            Ajuste::Idioma => {
                self.idioma = Idioma::TODOS[opcao];
                idioma::usar(self.idioma);
            }
            Ajuste::Tema => self.tema = Tema::TODOS[opcao],
        }
        self.gravar()
    }
}

/// `%APPDATA%` no Windows, `~/.config` no Linux.
fn pasta_do_usuario() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(PathBuf::from);
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|casa| casa.join(".config")))
}

/// Tema gravado por uma versão até a 2.2.
fn tema_antigo(base: &Path) -> Option<Tema> {
    PASTAS_DO_TEMA.iter().find_map(|pasta| {
        let texto = fs::read_to_string(base.join(pasta).join("tema.txt")).ok()?;
        match texto.trim() {
            "claro" => Some(Tema::Claro),
            "escuro" => Some(Tema::Escuro),
            _ => Some(Tema::Automatico),
        }
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    fn escrever(base: &Path, nome: &str, texto: &str) {
        let arquivo = base.join(nome);
        fs::create_dir_all(arquivo.parent().unwrap()).unwrap();
        fs::write(arquivo, texto).unwrap();
    }

    #[test]
    fn sem_arquivo_vale_ingles_e_tema_automatico() {
        let base = tempfile::tempdir().unwrap();
        let config = Configuracoes::ler(base.path());
        assert_eq!((config.idioma, config.tema), (Idioma::Ingles, Tema::Automatico));
    }

    #[test]
    fn grava_e_le_cada_opcao() {
        let base = tempfile::tempdir().unwrap();
        for ajuste in Ajuste::TODOS {
            for opcao in (0..ajuste.opcoes().len()).rev() {
                let mut config = Configuracoes::ler(base.path());
                config.escolher(ajuste, opcao).unwrap();
                assert_eq!(Configuracoes::ler(base.path()), config);
                assert_eq!(config.escolhida(ajuste), opcao);
            }
        }
    }

    #[test]
    fn valor_estranho_vira_padrao_e_opcao_desconhecida_e_mantida() {
        let base = tempfile::tempdir().unwrap();
        let nome = "doppel-remover/settings.txt";
        escrever(base.path(), nome, "language = xx\nfuture = 1\ntheme=dark\n");
        let mut config = Configuracoes::ler(base.path());
        assert_eq!((config.idioma, config.tema), (Idioma::Ingles, Tema::Escuro));
        config.escolher(Ajuste::Idioma, 1).unwrap();
        let texto = fs::read_to_string(base.path().join(nome)).unwrap();
        assert_eq!(texto, "language = pt-BR\ntheme = dark\nfuture = 1\n");
    }

    #[test]
    fn aproveita_o_tema_das_versoes_antigas() {
        let base = tempfile::tempdir().unwrap();
        escrever(base.path(), "duplicados/tema.txt", "escuro");
        assert_eq!(Configuracoes::ler(base.path()).tema, Tema::Escuro);
        escrever(base.path(), "doppel-remover/tema.txt", "claro");
        assert_eq!(Configuracoes::ler(base.path()).tema, Tema::Claro);
        escrever(base.path(), "doppel-remover/settings.txt", "theme = auto\n");
        assert_eq!(Configuracoes::ler(base.path()).tema, Tema::Automatico);
    }
}

//! Estado do programa, igual para a janela e para o terminal.
//!
//! As duas telas só desenham o que está aqui e chamam estes métodos. Assim as
//! regras (o que pode ser marcado, quando pedir confirmação) ficam num lugar só.
//!
//! Busca e exclusão rodam em outra thread, para a tela não congelar. O
//! resultado volta por um canal, recolhido em [`Sessao::atualizar`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::abertura;
use crate::config::{Ajuste, Configuracoes};
use crate::exclusao;
use crate::idioma::{t, tf, BIN};
use crate::motor::{self, Arquivo, Erro, Fica, Grupo, Opcoes, PastaVazia, Progresso, Resultado};
use crate::texto::{contar, decimal, milhar, tamanho};

/// Trabalho em andamento na outra thread.
struct Tarefa {
    cancelar: Arc<AtomicBool>,
    progresso: Arc<Mutex<Progresso>>,
    chegada: Receiver<Fim>,
}

/// O que a outra thread devolve ao terminar.
enum Fim {
    Busca(Result<Resultado, Erro>, f32),
    Exclusao(Exclusao),
}

/// Arquivos a apagar de um grupo e os que ficam nele.
struct Plano {
    grupo: usize,
    apagar: Vec<(usize, Arquivo)>,
    ficam: Vec<Arquivo>,
}

#[derive(Default)]
struct Exclusao {
    /// (grupo, posição no grupo, bytes liberados)
    apagados: Vec<(usize, usize, u64)>,
    /// Posições das pastas vazias removidas.
    pastas: Vec<usize>,
    falhas: Vec<(PathBuf, String)>,
    cancelada: bool,
}

/// Pergunta de sim ou não que a tela precisa mostrar.
pub struct Pergunta {
    pub texto: String,
    acao: Acao,
}

enum Acao {
    Buscar(PathBuf),
    Abrir(PathBuf),
    Apagar,
}

/// Uma linha da lista. As pastas vazias, se houver, vêm antes dos grupos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Linha {
    /// Cabeçalho das pastas vazias.
    Pastas,
    Pasta(usize),
    /// Cabeçalho de um grupo de arquivos iguais.
    Grupo(usize),
    Arquivo(usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Marca {
    Vazia,
    Parcial,
    Cheia,
}

pub struct Sessao {
    /// Texto do campo "Pasta".
    pub pasta: String,
    /// Caminho exato, para pastas cujo nome não pode ser escrito como texto.
    pasta_exata: Option<PathBuf>,
    pub opcoes: Opcoes,
    pub lixeira: bool,
    pub config: Configuracoes,
    pub grupos: Vec<Grupo>,
    pub pastas_vazias: Vec<PastaVazia>,
    /// A última busca incluiu pastas vazias? Só então as telas mostram a caixa
    /// que marca todas.
    pub buscou_pastas: bool,
    /// Na tela: mostra as pastas vazias ou só o cabeçalho delas?
    pub pastas_abertas: bool,
    pub avisos: Vec<(PathBuf, String)>,
    /// A tela deve abrir a lista de avisos?
    pub mostrar_avisos: bool,
    pub situacao: String,
    pub pergunta: Option<Pergunta>,
    tarefa: Option<Tarefa>,
}

impl Sessao {
    pub fn nova(pasta: Option<PathBuf>, config: Configuracoes) -> Sessao {
        let mut sessao = Sessao {
            pasta: String::new(),
            pasta_exata: None,
            opcoes: Opcoes::default(),
            lixeira: true,
            config,
            grupos: Vec::new(),
            pastas_vazias: Vec::new(),
            buscou_pastas: false,
            pastas_abertas: true,
            avisos: Vec::new(),
            mostrar_avisos: false,
            situacao: t("Choose a folder and search.", "Escolha uma pasta e mande procurar.").into(),
            pergunta: None,
            tarefa: None,
        };
        if let Some(pasta) = pasta {
            sessao.definir_pasta(std::path::absolute(&pasta).unwrap_or(pasta));
            sessao.pedir_busca();
        }
        sessao
    }

    pub fn definir_pasta(&mut self, pasta: PathBuf) {
        self.pasta = pasta.to_string_lossy().into_owned();
        self.pasta_exata = Some(pasta);
    }

    /// Interpreta o que está no campo "Pasta".
    pub fn caminho(&self) -> PathBuf {
        if let Some(exata) = &self.pasta_exata {
            if exata.to_string_lossy() == self.pasta {
                return exata.clone();
            }
        }
        let texto = self.pasta.trim().trim_matches('"');
        // "~" é a pasta do usuário; "C:" sozinho seria a pasta atual de C:.
        if let (Some(resto), Some(casa)) = (texto.strip_prefix('~'), std::env::home_dir()) {
            if resto.is_empty() || resto.starts_with(['/', '\\']) {
                return casa.join(resto.trim_start_matches(['/', '\\']));
            }
        }
        if cfg!(windows) && texto.len() == 2 && texto.ends_with(':') {
            return PathBuf::from(format!("{texto}\\"));
        }
        PathBuf::from(texto)
    }

    pub fn ocupada(&self) -> bool {
        self.tarefa.is_some()
    }

    /// Muda uma opção do menu de configurações.
    pub fn configurar(&mut self, ajuste: Ajuste, opcao: usize) {
        self.situacao = match self.config.escolher(ajuste, opcao) {
            Ok(()) => t("Settings saved.", "Configurações salvas.").into(),
            Err(erro) => tf!(
                "The change is active, but could not be saved: {erro}",
                "A mudança já vale, mas não foi possível gravá-la: {erro}"
            ),
        };
    }

    // ------------------------------------------------------------- marcação

    pub fn linhas(&self) -> Vec<Linha> {
        let mut linhas = Vec::new();
        if !self.pastas_vazias.is_empty() {
            linhas.push(Linha::Pastas);
            if self.pastas_abertas {
                linhas.extend((0..self.pastas_vazias.len()).map(Linha::Pasta));
            }
        }
        for (g, grupo) in self.grupos.iter().enumerate() {
            linhas.push(Linha::Grupo(g));
            if grupo.aberto {
                linhas.extend((0..grupo.arquivos.len()).map(|a| Linha::Arquivo(g, a)));
            }
        }
        linhas
    }

    pub fn marca(&self, linha: Linha) -> Marca {
        match linha {
            Linha::Pastas => match self.pastas_marcadas() {
                0 => Marca::Vazia,
                n if n == self.pastas_vazias.len() => Marca::Cheia,
                _ => Marca::Parcial,
            },
            Linha::Pasta(p) if self.pastas_vazias[p].marcada => Marca::Cheia,
            Linha::Pasta(_) => Marca::Vazia,
            Linha::Arquivo(g, a) if self.grupos[g].marcados[a] => Marca::Cheia,
            Linha::Arquivo(..) => Marca::Vazia,
            Linha::Grupo(g) => match self.grupos[g].total_marcados() {
                0 => Marca::Vazia,
                n if n + 1 == self.grupos[g].arquivos.len() => Marca::Cheia,
                _ => Marca::Parcial,
            },
        }
    }

    /// Clique em uma caixa. No cabeçalho, vale para o grupo.
    pub fn alternar(&mut self, linha: Linha) {
        if self.ocupada() {
            return;
        }
        match linha {
            Linha::Pastas => {
                // Diferente dos arquivos, aqui podem ser marcadas todas.
                let marcar = self.marca(linha) != Marca::Cheia;
                self.pastas_vazias.iter_mut().for_each(|p| p.marcada = marcar);
            }
            Linha::Pasta(p) => self.pastas_vazias[p].marcada ^= true,
            Linha::Grupo(g) if self.grupos[g].total_marcados() > 0 => {
                self.grupos[g].desmarcar_todos();
            }
            Linha::Grupo(g) => self.grupos[g].marcar_todos(Fica::Original),
            Linha::Arquivo(g, a) => {
                if !self.grupos[g].alternar(a) {
                    self.situacao = t(
                        "One file in each group must stay. To delete this one, clear another file \
                         in the same group first.",
                        "Um arquivo de cada grupo precisa ficar. Para apagar este, desmarque outro \
                         do mesmo grupo antes.",
                    )
                    .into();
                    return;
                }
            }
        }
        self.resumir_marcados();
    }

    /// Abre ou fecha um grupo (ou as pastas vazias) e devolve o cabeçalho dele.
    pub fn dobrar(&mut self, linha: Linha) -> Linha {
        match linha {
            Linha::Pastas | Linha::Pasta(_) => {
                self.pastas_abertas ^= true;
                Linha::Pastas
            }
            Linha::Grupo(g) | Linha::Arquivo(g, _) => {
                self.grupos[g].aberto ^= true;
                Linha::Grupo(g)
            }
        }
    }

    /// Marca todos os arquivos de todos os grupos, menos um de cada. Não mexe
    /// nas pastas vazias.
    pub fn marcar_todos(&mut self, fica: Fica) {
        if self.ocupada() || self.grupos.is_empty() {
            return;
        }
        self.grupos.iter_mut().for_each(|grupo| grupo.marcar_todos(fica));
        let qual = match fica {
            Fica::Original => t("original", "original"),
            Fica::MaisAntigo => t("oldest", "mais antigo"),
        };
        let (n, bytes) = self.marcados();
        let arquivos = contar(
            n,
            t("file selected", "arquivo marcado"),
            t("files selected", "arquivos marcados"),
        );
        let bytes = tamanho(bytes);
        let grupos = contar(self.grupos.len(), t("group", "grupo"), t("groups", "grupos"));
        self.situacao = tf!(
            "{arquivos} ({bytes}), in {grupos}. The {qual} in each group was left out.",
            "{arquivos} ({bytes}), em {grupos}. Ficou de fora o {qual} de cada grupo."
        );
    }

    pub fn desmarcar_todos(&mut self) {
        if !self.ocupada() {
            self.grupos.iter_mut().for_each(Grupo::desmarcar_todos);
            self.pastas_vazias.iter_mut().for_each(|p| p.marcada = false);
            self.resumir_marcados();
        }
    }

    /// Quantos arquivos estão marcados e quantos bytes somam.
    pub fn marcados(&self) -> (usize, u64) {
        self.grupos.iter().fold((0, 0), |(n, bytes), grupo| {
            let marcados = grupo.total_marcados();
            (n + marcados, bytes + marcados as u64 * grupo.tamanho())
        })
    }

    pub fn pastas_marcadas(&self) -> usize {
        self.pastas_vazias.iter().filter(|p| p.marcada).count()
    }

    /// "8 files (1.3 MB) and 2 empty folders". None se nada estiver marcado.
    pub fn resumo_dos_marcados(&self) -> Option<String> {
        let (n, bytes) = self.marcados();
        let arquivos = contar(n, t("file", "arquivo"), t("files", "arquivos"));
        let arquivos = format!("{arquivos} ({})", tamanho(bytes));
        let pastas = pastas_vazias(self.pastas_marcadas());
        match (n, self.pastas_marcadas()) {
            (0, 0) => None,
            (_, 0) => Some(arquivos),
            (0, _) => Some(pastas),
            _ => Some(tf!("{arquivos} and {pastas}", "{arquivos} e {pastas}")),
        }
    }

    fn resumir_marcados(&mut self) {
        self.situacao = match self.resumo_dos_marcados() {
            Some(resumo) => tf!("To delete: {resumo}.", "Para apagar: {resumo}."),
            None => t("Nothing selected.", "Nada marcado.").into(),
        };
    }

    /// Texto da coluna Observação.
    pub fn observacao(&self, g: usize, a: usize) -> String {
        let grupo = &self.grupos[g];
        let mut texto = String::new();
        if a == 0 {
            let motivo = grupo.motivo.texto();
            texto = tf!("Suggested: {motivo}", "Sugerido: {motivo}");
        } else if a == grupo.mais_antigo {
            texto = t("Oldest", "Mais antigo").into();
        }
        let links = grupo.arquivos[a].links;
        if links > 1 {
            if !texto.is_empty() {
                texto.push_str("; ");
            }
            texto.push_str(&format!("{links} hardlinks"));
        }
        texto
    }

    pub fn titulo_das_pastas(&self) -> String {
        pastas_vazias(self.pastas_vazias.len())
    }

    /// Texto da coluna Observação de uma pasta vazia.
    pub fn observacao_da_pasta(&self, p: usize) -> String {
        match self.pastas_vazias[p].subpastas {
            0 => String::new(),
            n => {
                let dentro = contar(
                    n,
                    t("empty subfolder", "subpasta vazia"),
                    t("empty subfolders", "subpastas vazias"),
                );
                tf!("Contains {dentro}", "Contém {dentro}")
            }
        }
    }

    pub fn titulo_do_grupo(&self, g: usize) -> String {
        let grupo = &self.grupos[g];
        let (n, bytes) = (grupo.arquivos.len(), tamanho(grupo.desperdicio()));
        tf!("{n} identical files, {bytes} to free", "{n} arquivos iguais, {bytes} a liberar")
    }

    // ---------------------------------------------------------------- ações

    /// Começa a busca, ou antes pergunta se a pasta for de sistema.
    pub fn pedir_busca(&mut self) {
        if self.ocupada() {
            return;
        }
        let pasta = self.caminho();
        if self.pasta.trim().is_empty() || !pasta.is_dir() {
            self.situacao = t("That folder does not exist. Choose another.", "Essa pasta não existe. Escolha outra.")
                .into();
        } else if exclusao::pasta_de_sistema(&pasta) {
            self.pergunta = Some(Pergunta {
                texto: t(
                    "This folder contains system files or installed programs. Copies are often \
                     needed there, and deleting them can make something stop working.\n\n\
                     Search it anyway?",
                    "Esta pasta contém arquivos do sistema ou de programas instalados. Ali é comum \
                     haver cópias necessárias, e apagá-las pode fazer algo parar de funcionar.\n\n\
                     Quer procurar mesmo assim?",
                )
                .into(),
                acao: Acao::Buscar(pasta),
            });
        } else {
            self.buscar(pasta);
        }
    }

    /// Mostra a confirmação antes de apagar os marcados.
    pub fn pedir_exclusao(&mut self) {
        if self.ocupada() {
            return;
        }
        let Some(quantos) = self.resumo_dos_marcados() else { return };
        let mut marcados = self
            .grupos
            .iter()
            .flat_map(|g| g.arquivos.iter().zip(&g.marcados))
            .filter(|(_, marcado)| **marcado)
            .map(|(arquivo, _)| &arquivo.caminho)
            .chain(self.pastas_vazias.iter().filter(|p| p.marcada).map(|p| &p.caminho))
            .peekable();
        let sem_lixeira = marcados.peek().is_some_and(|c| exclusao::sem_lixeira(c));
        let mut texto = if self.lixeira {
            tf!("Move {quantos} to the {BIN}?", "Mandar {quantos} para a Lixeira?")
        } else {
            tf!(
                "PERMANENTLY delete {quantos}?\n\nNothing goes to the {BIN} and this cannot be \
                 undone.",
                "Apagar {quantos} DEFINITIVAMENTE?\n\nNada vai para a Lixeira e não há como \
                 desfazer."
            )
        };
        if self.lixeira && sem_lixeira {
            texto.push_str(t(
                "\n\nThis folder is on a USB drive or on the network, where Windows usually has no \
                 Recycle Bin. If so, nothing is deleted and the items are listed in the warnings.",
                "\n\nEsta pasta está em um pendrive ou na rede, onde o Windows costuma não ter \
                 Lixeira. Nesse caso nada é apagado e os itens aparecem nos avisos.",
            ));
        }
        if marcados.any(|caminho| exclusao::sincronizado(caminho)) {
            texto.push_str(t(
                "\n\nSome items are in a OneDrive folder. Deleting them here also deletes them from \
                 the cloud and from the other devices linked to the account.",
                "\n\nHá itens em uma pasta do OneDrive. Apagar aqui apaga também na nuvem e nos \
                 outros aparelhos ligados à conta.",
            ));
        }
        if self.marcados().0 > 0 {
            texto.push_str(t(
                "\n\nAt least one file in each group stays in place.",
                "\n\nPelo menos um arquivo de cada grupo continua no lugar.",
            ));
        }
        if self.pastas_marcadas() > 0 {
            texto.push_str(t(
                "\n\nEach folder is only removed if it is still empty.",
                "\n\nCada pasta só é removida se ainda estiver vazia.",
            ));
        }
        self.pergunta = Some(Pergunta { texto, acao: Acao::Apagar });
    }

    pub fn responder(&mut self, sim: bool) {
        let Some(pergunta) = self.pergunta.take() else { return };
        match pergunta.acao {
            _ if !sim => {}
            Acao::Buscar(pasta) => self.buscar(pasta),
            Acao::Abrir(caminho) => self.abrir_agora(&caminho),
            Acao::Apagar => self.apagar(),
        }
    }

    pub fn cancelar(&mut self) {
        if let Some(tarefa) = &self.tarefa {
            tarefa.cancelar.store(true, Ordering::Relaxed);
        }
    }

    /// Abre uma pasta no gerenciador de arquivos ou um arquivo no programa padrão, para conferir antes de apagar. Se
    /// abrir puder executar algo, pergunta antes.
    pub fn abrir(&mut self, linha: Linha) {
        let (g, a) = match linha {
            Linha::Arquivo(g, a) => (g, a),
            Linha::Pasta(p) => {
                let caminho = self.pastas_vazias[p].caminho.clone();
                return self.informar_abertura(&caminho, abertura::abrir_pasta(&caminho));
            }
            Linha::Pastas | Linha::Grupo(_) => return,
        };
        let caminho = self.grupos[g].arquivos[a].caminho.clone();
        if abertura::pode_executar(&caminho) {
            let texto = abertura::pergunta(&caminho);
            self.pergunta = Some(Pergunta { texto, acao: Acao::Abrir(caminho) });
        } else {
            self.abrir_agora(&caminho);
        }
    }

    pub fn abrir_site_do_autor(&mut self) {
        let site = Path::new(crate::SITE_DO_AUTOR);
        self.informar_abertura(site, abertura::abrir(site));
    }

    fn abrir_agora(&mut self, caminho: &Path) {
        self.informar_abertura(caminho, abertura::abrir(caminho));
    }

    fn informar_abertura(&mut self, caminho: &Path, resultado: Result<(), String>) {
        self.situacao = match resultado {
            Ok(()) => {
                let caminho = caminho.to_string_lossy();
                tf!("Opening {caminho}…", "Abrindo {caminho}…")
            }
            Err(erro) => erro,
        };
    }

    // -------------------------------------------------- trabalho em paralelo

    fn iniciar(&mut self, trabalho: impl FnOnce(&AtomicBool, &Mutex<Progresso>) -> Fim + Send + 'static) {
        let (envio, chegada) = channel();
        let cancelar = Arc::new(AtomicBool::new(false));
        let progresso = Arc::new(Mutex::new(Progresso::default()));
        self.tarefa = Some(Tarefa {
            cancelar: cancelar.clone(),
            progresso: progresso.clone(),
            chegada,
        });
        std::thread::spawn(move || {
            // Se a tela já fechou não há quem receba, e tudo bem.
            let _ = envio.send(trabalho(&cancelar, &progresso));
        });
    }

    fn buscar(&mut self, pasta: PathBuf) {
        self.grupos.clear();
        self.pastas_vazias.clear();
        self.buscou_pastas = self.opcoes.pastas_vazias;
        self.avisos.clear();
        self.mostrar_avisos = false;
        let opcoes = self.opcoes;
        self.iniciar(move |cancelar, progresso| {
            let inicio = Instant::now();
            let resultado = motor::procurar(&pasta, opcoes, cancelar, &|p| {
                *progresso.lock().unwrap() = p;
            });
            Fim::Busca(resultado, inicio.elapsed().as_secs_f32())
        });
    }

    fn apagar(&mut self) {
        let planos: Vec<Plano> = self
            .grupos
            .iter()
            .enumerate()
            .filter(|(_, grupo)| grupo.total_marcados() > 0)
            .map(|(g, grupo)| {
                let (apagar, ficam): (Vec<_>, Vec<_>) =
                    grupo.arquivos.iter().cloned().enumerate().partition(|(a, _)| grupo.marcados[*a]);
                Plano { grupo: g, apagar, ficam: ficam.into_iter().map(|(_, a)| a).collect() }
            })
            .collect();
        let marcadas = self.pastas_vazias.iter().cloned().enumerate().filter(|(_, p)| p.marcada);
        let pastas: Vec<(usize, PastaVazia)> = marcadas.collect();
        self.avisos.clear();
        let lixeira = self.lixeira;
        self.iniciar(move |cancelar, progresso| {
            Fim::Exclusao(executar(planos, pastas, lixeira, cancelar, progresso))
        });
    }

    /// Recolhe o resultado, se já chegou. As telas chamam isto várias vezes por
    /// segundo enquanto [`Sessao::ocupada`].
    pub fn atualizar(&mut self) {
        let Some(tarefa) = &self.tarefa else { return };
        match tarefa.chegada.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Fim::Busca(resultado, segundos)) => self.receber_busca(resultado, segundos),
            Ok(Fim::Exclusao(exclusao)) => self.receber_exclusao(exclusao),
            // A thread morreu sem responder. Não deveria acontecer, mas a tela
            // precisa voltar a funcionar.
            Err(TryRecvError::Disconnected) => {
                self.grupos.clear();
                self.pastas_vazias.clear();
                self.situacao = t(
                    "The operation stopped because of an internal error. Search again.",
                    "A operação parou por um erro interno. Procure de novo.",
                )
                .into();
            }
        }
        self.tarefa = None;
    }

    fn receber_busca(&mut self, resultado: Result<Resultado, Erro>, segundos: f32) {
        let resultado = match resultado {
            Ok(resultado) => resultado,
            Err(Erro::Cancelado) => {
                self.situacao = t("Search cancelled.", "Busca cancelada.").into();
                return;
            }
            Err(erro) => {
                self.situacao = tf!("Could not read the folder: {erro}.", "Não foi possível ler a pasta: {erro}.");
                return;
            }
        };
        self.grupos = resultado.grupos;
        self.pastas_vazias = resultado.pastas_vazias;
        self.pastas_abertas = true;
        self.avisos = resultado.avisos;
        let mut texto = if self.grupos.is_empty() {
            t("No duplicates found.", "Nenhum duplicado encontrado.").to_string()
        } else {
            let copias: usize = self.grupos.iter().map(|g| g.arquivos.len() - 1).sum();
            let bytes = tamanho(self.grupos.iter().map(Grupo::desperdicio).sum());
            let grupos = contar(
                self.grupos.len(),
                t("group of duplicates", "grupo de duplicados"),
                t("groups of duplicates", "grupos de duplicados"),
            );
            let copias = contar(
                copias,
                t("extra copy", "cópia a mais"),
                t("extra copies", "cópias a mais"),
            );
            format!("{grupos}, {copias}, {bytes}.")
        };
        if self.buscou_pastas {
            texto.push_str(&match self.pastas_vazias.len() {
                0 => t(" No empty folders.", " Nenhuma pasta vazia.").to_string(),
                _ => format!(" {}.", self.titulo_das_pastas()),
            });
        }
        let segundos = decimal(segundos.into());
        let total = contar(
            resultado.total as usize,
            t("file checked", "arquivo verificado"),
            t("files checked", "arquivos verificados"),
        );
        texto.push_str(&tf!(" {total} in {segundos} s", " {total} em {segundos} s"));
        if resultado.ocultos_ignorados > 0 {
            let ocultos = resultado.ocultos_ignorados as usize;
            texto.push_str("; ");
            texto.push_str(&contar(
                ocultos,
                t("hidden item skipped", "item oculto ignorado"),
                t("hidden items skipped", "itens ocultos ignorados"),
            ));
        }
        if resultado.so_na_nuvem > 0 {
            texto.push_str("; ");
            texto.push_str(&milhar(resultado.so_na_nuvem as u64));
            texto.push_str(t(
                " only in the cloud, not compared (see the warnings)",
                " só na nuvem, não comparados (veja os avisos)",
            ));
        }
        self.situacao = texto + ".";
    }

    fn receber_exclusao(&mut self, exclusao: Exclusao) {
        let mut por_grupo: HashMap<usize, Vec<usize>> = HashMap::new();
        for (g, posicao, _) in &exclusao.apagados {
            por_grupo.entry(*g).or_default().push(*posicao);
        }
        for (g, posicoes) in por_grupo {
            self.grupos[g].retirar(&posicoes);
        }
        self.grupos.retain(|g| g.arquivos.len() > 1);
        let removidas: HashSet<usize> = exclusao.pastas.iter().copied().collect();
        let mut posicoes = 0..;
        self.pastas_vazias.retain(|_| !removidas.contains(&posicoes.next().unwrap()));

        let bytes = exclusao.apagados.iter().map(|x| x.2).sum();
        let n = exclusao.apagados.len();
        let mut texto = String::new();
        if n > 0 || exclusao.pastas.is_empty() {
            let arquivos = contar(
                n,
                t("file deleted", "arquivo apagado"),
                t("files deleted", "arquivos apagados"),
            );
            texto = format!("{arquivos} ({}).", tamanho(bytes));
        }
        if !exclusao.pastas.is_empty() {
            let pastas = contar(
                exclusao.pastas.len(),
                t("folder removed", "pasta removida"),
                t("folders removed", "pastas removidas"),
            );
            texto = format!("{texto} {pastas}.").trim_start().to_string();
        }
        if exclusao.cancelada {
            texto.push_str(t(" The rest was cancelled.", " O restante foi cancelado."));
        }
        if !exclusao.falhas.is_empty() {
            let falhas = contar(
                exclusao.falhas.len(),
                t("item was not deleted", "item não foi apagado"),
                t("items were not deleted", "itens não foram apagados"),
            );
            texto.push_str(&tf!(" {falhas}, see the warnings.", " {falhas}, veja os avisos."));
            self.mostrar_avisos = true;
        }
        self.avisos = exclusao.falhas;
        self.situacao = texto;
    }

    /// Texto e fração (0 a 1) do andamento. Fração None: total desconhecido.
    pub fn andamento(&self) -> Option<(String, Option<f32>)> {
        let tarefa = self.tarefa.as_ref()?;
        if tarefa.cancelar.load(Ordering::Relaxed) {
            return Some((t("Cancelling…", "Cancelando…").into(), None));
        }
        let fracao = |feito: u64, total: u64| Some(feito as f32 / total.max(1) as f32);
        let progresso = *tarefa.progresso.lock().unwrap();
        Some(match progresso {
            Progresso::Comecando => (t("Starting…", "Começando…").into(), None),
            Progresso::Listando { arquivos } => {
                let n = milhar(arquivos);
                (tf!("Listing: {n} files…", "Listando: {n} arquivos…"), None)
            }
            Progresso::Separando { feito, total } => (
                tf!(
                    "Picking candidates: {} of {}…",
                    "Separando candidatos: {} de {}…",
                    milhar(feito),
                    milhar(total)
                ),
                fracao(feito, total),
            ),
            Progresso::Lendo { feito, total } => (
                tf!(
                    "Reading full content: {} of {}…",
                    "Lendo o conteúdo completo: {} de {}…",
                    tamanho(feito),
                    tamanho(total)
                ),
                fracao(feito, total),
            ),
            Progresso::Apagando { feito, total } => (
                tf!(
                    "Checking and deleting: {} of {}…",
                    "Conferindo e apagando: {} de {}…",
                    milhar(feito),
                    milhar(total)
                ),
                fracao(feito, total),
            ),
        })
    }
}

fn pastas_vazias(n: usize) -> String {
    contar(n, t("empty folder", "pasta vazia"), t("empty folders", "pastas vazias"))
}

/// Apaga o que foi planejado, um item por vez. Roda na outra thread.
fn executar(
    planos: Vec<Plano>,
    pastas: Vec<(usize, PastaVazia)>,
    lixeira: bool,
    cancelar: &AtomicBool,
    progresso: &Mutex<Progresso>,
) -> Exclusao {
    let remover: fn(&Path) -> Result<(), Erro> =
        if lixeira { exclusao::para_lixeira } else { exclusao::definitivo };
    let total = planos.iter().map(|p| p.apagar.len()).sum::<usize>() as u64 + pastas.len() as u64;
    let mut feito = 0;
    let mut saida = Exclusao::default();
    for plano in planos {
        for (posicao, arquivo) in plano.apagar {
            *progresso.lock().unwrap() = Progresso::Apagando { feito, total };
            let tentativa = if cancelar.load(Ordering::Relaxed) {
                Err(Erro::Cancelado)
            } else {
                exclusao::apagar(&arquivo, &plano.ficam, cancelar, remover)
            };
            match tentativa {
                Ok(()) => {
                    // Com hardlinks, o conteúdo continua no disco por outro nome.
                    let liberado = if arquivo.links == 1 { arquivo.tamanho } else { 0 };
                    saida.apagados.push((plano.grupo, posicao, liberado));
                }
                Err(Erro::Cancelado) => {
                    saida.cancelada = true;
                    return saida;
                }
                Err(erro) => saida.falhas.push((arquivo.caminho, erro.to_string())),
            }
            feito += 1;
        }
    }
    for (posicao, pasta) in pastas {
        *progresso.lock().unwrap() = Progresso::Apagando { feito, total };
        if cancelar.load(Ordering::Relaxed) {
            saida.cancelada = true;
            return saida;
        }
        match exclusao::apagar_pasta(&pasta, lixeira) {
            Ok(()) => saida.pastas.push(posicao),
            Err(erro) => saida.falhas.push((pasta.caminho, erro.to_string())),
        }
        feito += 1;
    }
    saida
}

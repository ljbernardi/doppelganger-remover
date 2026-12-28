//! Textos em inglês (padrão) e português.
//!
//! As duas versões de cada texto ficam lado a lado no código, em [`t`] para
//! textos fixos e em `tf!` para textos com valores. Assim o compilador garante
//! que nenhuma tradução falte, e quem muda um texto vê o outro.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Idioma {
    #[default]
    Ingles,
    Portugues,
}

impl Idioma {
    pub const TODOS: [Idioma; 2] = [Idioma::Ingles, Idioma::Portugues];

    /// O nome aparece sempre no próprio idioma, para quem não entende o atual.
    pub fn nome(self) -> &'static str {
        match self {
            Idioma::Ingles => "English",
            Idioma::Portugues => "Português (Brasil)",
        }
    }

    /// Como o idioma é gravado no arquivo de configurações.
    pub fn codigo(self) -> &'static str {
        match self {
            Idioma::Ingles => "en",
            Idioma::Portugues => "pt-BR",
        }
    }
}

pub use guardado::{atual, usar};

/// Texto fixo no idioma atual.
pub fn t(ingles: &'static str, portugues: &'static str) -> &'static str {
    match atual() {
        Idioma::Ingles => ingles,
        Idioma::Portugues => portugues,
    }
}

/// Como `format!`, com um modelo para cada idioma: `tf!("{n} of {m}", "{n} de {m}")`.
macro_rules! tf {
    ($ingles:literal, $portugues:literal $(, $($valor:tt)*)?) => {
        match $crate::idioma::atual() {
            $crate::idioma::Idioma::Ingles => format!($ingles $(, $($valor)*)?),
            $crate::idioma::Idioma::Portugues => format!($portugues $(, $($valor)*)?),
        }
    };
}
pub(crate) use tf;

/// Nome da Lixeira em inglês, que muda conforme o sistema.
pub const BIN: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };

/// O idioma vale para o programa inteiro, inclusive para as outras threads.
#[cfg(not(test))]
mod guardado {
    use super::Idioma;
    use std::sync::atomic::{AtomicBool, Ordering};

    static PORTUGUES: AtomicBool = AtomicBool::new(false);

    pub fn atual() -> Idioma {
        if PORTUGUES.load(Ordering::Relaxed) { Idioma::Portugues } else { Idioma::Ingles }
    }

    pub fn usar(idioma: Idioma) {
        PORTUGUES.store(idioma == Idioma::Portugues, Ordering::Relaxed);
    }
}

/// Nos testes, que rodam ao mesmo tempo, cada thread tem o seu.
#[cfg(test)]
mod guardado {
    use super::Idioma;
    use std::cell::Cell;

    thread_local!(static IDIOMA: Cell<Idioma> = const { Cell::new(Idioma::Ingles) });

    pub fn atual() -> Idioma {
        IDIOMA.get()
    }

    pub fn usar(idioma: Idioma) {
        IDIOMA.set(idioma);
    }
}

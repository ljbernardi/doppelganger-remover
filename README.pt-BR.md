# <img src="resources/icon.png" width="48" align="top" alt=""> Doppelganger Remover

[English](README.md) | **Português**

Procura arquivos de conteúdo idêntico em uma pasta e nas subpastas, mostra os
grupos em uma lista com caixas de marcar e apaga os que você escolher. Também
encontra e remove pastas vazias. Funciona no Windows e no Linux, com janela ou
dentro do terminal.

![Janela com grupos de duplicados e miniaturas](docs/window.pt-BR.png)

## Começar

Baixe o programa na [versão mais recente](https://github.com/ljbernardi/doppelganger-remover/releases/latest):
`doppel-remover-windows.zip` ou `doppel-remover-linux.tar.gz`. É um arquivo só, que não
precisa de instalação. Extraia, abra o `doppel-remover.exe` (Windows) ou o
`doppel-remover` (Linux), escolha uma pasta e clique em Procurar.

O `.exe` não é assinado, então o Windows pode mostrar "O Windows protegeu o computador"
na primeira vez. Clique em "Mais informações" e depois em "Executar assim mesmo". Para
compilar por conta própria, siga [o guia de compilação](BUILD.pt-BR.md).

```
doppel-remover                    abre a janela
doppel-remover --cli              abre no terminal, com teclado e mouse
doppel-remover [--cli] PASTA      já começa procurando na pasta
```

O uso completo está no [manual de operação](MANUAL.pt-BR.md).

O programa abre em inglês. Para mudar, clique em **Settings** e escolha
**Português (Brasil)** em Language. No terminal, use a tecla `c`.

## O que ele garante

- Dois arquivos só são duplicados se o conteúdo inteiro for igual, conferido por
  SHA-256 do arquivo completo.
- Nunca é possível marcar todos os arquivos de um grupo.
- Antes de apagar cada arquivo, ele é comparado byte a byte com um que vai
  ficar. Se algo mudou desde a busca, ele não é apagado.
- Uma pasta só é tratada como vazia se não tiver nenhum arquivo, nem oculto, e
  isso é conferido de novo na hora de remover.
- A exclusão vai para a Lixeira, a menos que você desligue a opção.

## Código

| Arquivo | Função |
|---|---|
| `src/main.rs` | lê as opções e escolhe a tela |
| `src/engine.rs` | encontra os duplicados e as pastas vazias |
| `src/choice.rs` | decide qual arquivo de cada grupo fica |
| `src/deletion.rs` | apaga com segurança |
| `src/session.rs` | estado e regras comuns às duas telas |
| `src/window.rs` | janela, com [egui](https://github.com/emilk/egui) |
| `src/terminal.rs` | modo `--cli`, com [ratatui](https://ratatui.rs) |
| `src/thumbnail.rs` | lê e reduz as imagens em segundo plano |
| `src/config.rs` | configurações gravadas e o menu delas |
| `src/language.rs` | textos em inglês e português |
| `src/theme.rs` | tema claro ou escuro da janela |
| `src/opening.rs` | abre arquivos, com cuidado extra para programas |
| `src/console.rs` | diferenças do Windows para mensagens e terminal |
| `src/crash.rs` | mostra e grava em arquivo os erros fatais |
| `src/format.rs` | números e datas no formato de cada idioma |
| `src/*tests.rs` | testes automáticos (`cargo test`) |

`engine`, `choice` e `deletion` não conhecem as telas. As telas só desenham o que
está em `session`, então uma regra nova entra em um lugar só.

## Autor

[Lucas José Bernardi](https://carreira.bernardi.inf.br/)

## Licença

[MIT](LICENSE). As licenças das bibliotecas usadas estão em
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

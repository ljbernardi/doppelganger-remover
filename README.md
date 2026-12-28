# Doppelganger Remover

Procura arquivos de conteúdo idêntico em uma pasta e nas subpastas, mostra os
grupos em uma lista com caixas de marcar e apaga os que você escolher. Também
encontra e remove pastas vazias. Funciona no Windows e no Linux, com janela ou
dentro do terminal.

![Janela com grupos de duplicados e miniaturas](docs/janela.png)

## Começar

Abra o `doppel-remover.exe` (Windows) ou o `doppel-remover` (Linux), escolha uma
pasta e clique em Procurar. Não precisa instalar nada.

```
doppel-remover                    abre a janela
doppel-remover --cli              abre no terminal, com teclado e mouse
doppel-remover [--cli] PASTA      já começa procurando na pasta
```

O uso completo está no [manual de operação](MANUAL.md). Para gerar o programa a
partir do código, veja [como compilar](COMPILAR.md).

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
| `src/motor.rs` | encontra os duplicados e as pastas vazias |
| `src/escolha.rs` | decide qual arquivo de cada grupo fica |
| `src/exclusao.rs` | apaga com segurança |
| `src/sessao.rs` | estado e regras comuns às duas telas |
| `src/janela.rs` | janela, com [egui](https://github.com/emilk/egui) |
| `src/terminal.rs` | modo `--cli`, com [ratatui](https://ratatui.rs) |
| `src/miniatura.rs` | lê e reduz as imagens em segundo plano |
| `src/tema.rs` | tema claro ou escuro da janela |
| `src/abertura.rs` | abre arquivos, com cuidado extra para programas |
| `src/console.rs` | diferenças do Windows para mensagens e terminal |
| `src/falha.rs` | mostra e grava em arquivo os erros fatais |
| `src/texto.rs` | números e datas em formato brasileiro |
| `src/testes*.rs` | testes automáticos (`cargo test`) |

`motor`, `escolha` e `exclusao` não conhecem as telas. As telas só desenham o que
está em `sessao`, então uma regra nova entra em um lugar só.

## Licença

[MIT](LICENSE).

# Doppelganger Remover

**English** | [Português](README.pt-BR.md)

Finds files with identical content in a folder and its subfolders, shows them in
groups with checkboxes and deletes the ones you choose. It also finds and removes
empty folders. Runs on Windows and Linux, in a window or inside the terminal.

![Window with groups of duplicates and thumbnails](docs/window.png)

## Getting started

Build the program by following [the build guide](BUILD.md). The result is a single
file that needs no installation. Open `doppel-remover.exe` (Windows) or
`doppel-remover` (Linux), choose a folder and click Search.

```
doppel-remover                    opens the window
doppel-remover --cli              opens in the terminal, with keyboard and mouse
doppel-remover [--cli] FOLDER     starts searching the folder right away
```

Everything else is in the [user manual](MANUAL.md).

The program is in English by default and also speaks Portuguese. Click **Settings**
to change the language, or press `c` in the terminal.

## What it guarantees

- Two files are only duplicates if their whole content is identical, checked with the
  SHA-256 of the complete file.
- It is never possible to select every file in a group.
- Before each file is deleted, it is compared byte by byte with one that will stay. If
  anything changed since the search, it is not deleted.
- A folder is only treated as empty if it has no files at all, not even hidden ones,
  and this is checked again when it is removed.
- Deleted items go to the Recycle Bin (or Trash) unless you turn that off.

## Code

| File | Purpose |
|---|---|
| `src/main.rs` | reads the options and picks the interface |
| `src/motor.rs` | finds the duplicates and the empty folders |
| `src/escolha.rs` | decides which file in each group stays |
| `src/exclusao.rs` | deletes safely |
| `src/sessao.rs` | state and rules shared by both interfaces |
| `src/janela.rs` | window, with [egui](https://github.com/emilk/egui) |
| `src/terminal.rs` | `--cli` mode, with [ratatui](https://ratatui.rs) |
| `src/miniatura.rs` | reads and shrinks images in the background |
| `src/config.rs` | saved settings and their menu |
| `src/idioma.rs` | English and Portuguese texts |
| `src/tema.rs` | light or dark window theme |
| `src/abertura.rs` | opens files, with extra care for programs |
| `src/console.rs` | Windows differences for messages and terminal |
| `src/falha.rs` | shows fatal errors and saves them to a file |
| `src/texto.rs` | numbers and dates in each language's format |
| `src/testes*.rs` | automated tests (`cargo test`) |

`motor`, `escolha` and `exclusao` know nothing about the interfaces, which only draw
what is in `sessao`, so a new rule goes in one place. Names and comments in the code
are in Portuguese.

## Author

[Lucas José Bernardi](https://carreira.bernardi.inf.br/)

## License

[MIT](LICENSE). The licenses of the libraries it uses are in
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

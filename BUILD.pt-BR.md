# Como compilar o Doppelganger Remover

[English](BUILD.md) | **Português**

O resultado é um programa só, que pode ser copiado para outro computador do mesmo
sistema. A primeira compilação baixa as bibliotecas da internet e demora alguns
minutos. As seguintes são bem mais rápidas.

É preciso o Rust 1.95 ou mais novo. Se já tem uma versão antiga, rode
`rustup update`.

## Gerar o .exe no Windows

1. Baixe o instalador do Rust em <https://rustup.rs> e abra. Se ele avisar que
   faltam as ferramentas do Visual Studio (C++), aceite a instalação que ele
   oferece. O Rust precisa delas para montar o `.exe`. Se preferir instalar à
   parte, elas se chamam "Build Tools para Visual Studio", com o item
   "Desenvolvimento para desktop com C++" marcado.
2. Feche e abra de novo o PowerShell, para ele reconhecer o comando `cargo`.
3. Entre na pasta do código (a que tem o `Cargo.toml`) e compile:

   ```powershell
   cd C:\caminho\para\doppelganger-remover
   cargo build --release
   ```

4. O programa fica em `target\release\doppel-remover.exe`.

O `.exe` não é assinado, então o Windows pode mostrar "O Windows protegeu o
computador" na primeira vez em que ele for aberto em outra máquina. Clique em
"Mais informações" e em "Executar assim mesmo".

## Compilar no Linux

1. Instale um compilador C, que o Rust usa para montar o programa:

   ```sh
   sudo apt install build-essential curl      # Ubuntu, Debian, Mint
   sudo dnf install gcc curl                  # Fedora
   sudo pacman -S base-devel curl             # Arch
   ```

2. Instale o Rust e carregue o comando `cargo` no terminal atual:

   ```sh
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   . "$HOME/.cargo/env"
   ```

3. Entre na pasta do código e compile:

   ```sh
   cd /caminho/para/doppelganger-remover
   cargo build --release
   ```

4. O programa fica em `target/release/doppel-remover`. Para usar de qualquer pasta:

   ```sh
   mkdir -p ~/.local/bin
   cp target/release/doppel-remover ~/.local/bin/
   ```

Para ele aparecer no menu de aplicativos:

```sh
mkdir -p ~/.local/share/applications ~/.local/share/icons
cp resources/icon.png ~/.local/share/icons/doppel-remover.png
cat > ~/.local/share/applications/doppel-remover.desktop <<FIM
[Desktop Entry]
Type=Application
Name=Doppelganger Remover
Exec=$HOME/.local/bin/doppel-remover
Icon=$HOME/.local/share/icons/doppel-remover.png
Categories=Utility;
FIM
```

O programa compilado em uma distribuição pode não abrir em outra mais antiga. Se
for distribuir, compile na mais antiga que quer atender.

## Gerar o .exe a partir do Linux

```sh
sudo apt install gcc-mingw-w64-x86-64      # compilador de recursos (ícone)
pip install ziglang cargo-zigbuild
rustup target add x86_64-pc-windows-gnu
cargo zigbuild --release --target x86_64-pc-windows-gnu
python3 tools/check-exe.py target/x86_64-pc-windows-gnu/release/doppel-remover.exe
```

O resultado fica em `target/x86_64-pc-windows-gnu/release/doppel-remover.exe`. Só
distribua se o `check-exe.py` aprovar.

Não troque o `cargo zigbuild` por `cargo build` aqui. O montador do MinGW (GNU ld
2.41, o do Ubuntu) grava ajustes de endereço errados neste programa, e o `.exe`
cai ao abrir no Windows com o código 0xC0000005, sem mensagem. No Wine o defeito
não aparece. Quem compila no próprio Windows, pelo
caminho do começo deste guia, não usa esse montador.

## Rodar os testes

```sh
cargo test
```

Os testes usam só pastas temporárias e não tocam nos seus arquivos.

## Licenças das bibliotecas

O programa leva junto o código das bibliotecas, então os avisos de licença delas
precisam acompanhar as cópias que você distribuir. Se mudar as dependências, refaça o
arquivo:

```sh
python3 tools/third-party-licenses.py > THIRD-PARTY-LICENSES.txt
```

## Publicar uma versão

O GitHub compila e publica as versões sozinho, com
[esta automação](.github/workflows/release.yml):

1. Mude `version` no `Cargo.toml` e rode `cargo build`, que atualiza o `Cargo.lock`.
2. Em `.github/release-notes.md`, atualize a parte "What's new in X.Y.Z".
3. Envie para a `main` e espere o sinal verde na página Actions. Nesse ponto o programa
   foi testado e compilado, mas não publicado.
4. Na página Actions, abra "Build and release", clique em "Run workflow", marque "Publish
   the version in Cargo.toml" e confirme. Enviar uma tag como `v2.4.0` tem o mesmo efeito.

A versão só sai se os testes passarem no Linux e no Windows, o `check-exe.py` aprovar o
`.exe` e ele abrir no Windows sem cair. Uma versão que já existe não é alterada: para
corrigir algo, publique uma nova.

## Problemas comuns

- `linker 'link.exe' not found` (Windows): faltam as ferramentas de C++ do passo 1.
- `linker 'cc' not found` (Linux): falta o compilador C do passo 1.
- `requires rustc 1.95`: rode `rustup update`.
- Aviso ".exe without icon or manifest": o compilador de recursos do Windows não
  foi encontrado. O programa funciona, só fica sem ícone.

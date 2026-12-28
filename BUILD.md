# Building Doppelganger Remover

**English** | [Português](BUILD.pt-BR.md)

The result is a single program that can be copied to another computer with the same
system. The first build downloads the libraries from the internet and takes a few
minutes. The next ones are much faster.

You need Rust 1.95 or newer. If you already have an older version, run `rustup update`.

## Building the .exe on Windows

1. Download the Rust installer from <https://rustup.rs> and open it. If it says the Visual
   Studio (C++) tools are missing, accept the installation it offers. Rust needs them to
   link the `.exe`. To install them separately, look for "Build Tools for Visual Studio"
   and select "Desktop development with C++".
2. Close and reopen PowerShell so that it finds the `cargo` command.
3. Go to the source folder (the one with `Cargo.toml`) and build:

   ```powershell
   cd C:\path\to\doppelganger-remover
   cargo build --release
   ```

4. The program is in `target\release\doppel-remover.exe`.

The `.exe` is not signed, so Windows may show "Windows protected your PC" the first time
it is opened on another machine. Click "More info" and then "Run anyway".

## Building on Linux

1. Install a C compiler, which Rust uses to link the program:

   ```sh
   sudo apt install build-essential curl      # Ubuntu, Debian, Mint
   sudo dnf install gcc curl                  # Fedora
   sudo pacman -S base-devel curl             # Arch
   ```

2. Install Rust and load the `cargo` command in the current terminal:

   ```sh
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   . "$HOME/.cargo/env"
   ```

3. Go to the source folder and build:

   ```sh
   cd /path/to/doppelganger-remover
   cargo build --release
   ```

4. The program is in `target/release/doppel-remover`. To use it from any folder:

   ```sh
   mkdir -p ~/.local/bin
   cp target/release/doppel-remover ~/.local/bin/
   ```

To add it to the applications menu:

```sh
mkdir -p ~/.local/share/applications ~/.local/share/icons
cp resources/icon.png ~/.local/share/icons/doppel-remover.png
cat > ~/.local/share/applications/doppel-remover.desktop <<END
[Desktop Entry]
Type=Application
Name=Doppelganger Remover
Exec=$HOME/.local/bin/doppel-remover
Icon=$HOME/.local/share/icons/doppel-remover.png
Categories=Utility;
END
```

A program built on one distribution may not open on an older one. If you are going to
distribute it, build on the oldest one you want to support.

## Building the .exe from Linux

```sh
sudo apt install gcc-mingw-w64-x86-64      # resource compiler (icon)
pip install ziglang cargo-zigbuild
rustup target add x86_64-pc-windows-gnu
cargo zigbuild --release --target x86_64-pc-windows-gnu
python3 tools/check-exe.py target/x86_64-pc-windows-gnu/release/doppel-remover.exe
```

The result is in `target/x86_64-pc-windows-gnu/release/doppel-remover.exe`. Only
distribute it if `check-exe.py` approves it.

Do not replace `cargo zigbuild` with `cargo build` here. The MinGW linker (GNU ld 2.41,
the one in Ubuntu) writes wrong address relocations for this program, and the `.exe`
crashes on startup on Windows with code 0xC0000005 and no message. The defect does not
show in Wine. Building on Windows itself, as described at the start of this guide, does
not use that linker.

## Running the tests

```sh
cargo test
```

The tests only use temporary folders and do not touch your files.

## Library licenses

The program includes the code of its libraries, so their license notices must go with
any copy you distribute. If you change the dependencies, regenerate the file:

```sh
python3 tools/third-party-licenses.py > THIRD-PARTY-LICENSES.txt
```

## Publishing a version

GitHub builds and publishes the releases by itself, with
[this workflow](.github/workflows/release.yml):

1. Change `version` in `Cargo.toml` and run `cargo build`, which updates `Cargo.lock`.
2. In `.github/release-notes.md`, update the "What's new in X.Y.Z" section.
3. Push to `main` and wait for the green check on the Actions page. At this point the
   program has been tested and built, but not published.
4. On the Actions page, open "Build and release", click "Run workflow", check "Publish the
   version in Cargo.toml" and confirm. Pushing a tag such as `v2.4.0` has the same effect.

The release only comes out if the tests pass on Linux and Windows, `check-exe.py` accepts
the `.exe` and it opens on Windows without crashing. A release that already exists is not
changed: to fix something, publish a new version.

## Troubleshooting

- `linker 'link.exe' not found` (Windows): the C++ tools from step 1 are missing.
- `linker 'cc' not found` (Linux): the C compiler from step 1 is missing.
- `requires rustc 1.95`: run `rustup update`.
- Warning ".exe without icon or manifest": the Windows resource compiler was not found.
  The program works, it just has no icon.

# Doppelganger Remover: user manual

**English** | [Português](MANUAL.pt-BR.md)

Author: [Lucas José Bernardi](https://carreira.bernardi.inf.br/)

## Opening the program

On Windows, double-click `doppel-remover.exe`. The first time, "Windows protected your
PC" may appear, because the program is not signed: click "More info" and then "Run
anyway".

On Linux, run `./doppel-remover` in the program's folder. If you get a permission
error, first run `chmod +x doppel-remover`.

The command is called `doppel-remover` on both systems. Up to version 2.1 it was
`duplicados`: if you copied that file to another folder or created a shortcut, replace
it with the new one.

## Step by step in the window

1. Click **Browse…** or type the path in the Folder field.
2. Click **Search**. Subfolders are included. **Cancel** stops the search at any time.
3. Select what you want to delete, one by one or with **Select all except**.
4. Click the delete button and confirm.

Identical files appear in groups, starting with the ones that free the most space. The
arrow expands and collapses a group. The checkbox on the group row selects the copies
and leaves out the suggested file. With the keyboard, the arrows move in the list and
the space bar selects.

### Select all

The two buttons apply to every group at once, including those not visible on the
screen. They differ in which file is left out:

- **the oldest**: keeps the file with the oldest date, whatever its name. If the dates
  tie, keeps the one with the original name.
- **the original**: keeps the file whose name has no copy mark. If the names do not
  decide, keeps the oldest.

The difference shows when the copy has an earlier date than the original. In the group
below, "the oldest" keeps `photo (1).jpg` and "the original" keeps `photo.jpg`.

| File | Modified |
|---|---|
| photo.jpg | 2023-11-15 |
| photo (1).jpg | 2023-11-14 |

The Note column shows both: "Suggested" is the original, with the reason, and "Oldest"
appears when that is a different file. After selecting all you can still change the
checkboxes by hand. The program only refuses to select a whole group: to delete the
file that was left, clear another one in the same group first.

### Empty folders

Turn on **Find empty folders** before clicking Search. The folders found appear at the
top of the list, each with its checkbox, and the **Select all empty folders** checkbox
appears above the buttons. Without that option, none of this is shown.

A folder counts as empty when it has no files, not even in its subfolders. If it only
contains other empty folders, it appears once, at the highest level, with the number of
subfolders in the Note column. Removing the top one also removes those inside it.

These do not count as empty:

- the folder you chose for the search;
- folders with a hidden file, such as `desktop.ini`, even if Explorer shows nothing in
  them;
- folders with a 0-byte file, a link, an item you have no permission to read or an item
  that is only in the cloud.

Here you can select all of them. The "Select all except" buttons apply only to files,
and **Clear all** clears both. Before removing a folder, the program checks again that
it is empty. If it is not, it stays in place and is listed in the warnings. Folders that
become empty after you delete duplicates appear in the next search.

### Settings

The **Settings** button, at the top right, opens the menu with:

- **Language**: English or Português (Brasil). It also changes the format of dates and
  numbers.
- **Window theme**: Automatic, Light or Dark. Automatic follows the operating system.
  The terminal mode uses the terminal's own colors.

Changes take effect immediately, in the window and in `--cli`, and are saved in
`%APPDATA%\doppel-remover\settings.txt` on Windows and
`~/.config/doppel-remover/settings.txt` on Linux. The theme chosen in earlier versions
is kept.

### Thumbnails

Images show a thumbnail next to the name. Rest the mouse on it to see it larger. The
formats are JPG, PNG, GIF, WebP, BMP, TIFF and ICO. HEIC (iPhone), RAW and SVG files are
searched normally, but have no thumbnail. A "?" means the image is damaged or too large.

### Opening a file

The **Open** link on each row opens the file in the system's default program, or the
folder in the file manager. Double-clicking the row does the same.

Opening a program or script means running it. For that reason only common documents,
images, audio, video and archives open directly. For any other type, the program asks
first. If in doubt, answer "No".

### Options

- **Include hidden files and folders**: off by default, which skips hidden items and
  those whose name starts with a dot. The number skipped appears when the search ends.
- **Include empty files**: off by default, because every empty file is identical to any
  other.
- **Find empty folders**: off by default.
- **Move to the Recycle Bin** (Trash on Linux): on by default. When off, deletion is
  permanent.

The search options apply the next time you click Search.

## Terminal mode (--cli)

```
doppel-remover --cli
doppel-remover --cli FOLDER
```

![Terminal mode](docs/terminal.png)

On Linux it runs in the terminal it was started from. On Windows it opens a terminal
window of its own.

Without a folder in the command, it starts on the folder screen. Type the path or go
into the folders with the arrows and Enter (or with the mouse), then press F5 to search.

| Key | Action |
|---|---|
| Arrows, PgUp, PgDn, Home, End | move in the list |
| Space | select or clear |
| Enter | expand or collapse the group |
| F3 or t | select all except the oldest |
| F4 or g | select all except the original |
| F7 or m | select all empty folders, if they were searched for |
| F6 or n | clear all |
| F9 or Del | delete the selected items |
| o | open the file or folder |
| v | view the image larger |
| F2 or p | choose the folder |
| F5 or r | search |
| F8 or l | turn the Recycle Bin on or off |
| h, z | include hidden, include empty files |
| e | find empty folders |
| c | settings |
| a | see the warnings |
| Esc | cancel the work in progress |
| F1 or ? | help |
| F10 or q | quit |

With the mouse, click the `[ ]` box to select, the `-` or `+` to collapse or expand the
group, `[open]`, the options at the top and the buttons at the bottom. The wheel scrolls
the list. If your terminal uses some F key for something else, use the letter.

In terminals with 120 columns or more, the selected image appears on the right, drawn
with colored blocks. It is enough to recognize the photo, not to see details, and it
needs a terminal with 24-bit color. In narrow terminals, use the v key.

## How the program decides

**What is a duplicate.** Files whose whole content is identical. That includes metadata
stored inside the file, such as EXIF in photos and ID3 in music: two photos that look
the same but have different EXIF are not listed. Names and dates do not need to match,
because they almost always change between copies.

**What is a copy mark in the name.** Endings such as `(1)`, `- Copy`, `- Copia`,
`(cópia)`, and beginnings such as `Copy of`. Endings such as `_1` only count when the
file without that ending is in the same group, because many legitimate names end in a
number. `Movie (1999)` is not treated as a copy.

**What is older.** The modification date decides and, if it ties, the creation date.
Modification comes first because a copy usually keeps the original's modification date,
while Windows gives it a new creation date. Differences of up to 2 seconds in
modification count as a tie, because USB drives round the time.

**What is left out.** Symbolic links, recycle bins and the system's virtual folders. Hard
links (two names for the same file) count as one file. OneDrive files that are only in
the cloud are not downloaded: the program counts them and lists them in the warnings.

## Warnings

The **Warnings** button appears when an item could not be read, compared or deleted, with
the reason. No item listed there was deleted. Common causes:

- *permission denied*: the file belongs to another user or to the system;
- *changed after the scan*: someone changed the file; search again;
- *not moved to the Recycle Bin*: on Windows, USB drives and network folders usually have
  no Recycle Bin. To delete there, turn off "Move to the Recycle Bin", knowing that it
  cannot be undone.

## Precautions

Avoid system folders and folders of installed programs, where copies are often needed.
The program asks before searching them. If a shortcut or another program points to a
deleted file, it will no longer find it.

Some programs create empty folders on purpose and expect to find them. In folders of
programs, games or projects, check before selecting all.

In OneDrive, deleting a file on the computer also deletes it from the cloud and from the
other devices linked to the account. The program reminds you of this when it asks for
confirmation. To also compare files that are only in the cloud, right-click the folder in
Explorer, choose "Always keep on this device", wait for the download and search again.

## Troubleshooting

- **The program closed with an error.** It shows a message and saves the details in
  `doppel-remover-error.txt`, in the program's folder. If it cannot write there, it uses
  the temporary folder (`%TEMP%` on Windows). The message shows the path.
- **The window does not open.** It needs OpenGL, which may be missing on virtual machines
  or remote access. Use `doppel-remover --cli`.
- **Browse… does nothing on Linux.** The system's folder picker is missing
  (`xdg-desktop-portal` or `zenity`). Type the path in the field.
- **Small squares instead of letters.** The window lacks the letters of some languages,
  such as Chinese and Japanese. The file is handled normally.

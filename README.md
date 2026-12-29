# Text editor

Plain text editor. Part of [Leven OS](https://github.com/Leven-OS).

![Editor](docs/screenshot.png)

## What it does
- Tabs, find and replace, go to line
- Keeps unsaved text when closed, brings back closed tabs
- Encodings and line endings; warns when the file changed on disk

## Layout
| Folder | Contents |
|---|---|
| `qml/` | window, tabs, search |
| `src/` | text canvas, input, accessibility |
| `core/` | Rust: document, encodings, journal of unsaved text, safe writing |

Translations are in `translations/` folders; texts in code are English.

## Depends on
[design](https://github.com/Leven-OS/design) (elements and colours), [platform](https://github.com/Leven-OS/platform) (build recipes).

## Install
Ubuntu 26.04. Download `leven-editor` from [Releases](https://github.com/Leven-OS/editor/releases) and `leven-design` from [design](https://github.com/Leven-OS/design/releases), then:

```bash
sudo apt install ./leven-design_*.deb ./leven-editor_*.deb
```

Flatpak: yes: it works on documents, with access to your files.

```bash
flatpak install ./leven-editor.flatpak
```

## Build and test
Ubuntu 26.04 with Qt 6 and KF6.

```bash
cmake -S . -B build -G Ninja && ninja -C build && ctest --test-dir build
```
The shared parts are downloaded from Leven-OS. To use local copies, add `-DPARTS=<folder with design and platform>`.
Click tests that need the whole system are in [leven](https://github.com/Leven-OS/leven).

## Before you change it
Look and behaviour: [9. Design language of the apps](https://github.com/Leven-OS/docs/blob/main/docs/specification/09-app-language.md). Shared elements belong to `design`, no private copies here.
No data loss: writing and the journal are covered by tests, keep it so.

Licence: GPL-3.0-or-later.

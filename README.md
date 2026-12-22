# NeoUnikey

A clean Rust rewrite of **UniKeyNT 4.6 RC2** (Vietnamese Input Method Editor for Windows).

## Overview

NeoUnikey faithfully reproduces UniKeyNT's core typing state machine, character-set tables, macro system, RTF converter, INI configuration, low-level Windows hooks, system tray integration, and Win32 dialogs using Rust (`edition = 2024`) and [`windows-sys`](https://crates.io/crates/windows-sys) bindings on Windows.

### Modules

| File | Description |
| --- | --- |
| `src/tables.rs` | Bit-exact Vietnamese symbol tables, vowel/consonant sequences, validity pairs, built-in keymaps, charset tables, and autocomplete quirk app list extracted from `UniKeyNT.exe`. |
| `src/charsets.rs` | Decoders and encoders for Unicode (UTF-16LE), Composite Unicode, UTF-8 / X-UTF-8, NCR Dec/Hex, Unicode C String, Windows-1258, VIQR, TCVN3 (ABC), VPS, VISCII, BK HCM 1/2, Vietware F/X, VNI-Win, VNI-Mac, and atomic file conversion. |
| `src/input_method.rs` | Telex, Simple Telex, VNI, VIQR, Microsoft VI, and user-defined `keymap.txt` parser/writer. |
| `src/macro_table.rs` | Unicode (UTF-8, optional BOM) `ukmacro.txt` loader/saver with case-insensitive lookup and auto-upcase matching. |
| `src/engine.rs` | `UkEngine` syllable state machine: tone placement (classic and modern `oà/uý`), free marking, `gi`/`qu` handling, double-tap undo, backspace tone shifting, spell checking, auto/manual non-Vietnamese restore, and macro expansion. |
| `src/rtf.rs` | RTF converter preserving metadata groups while rewriting `\fonttbl`, `\fcharset`, `\ansicpg`, `\'hh`, and `\uN`. |
| `src/config.rs` | Preferences persisted to `config.ini` (next to the executable) and autostart (`Run\NeoUnikey`). |
| `src/process_state.rs` | Per-application mode persistence (`uk_process_state.txt`). |
| `src/win32/` | `windows-sys` helpers, Task Scheduler "Run as admin" integration (`admin.rs`), clipboard conversion, GDI-rendered V/E tray icon & menu, `WH_KEYBOARD_LL` / `WH_MOUSE_LL` / `SetWinEventHook` engine, and programmatic Win32 dialogs (Config, Toolkit, Macro Editor, KeyMap Editor, About). |

### Omitted Feature

- The legacy auto-updater (`CDownloader` / `CUpdateDlg`, which queried `http://unikey.org/updates/ukupdate4_1_2.txt` with an expired 2010-2018 certificate) is intentionally omitted.

## Keyboard Shortcuts

- Configurable switch hotkey (`Ctrl`/`Shift`/`Alt`/`Win` + optional key, default `Ctrl+Shift`): Toggle Vietnamese / English mode
- `Ctrl+Shift+F1`: Unicode
- `Ctrl+Shift+F2`: TCVN3 (ABC)
- `Ctrl+Shift+F3`: VNI Windows
- `Ctrl+Shift+F4`: VIQR
- `Ctrl+Shift+F5`: Show Config dialog
- `Ctrl+Shift+F6`: Show Toolkit dialog
- `Ctrl+Shift+F9`: Convert clipboard text
- Standalone `Shift` tap: Restore raw keystrokes for the current word (when Auto non-VN restore is enabled)

## Build & Test

Requires Rust (2024 edition) on `x86_64-pc-windows-msvc` (`windows-sys` is only used on Windows targets).

```powershell
cargo test
cargo build --release
```

The standalone GUI executable is written to `target\release\neounikey.exe`.

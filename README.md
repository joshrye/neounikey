<div class="hero">
<img src="NeoUnikey.png" alt="NeoUnikey icon" width="88" height="88">
<div>
<h1>NeoUnikey</h1>
<p>NeoUnikey is a Vietnamese input method editor for 64-bit Windows 10 and Windows 11. It is a Rust rewrite of UniKeyNT 4.6 RC2.</p>
</div>
</div>

Read the [Vietnamese user manual](https://joshrye.github.io/neounikey/manual/), see the [keyboard shortcuts](#keyboard-shortcuts), or [build from source](#build-from-source).

---

## Features

- Runs from a single executable, `neounikey.exe`, with no installer and no bundled fonts.
- Uses a Per-Monitor V2 high-DPI interface that follows Windows light and dark themes.
- Supports 6 input methods: Telex, Simple Telex, VNI, VIQR, Microsoft VI Layout, and a custom layout stored in `keymap.txt`.
- Supports 17 typing character sets. Unicode is the default, and direct Unicode input leaves the clipboard intact unless you enable clipboard mode or type inside a GTK `gdkWindow`.
- Expands up to 8192 macro entries stored as UTF-8 in `ukmacro.txt`, with optional case matching.
- Checks Vietnamese spelling and restores non-Vietnamese words to raw keystrokes.
- Remembers Vietnamese or English mode for each application when you enable per-application switching.
- Converts clipboard text, `.txt` files, and `.rtf` files between 15 source character sets and 16 destination character sets. RTF conversion keeps color tables and style sheets while updating fonts, `\fcharset`, and `\ansicpg`.
- Runs as administrator by default through a Task Scheduler task so typing works inside elevated windows such as Task Manager and Terminal. You can turn this off in the configuration dialog.

## Quick start

1. [Build `neounikey.exe`](#build-from-source) and copy it into a writable folder.
2. Run `neounikey.exe`.
3. In the configuration dialog, check that the character set is Unicode and the input method is Telex or VNI.
4. Find the NeoUnikey icon in the system tray. A red `V` indicates Vietnamese mode, and a blue `E` indicates English mode. Left-click the icon or press <kbd>Ctrl</kbd>+<kbd>Shift</kbd> to switch modes.
5. Open Notepad or a browser and type `tieengs Vieetj` in Telex, or `tie6ng1 Vie6t5` in VNI, to produce `tiếng Việt`.

Click Close to hide the window to the tray. Choose Exit from the window or the tray menu to quit NeoUnikey.

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| Switch hotkey, default <kbd>Ctrl</kbd>+<kbd>Shift</kbd> | Toggle Vietnamese and English mode |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F1</kbd> | Select Unicode |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F2</kbd> | Select TCVN3 (ABC) |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F3</kbd> | Select VNI Windows |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F4</kbd> | Select VIQR |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F5</kbd> | Open the configuration dialog |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F6</kbd> | Open the Encoding Converter dialog |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F9</kbd> | Convert clipboard text |
| Tap <kbd>Shift</kbd> | Restore raw keystrokes for the current word when automatic restore is enabled |
| Tap <kbd>Ctrl</kbd> | Clear the current word buffer |
| <kbd>Shift</kbd>+<kbd>Space</kbd> or <kbd>Shift</kbd>+<kbd>Enter</kbd> | Skip macro expansion for the current word |

## Stored files

NeoUnikey keeps its configuration and data files in the same folder as `neounikey.exe`.

| File | Purpose |
| --- | --- |
| `config.ini` | User preferences under the `[NeoUnikey]` section |
| `ukmacro.txt` | UTF-8 macro table |
| `keymap.txt` | Key bindings for the custom input method |
| `uk_process_state.txt` | Per-application mode when per-application switching is enabled |

## Build from source

Building requires Rust with the 2024 edition on the `x86_64-pc-windows-msvc` target.

```powershell
cargo test
cargo build --release
```

Cargo writes the executable to `target\release\neounikey.exe`. NeoUnikey links the MSVC C runtime statically, so the executable does not need external Visual C++ runtime DLLs.

## Differences from UniKeyNT

NeoUnikey omits UniKeyNT's legacy auto-updater, which queried `http://unikey.org/updates/ukupdate4_1_2.txt` with a certificate that expired in 2018.

## Source layout

| File | Purpose |
| --- | --- |
| `src/tables.rs` | Vietnamese symbol tables, vowel and consonant sequences, validity pairs, built-in keymaps, character-set tables, and the default autocomplete fix process list from `UniKeyNT.exe`. |
| `src/charsets.rs` | Encoders, decoders, and atomic file conversion for Unicode, Composite Unicode, UTF-8, X UTF-8, NCR Decimal, NCR Hex, Unicode C String, Windows-1258, VIQR, TCVN3 (ABC), VPS, VISCII, BK HCM 1, BK HCM 2, Vietware F, Vietware X, VNI Windows, and VNI Mac. |
| `src/input_method.rs` | Telex, Simple Telex, VNI, VIQR, Microsoft VI Layout, and `keymap.txt` reading and writing. |
| `src/macro_table.rs` | UTF-8 `ukmacro.txt` reader and writer with case-insensitive lookup and case matching. |
| `src/engine.rs` | `UkEngine` syllable state machine for tone placement, free marking, `gi` and `qu` rules, double-tap undo, backspace tone shifting, spell checking, word restore, and macro expansion. |
| `src/rtf.rs` | RTF converter that preserves metadata groups while rewriting `\fonttbl`, `\fcharset`, `\ansicpg`, `\'hh`, and `\uN`. |
| `src/config.rs` | `config.ini` persistence and Windows Run autostart under `Run\NeoUnikey`. |
| `src/process_state.rs` | Per-application mode persistence in `uk_process_state.txt`. |
| `src/win32/` | Windows bindings using `windows-sys`, Task Scheduler administrator launch, clipboard conversion, GDI tray icon and menu, keyboard, mouse, and window-event hooks, and Win32 dialogs. |

## License and credits

NeoUnikey is an independent project by Josh Matthew and is not affiliated with UniKey. It uses the [ISC license](https://github.com/joshrye/neounikey/blob/main/LICENSE).

Character-set tables, tone rules, and dialog layouts come from UniKeyNT 4.6 RC2 by Phạm Kim Long.

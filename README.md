# ratNative – Mad Catz R.A.T. mouse software for Linux

Set up a Mad Catz R.A.T. gaming mouse on Linux: buttons, macros, DPI and lighting. If you are looking for a Mad Catz
driver for Linux: the mouse itself already works without one, and this program does what the Windows software does on top
of that. It has a window and a command line, and stores the settings in the mouse.

It was written by an AI, Claude Opus, with the help of the analysis tool REA: see [How this was made](#how-this-was-made).

| Mouse | Also written as | USB ID (shown by `lsusb`) |
| --- | --- | --- |
| R.A.T. DWS | RAT DWS | `0738:0c09` or `0738:bc09` |
| R.A.T. 6 | RAT 6, RAT6 | `0738:1732` |
| R.A.T. 6+ | RAT 6+, RAT6+ | `12cf:0c04` or `12cf:0398` |
| R.A.T. 8+ | RAT 8+, RAT8+ | `12cf:0c05` or `12cf:0399` |

Other R.A.T. mice, including older ones with a similar name but another USB ID, are not supported. The R.A.T. DWS has no
lighting settings.

[Download the latest version](https://github.com/VWSkogen/RAT_native/releases/latest) (`.deb` or AppImage), then see
[Install](#install).

![Choosing what each button of a R.A.T. 8+ does](docs/buttons.png)

![Profile and DPI in use, DPI levels and polling rate of a R.A.T. 8+](docs/settings.png)

![Lighting effects and colours of a R.A.T. 8+](docs/lighting.png)

## How this was made

**This program was written by an AI, not by hand.** Claude Opus 5.6, a model by [Anthropic](https://www.anthropic.com), wrote
the code, the tests and this text in [Claude Code](https://claude.com/claude-code). To find out how the mice are controlled, it
decompiled and analysed Mad Catz's Windows software with [REA](https://github.com/morluto/rea) (Reverse Engineer Anything)
and Ghidra. The versions analysed are 1.0.70 for the R.A.T. DWS, 6+ and 8+, and 7.0.60.3 for the R.A.T. 6.

VWSkogen started the project, decided what it should do and tested it on real mice, but does not claim to have
programmed it.

It is a separate program that is compatible with the mice and with the profile files of the Windows software. It contains no
Mad Catz program files, firmware or artwork. Parts of the code were written by following the decompiled program closely, so
that the mouse receives the same data.

This project is unofficial: it is not made, supported or approved by Mad Catz. Mad Catz and R.A.T. are trademarks of their
owner, and are used here only to say which mice the program works with.

## What has been tried

**The R.A.T. 6+ part has not been tried on a real mouse yet.** It was written from the Windows program's code and tested
against a simulated mouse. On the other mice, these parts have been tried or not:

- R.A.T. 8+: reading, backing up and writing back settings, lighting, keyboard macros, loops,
  mouse buttons (also for dragging), and scrolling and media keys in macros work. Calibration has not been tried yet.
- R.A.T. 6: backing up and restoring, writing a profile to a slot, reading it back and clearing it, lighting, macros (also
  While held and Release steps), mouse buttons and media keys work, and the profile is still there after unplugging. The mouse
  stores the lift height and the brightness of the DPI and profile lights as set, but their effect has not been judged. A
  factory reset has not been tried yet.

Save a backup first (Support page), and try a slot you do not use.

## Install

### Debian, Ubuntu and relatives

Download the `.deb` file from the Releases page (64-bit x86, Debian 11 / Ubuntu 20.04 or newer), then:

```
sudo apt install ./ratnative_*_amd64.deb
```

It replaces the `ratdws` package, which is what this program was called up to version 1.1.0. Your profiles are kept.

This also installs the udev rule. If the mouse still cannot be used, unplug it or its dongle and plug it in again.

### AppImage

Download the `.AppImage` file from the Releases page (64-bit x86, glibc 2.31 or newer), then:

```
chmod +x ratNative-*.AppImage
./ratNative-*.AppImage          # opens the window; the commands below work too, e.g. ./ratNative-*.AppImage info
```

If it says it has no permission to use the mouse, download `70-ratNative.rules` from the same page and install it:

```
sudo install -m 644 70-ratNative.rules /etc/udev/rules.d/
sudo udevadm control --reload
```

Then unplug the mouse or dongle and plug it in again.

### From source

You need Rust (1.89 or newer) and a C linker (`gcc`).

```
./install.sh          # builds, installs to ~/.local/bin, adds a launcher
./install.sh --udev   # the same, plus a udev rule (uses sudo)
```

Use `--udev` if the program says it has no permission to use the mouse.

## Use

Start **Mad Catz R.A.T.** from your launcher, or run `ratNative`. The window shows the buttons, settings and profiles of
the mouse that is plugged in. If several are plugged in, or none, choose one at the top left.

1. Pick or create a profile on the left.
2. On **Programming**, choose a button, then click a command for it. **New command** records keys and macros.
3. On **Settings**, set DPI, polling rate, precision aim and angle snapping. The R.A.T. 6, 6+ and 8+ also have a **Lighting** page.
   The top right corner and **In use on the mouse** show the profile and DPI level the mouse uses now. The 6+ only shows
   the level after a DPI button has been pressed, and the R.A.T. 6 does not tell it.
   Tick **Show a pop-up when the profile or DPI changes** to see it as a desktop notification too, also when the window is closed.
   This starts `ratNative notify` at login, which listens to the mouse and reads the name and DPI of a newly chosen profile. It works on desktops that show notifications,
   such as GNOME, KDE Plasma, COSMIC and Xfce; others need a program such as mako or dunst.
4. Press **Apply** on one of the four slots at the bottom. That writes the profile to the mouse and makes it active.

Profiles are stored on the mouse, so they keep working when this program is closed and on other computers.
Changes are saved on this computer as you make them, but reach the mouse only when you press Apply. Lift height,
sensor angle, calibration and the brightness of the R.A.T. 6's DPI and profile lights are the exception: they belong to the whole mouse and are sent straight away.

A profile belongs to one kind of mouse and cannot be sent to another.

**Import** and **Export** use the Windows program's `.pr0` files. Keep the `.xml` file of the same name next to
the `.pr0`; it holds the DPI, lighting and other settings.

`ratNative help` lists the commands for use in a terminal or script. With more than one mouse plugged in, add
`--mouse dws`, `--mouse 6`, `--mouse 6+` or `--mouse 8+`.

### R.A.T. 8+ and 6+

The R.A.T. 8+ plays only the first part of a command: if it has Press steps, the While held and Release steps are skipped.
This was seen on a real mouse, with the same data that the Windows program sends. The 6+ uses the same format, so it probably
does the same. The command editor warns about it. Loop works, and stops when the button is let go.
Left click, Right click, Middle click, Mouse back and Mouse forward are stored as ordinary mouse buttons, which stay down for as long as
you hold the button. The Windows program sends them as macros, and then the mouse gives one short click.

### R.A.T. 6

The R.A.T. 6 (USB `0738:1732`) is a different mouse from the R.A.T. 6+, with its own protocol:

- The mouse does not tell which buttons have DPI up, DPI down, DPI cycle and precision aim. This program keeps a note of that in
  the profiles it writes. For a profile made with the Windows program, a backup can only put them back on their usual buttons,
  so you are asked before such a profile is overwritten.
- A command has room for 16 actions each for press, hold and release. A key press takes two.
- Lift height goes from 0.3 to 3 mm. There is no sensor angle and no calibration.
- The colour of the light at the profile button cannot be chosen. The mouse's firmware (1.17) fixes it per slot: off, red, blue
  and magenta. Only its brightness can be set, for all slots at once. To tell profiles apart by a colour of your own, give one
  of the three lighting zones a different colour in each profile.
- Backups include the macros.

## What is different from the Windows program

- Firmware updates are not included. They need the Windows tool.
- There is no automatic profile switching per program and no translation. The Windows code contains the switching, but it
  is not connected for these mice. The same goes for lighting on the DWS.
- Backup and restore of the mouse memory is new. Except on the R.A.T. 6, it does not
  include macro contents, which the original never reads back.
- Every settings write is read back and checked.
- The original has a few bugs that are not copied. Setting the lift height or angle could overwrite neighbouring settings,
  Clear zeroed values that the factory settings contain, and turning precision aim off disabled its button even when
  another DPI function was using it. On the 6+ and 8+, turning precision aim off disabled the Forward button instead.
- The 6+ and 8+ polling rate of 2000 Hz is offered as in the original, which sends the mouse no value for it. It may not work.
- Key recording cannot tell right-hand modifiers, the Super key or the number pad apart. Add those from the list in the editor.
- The list of ready-made commands is a new one, meant for Linux. They send key combinations, which do whatever your desktop or
  program assigns to those keys.

## Development

```
cargo test                                  # uses a simulated mouse
# On a real mouse; these write slot 4 back with the values it already has, on the R.A.T. 6 after trying a test profile there:
cargo test --test hardware -- --ignored --exact rewriting_the_same_bytes_is_acknowledged         # DWS
cargo test --test hardware -- --ignored --exact rat6plus_rewriting_the_same_settings_is_acknowledged # 6+
cargo test --test hardware -- --ignored --exact rat8_rewriting_the_same_settings_is_acknowledged # 8+
cargo test --test hardware -- --ignored --exact rat6_slot_4_stores_a_profile_and_nothing_else_changes # 6
```

`dist/appimage.sh` builds the AppImage and `dist/deb.sh` the Debian package. Both need Docker.

GitHub Actions tests every push to `main` and every pull request with simulated mice only, and builds the AppImage and the `.deb`.
To release, set the version in `Cargo.toml`, run `cargo test` to update `Cargo.lock`, commit, and push a matching tag
such as `v1.1.0`.

`src/device.rs` has the DWS protocol, `src/rat8.rs` that of the 6+ and 8+, and `src/rat6.rs` that of the R.A.T. 6. `src/model.rs` describes the mice (`Spec`) and
their memory layout.

## Licence

[MIT](LICENSE). The licence covers only what was made for this project. It gives no rights to anything that belongs to Mad Catz.
The libraries and fonts this program uses have their own licences. The `.deb` installs their texts as
`/usr/share/doc/ratnative/THIRD-PARTY-LICENCES.txt`; for the AppImage they are a separate file on the Releases page, and
also inside the AppImage.

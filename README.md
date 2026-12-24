# typetrace

Tracks which keyboard shortcuts you actually use, in the background, on Linux.

Keys are read from `/dev/input/event*` (evdev), below the display server, so
capture works identically on X11, Wayland and a bare TTY — including shortcuts
the compositor grabs for itself, such as workspace switches.

## What it records

**Every key press, together with the modifiers held at that instant.** Pressing
Shift then J records two rows — one for Shift, one for J — and J's row notes
that Shift was down. Modifier keys are recorded as keys in their own right,
with no modifiers of their own.

Storing the key *and* its modifier state means both views are derivable from
one set of rows: `typetrace stats` counts individual keys (J accumulates
whether or not Shift was held), `typetrace stats --chords` combines them into
`Shift+j` and shows only combinations. Nothing is lost either way, and the
choice is made when reading rather than when recording.

Storage is aggregated, never sequential: the database holds
`(hour bucket, key, modifiers, application) → count`. Keystroke *order* is not
recorded in any mode, so text cannot be reconstructed from the database.

Set `privacy.min_modifiers = 1` to record only modifier combinations,
discarding unmodified keys before they are counted so they never reach
memory or disk.

| Setting | Default | Effect |
|---|---|---|
| `privacy.min_modifiers` | `0` | Modifiers a press needs to be recorded; `0` counts every key |
| `privacy.ignored_apps` | `[]` | Substrings of app names to never record |

`ignored_apps` depends on focus detection, which is not available under Wayland
yet — see *Known limits*.

This program reads every keystroke on your machine, which is mechanically what
a keylogger does. It has no network code in its dependency tree, stores data
under your own `$XDG_DATA_HOME`, and should never be run as root.

## Setup

```sh
cargo build --release

# Grant read access to keyboards without running as root
./target/release/typetrace service udev-rule | sudo tee /etc/udev/rules.d/70-typetrace.rules
sudo groupadd -f typetrace && sudo usermod -aG typetrace "$USER"
sudo udevadm control --reload-rules && sudo udevadm trigger

typetrace doctor          # verify permissions, layout and device selection
typetrace service install # systemd --user unit, started at login
```

Group membership only takes effect after a full logout; the udev rule applies
to devices as they appear.

## Usage

```sh
typetrace daemon                       # run the capture loop in the foreground
typetrace devices                      # which keyboards are seen and tracked
typetrace doctor                       # diagnose setup problems
typetrace monitor                      # watch how each key is interpreted
typetrace top                          # alias for stats: most used keys, last 7 days
typetrace stats --since 30d --app code # scoped to one application
typetrace stats --chords               # combine modifiers into Ctrl+c and friends
```

### Monitor

`typetrace monitor` prints every key event and the full path it takes through
the interpreter. It is the first thing to reach for when a shortcut is recorded
as something unexpected.

It does **not** run the daemon: it opens the same keyboards and runs the same
interpreter, but never touches the database and never claims the pidfile. So it
records nothing on its own, and it can run alongside a live daemon — evdev
devices are never grabbed exclusively, so each reader gets its own copy of the
event stream. The `result` column says what the daemon *would* do with each
event.

```
 code  scancode           action   keysym (label) mods       chord              result
   29  KEY_LEFTCTRL       press    Control_L      -          Control_L          would record
   37  KEY_K              press    k              Ctrl       Ctrl+k             would record
   42  KEY_LEFTSHIFT      repeat   Shift_L        -          -                  ignored (key repeat) +resync
```

It runs the same interpreter the daemon uses, so its output cannot disagree
with what would be stored, and it can run alongside a running daemon. A
`+resync` marker means the state machine recovered a key press it had missed.
Reading the columns: `scancode` is what the hardware sent, `keysym (label)` is
what the layout makes of it, and `mods` is the modifier state at that instant.

**This prints your keystrokes to the terminal.** Use `--chords` to show only
combinations rather than every key.

### Export

One subcommand per format, writing to stdout unless `-o` is given. Unlike the
on-screen reports, exports are unlimited by default.

```sh
typetrace export json                       # array of objects
typetrace export jsonl | jq -r .shortcut    # one object per line, for pipelines
typetrace export csv -o shortcuts.csv
typetrace export tsv | awk -F'\t' '{print $3, $1}'
typetrace export markdown --app code        # paste into notes or an issue
typetrace export html -o report.html        # keyboard heatmap report
```

Every format accepts `--since`, `--app` and `--limit`.

`html` writes a single self-contained page — no network requests, no external
assets — containing headline figures, a keyboard heatmap, presses per day,
presses by hour of day, row usage, hand balance, and a table of the underlying
counts. The keyboard geometry is keyed by scancode, so the board is the same
everywhere and only the key labels follow your layout; row and hand statistics
are derived from that same geometry. It follows the system light/dark
preference.

The page is assembled from `src/assets/report.{html,css,js}`, embedded at
compile time with `include_str!`. The markup is generated server-side and the
script only adds tooltips, so the report is fully readable with JavaScript
disabled.

`--chords` switches the report's table to combinations; the heatmap always
counts individual keys.

## Configuration

`typetrace config init` writes the defaults to `$XDG_CONFIG_HOME/typetrace/config.toml`.

```toml
[capture]
devices = "auto"   # "auto" | "all" | { named = ["logitech"] }
# layout = "ch"    # detected automatically; set this to override
# variant = "colemak"
# options = "ctrl:nocaps"

[privacy]
min_modifiers = 0
ignored_apps = []

[storage]
flush_interval_secs = 60
bucket_secs = 3600
```

`devices = "auto"` prefers a virtual keyboard when a remapper (`keyd`, `kanata`,
`kmonad`) created one, so remapped keys are counted once rather than twice.

### Keyboard layout

Scancodes carry no layout information, so the layout decides whether evdev code
21 is recorded as `y` or `z`. It is resolved in this order, and `typetrace
doctor` always prints which source won:

1. `capture.layout` / `capture.variant` / `capture.options` in the config file
2. The `XKB_DEFAULT_LAYOUT`, `_VARIANT`, `_MODEL`, `_OPTIONS` environment variables
3. `/etc/X11/xorg.conf.d/00-keyboard.conf`, written by `localectl set-x11-keymap`
4. libxkbcommon's build default, reported as a warning rather than used silently

No per-layout key tables are involved: a layout is named by its xkb RMLVO
strings and compiled against the system's xkb data, so every layout and variant
shipped in `/usr/share/X11/xkb` works without any code.

### Write behaviour

The daemon buffers in memory and writes at most once per `flush_interval_secs`,
in a single transaction: one row per *distinct* chord seen in that interval, not
one per keystroke. Within an hour bucket those rows are updated in place rather
than appended, so the database grows with the number of distinct shortcuts you
use, not with how much you type.

**An idle daemon performs no writes at all** — nothing is recorded, so nothing
is written, and the disk is left alone.

If the database file is deleted or replaced while the daemon is running, the
next write detects it and reopens the file. SQLite itself does not notice an
unlinked file and would otherwise keep writing into it indefinitely, losing
everything silently. Rows written between the deletion and the next flush are
gone; the daemon logs a warning saying so.

## Architecture

```
capture     evdev + udev, thread per keyboard       capture/
   │        RawKeyEvent { device, code, action, at }
keymap      xkb state machine: modifiers + symbol   keymap.rs
   │        Chord { mods, key, symbol }
filter      privacy rules                           filter.rs
aggregate   hourly rollup buffer                    aggregate.rs
store       SQLite (WAL)                            store/
```

Everything after `capture` is tested without hardware. Focus detection plugs
in at `daemon::focused_app`, which currently always reports `unknown`.

## Known limits

- **Focus context is not implemented**, so every row is attributed to `unknown`.
  Wayland exposes no portable way to query the active window; X11, KDE and
  wlroots each need their own provider.
- Capture sees keys before the compositor, so it cannot tell whether a shortcut
  was actually consumed by an application.
- Linux only.
- Key sequences (`C-x C-s`, vim leaders) are counted as separate chords.
- The layout is resolved once at startup. Switching layouts while the daemon
  runs is not picked up. Rows are keyed by physical key and modifiers, so
  counts survive a layout change; labels follow the most recently used layout.

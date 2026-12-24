# typetrace

Tracks which keyboard shortcuts you use, in the background, on Linux.

Keys are read from `/dev/input/event*`, below the display server. This works the
same on X11, Wayland and a plain TTY, and includes shortcuts the compositor
grabs for itself.

## Privacy

typetrace reads every keystroke, which is mechanically what a keylogger does.

- It stores counts per hour, key and held modifiers. The order of keystrokes is
  never stored, so text cannot be reconstructed.
- It has no network code. The database stays in `~/.local/share/typetrace`.
- It runs as your user. Never run it as root.
- The udev rule below lets every program you run read your keyboards, not only
  typetrace.

Set `min_modifiers = 1` in the config to discard keys pressed without a modifier
before they are stored.

## Setup

```sh
cargo install --path .

typetrace service udev-rule | sudo tee /etc/udev/rules.d/70-typetrace.rules
sudo groupadd -f typetrace && sudo usermod -aG typetrace "$USER"
sudo udevadm control --reload-rules && sudo udevadm trigger
```

Log out and back in, then:

```sh
typetrace service install   # install, enable and start the systemd user service
typetrace doctor            # check config, layout, daemon and keyboards
```

## Usage

```sh
typetrace stats                       # most used shortcuts of the last 7 days
typetrace stats --keys -s 30d -n 50   # single keys
typetrace stats -s all --format csv   # or json; every row unless -n is given
typetrace report -s all -o report.html
typetrace monitor --shortcuts         # watch how shortcuts are interpreted
```

A shortcut is a key pressed with Ctrl, Alt or Super. Shift and AltGr alone count
as typing, so `Shift+a` and `Shift+F5` appear only under `--keys`.

`monitor` records nothing and can run next to the daemon. Without `--shortcuts`
it prints everything you type to the terminal.

## Configuration

`typetrace config` prints the file location and the settings in use;
`typetrace config init` creates the file.

```toml
[capture]
devices = "auto"         # "auto", "all" or { named = ["logitech"] }
# layout = "ch"          # detected when not set
# variant = "de_nodeadkeys"
# options = "ctrl:nocaps"

[privacy]
min_modifiers = 0        # modifiers a key press needs to be recorded

[storage]
flush_interval_secs = 60 # longest time counts stay in memory only
```

- `devices = "auto"` reads only the virtual keyboard when a remapper such as
  `keyd` or `kanata` created one, so keys are not counted twice.
- The layout is taken from the config, then `XKB_DEFAULT_LAYOUT`, then
  `/etc/X11/xorg.conf.d/00-keyboard.conf`. It is read once, at startup.
- `TYPETRACE_HOME` moves the config and the database into one directory.

## Known limits

- Counts are not attributed to applications.
- typetrace cannot tell whether an application acted on a shortcut.
- Key sequences such as `C-x C-s` are counted as separate shortcuts.

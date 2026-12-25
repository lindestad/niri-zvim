# Support and compatibility

## Release status

Version 0.3 is an enthusiast release of the complete integration on the stack
below. Other combinations may work, but have not been validated and should not
be presented as supported.

| Component | 0.3 support |
| --- | --- |
| Operating system | Linux in a running niri Wayland session |
| niri | 26.04, using `niri-ipc` 26.4.0 |
| Zellij | 0.44.3 or newer |
| Neovim | 0.12.4 or newer |
| Terminal for direct Neovim | Any terminal that delivers terminal-focus events to Neovim |
| Terminal for Zellij | Ghostty GTK, Alacritty, Kitty, Foot/Footclient, and WezTerm; one Zellij client per Wayland toplevel |
| Rust source build | Rust 1.97.1 or newer with `wasm32-wasip1` available through rustup |
| Service manager | systemd user services through the complete installer |

This project intentionally follows the latest stable niri, Zellij, Neovim, and
Rust releases rather than maintaining a broad compatibility range. Rust 1.97.1
is the floor because it contains the fix for an LLVM miscompilation present in
earlier toolchains. The release versions above are rechecked when each
niri-zvim release is prepared.

The daemon only relies on niri IPC and a Unix socket. Systemd is a requirement
of the complete installer, not of the routing graph itself. No terminal is an
unconditional install-time service dependency. The daemon and adapters require
either the standard
`XDG_RUNTIME_DIR` environment or an explicit absolute `NIRI_ZVIM_SOCKET`;
they do not create a socket in the shared temporary directory.

`niri-zvim doctor` checks these runtime and installation assumptions directly;
`niri-zvim doctor --json` exposes the same pass, warning, and failure records to
scripts. It is read-only and does not grant plugin permissions or modify the
installation.

## Zellij discovery assumptions

The daemon currently associates a niri window with a Zellij session by
inference. All of the following must be true:

- niri reports a window app ID included in `zellij.terminal_app_ids`;
- niri reports a Wayland window title containing the session name, optionally
  followed by `zellij.session_title_separator` and terminal content;
- the daemon can find the session socket and read Zellij's session metadata;
- every attached terminal client has one matching discovered Niri window; and
- the user has approved the plugin's requested Zellij permissions.

Zellij 0.46 uses a session ID for the socket filename and metadata directory.
The daemon reads the session name from `session-metadata.kdl` to match it to
the window title. Older versions use the session name as the socket filename.
If you set `XDG_CACHE_HOME` or `ZELLIJ_SOCKET_DIR`, use the same settings for
Zellij and the daemon so both can find the session index and sockets.

The default app IDs are `com.mitchellh.ghostty`, `Alacritty`, `kitty`, `foot`,
`footclient`, and `org.wezfurlong.wezterm`. Zellij's title separator is ` | `.
These are compositor metadata, not requirements to show a decorated title bar.
Window decorations may remain hidden. A static custom terminal title, however,
removes the session identity used by discovery.

The tested defaults assume Ghostty's `title` is unset, Alacritty's
`window.dynamic_title` remains true, Kitty is not launched with `--title` or a
fixed `os_window_title`, Foot's `locked-title` remains false, and custom WezTerm
window-title formatting preserves the active pane title. Doctor reports
definite conflicting settings in installed Ghostty, Alacritty, and Foot config
files. Missing terminal binaries and missing config files are intentionally not
reported.

The plugin asks for `ReadApplicationState`, `ChangeApplicationState`,
`ReadCliPipes`, and `ReadSessionEnvironmentVariables`. It hides itself after
permission is granted. Normal navigation uses the persistent plugin pipe;
session metadata and Zellij CLI queries are reconciliation fallbacks rather
than work performed for every keypress.

One daemon bridge is created per session name. Zellij supplies one background
plugin instance per attached terminal client, and navigation is tagged with
the target client ID. When several windows attach to the same session, sorted
client IDs are paired with sorted Niri window IDs; this models sequential
window creation and attachment. Every window must keep a session-bearing title.
In particular, if `zellij attach` leaves the terminal title at its command
name, a shell wrapper or terminal integration must set the title to the session
name before attaching. Renaming a running session after discovery remains
unsupported.

## Neovim assumptions

The Neovim adapter supports normal windows in the current tab. Floating windows
are intentionally excluded from its directional graph.

For Neovim running directly in a terminal, `FocusGained` and `FocusLost` tell
the adapter whether it may claim the focused niri window. This makes direct
Neovim terminal-independent, but the terminal and its settings must deliver
focus events.

Inside Zellij, the adapter uses `ZELLIJ_SESSION_NAME` and `ZELLIJ_PANE_ID` to
attach its window graph beneath the containing pane. This path inherits the
Zellij discovery restrictions above.

The adapter connects only after `require("niri-zvim").setup()`. Setup can
override the socket and retry interval; `disable()` removes its autocommands,
closes the connection, and removes the instance from the daemon graph. This is
an intentional opt-in boundary even when the runtime files are installed in
Neovim's user site.

## Known unsupported configurations

- Vim rather than Neovim;
- terminals that do not expose a stable app ID and session-bearing title;
- multiple terminal-native tabs or splits containing Zellij clients behind one
  Wayland toplevel;
- concurrently created attachments whose client and window creation orders do
  not correspond;
- renamed Zellij sessions; and
- automatic service setup without a systemd user manager.

Configurable terminal discovery and multiple attached clients are supported
within the identity assumptions above.

## Forwarded SSH clients

The unreleased SSH bridge supports a Zellij client whose Wayland terminal and
niri daemon run on the SSH client while Zellij runs on the server. It requires
an explicit OpenSSH Unix-socket remote forward and a foreground
`niri-zvim-zellij-bridge` process inside the remote Zellij client. Both machines
must have the matching native binary and Zellij plugin installed.

The bridge binds at startup to the focused Niri window and keeps one persistent
transport. Native discovery remains unchanged, and neither native nor forwarded
keypresses start SSH or Zellij command-line processes. Remote Neovim instances
nested inside the forwarded Zellij session are not yet included. Complete setup
and operational limits are documented in [ssh.md](ssh.md).

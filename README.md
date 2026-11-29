# vlc-rpc

Discord rich presence for VLC on Linux. Shows what you are watching with the poster, episode, a progress bar and a paused state.

- Reads VLC over MPRIS, no VLC setup needed
- Parses the file name for show, season, episode and year
- Posters from AniList (anime) and Cinemeta (shows and movies), no API keys
- Episode titles for shows
- Small GTK4 window to set the name, cover, season, episode and episode title by hand

## Requirements

- `playerctl`
- Rust, plus GTK4 development files for the GUI

## Build

```
cargo build --release --features gui
install -m755 target/release/vlc-rpc target/release/vlc-rpc-gui ~/.local/bin/
```

## Run

As a user service:

```
[Unit]
Description=VLC Discord rich presence
After=graphical-session.target

[Service]
ExecStart=%h/.local/bin/vlc-rpc
Restart=always
RestartSec=5

[Install]
WantedBy=default.target
```

Save it as `~/.config/systemd/user/vlc-rpc.service`, then `systemctl --user enable --now vlc-rpc`.

Open `vlc-rpc-gui` while a file is playing to override what is shown. Overrides live in `~/.config/vlc-rpc/overrides.json`.

## Config

Set `VLC_RPC_CLIENT_ID` to your own Discord application ID. The application name is what Discord shows as the card header.

## License

MPL 2.0

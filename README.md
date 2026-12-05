# vlc-rpc

Discord rich presence for VLC on Linux and Windows. Shows what you are watching with the poster, episode, a progress bar and a paused state.

- Reads VLC over MPRIS on Linux (no VLC setup needed) and over VLC's web interface on Windows
- Parses the file name for show, season, episode and year
- Posters from AniList (anime) and Cinemeta (shows and movies), no API keys
- Episode titles for shows
- Small window to set the name, cover, season, episode and episode title by hand (GTK4 on Linux, egui on Windows)
- Covers can be a web link or a file on your computer (see Local covers)

## Linux

### Requirements

- `playerctl`
- Rust, plus GTK4 development files for the GUI

### Build

```
cargo build --release --features gui
install -m755 target/release/vlc-rpc target/release/vlc-rpc-gui ~/.local/bin/
```

### Run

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

## Windows

### VLC setup

VLC on Windows has no MPRIS, so vlc-rpc reads VLC's web interface instead. Turn it on once:

1. In VLC, open Tools > Preferences and set Show settings to All.
2. Interface > Main interfaces: tick Web.
3. Interface > Main interfaces > Lua: set a Lua HTTP password.
4. Save and restart VLC.

vlc-rpc reads the password and port from VLC's own settings (`%APPDATA%\vlc\vlcrc`), so there is nothing else to configure. To override them, set `VLC_RPC_HTTP_PASSWORD` and `VLC_RPC_HTTP_PORT`.

### Build

Only Rust is needed. The GUI uses egui, so there is no GTK to install.

```powershell
cargo build --release --features gui
$dir = "$env:LOCALAPPDATA\Programs\vlc-rpc"
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item target\release\vlc-rpc.exe, target\release\vlc-rpc-gui.exe $dir
```

### Run

`vlc-rpc.exe` runs without a console window. To start it at login and start it now:

```powershell
$exe = "$env:LOCALAPPDATA\Programs\vlc-rpc\vlc-rpc.exe"
New-ItemProperty -Path HKCU:\Software\Microsoft\Windows\CurrentVersion\Run -Name vlc-rpc -Value "`"$exe`"" -Force | Out-Null
Start-Process $exe
```

Only one copy runs at a time. Start it from a terminal to see its log, and stop it with `Stop-Process -Name vlc-rpc`.

Open `vlc-rpc-gui.exe` while a file is playing to override what is shown. Overrides live in `%APPDATA%\vlc-rpc\overrides.json`.

## Links to list.arshnah.in

The card shows the title as its name ("Watching 12 Angry Men"), and clicking the title opens its page on the list wall (`list.arshnah.in/arsh/film/...`). The List button goes to the same page. A title that is not on the wall falls back to its IMDb or AniList page, and the button to the wall itself.

The address is worked out the same way the list site works it out (a slug of the title plus an id hashed from it), then checked with a request, so it only links to pages that exist. Set `VLC_RPC_LIST_HANDLE` to use a different wall than `arsh`.

## Local covers

The cover field takes a web link or an image file on your computer (`C:\Users\me\Pictures\poster.jpg`, `file:///C:/...`, `~/poster.png`). On Windows you can also press Browse or drop an image onto the window.

Discord can only show images it can load from the web, so a local file is uploaded once to catbox.moe, an anonymous image host, and the link is sent to Discord. The link is remembered per file (cache folder, `vlc-rpc/uploads-v1.json`), so a file is only uploaded again after it changes. The upload is always named `cover.<ext>`, so the real file name is never sent.

- Uploaded images are public to anyone who has the link. Only use images you are happy to share.
- jpg, png, webp and gif, up to 10 MB.
- If an upload fails, the looked-up poster is shown instead and the upload is retried every two minutes. Start vlc-rpc from a terminal to see the reason.
- To use another host, set `VLC_RPC_UPLOAD_URL`. It must accept a multipart form with `reqtype=fileupload` and `fileToUpload` and answer with the file URL as plain text.

## Config

Set `VLC_RPC_CLIENT_ID` to your own Discord application ID. The application name is what Discord shows as the card header. On Windows use `setx VLC_RPC_CLIENT_ID <id>` and restart vlc-rpc.

## License

MPL 2.0

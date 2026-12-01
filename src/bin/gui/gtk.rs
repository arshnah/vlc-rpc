use gtk4::prelude::*;
use gtk4::{gdk, gio, glib, Application, ApplicationWindow, Box as GBox, Button, CheckButton, Entry, Grid, Label, Orientation, Picture, SpinButton};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use vlc_rpc::{lookup, overrides, parse, player};

#[derive(Clone)]
struct Widgets {
    file_label: Label,
    status: Label,
    name: Entry,
    cover: Entry,
    season: SpinButton,
    episode: SpinButton,
    ep_title: Entry,
    series_wide: CheckButton,
    preview: Picture,
}

#[derive(Default)]
struct State {
    url: Option<String>,
    info: Option<parse::Info>,
}

fn fill(w: &Widgets, state: &State) {
    let (Some(url), Some(info)) = (&state.url, &state.info) else { return };
    let data = overrides::load();
    let series = data.series.get(&info.title.to_lowercase()).cloned().unwrap_or_default();
    let file = data.files.get(url).cloned().unwrap_or_default();
    let found = lookup::load_cache().get(&lookup::key(info)).cloned().unwrap_or_default();

    let name = file.name.or(series.name).unwrap_or_else(|| if found.name.is_empty() { info.title.clone() } else { found.name.clone() });
    let cover = file.cover.or(series.cover).or(found.poster).unwrap_or_default();
    w.name.set_text(&name);
    w.cover.set_text(&cover);
    w.season.set_value(file.season.or(info.season).unwrap_or(0) as f64);
    w.episode.set_value(file.episode.or(info.episode).unwrap_or(0) as f64);
    w.ep_title.set_text(&file.ep_title.unwrap_or_default());
    w.status.set_text("");
}

fn poll(w: &Widgets, state: &Rc<RefCell<State>>) {
    let Some(p) = player::read() else {
        if state.borrow().url.is_some() {
            state.borrow_mut().url = None;
            w.file_label.set_text("Waiting for VLC...");
        }
        return;
    };
    if state.borrow().url.as_deref() == Some(p.url.as_str()) {
        return;
    }
    {
        let mut s = state.borrow_mut();
        s.info = Some(parse::parse(&p.url, &p.title));
        s.url = Some(p.url.clone());
    }
    w.file_label.set_text(&parse::file_name(&p.url));
    fill(w, &state.borrow());
}

fn opt(entry: &Entry) -> Option<String> {
    let t = entry.text().trim().to_string();
    if t.is_empty() { None } else { Some(t) }
}

fn save(w: &Widgets, state: &Rc<RefCell<State>>) {
    let s = state.borrow();
    let (Some(url), Some(info)) = (&s.url, &s.info) else {
        w.status.set_text("Nothing playing in VLC");
        return;
    };
    let mut data = overrides::load();
    let mut file = overrides::FileOverride::default();
    let season = w.season.value() as u32;
    let episode = w.episode.value() as u32;
    if season > 0 {
        file.season = Some(season);
    }
    if episode > 0 {
        file.episode = Some(episode);
    }
    file.ep_title = opt(&w.ep_title);
    let meta = overrides::Meta { name: opt(&w.name), cover: opt(&w.cover) };
    if w.series_wide.is_active() {
        data.series.insert(info.title.to_lowercase(), meta);
    } else {
        file.name = meta.name;
        file.cover = meta.cover;
    }
    data.files.insert(url.clone(), file);
    overrides::save(&data);
    w.status.set_text("Saved");
}

fn reset(w: &Widgets, state: &Rc<RefCell<State>>) {
    {
        let s = state.borrow();
        let (Some(url), Some(info)) = (&s.url, &s.info) else { return };
        let mut data = overrides::load();
        data.files.remove(url);
        data.series.remove(&info.title.to_lowercase());
        overrides::save(&data);
    }
    fill(w, &state.borrow());
    w.status.set_text("Reset to auto");
}

fn schedule_preview(w: &Widgets, counter: &Rc<Cell<u64>>) {
    counter.set(counter.get() + 1);
    let gen = counter.get();
    let w = w.clone();
    let counter = counter.clone();
    glib::spawn_future_local(async move {
        glib::timeout_future(Duration::from_millis(500)).await;
        if counter.get() != gen {
            return;
        }
        let url = w.cover.text().trim().to_string();
        if !url.starts_with("http") {
            w.preview.set_paintable(None::<&gdk::Paintable>);
            return;
        }
        let bytes = gio::spawn_blocking(move || {
            let resp = ureq::get(&url).timeout(Duration::from_secs(8)).call().ok()?;
            let mut buf = Vec::new();
            std::io::Read::read_to_end(&mut resp.into_reader(), &mut buf).ok()?;
            Some(buf)
        })
        .await
        .ok()
        .flatten();
        if counter.get() != gen {
            return;
        }
        match bytes.and_then(|b| gdk::Texture::from_bytes(&glib::Bytes::from_owned(b)).ok()) {
            Some(tex) => w.preview.set_paintable(Some(&tex)),
            None => {
                w.preview.set_paintable(None::<&gdk::Paintable>);
                w.status.set_text("Cover failed to load");
            }
        }
    });
}

fn build(app: &Application) {
    let file_label = Label::builder().label("Waiting for VLC...").wrap(true).xalign(0.0).build();
    file_label.add_css_class("dim-label");
    let status = Label::builder().xalign(0.0).build();

    let name = Entry::new();
    let cover = Entry::builder().placeholder_text("https://... image url").build();
    let season = SpinButton::with_range(0.0, 99.0, 1.0);
    let episode = SpinButton::with_range(0.0, 9999.0, 1.0);
    let ep_title = Entry::new();
    let series_wide = CheckButton::with_label("Apply name and cover to every file of this series");
    series_wide.set_active(true);
    let preview = Picture::new();
    preview.set_size_request(130, 195);

    for e in [&name, &cover, &ep_title] {
        e.set_hexpand(true);
    }

    let grid = Grid::builder().row_spacing(8).column_spacing(10).build();
    let rows: [(&str, &gtk4::Widget); 5] = [
        ("Name", name.upcast_ref()),
        ("Cover URL", cover.upcast_ref()),
        ("Season (0 = auto)", season.upcast_ref()),
        ("Episode (0 = auto)", episode.upcast_ref()),
        ("Episode title", ep_title.upcast_ref()),
    ];
    for (i, (label, widget)) in rows.iter().enumerate() {
        let l = Label::builder().label(*label).xalign(0.0).build();
        grid.attach(&l, 0, i as i32, 1, 1);
        grid.attach(*widget, 1, i as i32, 1, 1);
    }

    let reset_btn = Button::with_label("Reset to auto");
    let save_btn = Button::with_label("Save");
    save_btn.add_css_class("suggested-action");
    let buttons = GBox::new(Orientation::Horizontal, 8);
    buttons.set_halign(gtk4::Align::End);
    buttons.append(&reset_btn);
    buttons.append(&save_btn);

    let side = GBox::new(Orientation::Vertical, 10);
    side.set_hexpand(true);
    side.append(&grid);
    side.append(&series_wide);
    let top = GBox::new(Orientation::Horizontal, 14);
    top.append(&preview);
    top.append(&side);

    let root = GBox::new(Orientation::Vertical, 12);
    root.set_margin_top(16);
    root.set_margin_bottom(16);
    root.set_margin_start(16);
    root.set_margin_end(16);
    root.append(&file_label);
    root.append(&top);
    root.append(&buttons);
    root.append(&status);

    let window = ApplicationWindow::builder().application(app).title("VLC RPC").default_width(560).child(&root).build();

    let w = Widgets { file_label, status, name, cover, season, episode, ep_title, series_wide, preview };
    let state = Rc::new(RefCell::new(State::default()));

    {
        let (w, state) = (w.clone(), state.clone());
        save_btn.connect_clicked(move |_| save(&w, &state));
    }
    {
        let (w, state) = (w.clone(), state.clone());
        reset_btn.connect_clicked(move |_| reset(&w, &state));
    }
    {
        let (w2, counter) = (w.clone(), Rc::new(Cell::new(0u64)));
        w.cover.connect_changed(move |_| schedule_preview(&w2, &counter));
    }
    {
        let (w, state) = (w.clone(), state.clone());
        glib::timeout_add_seconds_local(2, move || {
            poll(&w, &state);
            glib::ControlFlow::Continue
        });
    }
    poll(&w, &state);
    window.present();
}

pub fn main() -> glib::ExitCode {
    let app = Application::builder().application_id("in.arshnah.vlcrpc").build();
    app.connect_activate(build);
    app.run()
}

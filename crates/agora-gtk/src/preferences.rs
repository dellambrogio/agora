//! Preferences: API key, speech models (download / delete), recognition model, pronunciations.

use std::rc::Rc;

use adw::prelude::*;
use agora_core::assets::{self, Asset, AssetKind, CATALOG};
use agora_core::settings::Settings;
use gtk::glib;

use crate::app::Core;

pub fn show(parent: &adw::ApplicationWindow, core: Rc<Core>) {
    build(parent, core, false);
}

/// Opens Preferences and starts downloading the default models that are missing (first run).
pub fn download_defaults(parent: &adw::ApplicationWindow, core: Rc<Core>) {
    build(parent, core, true);
}

pub fn missing_defaults(core: &Core) -> Vec<&'static Asset> {
    [assets::DEFAULT_WHISPER, assets::DEFAULT_KOKORO]
        .iter()
        .filter_map(|id| assets::find(id))
        .filter(|a| !core.paths.is_installed(a))
        .collect()
}

fn build(parent: &adw::ApplicationWindow, core: Rc<Core>, start_default_downloads: bool) {
    let dialog = adw::PreferencesDialog::new();
    let page = adw::PreferencesPage::builder().title("General").icon_name("emblem-system-symbolic").build();
    page.add(&key_group(&core, &dialog));
    let (models, starters) = models_group(&core);
    page.add(&models);
    page.add(&recognition_group(&core));
    page.add(&pronunciation_group(&core));
    dialog.add(&page);
    dialog.present(Some(parent));
    if start_default_downloads {
        for (asset, start) in starters {
            if [assets::DEFAULT_WHISPER, assets::DEFAULT_KOKORO].contains(&asset.id) && !core.paths.is_installed(asset) {
                start();
            }
        }
    }
}

fn key_group(core: &Rc<Core>, dialog: &adw::PreferencesDialog) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Claude API key")
        .description("Kept in the system keyring. Easiest: run tools/set-key.sh in the project folder.")
        .build();
    let status = adw::ActionRow::builder().title("Checking…").build();
    let remove = gtk::Button::builder().label("Remove").valign(gtk::Align::Center).css_classes(["flat"]).build();
    status.add_suffix(&remove);
    let paste = adw::PasswordEntryRow::builder().title("Or paste a key here (sk-ant-…)").show_apply_button(true).build();
    group.add(&status);
    group.add(&paste);

    let refresh: Rc<dyn Fn()> = {
        let (core, status, remove) = (core.clone(), status.clone(), remove.clone());
        Rc::new(move || match core.secrets.api_key() {
            Ok(Some(_)) => {
                status.set_title("A key is saved");
                remove.set_visible(true);
            }
            Ok(None) => {
                status.set_title("No key saved");
                remove.set_visible(false);
            }
            Err(e) => {
                status.set_title(&glib::markup_escape_text(&e.to_string()));
                remove.set_visible(false);
            }
        })
    };
    refresh();
    let (c, r) = (core.clone(), refresh.clone());
    remove.connect_clicked(move |_| {
        let _ = c.secrets.delete_api_key();
        r();
    });
    let (c, r, d) = (core.clone(), refresh, dialog.clone());
    paste.connect_apply(move |row| {
        match c.secrets.set_api_key(&row.text()) {
            Ok(()) => d.add_toast(adw::Toast::new("Key saved")),
            Err(e) => d.add_toast(adw::Toast::new(&e.to_string())),
        }
        row.set_text("");
        r();
    });
    group
}

type Starter = (&'static Asset, Rc<dyn Fn()>);

fn models_group(core: &Rc<Core>) -> (adw::PreferencesGroup, Vec<Starter>) {
    let group = adw::PreferencesGroup::builder().title("Speech models").description("Downloaded once, then used offline.").build();
    let mut starters = Vec::new();
    for asset in CATALOG {
        let row = adw::ActionRow::builder().title(asset.label).build();
        let button = gtk::Button::builder().valign(gtk::Align::Center).build();
        let progress = gtk::ProgressBar::builder().valign(gtk::Align::Center).width_request(120).visible(false).build();
        row.add_suffix(&progress);
        row.add_suffix(&button);
        group.add(&row);

        let update: Rc<dyn Fn()> = {
            let (core, row, button) = (core.clone(), row.clone(), button.clone());
            Rc::new(move || {
                let installed = core.paths.is_installed(asset);
                let size = format!("{} MB", asset.size / 1_000_000);
                row.set_subtitle(&if installed { format!("Downloaded · {size}") } else { size });
                button.set_label(if installed { "Delete" } else { "Download" });
                button.set_css_classes(if installed { &["flat"] } else { &["suggested-action"] });
            })
        };
        update();

        let start: Rc<dyn Fn()> = {
            let (core, button, progress, update, row) = (core.clone(), button.clone(), progress.clone(), update.clone(), row.clone());
            Rc::new(move || {
                button.set_sensitive(false);
                progress.set_visible(true);
                let (tx, rx) = async_channel::unbounded::<Result<f64, String>>();
                let paths = core.paths.clone();
                core.rt.spawn(async move {
                    let p = tx.clone();
                    let result = paths
                        .download(asset, move |done, total| {
                            let _ = p.try_send(Ok(done as f64 / total.max(1) as f64));
                        })
                        .await;
                    let _ = tx.send(result.map(|_| 2.0).map_err(|e| e.to_string())).await;
                });
                let (button, progress, update, row) = (button.clone(), progress.clone(), update.clone(), row.clone());
                glib::spawn_future_local(async move {
                    while let Ok(msg) = rx.recv().await {
                        match msg {
                            Ok(f) if f <= 1.0 => progress.set_fraction(f),
                            Ok(_) => break,
                            Err(e) => {
                                row.set_subtitle(&glib::markup_escape_text(&e));
                                progress.set_visible(false);
                                button.set_sensitive(true);
                                return;
                            }
                        }
                    }
                    progress.set_visible(false);
                    button.set_sensitive(true);
                    update();
                });
            })
        };

        let (c, s, u) = (core.clone(), start.clone(), update.clone());
        button.connect_clicked(move |_| {
            if c.paths.is_installed(asset) {
                if let Err(e) = c.paths.delete(asset) {
                    eprintln!("{e}");
                }
                u();
            } else {
                s();
            }
        });
        starters.push((asset, start));
    }
    (group, starters)
}

fn recognition_group(core: &Rc<Core>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title("Speech recognition").build();
    let whisper: Vec<&Asset> = CATALOG.iter().filter(|a| a.kind == AssetKind::Whisper).collect();
    let names: Vec<&str> = whisper.iter().map(|a| a.label).collect();
    let combo = adw::ComboRow::builder().title("Model").model(&gtk::StringList::new(&names)).build();
    let current = Settings::load(&core.store()).unwrap_or_default().stt_model;
    combo.set_selected(whisper.iter().position(|a| a.id == current).unwrap_or(0) as u32);
    let c = core.clone();
    combo.connect_selected_notify(move |row| {
        let store = c.store();
        let mut s = Settings::load(&store).unwrap_or_default();
        s.stt_model = whisper[row.selected() as usize].id.into();
        let _ = s.save(&store);
    });
    group.add(&combo);
    group
}

fn pronunciation_group(core: &Rc<Core>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Pronunciations")
        .description("How the voice should say words it doesn't know, one per line: Siobhan = shiv on")
        .build();
    let buf = gtk::TextBuffer::new(None);
    buf.set_text(&Settings::load(&core.store()).unwrap_or_default().pronunciations);
    let view = gtk::TextView::builder()
        .buffer(&buf)
        .monospace(true)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(8)
        .right_margin(8)
        .height_request(120)
        .css_classes(["card"])
        .build();
    let save = gtk::Button::builder().label("Save").css_classes(["flat"]).valign(gtk::Align::Center).build();
    group.set_header_suffix(Some(&save));
    group.add(&view);
    let c = core.clone();
    save.connect_clicked(move |b| {
        let store = c.store();
        let mut s = Settings::load(&store).unwrap_or_default();
        s.pronunciations = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
        let _ = s.save(&store);
        b.set_label("Saved");
    });
    group
}

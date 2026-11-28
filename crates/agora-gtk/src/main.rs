//! `agora`: the Linux app. A few command-line flags manage the API key; otherwise the window opens.

mod app;
mod avatars;
mod call_view;
mod gallery_view;
mod persona_editor;
mod preferences;
mod window;

use std::io::Read;
use std::process::ExitCode;
use std::rc::Rc;

use adw::prelude::*;
use agora_core::secrets::{KeyringStore, SecretStore};

const USAGE: &str = "usage: agora [--set-key | --has-key | --remove-key | --version]
  --set-key     read the Anthropic API key from stdin and save it in the keyring (tools/set-key.sh does this)
  --has-key     say whether a key is saved (exit 0 if yes, 1 if no)
  --remove-key  delete the saved key
  --show VIEW   open on a view (home, chat: the latest chat, gallery) as a separate instance; for screenshots
                (tools/update-doc.sh), with XDG_DATA_HOME pointing at demo data";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => run_app(None),
        Some("--show") => match args.get(1).map(String::as_str) {
            Some(v @ ("home" | "chat" | "gallery")) => run_app(Some(v.to_string())),
            _ => {
                eprintln!("{USAGE}");
                ExitCode::from(2)
            }
        },
        Some("--version") => {
            println!("agora {}", agora_core::VERSION);
            ExitCode::SUCCESS
        }
        Some(flag @ ("--set-key" | "--has-key" | "--remove-key")) => match key_command(flag) {
            Ok(code) => code,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        Some(_) => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn key_command(flag: &str) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let store = KeyringStore::new()?;
    match flag {
        "--set-key" => {
            let mut raw = String::new();
            std::io::stdin().read_to_string(&mut raw)?;
            store.set_api_key(&raw)?;
            println!("Key saved in the keyring.");
            Ok(ExitCode::SUCCESS)
        }
        "--has-key" => {
            let has = store.api_key()?.is_some();
            println!("{}", if has { "A key is saved." } else { "No key saved." });
            Ok(if has { ExitCode::SUCCESS } else { ExitCode::FAILURE })
        }
        _ => {
            store.delete_api_key()?;
            println!("Key removed.");
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// The app's icon (data/icons/dev.agora.Agora.svg), built in.
const ICON: &str = include_str!("../../../data/icons/dev.agora.Agora.svg");
pub const ICON_NAME: &str = "dev.agora.Agora";

/// Makes the icon available to GTK (window icon, start page) from the app's data folder. The launcher and dock
/// find it through tools/install-desktop.sh.
fn install_icon(core: &app::Core) {
    let dir = core.paths.root.join("icons");
    let file = dir.join("hicolor/scalable/apps").join(format!("{ICON_NAME}.svg"));
    if std::fs::read_to_string(&file).ok().as_deref() != Some(ICON) {
        let written = std::fs::create_dir_all(file.parent().unwrap()).and_then(|_| std::fs::write(&file, ICON));
        if let Err(e) = written {
            eprintln!("could not install the icon: {e}");
        }
    }
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::IconTheme::for_display(&display).add_search_path(&dir);
    }
    gtk::Window::set_default_icon_name(ICON_NAME);
}

fn run_app(show: Option<String>) -> ExitCode {
    let mut builder = adw::Application::builder().application_id("dev.agora.Agora");
    if show.is_some() {
        // A second, separate instance next to a running Agora (GTK apps are single-instance by default).
        builder = builder.flags(gtk::gio::ApplicationFlags::NON_UNIQUE);
    }
    let app = builder.build();
    app.connect_activate(move |app| {
        if let Some(w) = app.active_window() {
            w.present();
            return;
        }
        let core = match app::Core::open() {
            Ok(c) => Rc::new(c),
            Err(e) => {
                eprintln!("Agora could not start: {e}");
                app.quit();
                return;
            }
        };
        install_icon(&core);
        let win = window::Window::new(app, core.clone());
        win.window.present();
        match show.as_deref() {
            Some("chat") => {
                // Read first, so the database lock is released before the chat opens (it reads it too).
                let latest = core.store().conversations().ok().and_then(|c| c.into_iter().next());
                if let Some(latest) = latest {
                    win.open(latest.id);
                }
            }
            Some("gallery") => win.show_gallery(),
            _ => {}
        }
        if show.is_none() && !preferences::missing_defaults(&core).is_empty() {
            let missing = preferences::missing_defaults(&core);
            let mb: u64 = missing.iter().map(|a| a.size).sum::<u64>() / 1_000_000;
            let names: Vec<&str> = missing.iter().map(|a| a.label).collect();
            let dialog = adw::AlertDialog::new(
                Some("Download speech models?"),
                Some(&format!("Talking needs {} ({mb} MB). You can type while they download.", names.join(" and "))),
            );
            dialog.add_responses(&[("later", "Later"), ("download", "Download")]);
            dialog.set_response_appearance("download", adw::ResponseAppearance::Suggested);
            let (w, c) = (win.window.clone(), core.clone());
            dialog.connect_response(None, move |_, r| {
                if r == "download" {
                    preferences::download_defaults(&w, c.clone());
                }
            });
            dialog.present(Some(&win.window));
        }
        // Keep the window state alive as long as the app runs.
        unsafe { app.set_data("agora-window", win) };
    });
    let code = app.run_with_args::<&str>(&[]);
    if code == gtk::glib::ExitCode::SUCCESS { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

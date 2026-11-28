//! `agora`: the Linux app. A few command-line flags manage the API key; otherwise the window opens.

mod app;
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
  --remove-key  delete the saved key";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => run_app(),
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

fn run_app() -> ExitCode {
    let app = adw::Application::builder().application_id("dev.agora.Agora").build();
    app.connect_activate(|app| {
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
        let win = window::Window::new(app, core.clone());
        win.window.present();
        if !preferences::missing_defaults(&core).is_empty() {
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

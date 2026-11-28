//! The persona gallery: ready-made personas to listen to and add to my personas with one click.

use std::rc::Rc;

use adw::prelude::*;
use agora_core::gallery::gallery;
use gtk::glib;

use crate::app::Core;
use crate::persona_editor::play_sample;

/// Shows the gallery. `on_added` runs after each persona is added.
pub fn show(parent: &adw::ApplicationWindow, core: Rc<Core>, on_added: impl Fn() + 'static) {
    let on_added: Rc<dyn Fn()> = Rc::new(on_added);
    let list = gtk::ListBox::builder()
        .css_classes(["boxed-list"])
        .selection_mode(gtk::SelectionMode::None)
        .build();
    let mine = core.store().personas().unwrap_or_default();
    for entry in gallery() {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&entry.name))
            .subtitle(glib::markup_escape_text(&entry.description))
            .subtitle_lines(2)
            .build();
        row.add_prefix(&crate::avatars::avatar(&entry.name, Some(&entry.avatar()), 40));
        let listen = gtk::Button::builder()
            .icon_name("media-playback-start-symbolic")
            .tooltip_text("Listen")
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular"])
            .build();
        let (c, voice, text) = (
            core.clone(),
            entry.draft.voice.clone(),
            format!("Hi, this is your {}. What shall we talk about?", entry.name),
        );
        listen.connect_clicked(move |b| play_sample(&c, voice.clone(), text.clone(), b));
        row.add_suffix(&listen);

        let added = gtk::Label::builder()
            .label("Added")
            .css_classes(["dim-label"])
            .valign(gtk::Align::Center)
            .build();
        let add = gtk::Button::builder()
            .label("Add")
            .valign(gtk::Align::Center)
            .css_classes(["suggested-action", "pill"])
            .build();
        let already = entry.is_added(&mine);
        added.set_visible(already);
        add.set_visible(!already);
        let (c, a, done) = (core.clone(), added.clone(), on_added.clone());
        add.connect_clicked(move |b| {
            // Release the database before `done`, which reads it again (a held lock would freeze the app).
            let added = entry.add_to(&c.store());
            match added {
                Ok(_) => {
                    b.set_visible(false);
                    a.set_visible(true);
                    done();
                }
                Err(e) => {
                    eprintln!("could not add {}: {e}", entry.name);
                    b.set_tooltip_text(Some(&e.to_string()));
                }
            }
        });
        row.add_suffix(&add);
        row.add_suffix(&added);
        list.append(&row);
    }

    let hint = gtk::Label::builder()
        .label("Ready-made personas, each with its own voice. Added ones become yours to edit.")
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["dim-label"])
        .build();
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(18)
        .margin_end(18)
        .build();
    body.append(&hint);
    body.append(&list);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .child(&body)
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build(),
    ));
    let dialog = adw::Dialog::builder()
        .title("Persona gallery")
        .content_width(560)
        .content_height(680)
        .child(&view)
        .build();
    dialog.present(Some(parent));
}

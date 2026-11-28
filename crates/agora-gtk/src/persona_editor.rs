//! Choosing a persona for a new conversation, and creating / editing / deleting personas.

use std::rc::Rc;

use adw::prelude::*;
use agora_core::model::{LlmModel, Persona, PersonaDraft, PersonaId, VoiceRef};
use agora_core::settings::Settings;
use agora_core::tts::kokoro_voices;
use gtk::glib;

use crate::app::Core;

/// Refills the persona list (set once the list closure exists).
type Refresh = Rc<dyn Fn()>;

/// A picture change made in the editor, applied on save: `Some(Some(png))` set, `Some(None)` removed.
type Picture = Rc<std::cell::RefCell<Option<Option<Vec<u8>>>>>;

/// New call: tick 1–4 personas and start. Each row can be edited; "New persona" opens the editor.
pub fn choose(parent: &adw::ApplicationWindow, core: Rc<Core>, on_chosen: impl Fn(Vec<PersonaId>) + 'static) {
    picker(parent, core, "New chat", "Start chat", 4, Vec::new(), Rc::new(on_chosen));
}

/// Add person: pick one persona that is not in the call yet.
pub fn add_one(parent: &adw::ApplicationWindow, core: Rc<Core>, exclude: Vec<PersonaId>, on_chosen: impl Fn(PersonaId) + 'static) {
    picker(parent, core, "Add person", "Add", 1, exclude, Rc::new(move |ids: Vec<PersonaId>| on_chosen(ids[0])));
}

fn picker(
    parent: &adw::ApplicationWindow,
    core: Rc<Core>,
    title: &str,
    action: &str,
    max: usize,
    exclude: Vec<PersonaId>,
    on_chosen: Rc<dyn Fn(Vec<PersonaId>)>,
) {
    let dialog = adw::Dialog::builder().title(title).content_width(460).content_height(560).build();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    let new_button = gtk::Button::builder().label("New persona…").css_classes(["pill"]).build();
    let hint = gtk::Label::builder()
        .label(if max > 1 { "Pick one persona, or up to four for a group chat." } else { "Pick who joins the chat." })
        .css_classes(["dim-label"])
        .build();
    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).margin_top(12).margin_bottom(24).margin_start(18).margin_end(18).build();
    body.append(&hint);
    body.append(&list);
    let gallery_button = gtk::Button::builder().label("Browse gallery…").css_classes(["pill"]).build();
    let buttons = gtk::Box::builder().spacing(12).halign(gtk::Align::Center).build();
    buttons.append(&gallery_button);
    buttons.append(&new_button);
    body.append(&buttons);
    let start = gtk::Button::builder().label(action).css_classes(["suggested-action"]).sensitive(false).build();
    let header = adw::HeaderBar::new();
    header.pack_end(&start);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&gtk::ScrolledWindow::builder().child(&body).vexpand(true).build()));
    dialog.set_child(Some(&view));

    // Ticked personas, in the order they were ticked.
    let picked: Rc<std::cell::RefCell<Vec<PersonaId>>> = Rc::default();
    let me: Rc<std::cell::RefCell<Option<Refresh>>> = Rc::default();
    let fill: Refresh = {
        let (list, core, parent, me2, picked, start) = (list.clone(), core.clone(), parent.clone(), me.clone(), picked.clone(), start.clone());
        Rc::new(move || {
            while let Some(row) = list.row_at_index(0) {
                list.remove(&row);
            }
            let personas: Vec<_> = core.store().personas().unwrap_or_default().into_iter().filter(|p| !exclude.contains(&p.id)).collect();
            let pictures = core.store().avatars().unwrap_or_default();
            picked.borrow_mut().retain(|id| personas.iter().any(|p| p.id == *id));
            start.set_sensitive(!picked.borrow().is_empty());
            if personas.is_empty() {
                list.append(&adw::ActionRow::builder().title("No personas to pick").subtitle("Add ready-made ones from the gallery, or create your own.").build());
            }
            let mut leader: Option<gtk::CheckButton> = None;
            for p in personas {
                let check = gtk::CheckButton::builder().valign(gtk::Align::Center).active(picked.borrow().contains(&p.id)).build();
                if max == 1 {
                    // Single choice: radio buttons.
                    match &leader {
                        Some(l) => check.set_group(Some(l)),
                        None => leader = Some(check.clone()),
                    }
                }
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&p.name))
                    .subtitle(glib::markup_escape_text(p.model.label()))
                    .activatable_widget(&check)
                    .build();
                row.add_prefix(&check);
                row.add_prefix(&crate::avatars::avatar(&p.name, pictures.get(&p.id).map(Vec::as_slice), 36));
                let edit = gtk::Button::builder().icon_name("document-edit-symbolic").tooltip_text("Edit").valign(gtk::Align::Center).css_classes(["flat"]).build();
                row.add_suffix(&edit);
                let (picked, start, id) = (picked.clone(), start.clone(), p.id);
                check.connect_toggled(move |c| {
                    let mut ids = picked.borrow_mut();
                    if c.is_active() {
                        if max == 1 {
                            ids.clear();
                        } else if ids.len() >= max {
                            drop(ids);
                            c.set_active(false); // at most four in a call
                            return;
                        }
                        ids.push(id);
                    } else {
                        ids.retain(|x| *x != id);
                    }
                    start.set_sensitive(!ids.is_empty());
                });
                let (core, parent, refresh) = (core.clone(), parent.clone(), me2.clone());
                edit.connect_clicked(move |_| {
                    let refresh = refresh.borrow().clone();
                    edit_persona(&parent, core.clone(), Some(p.clone()), move || {
                        if let Some(r) = &refresh {
                            r();
                        }
                    });
                });
                list.append(&row);
            }
        })
    };
    *me.borrow_mut() = Some(fill.clone());
    fill();

    let (dlg, picked2) = (dialog.clone(), picked.clone());
    start.connect_clicked(move |_| {
        let ids = picked2.borrow().clone();
        if !ids.is_empty() {
            dlg.close();
            on_chosen(ids);
        }
    });
    let (parent2, core2, fill2) = (parent.clone(), core.clone(), fill.clone());
    gallery_button.connect_clicked(move |_| {
        let fill = fill2.clone();
        crate::gallery_view::show(&parent2, core2.clone(), move || fill());
    });
    let (parent2, core2, fill2) = (parent.clone(), core.clone(), fill.clone());
    new_button.connect_clicked(move |_| {
        let fill = fill2.clone();
        edit_persona(&parent2, core2.clone(), None, move || fill());
    });
    dialog.present(Some(parent));
}

const SAMPLE_PROMPT: &str = "You are an experienced machine learning engineer. You explain trade-offs clearly, \
ask about the data and constraints before recommending a model, and say when something is uncertain.";

/// Creates (`persona` None) or edits a persona. `on_saved` runs after save or delete.
pub fn edit_persona(parent: &adw::ApplicationWindow, core: Rc<Core>, persona: Option<Persona>, on_saved: impl Fn() + 'static) {
    let editing = persona.is_some();
    let p = persona.clone().unwrap_or_else(|| Persona {
        id: 0,
        name: String::new(),
        system_prompt: String::new(),
        voice: VoiceRef::default(),
        model: LlmModel::default(),
        topic_words: String::new(),
        created_at: 0,
        updated_at: 0,
    });

    let name = adw::EntryRow::builder().title("Name").text(&p.name).build();
    let voices = kokoro_voices();
    let voice_names: Vec<&str> = voices.iter().map(|v| v.name.as_str()).collect();
    let voice = adw::ComboRow::builder().title("Voice").model(&gtk::StringList::new(&voice_names)).build();
    voice.set_selected(voices.iter().position(|v| v.speaker == p.voice.speaker).unwrap_or(0) as u32);
    let preview = gtk::Button::builder().icon_name("media-playback-start-symbolic").tooltip_text("Play a sample").valign(gtk::Align::Center).css_classes(["flat"]).build();
    voice.add_suffix(&preview);
    let model_names: Vec<&str> = LlmModel::ALL.iter().map(|m| m.label()).collect();
    let model = adw::ComboRow::builder().title("Claude model").subtitle("Sonnet is faster; Opus thinks deeper").model(&gtk::StringList::new(&model_names)).build();
    model.set_selected(LlmModel::ALL.iter().position(|m| *m == p.model).unwrap_or(0) as u32);
    let topics = adw::EntryRow::builder().title("Topic words (help speech recognition, e.g. LoRA, PyTorch)").text(&p.topic_words).build();

    // Picture: chosen or removed here, stored on save.
    let picture: Picture = Rc::default();
    let shown = if p.id == 0 { None } else { core.store().avatar(p.id).ok().flatten() };
    let face = crate::avatars::avatar(&p.name, shown.as_deref(), 56);
    let picture_row = adw::ActionRow::builder().title("Picture").subtitle("PNG, JPEG or WebP; the centre square is used").build();
    picture_row.add_prefix(&face);
    let choose = gtk::Button::builder().label("Choose…").valign(gtk::Align::Center).build();
    let remove = gtk::Button::builder().label("Remove").valign(gtk::Align::Center).css_classes(["flat"]).sensitive(shown.is_some()).build();
    picture_row.add_suffix(&choose);
    picture_row.add_suffix(&remove);
    {
        let (pic, face2, remove2) = (picture.clone(), face.clone(), remove.clone());
        remove.connect_clicked(move |_| {
            *pic.borrow_mut() = Some(None);
            crate::avatars::set(&face2, None);
            remove2.set_sensitive(false);
        });
        let (pic, face2, remove2, parent2, name2) = (picture.clone(), face.clone(), remove.clone(), parent.clone(), name.clone());
        name.connect_changed(move |e| face.set_text(Some(e.text().as_str())));
        choose.connect_clicked(move |_| {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("Pictures"));
            for t in ["image/png", "image/jpeg", "image/webp"] {
                filter.add_mime_type(t);
            }
            let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            let dialog = gtk::FileDialog::builder().title("Choose a picture").filters(&filters).default_filter(&filter).build();
            let (pic, face, remove, name) = (pic.clone(), face2.clone(), remove2.clone(), name2.clone());
            dialog.open(Some(&parent2), gtk::gio::Cancellable::NONE, move |file| {
                let Ok(file) = file else { return };
                let bytes = file.load_bytes(gtk::gio::Cancellable::NONE).map(|(b, _)| b.to_vec());
                match bytes.map_err(|e| e.to_string()).and_then(|b| agora_core::avatar::from_image(&b).map_err(|e| e.to_string())) {
                    Ok(png) => {
                        crate::avatars::set(&face, Some(&png));
                        *pic.borrow_mut() = Some(Some(png));
                        remove.set_sensitive(true);
                    }
                    Err(e) => name.set_tooltip_text(Some(&e)),
                }
            });
        });
    }

    let basics = adw::PreferencesGroup::new();
    basics.add(&picture_row);
    basics.add(&name);
    basics.add(&voice);
    basics.add(&model);
    basics.add(&topics);

    let prompt_buf = gtk::TextBuffer::new(None);
    prompt_buf.set_text(&p.system_prompt);
    let prompt = gtk::TextView::builder()
        .buffer(&prompt_buf)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(10)
        .bottom_margin(10)
        .left_margin(10)
        .right_margin(10)
        .height_request(180)
        .css_classes(["card"])
        .build();
    let prompt_group = adw::PreferencesGroup::builder()
        .title("System prompt")
        .description("Who this persona is and how it should help. Leave empty for a plain assistant.")
        .build();
    if !editing {
        let sample = gtk::Button::builder().label("Example").css_classes(["flat"]).valign(gtk::Align::Center).build();
        let buf = prompt_buf.clone();
        sample.connect_clicked(move |_| buf.set_text(SAMPLE_PROMPT));
        prompt_group.set_header_suffix(Some(&sample));
    }
    prompt_group.add(&prompt);

    let page = adw::PreferencesPage::new();
    page.add(&basics);
    page.add(&prompt_group);

    let save = gtk::Button::builder().label(if editing { "Save" } else { "Create" }).css_classes(["suggested-action"]).build();
    let header = adw::HeaderBar::builder().show_end_title_buttons(false).show_start_title_buttons(false).build();
    let cancel = gtk::Button::builder().label("Cancel").build();
    header.pack_start(&cancel);
    header.pack_end(&save);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    if editing {
        let delete = gtk::Button::builder().label("Delete persona").css_classes(["destructive-action", "pill"]).halign(gtk::Align::Center).margin_bottom(18).build();
        let group = adw::PreferencesGroup::new();
        group.add(&delete);
        page.add(&group);
        let (core2, parent_win, id) = (core.clone(), parent.clone(), p.id);
        let on_saved_rc: Rc<dyn Fn()> = Rc::new(on_saved);
        let on_saved_delete = on_saved_rc.clone();
        let dialog = adw::Dialog::builder().title("Edit persona").content_width(560).content_height(680).child(&view).build();
        let dlg = dialog.clone();
        delete.connect_clicked(move |_| {
            let confirm = adw::AlertDialog::new(Some("Delete this persona?"), Some("Its conversations are deleted too."));
            confirm.add_responses(&[("cancel", "Cancel"), ("delete", "Delete")]);
            confirm.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
            let (core, dlg, on_saved) = (core2.clone(), dlg.clone(), on_saved_delete.clone());
            confirm.connect_response(None, move |_, r| {
                if r == "delete" {
                    let _ = core.store().delete_persona(id);
                    dlg.close();
                    on_saved();
                }
            });
            confirm.present(Some(&parent_win));
        });
        finish(parent, core, dialog, p, name, voice, model, topics, prompt_buf, save, cancel, preview, picture, on_saved_rc);
    } else {
        let dialog = adw::Dialog::builder().title("New persona").content_width(560).content_height(680).child(&view).build();
        finish(parent, core, dialog, p, name, voice, model, topics, prompt_buf, save, cancel, preview, picture, Rc::new(on_saved));
    }
}

#[allow(clippy::too_many_arguments)]
fn finish(
    parent: &adw::ApplicationWindow,
    core: Rc<Core>,
    dialog: adw::Dialog,
    p: Persona,
    name: adw::EntryRow,
    voice: adw::ComboRow,
    model: adw::ComboRow,
    topics: adw::EntryRow,
    prompt: gtk::TextBuffer,
    save: gtk::Button,
    cancel: gtk::Button,
    preview: gtk::Button,
    picture: Picture,
    on_saved: Rc<dyn Fn()>,
) {
    let voices = kokoro_voices();
    let draft = {
        let (name, voice, model, topics, prompt, base_voice) = (name.clone(), voice.clone(), model.clone(), topics, prompt, p.voice.clone());
        move || PersonaDraft {
            name: name.text().trim().to_string(),
            system_prompt: prompt.text(&prompt.start_iter(), &prompt.end_iter(), false).trim().to_string(),
            voice: VoiceRef { speaker: voices[voice.selected() as usize].speaker, ..base_voice.clone() },
            model: LlmModel::ALL[model.selected() as usize],
            topic_words: topics.text().trim().to_string(),
        }
    };
    let draft = Rc::new(draft);

    // Save is possible once there is a name.
    let s = save.clone();
    save.set_sensitive(!name.text().trim().is_empty());
    name.connect_changed(move |e| s.set_sensitive(!e.text().trim().is_empty()));

    let (d, c, dl) = (draft.clone(), core.clone(), dialog.clone());
    save.connect_clicked(move |_| {
        let draft = d();
        let store = c.store();
        let saved = if p.id == 0 { store.create_persona(&draft) } else { store.update_persona(p.id, &draft) };
        let result = saved.and_then(|s| match picture.borrow().as_ref() {
            Some(change) => store.set_avatar(s.id, change.as_deref()),
            None => Ok(()),
        });
        drop(store);
        match result {
            Ok(()) => {
                dl.close();
                on_saved();
            }
            Err(e) => eprintln!("could not save the persona: {e}"),
        }
    });
    let dl = dialog.clone();
    cancel.connect_clicked(move |_| {
        dl.close();
    });

    // Preview: say a sample sentence in the selected voice.
    let (d, c) = (draft.clone(), core.clone());
    preview.connect_clicked(move |b| {
        let draft = d();
        let who = if draft.name.is_empty() { "your new persona".to_string() } else { draft.name.clone() };
        play_sample(&c, draft.voice, format!("Hi, I'm {who}. What would you like to talk about?"), b);
    });

    dialog.present(Some(parent));
}

/// Says `text` in `voice`; `button` is disabled while the sample is being prepared.
pub fn play_sample(core: &Rc<Core>, voice: VoiceRef, text: String, button: &gtk::Button) {
    let (engines, out) = (core.engines.clone(), core.audio_out.clone());
    let overrides = Settings::load(&core.store()).map(|s| s.pronunciations).unwrap_or_default();
    button.set_sensitive(false);
    let b = button.clone();
    let (tx, rx) = async_channel::bounded::<Result<(), String>>(1);
    core.rt.spawn_blocking(move || {
        use agora_core::audio::AudioOut;
        use agora_core::factory::SpeechEngines;
        let result = (|| {
            let tts = engines.tts(&voice).map_err(|e| e.to_string())?;
            let spoken = engines.pronouncer(&voice, &overrides).map_err(|e| e.to_string())?.speakable(&text);
            let speech = tts.synthesize(&spoken.text, voice.speaker).map_err(|e| e.to_string())?;
            out.play(speech, Box::new(|_| {})).map_err(|e| e.to_string())
        })();
        let _ = tx.send_blocking(result);
    });
    glib::spawn_future_local(async move {
        if let Ok(Err(e)) = rx.recv().await {
            eprintln!("voice sample: {e}");
            b.set_tooltip_text(Some(&e));
        }
        b.set_sensitive(true);
    });
}

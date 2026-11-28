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

/// Lists personas; picking one calls `on_chosen`. Each row can be edited; "New persona" opens the editor.
pub fn choose(parent: &adw::ApplicationWindow, core: Rc<Core>, on_chosen: impl Fn(PersonaId) + 'static) {
    let on_chosen = Rc::new(on_chosen);
    let dialog = adw::Dialog::builder().title("New conversation").content_width(460).content_height(520).build();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    let new_button = gtk::Button::builder().label("New persona…").css_classes(["pill"]).halign(gtk::Align::Center).build();
    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).margin_top(12).margin_bottom(24).margin_start(18).margin_end(18).build();
    body.append(&list);
    body.append(&new_button);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&gtk::ScrolledWindow::builder().child(&body).vexpand(true).build()));
    dialog.set_child(Some(&view));

    let fill: Rc<dyn Fn()> = {
        let (list, core, dialog, on_chosen, parent) = (list.clone(), core.clone(), dialog.clone(), on_chosen.clone(), parent.clone());
        let me: Rc<std::cell::RefCell<Option<Refresh>>> = Rc::default();
        let me2 = me.clone();
        let f: Rc<dyn Fn()> = Rc::new(move || {
            while let Some(row) = list.row_at_index(0) {
                list.remove(&row);
            }
            let personas = core.store().personas().unwrap_or_default();
            if personas.is_empty() {
                list.append(&adw::ActionRow::builder().title("No personas yet").subtitle("Create one: e.g. an ML expert.").build());
            }
            for p in personas {
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&p.name))
                    .subtitle(glib::markup_escape_text(p.model.label()))
                    .activatable(true)
                    .build();
                let edit = gtk::Button::builder().icon_name("document-edit-symbolic").tooltip_text("Edit").valign(gtk::Align::Center).css_classes(["flat"]).build();
                row.add_suffix(&edit);
                let (dialog, on_chosen, id) = (dialog.clone(), on_chosen.clone(), p.id);
                row.connect_activated(move |_| {
                    dialog.close();
                    on_chosen(id);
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
        });
        *me.borrow_mut() = Some(f.clone());
        f
    };
    fill();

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

    let basics = adw::PreferencesGroup::new();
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
        finish(parent, core, dialog, p, name, voice, model, topics, prompt_buf, save, cancel, preview, on_saved_rc);
    } else {
        let dialog = adw::Dialog::builder().title("New persona").content_width(560).content_height(680).child(&view).build();
        finish(parent, core, dialog, p, name, voice, model, topics, prompt_buf, save, cancel, preview, Rc::new(on_saved));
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
        let result = if p.id == 0 { c.store().create_persona(&draft).map(|_| ()) } else { c.store().update_persona(p.id, &draft).map(|_| ()) };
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
        let text = format!("Hi, I'm {who}. What would you like to talk about?");
        let (engines, out) = (c.engines.clone(), c.audio_out.clone());
        let overrides = Settings::load(&c.store()).map(|s| s.pronunciations).unwrap_or_default();
        b.set_sensitive(false);
        let b = b.clone();
        let (tx, rx) = async_channel::bounded::<Result<(), String>>(1);
        c.rt.spawn_blocking(move || {
            use agora_core::audio::AudioOut;
            use agora_core::factory::SpeechEngines;
            let result = (|| {
                let tts = engines.tts(&draft.voice).map_err(|e| e.to_string())?;
                let spoken = engines.pronouncer(&draft.voice, &overrides).map_err(|e| e.to_string())?.speakable(&text);
                let speech = tts.synthesize(&spoken.text, draft.voice.speaker).map_err(|e| e.to_string())?;
                out.play(speech, Box::new(|_| {})).map_err(|e| e.to_string())
            })();
            let _ = tx.send_blocking(result);
        });
        glib::spawn_future_local(async move {
            if let Ok(Err(e)) = rx.recv().await {
                eprintln!("voice preview: {e}");
                b.set_tooltip_text(Some(&e));
            }
            b.set_sensitive(true);
        });
    });

    dialog.present(Some(parent));
}

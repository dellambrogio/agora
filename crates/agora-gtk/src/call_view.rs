//! One open conversation, shown like a call: tiles for the persona and me in the middle, call controls at the
//! bottom, and the transcript (with a text field) in a panel on the right.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use agora_core::model::{ConversationId, INTERRUPTED_MARKER, Message, Persona, PersonaId, Role};
use agora_core::session::{Session, SessionEvent, TurnState};
use agora_core::settings::Settings;
use gtk::glib;

use crate::app::Core;

/// A participant tile: avatar, name and what they are doing.
struct Tile {
    root: gtk::Box,
    sub: gtk::Label,
    status: gtk::Label,
}

impl Tile {
    fn new(name: &str, subtitle: &str, picture: Option<&[u8]>) -> Self {
        let avatar = crate::avatars::avatar(name, picture, 112);
        let title = gtk::Label::builder().label(name).css_classes(["title-3"]).build();
        let sub = gtk::Label::builder().label(subtitle).css_classes(["caption", "dim-label"]).build();
        let status = gtk::Label::builder().css_classes(["caption"]).height_request(18).build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .valign(gtk::Align::Center)
            .css_classes(["tile"])
            .build();
        root.append(&avatar);
        root.append(&title);
        root.append(&sub);
        root.append(&status);
        Self { root, sub, status }
    }

    fn set(&self, status: &str, ring: Option<&str>) {
        self.status.set_text(status);
        for c in ["speaking", "listening", "thinking"] {
            self.root.remove_css_class(c);
        }
        if let Some(c) = ring {
            self.root.add_css_class(c);
        }
    }
}

pub struct CallView {
    pub root: gtk::Widget,
    core: Rc<Core>,
    session: Session,
    /// One tile per persona in the call, by id.
    tiles: RefCell<Vec<(PersonaId, Tile)>>,
    tile_box: gtk::FlowBox,
    me_tile: Tile,
    transcript: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    banner: adw::Banner,
    toasts: adw::ToastOverlay,
    entry: gtk::Entry,
    talk: gtk::Button,
    /// Always-on (true) or hold-to-talk mic mode.
    mode: gtk::gio::SimpleAction,
    /// Always-on listening is running (always-on mode only).
    listening: Cell<bool>,
    state: Cell<TurnState>,
    mute: gtk::ToggleButton,
    transcript_toggle: gtk::ToggleButton,
    panel: adw::OverlaySplitView,
    /// Names of the personas in the call (and of any that left), by id.
    names: RefCell<HashMap<PersonaId, String>>,
    /// Replies being streamed, shown in the transcript as they arrive: persona → (text label, text so far).
    pending: RefCell<HashMap<PersonaId, (gtk::Label, String)>>,
    /// Push-to-talk is held (button or key).
    held: Cell<bool>,
    /// Called when the conversation changed (title, order) so the call list can refresh.
    on_changed: Box<dyn Fn()>,
}

impl CallView {
    pub fn new(
        core: Rc<Core>,
        conversation: ConversationId,
        on_changed: impl Fn() + 'static,
        on_end: impl Fn() + 'static,
        on_add_person: impl Fn() + 'static,
    ) -> Rc<Self> {
        let (call, everyone, history) = {
            let store = core.store();
            let call: Vec<Persona> = store
                .conversation(conversation)
                .map(|c| c.participants.iter().filter_map(|p| store.persona(*p).ok()).collect())
                .unwrap_or_default();
            let everyone: HashMap<PersonaId, String> =
                store.personas().unwrap_or_default().into_iter().map(|p| (p.id, p.name)).collect();
            (call, everyone, store.messages(conversation).unwrap_or_default())
        };

        // Events from the core arrive on tokio threads; hand them to the GTK main loop.
        let (tx, rx) = async_channel::unbounded::<SessionEvent>();
        let session = {
            let _guard = core.rt.enter();
            Session::start(core.services.clone(), conversation, move |e| {
                let _ = tx.send_blocking(e);
            })
        };

        // Stage: the participants.
        let tile_box = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .homogeneous(true)
            .max_children_per_line(3)
            .column_spacing(24)
            .row_spacing(24)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .vexpand(true)
            .build();
        let me_tile = Tile::new("You", "push to talk", None);
        let pictures = core.store().avatars().unwrap_or_default();
        let tiles: Vec<(PersonaId, Tile)> =
            call.iter().map(|p| (p.id, Tile::new(&p.name, p.model.label(), pictures.get(&p.id).map(Vec::as_slice)))).collect();
        for (_, t) in &tiles {
            tile_box.append(&t.root);
        }
        tile_box.append(&me_tile.root);

        // Call controls.
        let talk = gtk::Button::builder().css_classes(["pill", "talk"]).build();
        talk.set_child(Some(&adw::ButtonContent::builder().icon_name("audio-input-microphone-symbolic").label("Hold to talk").build()));
        // Mic mode: always listening, or hold to talk.
        let hands_free = Settings::load(&core.store()).map(|s| s.hands_free).unwrap_or(true);
        let mode = gtk::gio::SimpleAction::new_stateful("mic-mode", Some(glib::VariantTy::STRING), &(if hands_free { "always" } else { "hold" }).to_variant());
        let actions = gtk::gio::SimpleActionGroup::new();
        actions.add_action(&mode);
        let menu = gtk::gio::Menu::new();
        menu.append(Some("Always listening: just talk"), Some("call.mic-mode::always"));
        menu.append(Some("Hold to talk"), Some("call.mic-mode::hold"));
        let mode_button = gtk::MenuButton::builder()
            .icon_name("pan-up-symbolic")
            .menu_model(&menu)
            .tooltip_text("Microphone mode")
            .css_classes(["circular", "flat"])
            .valign(gtk::Align::Center)
            .build();
        let talk_group = gtk::Box::builder().spacing(4).build();
        talk_group.append(&talk);
        talk_group.append(&mode_button);
        let mute = gtk::ToggleButton::builder()
            .icon_name("audio-volume-high-symbolic")
            .tooltip_text("Mute the voice (text only)")
            .css_classes(["circular", "callbutton"])
            .build();
        let transcript_toggle = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-right-symbolic")
            .tooltip_text("Show or hide the transcript")
            .active(true)
            .css_classes(["circular", "callbutton"])
            .build();
        let end = gtk::Button::builder()
            .icon_name("call-stop-symbolic")
            .tooltip_text("End chat (the conversation stays saved)")
            .css_classes(["circular", "callbutton", "destructive-action"])
            .build();
        let controls = gtk::Box::builder().spacing(16).halign(gtk::Align::Center).margin_bottom(24).margin_top(12).css_classes(["callbar"]).build();
        let add_person = gtk::Button::builder()
            .icon_name("contact-new-symbolic")
            .tooltip_text("Add a persona to this chat")
            .css_classes(["circular", "callbutton"])
            .sensitive(call.len() < 4)
            .build();
        controls.insert_action_group("call", Some(&actions));
        controls.append(&talk_group);
        controls.append(&mute);
        controls.append(&add_person);
        controls.append(&transcript_toggle);
        controls.append(&end);

        let banner = adw::Banner::new("");
        // Notices appear over the tiles, not over the call controls.
        let toasts = adw::ToastOverlay::new();
        toasts.set_vexpand(true);
        toasts.set_child(Some(&tile_box));
        let stage = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["stage"]).build();
        stage.append(&banner);
        stage.append(&toasts);
        stage.append(&controls);

        // Transcript panel.
        let transcript = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["transcript"]).build();
        let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&transcript).build();
        let entry = gtk::Entry::builder().placeholder_text("Type a message…").hexpand(true).build();
        let send = gtk::Button::builder().icon_name("mail-send-symbolic").tooltip_text("Send").css_classes(["circular", "flat"]).build();
        let input = gtk::Box::builder().spacing(6).margin_top(6).margin_bottom(12).margin_start(12).margin_end(12).build();
        input.append(&entry);
        input.append(&send);
        let panel_header = adw::HeaderBar::builder().show_end_title_buttons(false).show_start_title_buttons(false).build();
        panel_header.set_title_widget(Some(&gtk::Label::builder().label("Transcript").css_classes(["heading"]).build()));
        let panel_view = adw::ToolbarView::new();
        panel_view.add_top_bar(&panel_header);
        panel_view.set_content(Some(&scroller));
        panel_view.add_bottom_bar(&input);

        let panel = adw::OverlaySplitView::builder()
            .sidebar_position(gtk::PackType::End)
            .content(&stage)
            .sidebar(&panel_view)
            .min_sidebar_width(300.0)
            .max_sidebar_width(440.0)
            .sidebar_width_fraction(0.32)
            .build();

        let view = Rc::new(Self {
            root: panel.clone().upcast(),
            core,
            session,
            tiles: RefCell::new(tiles),
            tile_box,
            me_tile,
            transcript,
            scroller,
            banner,
            toasts,
            entry,
            talk,
            mode,
            listening: Cell::new(false),
            state: Cell::new(TurnState::Idle),
            mute,
            transcript_toggle,
            panel,
            names: RefCell::new(everyone),
            pending: RefCell::new(HashMap::new()),
            held: Cell::new(false),
            on_changed: Box::new(on_changed),
        });
        for m in &history {
            view.add_message(m);
        }
        view.set_state(TurnState::Idle);
        let muted = view.muted();
        view.mute.set_active(muted);
        view.update_mute_icon();
        view.connect(&send, &end, on_end);
        view.update_talk();
        if view.hands_free() {
            view.session.listen(true);
        }
        add_person.connect_clicked(move |_| on_add_person());

        let weak = Rc::downgrade(&view);
        glib::spawn_future_local(async move {
            while let Ok(event) = rx.recv().await {
                let Some(view) = weak.upgrade() else { break };
                view.handle(event);
            }
        });
        view
    }

    fn connect(self: &Rc<Self>, send: &gtk::Button, end: &gtk::Button, on_end: impl Fn() + 'static) {
        // Push-to-talk on the button: press and release, also when the pointer leaves while held.
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let v = Rc::downgrade(self);
        click.connect_pressed(move |_, _, _, _| {
            if let Some(v) = v.upgrade()
                && !v.hands_free()
            {
                v.press();
            }
        });
        let v = Rc::downgrade(self);
        click.connect_released(move |_, _, _, _| {
            if let Some(v) = v.upgrade() {
                if v.hands_free() {
                    v.session.listen(!v.listening.get()); // mic on / off
                } else {
                    v.release();
                }
            }
        });
        let v = Rc::downgrade(self);
        click.connect_cancel(move |_, _| {
            if let Some(v) = v.upgrade() {
                v.release();
            }
        });
        self.talk.add_controller(click);

        let v = Rc::downgrade(self);
        self.entry.connect_activate(move |_| {
            if let Some(v) = v.upgrade() {
                v.send_typed();
            }
        });
        let v = Rc::downgrade(self);
        send.connect_clicked(move |_| {
            if let Some(v) = v.upgrade() {
                v.send_typed();
            }
        });
        let v = Rc::downgrade(self);
        self.banner.connect_button_clicked(move |b| {
            b.set_revealed(false);
            if let Some(v) = v.upgrade() {
                v.session.retry();
            }
        });
        let v = Rc::downgrade(self);
        self.mute.connect_toggled(move |b| {
            if let Some(v) = v.upgrade() {
                v.update_mute_icon();
                if v.muted() != b.is_active() {
                    v.session.set_muted(b.is_active());
                }
            }
        });
        let v = Rc::downgrade(self);
        self.mode.connect_activate(move |a, target| {
            let (Some(v), Some(target)) = (v.upgrade(), target.and_then(|t| t.str().map(String::from))) else { return };
            a.set_state(&target.to_variant());
            let on = target == "always";
            {
                let store = v.core.store();
                let mut s = Settings::load(&store).unwrap_or_default();
                s.hands_free = on;
                let _ = s.save(&store);
            }
            v.session.listen(on);
            v.update_talk();
        });
        let panel = self.panel.clone();
        self.transcript_toggle.connect_toggled(move |b| panel.set_show_sidebar(b.is_active()));
        let toggle = self.transcript_toggle.clone();
        self.panel.connect_show_sidebar_notify(move |p| toggle.set_active(p.shows_sidebar()));
        end.connect_clicked(move |_| on_end());
    }

    fn hands_free(&self) -> bool {
        self.mode.state().and_then(|s| s.str().map(|m| m == "always")).unwrap_or(true)
    }

    /// The talk button and my tile, for the mic mode and what is going on.
    fn update_talk(&self) {
        let (hands_free, on, s) = (self.hands_free(), self.listening.get(), self.state.get());
        let talking = s == TurnState::Recording;
        let (icon, label, tip, sub) = match (hands_free, on) {
            (true, true) => (
                "audio-input-microphone-symbolic",
                if talking { "Hearing you…" } else { "Listening" },
                "Just talk; talking over a persona interrupts it. Click to turn the microphone off.",
                "always listening",
            ),
            (true, false) => ("microphone-disabled-symbolic", "Mic off", "Click to turn the microphone on", "mic off"),
            (false, _) => (
                "audio-input-microphone-symbolic",
                if talking { "Listening…" } else { "Hold to talk" },
                "Hold to talk, release to send (keyboard: hold Space, or Ctrl+Space while typing)",
                "push to talk",
            ),
        };
        if let Some(content) = self.talk.child().and_downcast::<adw::ButtonContent>() {
            content.set_icon_name(icon);
            content.set_label(label);
        }
        self.talk.set_tooltip_text(Some(tip));
        let lit = !hands_free || on;
        if lit { self.talk.add_css_class("suggested-action") } else { self.talk.remove_css_class("suggested-action") }
        self.me_tile.sub.set_text(sub);
    }

    fn update_mute_icon(&self) {
        self.mute.set_icon_name(if self.mute.is_active() { "audio-volume-muted-symbolic" } else { "audio-volume-high-symbolic" });
    }

    /// Push-to-talk pressed (button or key). Interrupts the persona if it is answering.
    pub fn press(&self) {
        if !self.held.replace(true) {
            self.banner.set_revealed(false);
            self.session.talk_pressed();
        }
    }

    pub fn release(&self) {
        if self.held.replace(false) {
            self.session.talk_released();
        }
    }

    pub fn is_held(&self) -> bool {
        self.held.get()
    }

    fn send_typed(&self) {
        let text = self.entry.text().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.entry.set_text("");
        self.banner.set_revealed(false);
        self.session.send_text(&text);
    }

    fn muted(&self) -> bool {
        Settings::load(&self.core.store()).map(|s| s.muted).unwrap_or(false)
    }

    fn handle(&self, event: SessionEvent) {
        match event {
            SessionEvent::State(s) => self.set_state(s),
            SessionEvent::UserMessage(m) => {
                self.add_message(&m);
                (self.on_changed)();
            }
            SessionEvent::AssistantDelta { persona, text: t } => {
                let mut pending = self.pending.borrow_mut();
                let (label, text) = pending.entry(persona).or_insert_with(|| (self.add_entry(Some(persona), "", false), String::new()));
                text.push_str(&t);
                label.set_text(text);
                drop(pending);
                self.scroll_to_end();
            }
            SessionEvent::AssistantDone(m) => {
                // Replace the streamed entry in place (a later speaker's entry may already be below it).
                match m.speaker.and_then(|p| self.pending.borrow_mut().remove(&p)) {
                    Some((label, _)) => {
                        label.set_text(display_text(&m));
                        if m.interrupted
                            && let Some(header) = label.prev_sibling().and_downcast::<gtk::Label>()
                        {
                            header.set_text(&format!("{} · interrupted", header.text()));
                        }
                    }
                    None => self.add_message(&m),
                }
                (self.on_changed)();
            }
            SessionEvent::Error { message, retryable } => {
                // A failed reply shows nothing of itself; my message stays and can be retried.
                self.drop_pending();
                self.banner.set_title(&message);
                self.banner.set_button_label(retryable.then_some("Retry"));
                self.banner.set_revealed(true);
            }
            SessionEvent::NothingHeard => self.toast("Didn't catch that. Hold the button while you speak."),
            SessionEvent::Listening(on) => {
                self.listening.set(on);
                self.update_talk();
            }
            SessionEvent::Spelled(words) => {
                self.toast(&format!("Spelled out: {}. Add a pronunciation in Preferences.", words.join(", ")))
            }
            SessionEvent::Latency(l) => {
                let ms = |d: Option<std::time::Duration>| d.map_or("-".into(), |d| format!("{} ms", d.as_millis()));
                eprintln!(
                    "latency: transcription {}, first text {}, first audio {}",
                    ms(l.transcription),
                    ms(l.first_text),
                    ms(l.first_audio)
                );
            }
        }
    }

    fn drop_pending(&self) {
        for (_, (label, _)) in self.pending.borrow_mut().drain() {
            if let Some(row) = label.ancestor(gtk::ListBoxRow::static_type()) {
                self.transcript.remove(&row);
            }
        }
    }

    /// Adds a tile for a persona that joined the call.
    pub fn add_persona(&self, p: &Persona) {
        self.names.borrow_mut().insert(p.id, p.name.clone());
        let picture = self.core.store().avatar(p.id).ok().flatten();
        let tile = Tile::new(&p.name, p.model.label(), picture.as_deref());
        // Before my tile, which stays last.
        let mine = self.me_tile.root.parent().and_downcast::<gtk::FlowBoxChild>().map_or(-1, |c| c.index());
        self.tile_box.insert(&tile.root, mine);
        self.tiles.borrow_mut().push((p.id, tile));
    }

    fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::builder().title(text).timeout(4).build());
    }

    fn set_state(&self, s: TurnState) {
        let me = match s {
            TurnState::Recording if self.hands_free() => ("talking…", Some("listening")),
            TurnState::Recording => ("listening…", Some("listening")),
            TurnState::Transcribing => ("transcribing…", Some("thinking")),
            _ => ("", None),
        };
        self.me_tile.set(me.0, me.1);
        for (id, tile) in self.tiles.borrow().iter() {
            match s {
                TurnState::Choosing => tile.set("…", None),
                TurnState::Thinking(p) if p == *id => tile.set("thinking…", Some("thinking")),
                TurnState::Speaking(p) if p == *id => {
                    tile.set(if self.hands_free() { "speaking… talk to interrupt" } else { "speaking… press talk to interrupt" }, Some("speaking"))
                }
                _ => tile.set("", None),
            }
        }
        self.state.set(s);
        self.update_talk();
    }

    fn add_message(&self, m: &Message) {
        let speaker = if m.role == Role::User { None } else { Some(m.speaker.unwrap_or(-1)) };
        self.add_entry(speaker, display_text(m), m.interrupted);
    }

    /// Adds a transcript entry (speaker's name over the text; `None` is me) and returns its text label.
    fn add_entry(&self, speaker: Option<PersonaId>, text: &str, interrupted: bool) -> gtk::Label {
        let mine = speaker.is_none();
        let name = match speaker {
            None => "You".to_string(),
            Some(p) => self.names.borrow().get(&p).cloned().unwrap_or_else(|| "Someone".into()),
        };
        let header = gtk::Label::builder()
            .label(if interrupted { format!("{name} · interrupted") } else { name.to_string() })
            .xalign(0.0)
            .css_classes(["caption-heading", if mine { "accent" } else { "dim-label" }])
            .build();
        let label = gtk::Label::builder()
            .label(text)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .xalign(0.0)
            .build();
        let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).build();
        column.append(&header);
        column.append(&label);
        let row = gtk::ListBoxRow::builder().activatable(false).selectable(false).child(&column).build();
        self.transcript.append(&row);
        self.scroll_to_end();
        label
    }

    fn scroll_to_end(&self) {
        let adj = self.scroller.vadjustment();
        glib::idle_add_local_once(move || adj.set_value(adj.upper()));
    }
}

/// A message's text without the interrupted marker (shown separately).
fn display_text(m: &Message) -> &str {
    m.text.strip_suffix(INTERRUPTED_MARKER).map_or(m.text.as_str(), str::trim_end)
}

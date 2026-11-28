//! One open conversation, shown like a call: tiles for the persona and me in the middle, call controls at the
//! bottom, and the transcript (with a text field) in a panel on the right.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use agora_core::model::{ConversationId, INTERRUPTED_MARKER, Message, Role};
use agora_core::session::{Session, SessionEvent, TurnState};
use agora_core::settings::Settings;
use gtk::glib;

use crate::app::Core;

/// A participant tile: avatar, name and what they are doing.
struct Tile {
    root: gtk::Box,
    status: gtk::Label,
}

impl Tile {
    fn new(name: &str, subtitle: &str) -> Self {
        let avatar = adw::Avatar::builder().text(name).show_initials(true).size(112).build();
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
        Self { root, status }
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
    persona_tile: Tile,
    me_tile: Tile,
    transcript: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    banner: adw::Banner,
    toasts: adw::ToastOverlay,
    entry: gtk::Entry,
    talk: gtk::Button,
    mute: gtk::ToggleButton,
    transcript_toggle: gtk::ToggleButton,
    panel: adw::OverlaySplitView,
    persona_name: String,
    /// The reply being streamed, shown in the transcript as it arrives.
    pending: RefCell<Option<(gtk::Label, String)>>,
    /// Push-to-talk is held (button or key).
    held: Cell<bool>,
    /// Called when the conversation changed (title, order) so the call list can refresh.
    on_changed: Box<dyn Fn()>,
}

impl CallView {
    pub fn new(core: Rc<Core>, conversation: ConversationId, on_changed: impl Fn() + 'static, on_end: impl Fn() + 'static) -> Rc<Self> {
        let (persona_name, model, history) = {
            let store = core.store();
            let persona = store
                .conversation(conversation)
                .ok()
                .and_then(|c| c.participants.first().copied())
                .and_then(|p| store.persona(p).ok());
            let name = persona.as_ref().map_or_else(|| "Persona".to_string(), |p| p.name.clone());
            let model = persona.map_or("", |p| p.model.label());
            (name, model, store.messages(conversation).unwrap_or_default())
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
        let persona_tile = Tile::new(&persona_name, model);
        let me_tile = Tile::new("You", "push to talk");
        let tiles = gtk::Box::builder().spacing(24).halign(gtk::Align::Center).valign(gtk::Align::Center).vexpand(true).build();
        tiles.append(&persona_tile.root);
        tiles.append(&me_tile.root);

        // Call controls.
        let talk = gtk::Button::builder()
            .tooltip_text("Hold to talk, release to send (keyboard: hold Space, or Ctrl+Space while typing)")
            .css_classes(["pill", "suggested-action", "talk"])
            .build();
        talk.set_child(Some(&adw::ButtonContent::builder().icon_name("audio-input-microphone-symbolic").label("Hold to talk").build()));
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
            .tooltip_text("End call (the conversation stays saved)")
            .css_classes(["circular", "callbutton", "destructive-action"])
            .build();
        let controls = gtk::Box::builder().spacing(16).halign(gtk::Align::Center).margin_bottom(24).margin_top(12).css_classes(["callbar"]).build();
        controls.append(&talk);
        controls.append(&mute);
        controls.append(&transcript_toggle);
        controls.append(&end);

        let banner = adw::Banner::new("");
        // Notices appear over the tiles, not over the call controls.
        let toasts = adw::ToastOverlay::new();
        toasts.set_vexpand(true);
        toasts.set_child(Some(&tiles));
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
            persona_tile,
            me_tile,
            transcript,
            scroller,
            banner,
            toasts,
            entry,
            talk,
            mute,
            transcript_toggle,
            panel,
            persona_name,
            pending: RefCell::new(None),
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
            if let Some(v) = v.upgrade() {
                v.press();
            }
        });
        let v = Rc::downgrade(self);
        click.connect_released(move |_, _, _, _| {
            if let Some(v) = v.upgrade() {
                v.release();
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
        let panel = self.panel.clone();
        self.transcript_toggle.connect_toggled(move |b| panel.set_show_sidebar(b.is_active()));
        let toggle = self.transcript_toggle.clone();
        self.panel.connect_show_sidebar_notify(move |p| toggle.set_active(p.shows_sidebar()));
        end.connect_clicked(move |_| on_end());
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
            SessionEvent::AssistantDelta(t) => {
                let mut pending = self.pending.borrow_mut();
                if pending.is_none() {
                    let label = self.add_entry(Role::Assistant, "", false);
                    *pending = Some((label, String::new()));
                }
                let (label, text) = pending.as_mut().unwrap();
                text.push_str(&t);
                label.set_text(text);
                drop(pending);
                self.scroll_to_end();
            }
            SessionEvent::AssistantDone(m) => {
                self.drop_pending();
                self.add_message(&m);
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
        if let Some((label, _)) = self.pending.borrow_mut().take()
            && let Some(row) = label.ancestor(gtk::ListBoxRow::static_type())
        {
            self.transcript.remove(&row);
        }
    }

    fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::builder().title(text).timeout(4).build());
    }

    fn set_state(&self, s: TurnState) {
        let (persona, me) = match s {
            TurnState::Idle => (("", None), ("", None)),
            TurnState::Recording => (("", None), ("listening…", Some("listening"))),
            TurnState::Transcribing => (("", None), ("transcribing…", Some("thinking"))),
            TurnState::Thinking => (("thinking…", Some("thinking")), ("", None)),
            TurnState::Speaking => (("speaking… press talk to interrupt", Some("speaking")), ("", None)),
        };
        self.persona_tile.set(persona.0, persona.1);
        self.me_tile.set(me.0, me.1);
        if let Some(content) = self.talk.child().and_downcast::<adw::ButtonContent>() {
            content.set_label(if s == TurnState::Recording { "Listening…" } else { "Hold to talk" });
        }
    }

    fn add_message(&self, m: &Message) {
        let text = m.text.strip_suffix(INTERRUPTED_MARKER).map_or(m.text.as_str(), str::trim_end);
        self.add_entry(m.role, text, m.interrupted);
    }

    /// Adds a transcript entry ("name" over the text) and returns its text label.
    fn add_entry(&self, role: Role, text: &str, interrupted: bool) -> gtk::Label {
        let mine = role == Role::User;
        let name = if mine { "You" } else { self.persona_name.as_str() };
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

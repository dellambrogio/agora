//! One open conversation: transcript, push-to-talk, text entry, mute, errors.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use agora_core::model::{ConversationId, Message, Role};
use agora_core::session::{Session, SessionEvent, TurnState};
use agora_core::settings::Settings;
use gtk::glib;

use crate::app::Core;

pub struct ConversationView {
    pub root: gtk::Widget,
    core: Rc<Core>,
    session: Session,
    transcript: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    status: gtk::Label,
    banner: adw::Banner,
    toasts: adw::ToastOverlay,
    entry: gtk::Entry,
    talk: gtk::Button,
    persona_name: String,
    /// The reply being streamed, shown as it arrives.
    pending: RefCell<Option<(gtk::Label, String)>>,
    state: Cell<TurnState>,
    /// Push-to-talk is held (button or key).
    held: Cell<bool>,
    /// Called when the conversation changed (title, order) so the list can refresh.
    on_changed: Box<dyn Fn()>,
}

impl ConversationView {
    pub fn new(core: Rc<Core>, conversation: ConversationId, on_changed: impl Fn() + 'static) -> Rc<Self> {
        let (persona_name, history) = {
            let store = core.store();
            let conv = store.conversation(conversation).ok();
            let name = conv
                .and_then(|c| c.participants.first().copied())
                .and_then(|p| store.persona(p).ok())
                .map_or_else(|| "Persona".to_string(), |p| p.name);
            (name, store.messages(conversation).unwrap_or_default())
        };

        // Events from the core arrive on tokio threads; hand them to the GTK main loop.
        let (tx, rx) = async_channel::unbounded::<SessionEvent>();
        let session = {
            let _guard = core.rt.enter();
            Session::start(core.services.clone(), conversation, move |e| {
                let _ = tx.send_blocking(e);
            })
        };

        let transcript = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["transcript"]).build();
        let clamp = adw::Clamp::builder().maximum_size(820).child(&transcript).build();
        let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build();

        let banner = adw::Banner::new("");
        let status = gtk::Label::builder().css_classes(["dim-label", "caption"]).xalign(0.0).hexpand(true).build();
        let talk = gtk::Button::builder()
            .label("Hold to talk")
            .tooltip_text("Hold to talk; release to send. Keyboard: hold Space, or Ctrl+Space in the text field.")
            .css_classes(["pill", "suggested-action", "talk"])
            .build();
        let entry = gtk::Entry::builder().placeholder_text("Or type a message…").hexpand(true).build();
        let send = gtk::Button::builder().icon_name("mail-send-symbolic").tooltip_text("Send").css_classes(["circular"]).build();

        let input_row = gtk::Box::builder().spacing(8).build();
        input_row.append(&entry);
        input_row.append(&send);
        let bottom = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_top(8).margin_bottom(12).margin_start(12).margin_end(12).build();
        let talk_row = gtk::Box::builder().spacing(12).build();
        talk_row.append(&status);
        talk_row.append(&talk);
        bottom.append(&talk_row);
        bottom.append(&input_row);
        let bottom_clamp = adw::Clamp::builder().maximum_size(820).child(&bottom).build();

        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        content.append(&banner);
        content.append(&scroller);
        content.append(&bottom_clamp);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&content));

        let view = Rc::new(Self {
            root: toasts.clone().upcast(),
            core,
            session,
            transcript,
            scroller,
            status,
            banner,
            toasts,
            entry,
            talk,
            persona_name,
            pending: RefCell::new(None),
            state: Cell::new(TurnState::Idle),
            held: Cell::new(false),
            on_changed: Box::new(on_changed),
        });
        for m in &history {
            view.add_message(m);
        }
        view.set_status(TurnState::Idle);
        view.connect_input(&send);

        let weak = Rc::downgrade(&view);
        glib::spawn_future_local(async move {
            while let Ok(event) = rx.recv().await {
                let Some(view) = weak.upgrade() else { break };
                view.handle(event);
            }
        });
        view
    }

    fn connect_input(self: &Rc<Self>, send: &gtk::Button) {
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

    pub fn set_muted(&self, muted: bool) {
        self.session.set_muted(muted);
    }

    pub fn muted(&self) -> bool {
        Settings::load(&self.core.store()).map(|s| s.muted).unwrap_or(false)
    }

    pub fn focus_entry(&self) {
        self.entry.grab_focus();
    }

    fn handle(&self, event: SessionEvent) {
        match event {
            SessionEvent::State(s) => self.set_status(s),
            SessionEvent::UserMessage(m) => {
                self.add_message(&m);
                (self.on_changed)();
            }
            SessionEvent::AssistantDelta(t) => {
                let mut pending = self.pending.borrow_mut();
                if pending.is_none() {
                    let label = self.add_bubble(Role::Assistant, "", false);
                    *pending = Some((label, String::new()));
                }
                let (label, text) = pending.as_mut().unwrap();
                text.push_str(&t);
                label.set_text(text);
                drop(pending);
                self.scroll_to_end();
            }
            SessionEvent::AssistantDone(m) => {
                if let Some((label, _)) = self.pending.borrow_mut().take()
                    && let Some(row) = label.ancestor(gtk::ListBoxRow::static_type())
                {
                    self.transcript.remove(&row);
                }
                self.add_message(&m);
                (self.on_changed)();
            }
            SessionEvent::Error { message, retryable } => {
                // A failed reply shows nothing of itself; my message stays and can be retried.
                if let Some((label, _)) = self.pending.borrow_mut().take()
                    && let Some(row) = label.ancestor(gtk::ListBoxRow::static_type())
                {
                    self.transcript.remove(&row);
                }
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

    fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::builder().title(text).timeout(4).build());
    }

    fn set_status(&self, s: TurnState) {
        self.state.set(s);
        let text = match s {
            TurnState::Idle => "",
            TurnState::Recording => "Listening… release to send",
            TurnState::Transcribing => "Transcribing…",
            TurnState::Thinking => "Thinking… (press talk to interrupt)",
            TurnState::Speaking => "Speaking… (press talk to interrupt)",
        };
        self.status.set_text(text);
        self.talk.set_label(if s == TurnState::Recording { "Listening…" } else { "Hold to talk" });
    }

    fn add_message(&self, m: &Message) {
        let text = m.text.strip_suffix(agora_core::model::INTERRUPTED_MARKER).map_or(m.text.as_str(), str::trim_end);
        self.add_bubble(m.role, text, m.interrupted);
    }

    /// Adds a message bubble and returns its text label.
    fn add_bubble(&self, role: Role, text: &str, interrupted: bool) -> gtk::Label {
        let mine = role == Role::User;
        let label = gtk::Label::builder()
            .label(text)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .xalign(0.0)
            .css_classes(["bubble", if mine { "me" } else { "them" }])
            .build();
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .halign(if mine { gtk::Align::End } else { gtk::Align::Start })
            .margin_start(if mine { 64 } else { 0 })
            .margin_end(if mine { 0 } else { 64 })
            .build();
        if !mine {
            column.append(&gtk::Label::builder().label(&self.persona_name).xalign(0.0).css_classes(["caption-heading", "dim-label"]).build());
        }
        column.append(&label);
        if interrupted {
            column.append(&gtk::Label::builder().label("interrupted").xalign(0.0).css_classes(["caption", "dim-label"]).build());
        }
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

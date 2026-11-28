//! Main window: conversations on the left, the open conversation on the right.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use agora_core::model::ConversationId;
use gtk::{gdk, glib};

use crate::app::Core;
use crate::conversation_view::ConversationView;
use crate::{persona_editor, preferences};

pub struct Window {
    pub window: adw::ApplicationWindow,
    core: Rc<Core>,
    list: gtk::ListBox,
    content_page: adw::NavigationPage,
    content_view: adw::ToolbarView,
    split: adw::NavigationSplitView,
    mute: gtk::ToggleButton,
    menu_button: gtk::MenuButton,
    current: RefCell<Option<(ConversationId, Rc<ConversationView>)>>,
    /// Conversation ids in list order.
    ids: RefCell<Vec<ConversationId>>,
}

const CSS: &str = "
.bubble { border-radius: 14px; padding: 8px 12px; }
.bubble.me { background: alpha(@accent_bg_color, 0.18); }
.bubble.them { background: alpha(@window_fg_color, 0.07); }
.transcript { background: none; }
.transcript row { padding: 6px 12px; }
.talk { min-height: 44px; padding-left: 24px; padding-right: 24px; }
";

impl Window {
    pub fn new(app: &adw::Application, core: Rc<Core>) -> Rc<Self> {
        let css = gtk::CssProvider::new();
        css.load_from_string(CSS);
        gtk::style_context_add_provider_for_display(&gdk::Display::default().unwrap(), &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

        // Sidebar.
        let list = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
        let new_button = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text("New conversation").build();
        let prefs_button = gtk::Button::builder().icon_name("emblem-system-symbolic").tooltip_text("Preferences").build();
        let side_header = adw::HeaderBar::new();
        side_header.pack_start(&new_button);
        side_header.pack_end(&prefs_button);
        let side_view = adw::ToolbarView::new();
        side_view.add_top_bar(&side_header);
        side_view.set_content(Some(&gtk::ScrolledWindow::builder().child(&list).vexpand(true).build()));
        let side_page = adw::NavigationPage::new(&side_view, "Agora");

        // Content.
        let mute = gtk::ToggleButton::builder().icon_name("audio-volume-high-symbolic").tooltip_text("Mute the voice (text only)").build();
        let menu = gtk::gio::Menu::new();
        menu.append(Some("Rename…"), Some("win.rename"));
        menu.append(Some("Delete"), Some("win.delete"));
        let menu_button = gtk::MenuButton::builder().icon_name("view-more-symbolic").menu_model(&menu).tooltip_text("Conversation").build();
        let content_header = adw::HeaderBar::new();
        content_header.pack_end(&menu_button);
        content_header.pack_end(&mute);
        let content_view = adw::ToolbarView::new();
        content_view.add_top_bar(&content_header);
        let content_page = adw::NavigationPage::new(&content_view, "Agora");

        let split = adw::NavigationSplitView::builder().sidebar(&side_page).content(&content_page).build();
        split.set_min_sidebar_width(240.0);
        let window = adw::ApplicationWindow::builder().application(app).title("Agora").default_width(1100).default_height(760).content(&split).build();

        let w = Rc::new(Self {
            window,
            core,
            list,
            content_page,
            content_view,
            split,
            mute,
            menu_button,
            current: RefCell::new(None),
            ids: RefCell::new(Vec::new()),
        });
        w.show_empty();
        w.refresh_list();
        w.connect(&new_button, &prefs_button);
        w
    }

    fn connect(self: &Rc<Self>, new_button: &gtk::Button, prefs_button: &gtk::Button) {
        let me = Rc::downgrade(self);
        new_button.connect_clicked(move |_| {
            if let Some(w) = me.upgrade() {
                w.new_conversation();
            }
        });
        let me = Rc::downgrade(self);
        prefs_button.connect_clicked(move |_| {
            if let Some(w) = me.upgrade() {
                preferences::show(&w.window, w.core.clone());
            }
        });
        let me = Rc::downgrade(self);
        self.list.connect_row_activated(move |_, row| {
            if let Some(w) = me.upgrade() {
                let id = w.ids.borrow().get(row.index() as usize).copied();
                if let Some(id) = id {
                    w.open(id);
                }
            }
        });
        let me = Rc::downgrade(self);
        self.mute.connect_toggled(move |b| {
            b.set_icon_name(if b.is_active() { "audio-volume-muted-symbolic" } else { "audio-volume-high-symbolic" });
            if let Some(w) = me.upgrade()
                && let Some((_, v)) = w.current.borrow().as_ref()
                && v.muted() != b.is_active()
            {
                v.set_muted(b.is_active());
            }
        });

        let rename = gtk::gio::SimpleAction::new("rename", None);
        let me = Rc::downgrade(self);
        rename.connect_activate(move |_, _| {
            if let Some(w) = me.upgrade() {
                w.rename_current();
            }
        });
        let delete = gtk::gio::SimpleAction::new("delete", None);
        let me = Rc::downgrade(self);
        delete.connect_activate(move |_, _| {
            if let Some(w) = me.upgrade() {
                w.delete_current();
            }
        });
        self.window.add_action(&rename);
        self.window.add_action(&delete);

        self.connect_keys();

        // Losing focus while holding the key counts as releasing it.
        let me = Rc::downgrade(self);
        self.window.connect_is_active_notify(move |win| {
            if !win.is_active()
                && let Some(w) = me.upgrade()
                && let Some((_, v)) = w.current.borrow().as_ref()
            {
                v.release();
            }
        });
    }

    /// Hold Space (when not typing) or Ctrl+Space (anywhere) to talk.
    fn connect_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let me = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(w) = me.upgrade() else { return glib::Propagation::Proceed };
            let Some(view) = w.current.borrow().as_ref().map(|(_, v)| v.clone()) else { return glib::Propagation::Proceed };
            if key != gdk::Key::space {
                return glib::Propagation::Proceed;
            }
            let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
            if !ctrl && w.typing() {
                return glib::Propagation::Proceed;
            }
            view.press(); // repeats while held are ignored
            glib::Propagation::Stop
        });
        let me = Rc::downgrade(self);
        keys.connect_key_released(move |_, key, _, _| {
            if key == gdk::Key::space
                && let Some(w) = me.upgrade()
                && let Some((_, v)) = w.current.borrow().as_ref()
                && v.is_held()
            {
                v.release();
            }
        });
        self.window.add_controller(keys);
    }

    /// Whether keyboard focus is in a text field.
    fn typing(&self) -> bool {
        gtk::prelude::GtkWindowExt::focus(&self.window)
            .is_some_and(|f| f.is::<gtk::Text>() || f.is::<gtk::TextView>() || f.is::<gtk::Editable>())
    }

    pub fn refresh_list(&self) {
        while let Some(row) = self.list.row_at_index(0) {
            self.list.remove(&row);
        }
        let (convs, names) = {
            let store = self.core.store();
            let convs = store.conversations().unwrap_or_default();
            let names: Vec<String> = convs
                .iter()
                .map(|c| c.participants.first().and_then(|p| store.persona(*p).ok()).map_or_else(String::new, |p| p.name))
                .collect();
            (convs, names)
        };
        let current = self.current.borrow().as_ref().map(|(id, _)| *id);
        *self.ids.borrow_mut() = convs.iter().map(|c| c.id).collect();
        for (c, name) in convs.iter().zip(names) {
            let title = if c.title.is_empty() { "New conversation" } else { c.title.as_str() };
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(title)).subtitle(glib::markup_escape_text(&name)).activatable(true).build();
            self.list.append(&row);
            if Some(c.id) == current {
                self.list.select_row(Some(&row));
                self.content_page.set_title(title);
            }
        }
    }

    fn show_empty(self: &Rc<Self>) {
        let button = gtk::Button::builder().label("New conversation").halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
        let me = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(w) = me.upgrade() {
                w.new_conversation();
            }
        });
        let status = adw::StatusPage::builder()
            .icon_name("audio-input-microphone-symbolic")
            .title("Talk with an expert")
            .description("Pick a persona and hold the talk button (or Space) to speak.")
            .child(&button)
            .build();
        self.content_view.set_content(Some(&status));
        self.content_page.set_title("Agora");
        self.mute.set_sensitive(false);
        self.menu_button.set_sensitive(false);
    }

    fn new_conversation(self: &Rc<Self>) {
        let me = Rc::downgrade(self);
        persona_editor::choose(&self.window, self.core.clone(), move |persona| {
            let Some(w) = me.upgrade() else { return };
            let created = w.core.store().create_conversation(&[persona]);
            match created {
                Ok(c) => {
                    w.open(c.id);
                    w.refresh_list();
                }
                Err(e) => eprintln!("could not create a conversation: {e}"),
            }
        });
    }

    pub fn open(self: &Rc<Self>, id: ConversationId) {
        if self.current.borrow().as_ref().is_some_and(|(cur, _)| *cur == id) {
            self.split.set_show_content(true);
            return;
        }
        // Dropping the previous view ends its session (a reply in progress is cut off, keeping what was heard).
        self.current.borrow_mut().take();
        let me = Rc::downgrade(self);
        let view = ConversationView::new(self.core.clone(), id, move || {
            if let Some(w) = me.upgrade() {
                w.refresh_list();
            }
        });
        self.content_view.set_content(Some(&view.root));
        self.mute.set_sensitive(true);
        self.menu_button.set_sensitive(true);
        let muted = view.muted();
        *self.current.borrow_mut() = Some((id, view.clone()));
        self.mute.set_active(muted);
        self.refresh_list();
        self.split.set_show_content(true);
        view.focus_entry();
        // Focus in the entry means Space types; move focus to the transcript so Space talks right away.
        GtkWindowExt::set_focus(&self.window, None::<&gtk::Widget>);
    }

    fn rename_current(self: &Rc<Self>) {
        let Some(id) = self.current.borrow().as_ref().map(|(id, _)| *id) else { return };
        let title = self.core.store().conversation(id).map(|c| c.title).unwrap_or_default();
        let entry = gtk::Entry::builder().text(&title).activates_default(true).build();
        let dialog = adw::AlertDialog::builder().heading("Rename conversation").extra_child(&entry).default_response("rename").build();
        dialog.add_responses(&[("cancel", "Cancel"), ("rename", "Rename")]);
        dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
        let me = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            if response == "rename"
                && let Some(w) = me.upgrade()
            {
                let _ = w.core.store().rename_conversation(id, &entry.text());
                w.refresh_list();
            }
        });
        dialog.present(Some(&self.window));
    }

    fn delete_current(self: &Rc<Self>) {
        let Some(id) = self.current.borrow().as_ref().map(|(id, _)| *id) else { return };
        let dialog = adw::AlertDialog::new(Some("Delete this conversation?"), Some("Its messages are deleted for good."));
        dialog.add_responses(&[("cancel", "Cancel"), ("delete", "Delete")]);
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        let me = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            if response == "delete"
                && let Some(w) = me.upgrade()
            {
                w.current.borrow_mut().take();
                let _ = w.core.store().delete_conversation(id);
                w.show_empty();
                w.refresh_list();
            }
        });
        dialog.present(Some(&self.window));
    }
}

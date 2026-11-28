//! Main window: a "Chats" drawer on the left (hidden during a call) and the call in the middle.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use agora_core::model::ConversationId;
use gtk::{gdk, glib};

use crate::app::Core;
use crate::call_view::CallView;
use crate::{gallery_view, persona_editor, preferences};

pub struct Window {
    pub window: adw::ApplicationWindow,
    core: Rc<Core>,
    list: gtk::ListBox,
    drawer: adw::OverlaySplitView,
    content_view: adw::ToolbarView,
    title: adw::WindowTitle,
    menu_button: gtk::MenuButton,
    current: RefCell<Option<(ConversationId, Rc<CallView>)>>,
    /// Conversation ids in list order.
    ids: RefCell<Vec<ConversationId>>,
}

const CSS: &str = "
.stage { background: alpha(@window_fg_color, 0.03); }
.tile {
  background: @card_bg_color;
  border-radius: 24px;
  padding: 36px 48px;
  min-width: 240px;
  box-shadow: 0 1px 3px alpha(black, 0.2);
  transition: box-shadow 200ms;
}
@keyframes ring {
  from { box-shadow: 0 0 0 3px alpha(@accent_color, 0.9), 0 0 0 3px alpha(@accent_color, 0.4); }
  to   { box-shadow: 0 0 0 3px alpha(@accent_color, 0.9), 0 0 0 14px alpha(@accent_color, 0.0); }
}
@keyframes ring-green {
  from { box-shadow: 0 0 0 3px alpha(@success_color, 0.9), 0 0 0 3px alpha(@success_color, 0.4); }
  to   { box-shadow: 0 0 0 3px alpha(@success_color, 0.9), 0 0 0 14px alpha(@success_color, 0.0); }
}
.tile.speaking { animation: ring 900ms ease-out infinite; }
.tile.listening { animation: ring-green 900ms ease-out infinite; }
.tile.thinking { box-shadow: 0 0 0 2px alpha(@window_fg_color, 0.3); }
.callbar button { min-height: 56px; padding-top: 0; padding-bottom: 0; }
.callbar .talk { padding-left: 28px; padding-right: 28px; }
.callbar .callbutton { min-width: 56px; padding-left: 0; padding-right: 0; border-radius: 9999px; }
.callbar .callbutton.destructive-action { background: @destructive_bg_color; color: white; }
.transcript { background: none; }
.transcript row { padding: 8px 14px; }
";

impl Window {
    pub fn new(app: &adw::Application, core: Rc<Core>) -> Rc<Self> {
        let css = gtk::CssProvider::new();
        css.load_from_string(CSS);
        gtk::style_context_add_provider_for_display(&gdk::Display::default().unwrap(), &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

        // Calls drawer.
        let list = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
        let new_button = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text("New chat").build();
        let gallery_button = gtk::Button::builder().icon_name("view-grid-symbolic").tooltip_text("Persona gallery").build();
        let prefs_button = gtk::Button::builder().icon_name("emblem-system-symbolic").tooltip_text("Preferences").build();
        let side_header = adw::HeaderBar::builder().show_end_title_buttons(false).build();
        side_header.set_title_widget(Some(&adw::WindowTitle::new("Chats", "")));
        side_header.pack_start(&new_button);
        side_header.pack_start(&gallery_button);
        side_header.pack_end(&prefs_button);
        let side_view = adw::ToolbarView::new();
        side_view.add_top_bar(&side_header);
        side_view.set_content(Some(&gtk::ScrolledWindow::builder().child(&list).vexpand(true).build()));

        // Content.
        let calls_toggle = gtk::ToggleButton::builder().icon_name("sidebar-show-symbolic").tooltip_text("Chats").active(true).build();
        let menu = gtk::gio::Menu::new();
        menu.append(Some("Rename…"), Some("win.rename"));
        menu.append(Some("Delete"), Some("win.delete"));
        let menu_button = gtk::MenuButton::builder().icon_name("view-more-symbolic").menu_model(&menu).tooltip_text("Conversation").build();
        let title = adw::WindowTitle::new("Agora", "");
        let content_header = adw::HeaderBar::new();
        content_header.set_title_widget(Some(&title));
        content_header.pack_start(&calls_toggle);
        content_header.pack_end(&menu_button);
        let content_view = adw::ToolbarView::new();
        content_view.add_top_bar(&content_header);

        let drawer = adw::OverlaySplitView::builder().sidebar(&side_view).content(&content_view).min_sidebar_width(240.0).max_sidebar_width(300.0).build();
        calls_toggle.bind_property("active", &drawer, "show-sidebar").bidirectional().sync_create().build();
        let window = adw::ApplicationWindow::builder().application(app).title("Agora").default_width(1200).default_height(760).content(&drawer).build();

        let w = Rc::new(Self {
            window,
            core,
            list,
            drawer,
            content_view,
            title,
            menu_button,
            current: RefCell::new(None),
            ids: RefCell::new(Vec::new()),
        });
        w.show_empty();
        w.refresh_list();
        w.connect(&new_button, &prefs_button);
        let me = Rc::downgrade(&w);
        gallery_button.connect_clicked(move |_| {
            if let Some(w) = me.upgrade() {
                w.show_gallery();
            }
        });
        w
    }

    fn connect(self: &Rc<Self>, new_button: &gtk::Button, prefs_button: &gtk::Button) {
        let me = Rc::downgrade(self);
        new_button.connect_clicked(move |_| {
            if let Some(w) = me.upgrade() {
                w.new_call();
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
        GtkWindowExt::focus(&self.window).is_some_and(|f| f.is::<gtk::Text>() || f.is::<gtk::TextView>() || f.is::<gtk::Editable>())
    }

    pub fn refresh_list(&self) {
        while let Some(row) = self.list.row_at_index(0) {
            self.list.remove(&row);
        }
        let (convs, names, pictures) = {
            let store = self.core.store();
            let convs = store.conversations().unwrap_or_default();
            let names: Vec<String> = convs
                .iter()
                .map(|c| c.participants.iter().filter_map(|p| store.persona(*p).ok()).map(|p| p.name).collect::<Vec<_>>().join(", "))
                .collect();
            (convs, names, store.avatars().unwrap_or_default())
        };
        let current = self.current.borrow().as_ref().map(|(id, _)| *id);
        *self.ids.borrow_mut() = convs.iter().map(|c| c.id).collect();
        for (c, name) in convs.iter().zip(names) {
            let title = if c.title.is_empty() { "New conversation" } else { c.title.as_str() };
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&name))
                .subtitle(glib::markup_escape_text(title))
                .activatable(true)
                .build();
            // A chat shows its first persona's picture.
            let picture = c.participants.first().and_then(|p| pictures.get(p)).map(Vec::as_slice);
            row.add_prefix(&crate::avatars::avatar(&name, picture, 32));
            self.list.append(&row);
            if Some(c.id) == current {
                self.list.select_row(Some(&row));
                self.title.set_title(&name);
                self.title.set_subtitle(title);
            }
        }
    }

    fn show_empty(self: &Rc<Self>) {
        let button = gtk::Button::builder().label("New chat").halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
        let me = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(w) = me.upgrade() {
                w.new_call();
            }
        });
        let gallery = gtk::Button::builder().label("Persona gallery").halign(gtk::Align::Center).css_classes(["pill"]).build();
        let me = Rc::downgrade(self);
        gallery.connect_clicked(move |_| {
            if let Some(w) = me.upgrade() {
                w.show_gallery();
            }
        });
        let buttons = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).halign(gtk::Align::Center).build();
        buttons.append(&button);
        buttons.append(&gallery);
        let status = adw::StatusPage::builder()
            .icon_name(crate::ICON_NAME)
            .title("Talk with an expert")
            .description("Start a new chat with a persona, or pick up one from the list. Ready-made personas are in the gallery.")
            .child(&buttons)
            .build();
        self.content_view.set_content(Some(&status));
        self.title.set_title("Agora");
        self.title.set_subtitle("");
        self.menu_button.set_sensitive(false);
        self.drawer.set_show_sidebar(true);
    }

    pub fn show_gallery(self: &Rc<Self>) {
        gallery_view::show(&self.window, self.core.clone(), || {});
    }

    fn new_call(self: &Rc<Self>) {
        let me = Rc::downgrade(self);
        persona_editor::choose(&self.window, self.core.clone(), move |personas| {
            let Some(w) = me.upgrade() else { return };
            let created = w.core.store().create_conversation(&personas);
            match created {
                Ok(c) => w.open(c.id),
                Err(e) => eprintln!("could not create a conversation: {e}"),
            }
        });
    }

    pub fn open(self: &Rc<Self>, id: ConversationId) {
        if self.current.borrow().as_ref().is_some_and(|(cur, _)| *cur == id) {
            self.drawer.set_show_sidebar(false);
            return;
        }
        // Dropping the previous view ends its session (a reply in progress is cut off, keeping what was heard).
        self.current.borrow_mut().take();
        let (me, me2, me3) = (Rc::downgrade(self), Rc::downgrade(self), Rc::downgrade(self));
        let view = CallView::new(
            self.core.clone(),
            id,
            move || {
                if let Some(w) = me.upgrade() {
                    w.refresh_list();
                }
            },
            move || {
                if let Some(w) = me2.upgrade() {
                    w.end_call();
                }
            },
            move || {
                if let Some(w) = me3.upgrade() {
                    w.add_person();
                }
            },
        );
        self.content_view.set_content(Some(&view.root));
        self.menu_button.set_sensitive(true);
        *self.current.borrow_mut() = Some((id, view));
        self.refresh_list();
        self.drawer.set_show_sidebar(false);
        // No text field focused, so Space talks right away.
        GtkWindowExt::set_focus(&self.window, None::<&gtk::Widget>);
    }

    /// Adds a persona to the running call: it takes part from my next message.
    fn add_person(self: &Rc<Self>) {
        let Some((id, _)) = self.current.borrow().as_ref().map(|(id, v)| (*id, v.clone())) else { return };
        let exclude = self.core.store().conversation(id).map(|c| c.participants).unwrap_or_default();
        let me = Rc::downgrade(self);
        persona_editor::add_one(&self.window, self.core.clone(), exclude, move |persona| {
            let Some(w) = me.upgrade() else { return };
            let added = w.core.store().add_participant(id, persona).and_then(|_| w.core.store().persona(persona));
            match added {
                Ok(p) => {
                    if let Some((_, v)) = w.current.borrow().as_ref() {
                        v.add_persona(&p);
                    }
                    w.refresh_list();
                }
                Err(e) => eprintln!("could not add the persona: {e}"),
            }
        });
    }

    /// Hangs up: stops the persona if it is talking; the conversation stays saved and can be rejoined.
    fn end_call(self: &Rc<Self>) {
        self.current.borrow_mut().take();
        self.list.unselect_all();
        self.show_empty();
        self.refresh_list();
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

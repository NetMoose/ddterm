use crate::i18n::{Catalog, Msg};
use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use vte4::prelude::*;

// PCRE2 flags accepted by VTE's search API.
const CASELESS: u32 = 0x0000_0008;
const MULTILINE: u32 = 0x0000_0400;

pub(crate) struct TerminalSearch {
    pub(crate) widget: gtk::Box,
    buttons: [(gtk::Button, Msg); 3],
    entry: gtk::Entry,
    feedback: gtk::Label,
    terminal: RefCell<Option<vte4::Terminal>>,
}

impl TerminalSearch {
    pub(crate) fn new() -> Rc<Self> {
        let widget = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        widget.add_css_class("ddterm-search");
        widget.set_visible(false);
        let entry = gtk::Entry::builder().hexpand(true).build();

        let feedback = gtk::Label::new(None);
        feedback.set_visible(false);
        let previous = gtk::Button::from_icon_name("go-up-symbolic");
        let next = gtk::Button::from_icon_name("go-down-symbolic");
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        widget.append(&entry);
        widget.append(&feedback);
        widget.append(&previous);
        widget.append(&next);
        widget.append(&close);

        let search = Rc::new(Self {
            buttons: [
                (previous.clone(), Msg::Previous),
                (next.clone(), Msg::Next),
                (close.clone(), Msg::CloseSearch),
            ],
            widget,
            entry,
            feedback,
            terminal: RefCell::new(None),
        });
        let weak = Rc::downgrade(&search);
        search.entry.connect_changed(move |_| {
            if let Some(search) = weak.upgrade() {
                search.update_query();
            }
        });
        let weak = Rc::downgrade(&search);
        search.entry.connect_activate(move |_| {
            if let Some(search) = weak.upgrade() {
                search.navigate(false);
            }
        });
        for (button, backwards) in [(previous, true), (next, false)] {
            let weak = Rc::downgrade(&search);
            button.connect_clicked(move |_| {
                if let Some(search) = weak.upgrade() {
                    search.navigate(backwards);
                }
            });
        }
        let weak = Rc::downgrade(&search);
        close.connect_clicked(move |_| {
            if let Some(search) = weak.upgrade() {
                search.close(true);
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(&search);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape
                && let Some(search) = weak.upgrade()
            {
                search.close(true);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        search.widget.add_controller(keys);
        search
    }

    pub(crate) fn translate(&self, c: &Catalog) {
        let find = c.text(Msg::Find);
        self.entry.set_placeholder_text(Some(&find));
        self.entry
            .update_property(&[gtk::accessible::Property::Label(&find)]);
        self.feedback.set_text(&c.text(Msg::NoMatches));
        for (button, key) in &self.buttons {
            crate::window::tooltip(button, &c.text(*key));
        }
    }

    pub(crate) fn open(&self, terminal: vte4::Terminal) {
        if self.terminal.borrow().as_ref() != Some(&terminal) {
            self.close(false);
            terminal.search_set_wrap_around(true);
            self.terminal.replace(Some(terminal));
        }
        self.widget.set_visible(true);
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
    }

    pub(crate) fn close(&self, restore_focus: bool) {
        let Some(terminal) = self.terminal.take() else {
            return;
        };
        Self::clear_query(&terminal);
        self.widget.set_visible(false);
        self.entry.set_text("");
        self.feedback.set_visible(false);
        if restore_focus {
            terminal.grab_focus();
        }
    }

    fn update_query(&self) {
        let current = self.terminal.borrow();
        let Some(terminal) = current.as_ref() else {
            return;
        };
        let query = self.entry.text();
        if query.is_empty() {
            Self::clear_query(terminal);
            self.feedback.set_visible(false);
            return;
        }
        let literal = glib::Regex::escape_string(&query);
        let regex = vte4::Regex::for_search(&literal, CASELESS | MULTILINE);
        // VTE starts at the current selection and skips its logical line.
        terminal.unselect_all();
        terminal.search_set_regex(regex.as_ref().ok(), 0);
        self.show_result(regex.is_ok() && terminal.search_find_previous());
    }

    fn navigate(&self, backwards: bool) {
        if let Some(terminal) = self.terminal.borrow().as_ref()
            && terminal.search_get_regex().is_some()
        {
            let find = if backwards {
                vte4::Terminal::search_find_previous
            } else {
                vte4::Terminal::search_find_next
            };
            let had_match = terminal.has_selection();
            // If wrapping skipped the only match, VTE has now cleared the
            // selection. Searching from the viewport can select it again.
            self.show_result(find(terminal) || (had_match && find(terminal)));
        }
    }

    fn clear_query(terminal: &vte4::Terminal) {
        if terminal.search_get_regex().is_some() {
            terminal.search_set_regex(None, 0);
            terminal.unselect_all();
        }
    }

    fn show_result(&self, found: bool) {
        self.feedback.set_visible(!found);
    }
}

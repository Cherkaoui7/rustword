use crate::document::{
    Align, BreakBefore, Document, FontFamily, ListStyle, PageLayout, PageOrientation, PageSize,
    TextStyle, ordered,
};
use crate::editor::{self, EditorAction};
use crate::file;
use eframe::egui::{
    self, Align as UiAlign, Button, Color32, ComboBox, FontId, Key, Layout, Modifiers, RichText,
    ScrollArea, Slider, Stroke, Vec2,
};
use std::path::{Path, PathBuf};

#[derive(Clone)]
struct HistoryEntry {
    document: Document,
    caret: usize,
    anchor: Option<usize>,
    typing_style: TextStyle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Home,
    Insert,
    Layout,
    View,
}

#[derive(Clone, Copy)]
enum PendingAction {
    New,
    NewFromTemplate,
    Open,
    Exit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DocumentTemplate {
    Letter,
    Report,
    Cv,
    Assignment,
}

impl DocumentTemplate {
    const ALL: [Self; 4] = [Self::Letter, Self::Report, Self::Cv, Self::Assignment];

    fn name(self) -> &'static str {
        match self {
            Self::Letter => "Letter",
            Self::Report => "Report",
            Self::Cv => "CV",
            Self::Assignment => "Assignment",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Letter => "A formal letter with recipient and closing sections.",
            Self::Report => "A structured report with summary, findings, and conclusion.",
            Self::Cv => "A CV layout with experience, education, and skills.",
            Self::Assignment => "An assignment layout with introduction and conclusion.",
        }
    }

    fn content(self) -> &'static str {
        match self {
            Self::Letter => {
                "Your Name\nYour Street Address\nCity, State ZIP\n\n[Date]\n\nRecipient Name\nRecipient Address\n\nDear [Recipient Name],\n\n[Write your letter here.]\n\nSincerely,\nYour Name"
            }
            Self::Report => {
                "Report Title\nPrepared by: Your Name\nDate: [Date]\n\nExecutive Summary\n[Summarize your findings here.]\n\nIntroduction\n[Introduce the topic and purpose of this report.]\n\nFindings\n[Present your findings and supporting evidence.]\n\nConclusion\n[Summarize your results and recommend next steps.]"
            }
            Self::Cv => {
                "Your Name\nProfessional title\nEmail | Phone | Location\n\nProfessional Summary\n[Write a brief summary of your experience and goals.]\n\nWork Experience\nJob Title | Company | Dates\n[Describe your responsibilities and achievements.]\n\nEducation\nDegree | School | Graduation year\n\nSkills\n[List your relevant skills.]"
            }
            Self::Assignment => {
                "Assignment Title\nStudent Name | Course | Date\n\nIntroduction\n[Introduce the topic and state your main idea.]\n\nMain Body\n[Develop your ideas with examples and evidence.]\n\nConclusion\n[Summarize your key points.]"
            }
        }
    }
}

#[derive(Clone, Copy)]
enum PageTextTarget {
    Header,
    Footer,
}

struct Notice {
    text: String,
    error: bool,
}

pub struct RustWordApp {
    document: Document,
    clean_document: Option<Document>,
    path: Option<PathBuf>,
    dirty: bool,
    caret: usize,
    anchor: Option<usize>,
    typing_style: TextStyle,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    tab: Tab,
    zoom: f32,
    show_ribbon: bool,
    show_ruler: bool,
    pending: Option<PendingAction>,
    show_templates: bool,
    editing_page_text: Option<PageTextTarget>,
    page_text_draft: String,
    show_about: bool,
    show_shortcuts: bool,
    notice: Option<Notice>,
    pages: usize,
    current_page: usize,
    cursor_move: Option<editor::CursorMove>,
}

impl RustWordApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_fonts(crate::fonts::load_fonts());
        cc.egui_ctx.style_mut(|style| {
            style.visuals = egui::Visuals::light();
            let button_font = style
                .text_styles
                .get(&egui::TextStyle::Button)
                .cloned()
                .unwrap_or_else(|| FontId::proportional(12.5));
            style.text_styles.insert(
                egui::TextStyle::Button,
                FontId::new(
                    button_font.size,
                    egui::FontFamily::Name("Segoe UI-Bold".into()),
                ),
            );
            style.spacing.item_spacing = Vec2::new(7.0, 6.0);
            style.spacing.button_padding = Vec2::new(10.0, 5.0);
            style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(232, 237, 244);
            style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(232, 237, 244);
            style.visuals.widgets.inactive.fg_stroke.color = Color32::BLACK;
            style.visuals.widgets.hovered.bg_fill = Color32::BLACK;
            style.visuals.widgets.hovered.weak_bg_fill = Color32::BLACK;
            style.visuals.widgets.hovered.fg_stroke.color = Color32::WHITE;
            style.visuals.widgets.active.bg_fill = Color32::BLACK;
            style.visuals.widgets.active.weak_bg_fill = Color32::BLACK;
            style.visuals.widgets.active.fg_stroke.color = Color32::WHITE;
            style.visuals.widgets.open.bg_fill = Color32::from_rgb(232, 237, 244);
            style.visuals.widgets.open.weak_bg_fill = Color32::from_rgb(232, 237, 244);
            style.visuals.widgets.open.fg_stroke.color = Color32::BLACK;
            style.visuals.selection.bg_fill = Color32::from_rgb(185, 211, 246);
            style.visuals.hyperlink_color = Color32::from_rgb(32, 91, 170);
        });
        Self {
            document: Document::default(),
            clean_document: Some(Document::default()),
            path: None,
            dirty: false,
            caret: 0,
            anchor: None,
            typing_style: TextStyle::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            tab: Tab::Home,
            zoom: 1.0,
            show_ribbon: true,
            show_ruler: true,
            pending: None,
            show_templates: false,
            editing_page_text: None,
            page_text_draft: String::new(),
            show_about: false,
            show_shortcuts: false,
            notice: None,
            pages: 1,
            current_page: 1,
            cursor_move: None,
        }
    }

    fn selection(&self) -> (usize, usize) {
        ordered(self.anchor.unwrap_or(self.caret), self.caret)
    }

    fn has_selection(&self) -> bool {
        let (start, end) = self.selection();
        start != end
    }

    fn snapshot(&self) -> HistoryEntry {
        HistoryEntry {
            document: self.document.clone(),
            caret: self.caret,
            anchor: self.anchor,
            typing_style: self.typing_style,
        }
    }

    fn record_history(&mut self) {
        self.undo.push(self.snapshot());
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.refresh_dirty();
    }

    fn undo(&mut self) {
        if let Some(entry) = self.undo.pop() {
            self.redo.push(self.snapshot());
            self.restore(entry);
            self.refresh_dirty();
        }
    }

    fn redo(&mut self) {
        if let Some(entry) = self.redo.pop() {
            self.undo.push(self.snapshot());
            self.restore(entry);
            self.refresh_dirty();
        }
    }

    fn refresh_dirty(&mut self) {
        self.dirty = self
            .clean_document
            .as_ref()
            .is_none_or(|document| document != &self.document);
    }

    fn restore(&mut self, entry: HistoryEntry) {
        self.document = entry.document;
        self.caret = entry.caret.min(self.document.len());
        self.anchor = entry.anchor;
        self.typing_style = entry.typing_style;
    }

    fn format_text(&mut self, update: impl Fn(&mut TextStyle) + Copy) {
        if self.has_selection() {
            let (start, end) = self.selection();
            self.record_history();
            self.document.apply_style(start, end, update);
        }
        update(&mut self.typing_style);
    }

    fn format_paragraphs(&mut self, update: impl Fn(&mut crate::document::Paragraph)) {
        self.record_history();
        self.document
            .update_paragraphs(self.selection().0, self.selection().1, update);
        self.refresh_dirty();
    }

    fn update_page_layout(&mut self, update: impl FnOnce(&mut PageLayout)) {
        let mut layout = self.document.page_layout;
        update(&mut layout);
        if layout != self.document.page_layout {
            self.record_history();
            self.document.page_layout = layout;
            self.refresh_dirty();
        }
    }

    fn insert_document_break(&mut self, kind: BreakBefore) {
        self.record_history();
        if self.has_selection() {
            let (start, end) = self.selection();
            self.caret = self.document.delete_range(start, end);
            self.anchor = None;
        }
        self.caret = self.document.insert_break(self.caret, kind);
        self.anchor = None;
        self.refresh_dirty();
    }

    fn insert(&mut self, text: String) {
        self.record_history();
        let (start, end) = self.selection();
        let style = if start != end {
            self.document.style_at(start)
        } else {
            self.typing_style
        };
        let mut caret = self.caret;
        if start != end {
            caret = self.document.delete_range(start, end);
        }
        caret = self.document.insert_text(caret, &text, style);
        self.caret = caret;
        self.anchor = None;
    }

    fn delete_selection(&mut self) {
        if !self.has_selection() {
            return;
        }
        self.record_history();
        let (start, end) = self.selection();
        self.caret = self.document.delete_range(start, end);
        self.anchor = None;
    }

    fn apply_editor_action(&mut self, action: EditorAction) {
        match action {
            EditorAction::Selection { caret, anchor } => {
                self.caret = caret.min(self.document.len());
                self.anchor = anchor;
                self.typing_style = self.document.style_at(self.selection().0);
            }
            EditorAction::Insert(text) => self.insert(text),
            EditorAction::Backspace => {
                if self.has_selection() {
                    self.delete_selection();
                } else if self.caret > 0 {
                    self.record_history();
                    self.caret = self.document.delete_range(self.caret - 1, self.caret);
                    self.anchor = None;
                }
            }
            EditorAction::Delete => {
                if self.has_selection() {
                    self.delete_selection();
                } else if self.caret < self.document.len() {
                    self.record_history();
                    self.document.delete_range(self.caret, self.caret + 1);
                }
            }
            EditorAction::DeleteSelection => self.delete_selection(),
            EditorAction::ToggleBold => {
                let value = !self.typing_style.bold;
                self.format_text(|style| style.bold = value);
            }
            EditorAction::ToggleItalic => {
                let value = !self.typing_style.italic;
                self.format_text(|style| style.italic = value);
            }
            EditorAction::ToggleUnderline => {
                let value = !self.typing_style.underline;
                self.format_text(|style| style.underline = value);
            }
            EditorAction::SelectAll => {
                self.anchor = Some(0);
                self.caret = self.document.len();
            }
        }
    }

    fn title(&self) -> String {
        let name = self
            .path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .unwrap_or("Document1");
        format!("{}{} — RustWord", name, if self.dirty { " *" } else { "" })
    }

    fn set_notice(&mut self, text: impl Into<String>, error: bool) {
        self.notice = Some(Notice {
            text: text.into(),
            error,
        });
    }

    fn new_document(&mut self) {
        self.document = Document::default();
        self.clean_document = Some(self.document.clone());
        self.path = None;
        self.dirty = false;
        self.caret = 0;
        self.anchor = None;
        self.typing_style = TextStyle::default();
        self.undo.clear();
        self.redo.clear();
        self.show_templates = false;
        self.set_notice("New document created", false);
    }

    fn request_template_document(&mut self) {
        if self.dirty {
            self.pending = Some(PendingAction::NewFromTemplate);
        } else {
            self.show_templates = true;
        }
    }

    fn create_template_document(&mut self, template: DocumentTemplate) {
        self.document = template_document(template);
        self.clean_document = None;
        self.path = None;
        self.dirty = true;
        self.caret = 0;
        self.anchor = None;
        self.typing_style = self.document.style_at(0);
        self.undo.clear();
        self.redo.clear();
        self.show_templates = false;
        self.set_notice(format!("{} template created", template.name()), false);
    }

    fn edit_page_text(&mut self, target: PageTextTarget) {
        self.page_text_draft = match target {
            PageTextTarget::Header => self.document.header.clone(),
            PageTextTarget::Footer => self.document.footer.clone(),
        };
        self.editing_page_text = Some(target);
    }

    fn save_page_text(&mut self, target: PageTextTarget) {
        if self.page_text_draft
            != match target {
                PageTextTarget::Header => self.document.header.as_str(),
                PageTextTarget::Footer => self.document.footer.as_str(),
            }
        {
            self.record_history();
            match target {
                PageTextTarget::Header => self.document.header = self.page_text_draft.clone(),
                PageTextTarget::Footer => self.document.footer = self.page_text_draft.clone(),
            }
            self.refresh_dirty();
        }
        self.editing_page_text = None;
    }

    fn toggle_page_numbers(&mut self) {
        self.record_history();
        self.document.page_numbers = !self.document.page_numbers;
        self.refresh_dirty();
        self.set_notice(
            if self.document.page_numbers {
                "Page numbers added"
            } else {
                "Page numbers removed"
            },
            false,
        );
    }

    fn request_new(&mut self) {
        if self.dirty {
            self.pending = Some(PendingAction::New);
        } else {
            self.new_document();
        }
    }

    fn request_open(&mut self) {
        if self.dirty {
            self.pending = Some(PendingAction::Open);
        } else {
            self.open_document();
        }
    }

    fn open_document(&mut self) {
        let Some(path) = file_dialog()
            .add_filter("All supported documents", &["rwd", "rtf", "txt", "md"])
            .add_filter("RustWord document", &["rwd"])
            .add_filter("Rich Text Format", &["rtf"])
            .add_filter("Plain text", &["txt", "md"])
            .pick_file()
        else {
            return;
        };
        self.open_path(path);
    }

    fn open_path(&mut self, path: PathBuf) {
        match file::load(&path) {
            Ok(document) => {
                self.document = document;
                self.clean_document = Some(self.document.clone());
                self.path = Some(path);
                self.dirty = false;
                self.caret = 0;
                self.anchor = None;
                self.typing_style = self.document.style_at(0);
                self.undo.clear();
                self.redo.clear();
                self.set_notice("Document opened", false);
            }
            Err(error) => self.set_notice(error, true),
        }
    }

    fn save_document(&mut self) -> bool {
        if self.path.is_none() {
            return self.save_document_as();
        }
        self.save_to_path()
    }

    fn save_document_as(&mut self) -> bool {
        let Some(mut path) = save_dialog()
            .add_filter("RustWord document", &["rwd"])
            .add_filter("Word-compatible Rich Text", &["rtf"])
            .add_filter("Plain text", &["txt"])
            .set_file_name(
                self.path
                    .as_deref()
                    .and_then(Path::file_name)
                    .and_then(|n| n.to_str())
                    .unwrap_or("Document1.rwd"),
            )
            .save_file()
        else {
            return false;
        };
        if path.extension().is_none() {
            path.set_extension("rwd");
        }
        self.path = Some(path);
        self.save_to_path()
    }

    fn save_to_path(&mut self) -> bool {
        let Some(path) = self.path.clone() else {
            return false;
        };
        match file::save(&path, &self.document) {
            Ok(()) => {
                self.clean_document = Some(self.document.clone());
                self.dirty = false;
                self.set_notice(format!("Saved to {}", path.display()), false);
                true
            }
            Err(error) => {
                self.set_notice(error, true);
                false
            }
        }
    }

    fn export_html(&mut self) {
        let Some(mut path) = save_dialog()
            .add_filter("Web page", &["html"])
            .set_file_name("Document1.html")
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("html");
        }
        match file::save(&path, &self.document) {
            Ok(()) => self.set_notice(format!("Exported to {}", path.display()), false),
            Err(error) => self.set_notice(error, true),
        }
    }

    fn continue_pending(&mut self, ctx: &egui::Context, pending: PendingAction) {
        match pending {
            PendingAction::New => self.new_document(),
            PendingAction::NewFromTemplate => self.show_templates = true,
            PendingAction::Open => self.open_document(),
            PendingAction::Exit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn dialog_open(&self) -> bool {
        self.pending.is_some()
            || self.show_templates
            || self.editing_page_text.is_some()
            || self.show_about
            || self.show_shortcuts
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut shift_ctrl = Modifiers::CTRL;
        shift_ctrl.shift = true;
        let (new, open, save, save_as, undo, redo, zoom_in, zoom_out, zoom_reset) =
            ctx.input_mut(|input| {
                (
                    input.consume_key(Modifiers::CTRL, Key::N),
                    input.consume_key(Modifiers::CTRL, Key::O),
                    input.consume_key(Modifiers::CTRL, Key::S),
                    input.consume_key(shift_ctrl, Key::S),
                    input.consume_key(Modifiers::CTRL, Key::Z),
                    input.consume_key(Modifiers::CTRL, Key::Y),
                    input.consume_key(Modifiers::CTRL, Key::Plus),
                    input.consume_key(Modifiers::CTRL, Key::Minus),
                    input.consume_key(Modifiers::CTRL, Key::Num0),
                )
            });
        if new {
            self.request_new();
        }
        if open {
            self.request_open();
        }
        if save_as {
            self.save_document_as();
        } else if save {
            self.save_document();
        }
        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        if zoom_in {
            self.zoom = (self.zoom + 0.1).min(2.0);
        }
        if zoom_out {
            self.zoom = (self.zoom - 0.1).max(0.6);
        }
        if zoom_reset {
            self.zoom = 1.0;
        }
    }

    fn title_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("title-bar")
            .exact_height(45.0)
            .frame(
                egui::Frame::new()
                    .fill(Color32::WHITE)
                    .inner_margin(egui::Margin::symmetric(14, 7)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let logo = egui::Frame::new()
                        .fill(Color32::from_rgb(35, 93, 171))
                        .corner_radius(5.0)
                        .inner_margin(egui::Margin::symmetric(8, 3));
                    logo.show(ui, |ui| {
                        ui.label(
                            RichText::new("R")
                                .color(Color32::WHITE)
                                .font(FontId::proportional(20.0))
                                .strong(),
                        );
                    });
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new("RustWord")
                            .size(17.0)
                            .strong()
                            .color(Color32::from_rgb(30, 50, 75)),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.label(
                        RichText::new(self.title().replace(" — RustWord", ""))
                            .size(13.0)
                            .color(Color32::from_gray(85)),
                    );
                    ui.with_layout(Layout::right_to_left(UiAlign::Center), |ui| {
                        ui.label(
                            RichText::new("Native • Rust")
                                .size(11.5)
                                .color(Color32::from_gray(125)),
                        );
                        ui.add_space(8.0);
                        if ui.button("About").on_hover_text("About RustWord").clicked() {
                            self.show_about = true;
                        }
                        if ui
                            .add_enabled(!self.redo.is_empty(), Button::new("Redo"))
                            .on_hover_text("Redo (Ctrl+Y)")
                            .clicked()
                        {
                            self.redo();
                        }
                        if ui
                            .add_enabled(!self.undo.is_empty(), Button::new("Undo"))
                            .on_hover_text("Undo (Ctrl+Z)")
                            .clicked()
                        {
                            self.undo();
                        }
                    });
                });
            });
    }

    fn tabs(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("tabs")
            .exact_height(39.0)
            .frame(
                egui::Frame::new()
                    .fill(Color32::WHITE)
                    .inner_margin(egui::Margin::symmetric(12, 3)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    file_menu_button(ui, |ui| {
                        ui.set_min_width(225.0);
                        if ui.button("New                         Ctrl+N").clicked() {
                            ui.close_menu();
                            self.request_new();
                        }
                        if ui.button("New from template…").clicked() {
                            ui.close_menu();
                            self.request_template_document();
                        }
                        if ui.button("Open…                     Ctrl+O").clicked() {
                            ui.close_menu();
                            self.request_open();
                        }
                        ui.separator();
                        if ui.button("Save                        Ctrl+S").clicked() {
                            ui.close_menu();
                            self.save_document();
                        }
                        if ui.button("Save As…             Ctrl+Shift+S").clicked() {
                            ui.close_menu();
                            self.save_document_as();
                        }
                        if ui.button("Export as HTML…").clicked() {
                            ui.close_menu();
                            self.export_html();
                        }
                        ui.separator();
                        if ui.button("Keyboard shortcuts").clicked() {
                            ui.close_menu();
                            self.show_shortcuts = true;
                        }
                        if ui.button("Exit").clicked() {
                            ui.close_menu();
                            if self.dirty {
                                self.pending = Some(PendingAction::Exit);
                            } else {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                    });
                    ui.separator();
                    for (tab, label) in [
                        (Tab::Home, "Home"),
                        (Tab::Insert, "Insert"),
                        (Tab::Layout, "Layout"),
                        (Tab::View, "View"),
                    ] {
                        let selected = self.tab == tab && self.show_ribbon;
                        let button = Button::new(RichText::new(label).size(13.5))
                            .selected(selected)
                            .min_size(Vec2::new(72.0, 29.0));
                        let response = if selected {
                            selected_button(ui, button)
                        } else {
                            ui.add(button)
                        };
                        if response.clicked() {
                            self.tab = tab;
                            self.show_ribbon = true;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(UiAlign::Center), |ui| {
                        let label = if self.show_ribbon {
                            "Hide ribbon"
                        } else {
                            "Show ribbon"
                        };
                        if ui.small_button(label).clicked() {
                            self.show_ribbon = !self.show_ribbon;
                        }
                    });
                });
            });
    }

    fn ribbon(&mut self, ctx: &egui::Context) {
        if !self.show_ribbon {
            return;
        }
        let screen_width = ctx.screen_rect().width();
        let ribbon_height = if screen_width < 850.0 {
            315.0
        } else if screen_width < 1280.0 {
            210.0
        } else {
            105.0
        };
        egui::TopBottomPanel::top("ribbon")
            .exact_height(ribbon_height)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(248, 250, 253))
                    .inner_margin(egui::Margin::symmetric(14, 7))
                    .stroke(Stroke::new(1.0_f32, Color32::from_gray(225))),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| match self.tab {
                    Tab::Home => self.home_ribbon(ui),
                    Tab::Insert => self.insert_ribbon(ui),
                    Tab::Layout => self.layout_ribbon(ui),
                    Tab::View => self.view_ribbon(ui),
                });
            });
    }

    fn home_ribbon(&mut self, ui: &mut egui::Ui) {
        ribbon_group(ui, "Clipboard", |ui| {
            if tool(ui, "Paste", false, 52.0)
                .on_hover_text("Paste from clipboard")
                .clicked()
            {
                match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_text()) {
                    Ok(text) => self.insert(text),
                    Err(_) => self.set_notice("The clipboard does not contain text", true),
                }
            }
            if tool(ui, "Copy", self.has_selection(), 46.0)
                .on_hover_text("Copy selection")
                .clicked()
            {
                let (start, end) = self.selection();
                ui.ctx().copy_text(self.document.selected_text(start, end));
            }
            if tool(ui, "Cut", self.has_selection(), 40.0)
                .on_hover_text("Cut selection")
                .clicked()
            {
                let (start, end) = self.selection();
                ui.ctx().copy_text(self.document.selected_text(start, end));
                self.delete_selection();
            }
        });
        ribbon_group(ui, "Cursor", |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    if tool(ui, "Left", false, 48.0)
                        .on_hover_text("Move cursor left")
                        .clicked()
                    {
                        self.cursor_move = Some(editor::CursorMove::Left);
                    }
                    if tool(ui, "Right", false, 54.0)
                        .on_hover_text("Move cursor right")
                        .clicked()
                    {
                        self.cursor_move = Some(editor::CursorMove::Right);
                    }
                });
                ui.horizontal(|ui| {
                    if tool(ui, "Up", false, 48.0)
                        .on_hover_text("Move cursor up")
                        .clicked()
                    {
                        self.cursor_move = Some(editor::CursorMove::Up);
                    }
                    if tool(ui, "Down", false, 54.0)
                        .on_hover_text("Move cursor down")
                        .clicked()
                    {
                        self.cursor_move = Some(editor::CursorMove::Down);
                    }
                });
            });
        });
        ribbon_group(ui, "Font", |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let mut font = self.typing_style.font;
                    ComboBox::from_id_salt("font-family")
                        .selected_text(font.name())
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for candidate in FontFamily::ALL {
                                if ui
                                    .selectable_value(&mut font, candidate, candidate.name())
                                    .changed()
                                {
                                    self.format_text(|style| style.font = font);
                                }
                            }
                        });
                    let sizes = [
                        8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 36.0, 48.0,
                        72.0,
                    ];
                    let mut size = self.typing_style.size;
                    ComboBox::from_id_salt("font-size")
                        .selected_text(format!("{}", size as i32))
                        .width(55.0)
                        .show_ui(ui, |ui| {
                            for candidate in sizes {
                                if ui
                                    .selectable_value(
                                        &mut size,
                                        candidate,
                                        format!("{}", candidate as i32),
                                    )
                                    .changed()
                                {
                                    self.format_text(|style| style.size = size);
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    if tool(ui, "B", self.typing_style.bold, 30.0)
                        .on_hover_text("Bold (Ctrl+B)")
                        .clicked()
                    {
                        let value = !self.typing_style.bold;
                        self.format_text(|style| style.bold = value);
                    }
                    if tool(ui, "I", self.typing_style.italic, 30.0)
                        .on_hover_text("Italic (Ctrl+I)")
                        .clicked()
                    {
                        let value = !self.typing_style.italic;
                        self.format_text(|style| style.italic = value);
                    }
                    if tool(ui, "U", self.typing_style.underline, 30.0)
                        .on_hover_text("Underline (Ctrl+U)")
                        .clicked()
                    {
                        let value = !self.typing_style.underline;
                        self.format_text(|style| style.underline = value);
                    }
                    if tool(ui, "S", self.typing_style.strikethrough, 30.0)
                        .on_hover_text("Strikethrough")
                        .clicked()
                    {
                        let value = !self.typing_style.strikethrough;
                        self.format_text(|style| style.strikethrough = value);
                    }
                    ui.label(
                        RichText::new("A")
                            .color(Color32::from_rgb(
                                self.typing_style.color[0],
                                self.typing_style.color[1],
                                self.typing_style.color[2],
                            ))
                            .strong(),
                    );
                    let mut color = Color32::from_rgb(
                        self.typing_style.color[0],
                        self.typing_style.color[1],
                        self.typing_style.color[2],
                    );
                    if ui
                        .color_edit_button_srgba(&mut color)
                        .on_hover_text("Font color")
                        .changed()
                    {
                        let rgb = [color.r(), color.g(), color.b()];
                        self.format_text(|style| style.color = rgb);
                    }
                    let highlight = self.typing_style.highlight.unwrap_or([255, 235, 120]);
                    let mut highlight_color =
                        Color32::from_rgb(highlight[0], highlight[1], highlight[2]);
                    ui.label(
                        RichText::new("HL")
                            .background_color(highlight_color)
                            .size(11.0),
                    );
                    if ui
                        .color_edit_button_srgba(&mut highlight_color)
                        .on_hover_text("Text highlight color")
                        .changed()
                    {
                        let rgb = Some([
                            highlight_color.r(),
                            highlight_color.g(),
                            highlight_color.b(),
                        ]);
                        self.format_text(|style| style.highlight = rgb);
                    }
                    if ui
                        .small_button("No fill")
                        .on_hover_text("Remove highlighting")
                        .clicked()
                    {
                        self.format_text(|style| style.highlight = None);
                    }
                });
            });
        });
        let paragraph_index = self.document.location(self.caret).0;
        let paragraph = self.document.paragraphs[paragraph_index].clone();
        ribbon_group(ui, "Paragraph", |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    for (align, label, tooltip) in [
                        (Align::Left, "L", "Align left"),
                        (Align::Center, "C", "Center"),
                        (Align::Right, "R", "Align right"),
                        (Align::Justify, "J", "Justify"),
                    ] {
                        if tool(ui, label, paragraph.align == align, 31.0)
                            .on_hover_text(tooltip)
                            .clicked()
                        {
                            self.format_paragraphs(|p| p.align = align);
                        }
                    }
                    if tool(ui, "• List", paragraph.list == ListStyle::Bullet, 55.0)
                        .on_hover_text("Bulleted list")
                        .clicked()
                    {
                        let next = if paragraph.list == ListStyle::Bullet {
                            ListStyle::None
                        } else {
                            ListStyle::Bullet
                        };
                        self.format_paragraphs(|p| p.list = next);
                    }
                    if tool(ui, "1. List", paragraph.list == ListStyle::Numbered, 55.0)
                        .on_hover_text("Numbered list")
                        .clicked()
                    {
                        let next = if paragraph.list == ListStyle::Numbered {
                            ListStyle::None
                        } else {
                            ListStyle::Numbered
                        };
                        self.format_paragraphs(|p| p.list = next);
                    }
                });
                ui.horizontal(|ui| {
                    if tool(ui, "←", paragraph.indent == 0, 30.0)
                        .on_hover_text("Decrease indent")
                        .clicked()
                    {
                        self.format_paragraphs(|p| p.indent = p.indent.saturating_sub(1));
                    }
                    if tool(ui, "→", false, 30.0)
                        .on_hover_text("Increase indent")
                        .clicked()
                    {
                        self.format_paragraphs(|p| p.indent = (p.indent + 1).min(8));
                    }
                    ui.label("Line");
                    let mut spacing = paragraph.line_spacing;
                    ComboBox::from_id_salt("line-spacing")
                        .selected_text(format!("{spacing:.2}"))
                        .width(61.0)
                        .show_ui(ui, |ui| {
                            for candidate in [1.0, 1.15, 1.25, 1.5, 2.0] {
                                if ui
                                    .selectable_value(
                                        &mut spacing,
                                        candidate,
                                        format!("{candidate:.2}"),
                                    )
                                    .changed()
                                {
                                    self.format_paragraphs(|p| p.line_spacing = spacing);
                                }
                            }
                        });
                    ui.label("Before");
                    let mut space_before = paragraph.space_before;
                    ComboBox::from_id_salt("paragraph-space-before")
                        .selected_text(format!("{space_before:.0}"))
                        .width(48.0)
                        .show_ui(ui, |ui| {
                            for candidate in [0.0, 4.0, 8.0, 12.0, 16.0, 24.0] {
                                if ui
                                    .selectable_value(
                                        &mut space_before,
                                        candidate,
                                        format!("{candidate:.0} pt"),
                                    )
                                    .changed()
                                {
                                    self.format_paragraphs(|p| p.space_before = space_before);
                                }
                            }
                        });
                    ui.label("After");
                    let mut space_after = paragraph.space_after;
                    ComboBox::from_id_salt("paragraph-space-after")
                        .selected_text(format!("{space_after:.0}"))
                        .width(48.0)
                        .show_ui(ui, |ui| {
                            for candidate in [0.0, 4.0, 8.0, 12.0, 16.0, 24.0] {
                                if ui
                                    .selectable_value(
                                        &mut space_after,
                                        candidate,
                                        format!("{candidate:.0} pt"),
                                    )
                                    .changed()
                                {
                                    self.format_paragraphs(|p| p.space_after = space_after);
                                }
                            }
                        });
                    if ui
                        .small_button("Clear formatting")
                        .on_hover_text("Clear character formatting in selection")
                        .clicked()
                    {
                        let font = self.typing_style.font;
                        let size = self.typing_style.size;
                        self.format_text(|style| {
                            *style = TextStyle {
                                font,
                                size,
                                ..TextStyle::default()
                            };
                        });
                    }
                });
            });
        });
    }

    fn insert_ribbon(&mut self, ui: &mut egui::Ui) {
        ribbon_group(ui, "Date & time", |ui| {
            if tool(ui, "Date", false, 62.0)
                .on_hover_text("Insert today's date")
                .clicked()
            {
                self.insert(chrono::Local::now().format("%B %d, %Y").to_string());
            }
            if tool(ui, "Time", false, 62.0)
                .on_hover_text("Insert the current time")
                .clicked()
            {
                self.insert(chrono::Local::now().format("%H:%M").to_string());
            }
            if tool(ui, "Date + time", false, 88.0).clicked() {
                self.insert(chrono::Local::now().format("%B %d, %Y %H:%M").to_string());
            }
        });
        ribbon_group(ui, "Symbols", |ui| {
            for (label, symbol) in [
                ("Em dash", "—"),
                ("En dash", "–"),
                ("Bullet", "•"),
                ("Copyright", "©"),
                ("Trademark", "™"),
            ] {
                if tool(ui, label, false, 72.0).clicked() {
                    self.insert(symbol.to_string());
                }
            }
        });
        ribbon_group(ui, "Document", |ui| {
            if tool(ui, "Horizontal line", false, 112.0).clicked() {
                self.insert("\n────────────────────────────────────────\n".to_string());
            }
            if tool(ui, "Non-breaking space", false, 138.0).clicked() {
                self.insert("\u{00a0}".to_string());
            }
        });
        ribbon_group(ui, "Header & footer", |ui| {
            if tool(ui, "Header", false, 66.0)
                .on_hover_text("Edit the page header")
                .clicked()
            {
                self.edit_page_text(PageTextTarget::Header);
            }
            if tool(ui, "Footer", false, 62.0)
                .on_hover_text("Edit the page footer")
                .clicked()
            {
                self.edit_page_text(PageTextTarget::Footer);
            }
            if tool(ui, "Page number", self.document.page_numbers, 98.0)
                .on_hover_text("Show or hide page numbers")
                .clicked()
            {
                self.toggle_page_numbers();
            }
        });
    }

    fn layout_ribbon(&mut self, ui: &mut egui::Ui) {
        let current = self.document.page_layout;
        ribbon_group(ui, "Page setup", |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let mut size = current.size;
                    ComboBox::from_id_salt("page-size")
                        .selected_text(size.name())
                        .width(82.0)
                        .show_ui(ui, |ui| {
                            for candidate in PageSize::PRESETS {
                                if ui
                                    .selectable_value(&mut size, candidate, candidate.name())
                                    .changed()
                                {
                                    self.update_page_layout(|layout| layout.size = size);
                                }
                            }
                        });
                    let mut orientation = current.orientation;
                    ComboBox::from_id_salt("page-orientation")
                        .selected_text(match orientation {
                            PageOrientation::Portrait => "Portrait",
                            PageOrientation::Landscape => "Landscape",
                        })
                        .width(100.0)
                        .show_ui(ui, |ui| {
                            for (candidate, label) in [
                                (PageOrientation::Portrait, "Portrait"),
                                (PageOrientation::Landscape, "Landscape"),
                            ] {
                                if ui
                                    .selectable_value(&mut orientation, candidate, label)
                                    .changed()
                                {
                                    self.update_page_layout(|layout| {
                                        layout.orientation = orientation
                                    });
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Margins");
                    let margin = if current.margin_top == current.margin_bottom
                        && current.margin_left == current.margin_right
                    {
                        match (current.margin_top as u32, current.margin_left as u32) {
                            (36, 36) => "Narrow",
                            (54, 54) => "Moderate",
                            (96, 96) => "Wide",
                            (61, 66) => "Normal",
                            _ => "Custom",
                        }
                    } else {
                        "Custom"
                    };
                    ComboBox::from_id_salt("page-margins")
                        .selected_text(margin)
                        .width(100.0)
                        .show_ui(ui, |ui| {
                            for (label, points) in [
                                ("Narrow", 36.0),
                                ("Moderate", 54.0),
                                ("Normal", 66.0),
                                ("Wide", 96.0),
                            ] {
                                if ui.selectable_label(margin == label, label).clicked() {
                                    self.update_page_layout(|layout| {
                                        layout.margin_top = points;
                                        layout.margin_bottom = points;
                                        layout.margin_left = points;
                                        layout.margin_right = points;
                                    });
                                }
                            }
                        });
                });
            });
        });
        ribbon_group(ui, "Columns", |ui| {
            ui.vertical(|ui| {
                ui.label("Text columns");
                let mut columns = current.columns;
                ComboBox::from_id_salt("page-columns")
                    .selected_text(match columns {
                        1 => "One",
                        2 => "Two",
                        _ => "Three",
                    })
                    .width(92.0)
                    .show_ui(ui, |ui| {
                        for (candidate, label) in [(1, "One"), (2, "Two"), (3, "Three")] {
                            if ui
                                .selectable_value(&mut columns, candidate, label)
                                .changed()
                            {
                                self.update_page_layout(|layout| layout.columns = columns);
                            }
                        }
                    });
            });
        });
        ribbon_group(ui, "Breaks", |ui| {
            ui.vertical(|ui| {
                if tool(ui, "Page break", false, 100.0)
                    .on_hover_text("Start the next paragraph on a new page")
                    .clicked()
                {
                    self.insert_document_break(BreakBefore::Page);
                }
                if tool(ui, "Section break", false, 100.0)
                    .on_hover_text("Start a new section on a new page")
                    .clicked()
                {
                    self.insert_document_break(BreakBefore::Section);
                }
            });
        });
    }

    fn view_ribbon(&mut self, ui: &mut egui::Ui) {
        ribbon_group(ui, "Zoom", |ui| {
            if tool(ui, "100%", self.zoom == 1.0, 62.0).clicked() {
                self.zoom = 1.0;
            }
            if tool(ui, "Fit width", false, 78.0).clicked() {
                let available = ui.ctx().screen_rect().width();
                let (page_width, _) = self.document.page_layout.dimensions_pt();
                self.zoom = ((available - 90.0) / (page_width * 96.0 / 72.0)).clamp(0.6, 2.0);
            }
            ui.add_sized(
                Vec2::new(112.0, 24.0),
                Slider::new(&mut self.zoom, 0.6..=2.0).show_value(false),
            );
            ui.add_sized(
                Vec2::new(48.0, 24.0),
                egui::Label::new(
                    RichText::new(format!("{}%", (self.zoom * 100.0).round() as i32))
                        .strong()
                        .color(Color32::BLACK),
                ),
            );
        });
        ribbon_group(ui, "Workspace", |ui| {
            if tool(ui, "Ruler", self.show_ruler, 64.0).clicked() {
                self.show_ruler = !self.show_ruler;
            }
            if tool(ui, "Focus mode", !self.show_ribbon, 92.0).clicked() {
                self.show_ribbon = false;
            }
        });
        ribbon_group(ui, "Help", |ui| {
            if tool(ui, "Shortcuts", false, 82.0).clicked() {
                self.show_shortcuts = true;
            }
            if tool(ui, "About", false, 62.0).clicked() {
                self.show_about = true;
            }
        });
    }

    fn ruler(&self, ctx: &egui::Context) {
        if !self.show_ruler {
            return;
        }
        egui::TopBottomPanel::top("ruler")
            .exact_height(27.0)
            .frame(egui::Frame::new().fill(Color32::from_rgb(236, 239, 244)))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let (page_width, _) = self.document.page_layout.dimensions_pt();
                let page_width = (page_width * 96.0 / 72.0 * self.zoom).min(rect.width() - 40.0);
                let start = rect.center().x - page_width / 2.0;
                let ruler = egui::Rect::from_min_size(
                    egui::Pos2::new(start, rect.top() + 3.0),
                    Vec2::new(page_width, 21.0),
                );
                ui.painter()
                    .rect_filled(ruler, 2.0, Color32::from_rgb(250, 251, 253));
                ui.painter().rect_stroke(
                    ruler,
                    2.0,
                    Stroke::new(1.0_f32, Color32::from_gray(205)),
                    egui::StrokeKind::Inside,
                );
                let pixels_per_inch = 96.0 * self.zoom;
                let mut inch = 0;
                while start + inch as f32 * pixels_per_inch < ruler.right() {
                    let x = start + inch as f32 * pixels_per_inch;
                    for tick in 0..10 {
                        let tx = x + tick as f32 * pixels_per_inch / 10.0;
                        if tx > ruler.right() {
                            break;
                        }
                        let length = if tick == 0 {
                            8.0
                        } else if tick == 5 {
                            6.0
                        } else {
                            3.0
                        };
                        ui.painter().line_segment(
                            [
                                egui::Pos2::new(tx, ruler.bottom()),
                                egui::Pos2::new(tx, ruler.bottom() - length),
                            ],
                            Stroke::new(1.0_f32, Color32::from_gray(145)),
                        );
                    }
                    if inch > 0 {
                        ui.painter().text(
                            egui::Pos2::new(x + 3.0, ruler.top() + 2.0),
                            egui::Align2::LEFT_TOP,
                            inch.to_string(),
                            FontId::proportional(9.0),
                            Color32::from_gray(105),
                        );
                    }
                    inch += 1;
                }
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status")
            .exact_height(28.0)
            .frame(
                egui::Frame::new()
                    .fill(Color32::WHITE)
                    .inner_margin(egui::Margin::symmetric(13, 4))
                    .stroke(Stroke::new(1.0_f32, Color32::from_gray(225))),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Page {} of {}", self.current_page, self.pages))
                            .size(11.5),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!("{} words", self.document.word_count())).size(11.5),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!("{} characters", self.document.char_count()))
                            .size(11.5),
                    );
                    if let Some(notice) = &self.notice {
                        ui.separator();
                        ui.label(
                            RichText::new(&notice.text)
                                .size(11.0)
                                .color(if notice.error {
                                    Color32::from_rgb(185, 45, 45)
                                } else {
                                    Color32::from_gray(95)
                                }),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(UiAlign::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{}%", (self.zoom * 100.0).round() as i32))
                                .size(11.5),
                        );
                        ui.add(Slider::new(&mut self.zoom, 0.6..=2.0).show_value(false));
                        if ui.small_button("100%").clicked() {
                            self.zoom = 1.0;
                        }
                    });
                });
            });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.show_templates {
            let mut open = true;
            let mut selected_template = None;
            let mut create_blank = false;
            let mut cancel = false;
            egui::Window::new("Create a document")
                .open(&mut open)
                .resizable(false)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(470.0);
                    ui.label("Start with a blank page or choose a ready-made template.");
                    ui.add_space(8.0);
                    if ui.button("Blank document").clicked() {
                        create_blank = true;
                    }
                    ui.separator();
                    for template in DocumentTemplate::ALL {
                        ui.horizontal(|ui| {
                            if ui
                                .add_sized(Vec2::new(120.0, 30.0), Button::new(template.name()))
                                .clicked()
                            {
                                selected_template = Some(template);
                            }
                            ui.label(template.description());
                        });
                    }
                    ui.add_space(6.0);
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            if cancel {
                open = false;
            }
            if !open {
                self.show_templates = false;
            } else if create_blank {
                self.new_document();
            } else if let Some(template) = selected_template {
                self.create_template_document(template);
            }
        }

        if self.pending.is_some() {
            let mut choice = None;
            egui::Window::new("Save your changes?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(390.0);
                    ui.add_space(6.0);
                    ui.label("Your document has unsaved changes. Save them before continuing?");
                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            choice = Some(0);
                        }
                        if ui.button("Don't save").clicked() {
                            choice = Some(1);
                        }
                        if ui.button("Cancel").clicked() {
                            choice = Some(2);
                        }
                    });
                    ui.add_space(5.0);
                });
            match choice {
                Some(0) => {
                    if self.save_document() {
                        let pending = self.pending.take().unwrap();
                        self.continue_pending(ctx, pending);
                    }
                }
                Some(1) => {
                    let pending = self.pending.take().unwrap();
                    self.dirty = false;
                    self.continue_pending(ctx, pending);
                }
                Some(2) => self.pending = None,
                _ => {}
            }
        }
        if let Some(target) = self.editing_page_text {
            let title = match target {
                PageTextTarget::Header => "Edit header",
                PageTextTarget::Footer => "Edit footer",
            };
            let mut open = true;
            let mut apply = false;
            let mut cancel = false;
            egui::Window::new(title)
                .open(&mut open)
                .resizable(false)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(380.0);
                    ui.label(match target {
                        PageTextTarget::Header => "This text appears at the top of each page.",
                        PageTextTarget::Footer => "This text appears at the bottom of each page.",
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut self.page_text_draft)
                            .desired_width(f32::INFINITY)
                            .hint_text("Enter text"),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Apply").clicked() {
                            apply = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if cancel {
                open = false;
            }
            if apply {
                self.save_page_text(target);
            } else if !open {
                self.editing_page_text = None;
            }
        }
        if self.show_about {
            egui::Window::new("About RustWord")
                .open(&mut self.show_about)
                .resizable(false)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(400.0);
                    ui.heading(RichText::new("RustWord").color(Color32::from_rgb(35, 93, 171)));
                    ui.label("A native rich-text word processor written in Rust.");
                    ui.add_space(10.0);
                    ui.label("• Character and paragraph formatting\n• Multi-page editing with Unicode support\n• Word-compatible RTF and portable HTML\n• Native RWD documents and plain text\n• Undo/redo, lists, clipboard, and zoom");
                    ui.add_space(10.0);
                    ui.label(RichText::new("Version 0.1.0").weak());
                });
        }
        if self.show_shortcuts {
            egui::Window::new("Keyboard shortcuts")
                .open(&mut self.show_shortcuts)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(355.0);
                    for (action, shortcut) in [
                        ("New document", "Ctrl+N"),
                        ("Open", "Ctrl+O"),
                        ("Save", "Ctrl+S"),
                        ("Save As", "Ctrl+Shift+S"),
                        ("Undo / Redo", "Ctrl+Z / Ctrl+Y"),
                        ("Bold / Italic / Underline", "Ctrl+B / I / U"),
                        ("Select all", "Ctrl+A"),
                        ("Copy / Cut / Paste", "Ctrl+C / X / V"),
                        ("Previous / next word", "Ctrl+← / →"),
                        ("Zoom", "Ctrl + / − / 0"),
                        ("Double-click a word", "Select word"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(action);
                            ui.with_layout(Layout::right_to_left(UiAlign::Center), |ui| {
                                ui.label(RichText::new(shortcut).strong());
                            });
                        });
                        ui.separator();
                    }
                });
        }
    }
}

impl eframe::App for RustWordApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if !self.dialog_open() {
            if let Some(cursor_move) = capture_cursor_move(&mut raw_input.events) {
                self.cursor_move = Some(cursor_move);
            }
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_shortcuts(ctx);
        let compact = ctx.screen_rect().height() < 420.0;
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.title()));
        self.title_bar(ctx);
        self.tabs(ctx);
        if !compact {
            self.ribbon(ctx);
            self.ruler(ctx);
        }
        self.status_bar(ctx);
        let cursor_move = self.cursor_move.take();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_rgb(232, 235, 240)))
            .show(ctx, |ui| {
                let result = editor::show(
                    ui,
                    &self.document,
                    self.caret,
                    self.anchor,
                    self.zoom,
                    cursor_move,
                );
                self.pages = result.pages;
                self.current_page = result.current_page;
                for action in result.actions {
                    self.apply_editor_action(action);
                }
            });
        self.dialogs(ctx);

        let dropped = ctx.input(|input| input.raw.dropped_files.clone());
        if let Some(dropped) = dropped.first().and_then(|file| file.path.clone()) {
            self.open_path(dropped);
        }
    }
}

fn capture_cursor_move(events: &mut Vec<egui::Event>) -> Option<editor::CursorMove> {
    let mut cursor_move = None;
    events.retain(|event| {
        let move_event = match event {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if modifiers.matches_logically(Modifiers::NONE) => match key {
                Key::ArrowLeft => Some(editor::CursorMove::Left),
                Key::ArrowRight => Some(editor::CursorMove::Right),
                Key::ArrowUp => Some(editor::CursorMove::Up),
                Key::ArrowDown => Some(editor::CursorMove::Down),
                _ => None,
            },
            _ => None,
        };
        if let Some(direction) = move_event {
            cursor_move = Some(direction);
            false
        } else {
            true
        }
    });
    cursor_move
}

fn template_document(template: DocumentTemplate) -> Document {
    let mut document = Document::from_text(template.content(), TextStyle::default());
    let section_titles = [
        "Executive Summary",
        "Introduction",
        "Findings",
        "Conclusion",
        "Professional Summary",
        "Work Experience",
        "Education",
        "Skills",
        "Main Body",
    ];
    let mut position = 0;
    for index in 0..document.paragraphs.len() {
        let paragraph = &document.paragraphs[index];
        let length = paragraph.chars.len();
        let text: String = paragraph.chars.iter().map(|styled| styled.ch).collect();
        if index == 0 {
            document.paragraphs[index].align = Align::Center;
            document.apply_style(position, position + length, |style| {
                style.size = 22.0;
                style.bold = true;
                style.color = [35, 93, 171];
            });
        } else if section_titles.contains(&text.as_str()) {
            document.apply_style(position, position + length, |style| {
                style.size = 14.0;
                style.bold = true;
                style.color = [35, 93, 171];
            });
        }
        position += length + 1;
    }
    document
}

fn file_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().set_title("Open document")
}

fn save_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().set_title("Save document")
}

fn file_menu_button(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> egui::InnerResponse<Option<()>> {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(35, 93, 171);
        visuals.widgets.inactive.fg_stroke.color = Color32::WHITE;
        visuals.widgets.hovered.bg_fill = Color32::BLACK;
        visuals.widgets.hovered.weak_bg_fill = Color32::BLACK;
        visuals.widgets.hovered.fg_stroke.color = Color32::WHITE;
        visuals.widgets.active.bg_fill = Color32::BLACK;
        visuals.widgets.active.weak_bg_fill = Color32::BLACK;
        visuals.widgets.active.fg_stroke.color = Color32::WHITE;
        visuals.widgets.open.weak_bg_fill = Color32::from_rgb(35, 93, 171);
        visuals.widgets.open.fg_stroke.color = Color32::WHITE;
        egui::menu::menu_button(ui, RichText::new("File").strong(), add_contents)
    })
    .inner
}

fn tool(ui: &mut egui::Ui, label: &str, selected: bool, width: f32) -> egui::Response {
    let button = Button::new(label)
        .selected(selected)
        .min_size(Vec2::new(width, 28.0));
    if selected {
        selected_button(ui, button)
    } else {
        ui.add(button)
    }
}

fn selected_button(ui: &mut egui::Ui, button: Button<'_>) -> egui::Response {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.selection.bg_fill = Color32::from_rgb(35, 93, 171);
        visuals.widgets.inactive.fg_stroke.color = Color32::WHITE;
        visuals.widgets.hovered.fg_stroke.color = Color32::WHITE;
        visuals.widgets.active.fg_stroke.color = Color32::WHITE;
        ui.add(button)
    })
    .inner
}

fn ribbon_group(
    ui: &mut egui::Ui,
    title: &str,
    content: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let response = ui.vertical(|ui| {
        ui.set_min_height(85.0);
        let row = ui.horizontal(|ui| {
            ui.add_space(3.0);
            content(ui);
            ui.add_space(3.0);
        });
        ui.allocate_ui_with_layout(
            Vec2::new(row.response.rect.width(), 16.0),
            Layout::bottom_up(UiAlign::Center),
            |ui| {
                ui.label(
                    RichText::new(title)
                        .size(10.5)
                        .color(Color32::from_gray(115)),
                );
            },
        );
    });
    ui.separator();
    response.response
}

#[allow(dead_code)]
fn _scroll_area_marker() {
    let _ = ScrollArea::vertical;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_templates_have_formatted_titles_and_expected_sections() {
        for (template, expected_section) in [
            (DocumentTemplate::Letter, "Dear [Recipient Name]"),
            (DocumentTemplate::Report, "Executive Summary"),
            (DocumentTemplate::Cv, "Work Experience"),
            (DocumentTemplate::Assignment, "Main Body"),
        ] {
            let document = template_document(template);
            assert!(document.plain_text().contains(expected_section));
            assert!(document.paragraphs[0].chars[0].style.bold);
            assert_eq!(document.paragraphs[0].chars[0].style.size, 22.0);
        }
    }

    #[test]
    fn arrow_keys_are_removed_before_egui_focus_navigation() {
        let mut events = vec![
            egui::Event::Key {
                key: Key::ArrowUp,
                physical_key: Some(Key::ArrowUp),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
            egui::Event::Text("keep".to_owned()),
        ];

        assert!(matches!(
            capture_cursor_move(&mut events),
            Some(editor::CursorMove::Up)
        ));
        assert_eq!(events, vec![egui::Event::Text("keep".to_owned())]);
    }

    #[test]
    fn ribbon_group_does_not_expand_to_fill_the_available_width() {
        let context = egui::Context::default();
        let mut group_width = 0.0;
        let _ = context.run(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                ui.horizontal(|ui| {
                    let group = ribbon_group(ui, "Clipboard", |ui| {
                        ui.add(Button::new("Paste").min_size(Vec2::new(52.0, 28.0)));
                    });
                    group_width = group.rect.width();
                });
            });
        });

        assert!(
            group_width < 200.0,
            "group width should follow its controls"
        );
    }
}

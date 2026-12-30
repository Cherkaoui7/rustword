use crate::document::{
    Align, BreakBefore, ChartKind, DiagramLayout, Document, FontFamily, IconKind, InlineElement,
    ListStyle, PageLayout, PageOrientation, PageSize, ShapeKind, TableStyle, TextStyle, ordered,
};
use crate::editor::{self, EditorAction};
use crate::file;
use eframe::egui::{
    self, Align as UiAlign, Button, Color32, FontId, Key, Layout, Modifiers, RichText, Slider,
    Stroke, Vec2,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum InsertDialog {
    Equation,
    Hyperlink,
    Icon,
    Shape,
    Table,
    Chart,
    SmartArt,
    TextBox,
}

fn is_supported_link(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
}

struct Notice {
    text: String,
    error: bool,
}

fn parse_table_draft(draft: &str) -> Result<InlineElement, String> {
    let mut cells: Vec<Vec<String>> = draft
        .lines()
        .map(|line| {
            line.trim_end_matches('\r')
                .split('\t')
                .map(str::to_string)
                .collect()
        })
        .collect();
    if cells.is_empty() || cells.iter().all(|row| row.iter().all(|cell| cell.trim().is_empty())) {
        return Err("Enter at least one table row.".to_string());
    }
    if cells.len() > 50 {
        return Err("A table can have at most 50 rows.".to_string());
    }
    let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
    if columns > 16 {
        return Err("A table can have at most 16 columns.".to_string());
    }
    for row in &mut cells {
        row.resize(columns, String::new());
    }
    Ok(InlineElement::Table {
        cells,
        style: TableStyle::Grid,
    })
}

fn parse_chart_draft(title: &str, data: &str) -> Result<InlineElement, String> {
    let mut labels = Vec::new();
    let mut values = Vec::new();
    for (index, line) in data.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((label, value)) = line.rsplit_once(',') else {
            return Err(format!(
                "Chart row {} must be written as label, value.",
                index + 1
            ));
        };
        let value = value
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("Chart row {} needs a finite number.", index + 1))?;
        labels.push(label.trim().to_string());
        values.push(value);
        if values.len() > 24 {
            return Err("A chart can have at most 24 data points.".to_string());
        }
    }
    if labels.is_empty() || title.trim().is_empty() {
        return Err("Enter a chart title and at least one data point.".to_string());
    }
    Ok(InlineElement::Chart {
        title: title.trim().to_string(),
        labels,
        values,
        kind: ChartKind::Column,
        colors: Vec::new(),
    })
}

fn parse_smartart_draft(title: &str, items: &str) -> Result<InlineElement, String> {
    let items: Vec<String> = items
        .lines()
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect();
    if title.trim().is_empty() || items.is_empty() {
        return Err("Enter a diagram title and at least one step.".to_string());
    }
    if items.len() > 16 {
        return Err("A process diagram can have at most 16 steps.".to_string());
    }
    Ok(InlineElement::SmartArt {
        title: title.trim().to_string(),
        items,
        layout: DiagramLayout::VerticalProcess,
    })
}

fn chart_default_color(index: usize) -> [u8; 3] {
    const PALETTE: [[u8; 3]; 8] = [
        [35, 93, 171], [231, 174, 41], [55, 145, 111], [164, 91, 160],
        [218, 99, 73], [75, 151, 190], [126, 136, 63], [102, 102, 102],
    ];
    PALETTE[index % PALETTE.len()]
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
    zoom_pct: u16,
    show_ribbon: bool,
    show_ruler: bool,
    show_gridlines: bool,
    focus_mode: bool,
    dark_canvas: bool,
    pending: Option<PendingAction>,
    pending_open_path: Option<PathBuf>,
    show_templates: bool,
    editing_page_text: Option<PageTextTarget>,
    page_text_draft: String,
    show_about: bool,
    show_shortcuts: bool,
    notice: Option<Notice>,
    pages: usize,
    current_page: usize,
    cursor_move: Option<editor::CursorMove>,
    insert_dialog: Option<InsertDialog>,
    insert_draft: String,
    insert_aux_draft: String,
    hyperlink_url: String,
    selected_block: Option<usize>,
    editing_block: Option<usize>,
    edit_element_original: Option<InlineElement>,
    shape_kind: ShapeKind,
    shape_size: [f32; 2],
    shape_fill: Color32,
    icon_kind: IconKind,
    table_style: TableStyle,
    chart_kind: ChartKind,
    diagram_layout: DiagramLayout,
    chart_colors: Vec<[u8; 3]>,
    texture_cache: HashMap<u64, (egui::TextureHandle, Arc<Vec<u8>>)>,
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
            zoom_pct: 100,
            show_ribbon: true,
            show_ruler: true,
            show_gridlines: false,
            focus_mode: false,
            dark_canvas: false,
            pending: None,
            pending_open_path: None,
            show_templates: false,
            editing_page_text: None,
            page_text_draft: String::new(),
            show_about: false,
            show_shortcuts: false,
            notice: None,
            pages: 1,
            current_page: 1,
            cursor_move: None,
            insert_dialog: None,
            insert_draft: String::new(),
            insert_aux_draft: String::new(),
            hyperlink_url: String::new(),
            selected_block: None,
            editing_block: None,
            edit_element_original: None,
            shape_kind: ShapeKind::Rectangle,
            shape_size: [120.0, 56.0],
            shape_fill: Color32::from_rgb(75, 135, 205),
            icon_kind: IconKind::Star,
            table_style: TableStyle::Grid,
            chart_kind: ChartKind::Column,
            diagram_layout: DiagramLayout::VerticalProcess,
            chart_colors: Vec::new(),
            texture_cache: HashMap::new(),
        }
    }

    fn zoom_factor(&self) -> f32 {
        self.zoom_pct as f32 / 100.0
    }

    fn set_zoom_pct(&mut self, percent: f32) {
        self.zoom_pct = (percent.round() as i32).clamp(60, 200) as u16;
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
            self.refresh_dirty();
        }
        update(&mut self.typing_style);
    }

    fn clear_character_formatting(&mut self) {
        let defaults = TextStyle::default();
        if self.has_selection() {
            let (start, end) = self.selection();
            self.record_history();
            self.document.apply_style(start, end, |style| *style = defaults);
            self.refresh_dirty();
        }
        self.typing_style = defaults;
    }

    fn format_paragraphs(&mut self, update: impl Fn(&mut crate::document::Paragraph)) {
        let before = self.snapshot();
        self.document
            .update_paragraphs(self.selection().0, self.selection().1, update);
        if self.document != before.document {
            self.undo.push(before);
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.refresh_dirty();
        }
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
        if self.has_selection() {
            self.record_history();
            let (start, end) = self.selection();
            self.caret = self.document.delete_range(start, end);
            self.anchor = None;
        }
        self.caret = self.document.insert_break(self.caret, kind);
        self.anchor = None;
        self.selected_block = None;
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
        self.selected_block = None;
        self.refresh_dirty();
    }

    fn insert_element(&mut self, element: InlineElement) {
        self.record_history();
        if self.has_selection() {
            let (start, end) = self.selection();
            self.caret = self.document.delete_range(start, end);
        }
        self.caret = self
            .document
            .insert_element(self.caret, element, self.typing_style);
        self.selected_block = Some(self.caret - 1);
        self.anchor = Some(self.caret - 1);
        self.refresh_dirty();
    }

    fn insert_image(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Insert image")
            .add_filter("Images", &["png", "jpg", "jpeg"])
            .pick_file()
        else {
            return;
        };
        match image::open(&path) {
            Ok(image) => {
                let rgba = image.to_rgba8();
                let (pixel_width, pixel_height) = rgba.dimensions();
                let scale = (0.75_f32)
                    .min(220.0 / pixel_width.max(1) as f32)
                    .min(160.0 / pixel_height.max(1) as f32);
                self.insert_element(InlineElement::Image {
                    pixel_width,
                    pixel_height,
                    rgba: Arc::new(rgba.into_raw()),
                    width_pt: pixel_width as f32 * scale,
                    height_pt: pixel_height as f32 * scale,
                });
            }
            Err(error) => self.set_notice(format!("Could not open image: {error}"), true),
        }
    }

    fn insert_hyperlink(&mut self, label: String, url: String) -> bool {
        let url = url.trim().to_string();
        if !is_supported_link(&url) {
            self.set_notice(
                "Enter a link starting with http://, https://, or mailto:",
                true,
            );
            return false;
        }
        if self.has_selection() {
            self.record_history();
            let (start, end) = self.selection();
            self.document.apply_hyperlink(start, end, Some(url));
        } else if !label.trim().is_empty() {
            self.record_history();
            let start = self.caret;
            self.caret = self
                .document
                .insert_text(self.caret, &label, self.typing_style);
            self.document.apply_hyperlink(start, self.caret, Some(url));
        } else {
            self.set_notice("Enter link text or select text first.", true);
            return false;
        }
        self.refresh_dirty();
        self.set_notice("Hyperlink added. Ctrl-click it to open.", false);
        true
    }

    fn close_insert_dialog(&mut self) {
        self.insert_dialog = None;
        self.editing_block = None;
        self.edit_element_original = None;
        if self.notice.as_ref().is_some_and(|notice| notice.error) {
            self.notice = None;
        }
    }

    fn open_insert_dialog(&mut self, dialog: InsertDialog) {
        self.insert_dialog = Some(dialog);
        self.editing_block = None;
        self.edit_element_original = None;
        self.notice = None;
        self.insert_aux_draft.clear();
        self.insert_draft = match dialog {
            InsertDialog::Equation => "x² + y² = z²".to_string(),
            InsertDialog::Hyperlink => {
                self.hyperlink_url = "https://".to_string();
                "Link text".to_string()
            }
            InsertDialog::Table => {
                "Heading 1\tHeading 2\tHeading 3\nCell\tCell\tCell\nCell\tCell\tCell".to_string()
            }
            InsertDialog::Chart => {
                self.insert_aux_draft = "A, 4\nB, 7\nC, 5".to_string();
                "Sales".to_string()
            }
            InsertDialog::SmartArt => {
                self.insert_aux_draft = "Plan\nCreate\nReview".to_string();
                "Process".to_string()
            }
            InsertDialog::Icon | InsertDialog::Shape => String::new(),
            InsertDialog::TextBox => "Type your text here".to_string(),
        };
    }

    fn has_selected_element(&self) -> bool {
        self.selected_block
            .is_some_and(|position| self.document.inline_element_at(position).is_some())
    }

    fn edit_selected_element(&mut self) {
        let Some(start) = self.selected_block else { return };
        let Some(element) = self.document.inline_element_at(start).cloned() else {
            return;
        };
        if matches!(&element, InlineElement::Image { .. }) {
            self.insert_image();
            return;
        }
        let dialog = match &element {
            InlineElement::Table { .. } => InsertDialog::Table,
            InlineElement::Chart { .. } => InsertDialog::Chart,
            InlineElement::SmartArt { .. } => InsertDialog::SmartArt,
            InlineElement::Equation { .. } => InsertDialog::Equation,
            InlineElement::TextBox { .. } => InsertDialog::TextBox,
            InlineElement::Shape { .. } => InsertDialog::Shape,
            InlineElement::Icon { .. } => InsertDialog::Icon,
            InlineElement::Image { .. } => return,
        };
        self.open_insert_dialog(dialog);
        self.editing_block = Some(start);
        self.edit_element_original = Some(element.clone());
        match element {
            InlineElement::Table { cells, style } => {
                self.table_style = style;
                self.insert_draft = cells
                    .iter()
                    .map(|row| row.join("\t"))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            InlineElement::Chart {
                title,
                labels,
                values,
                kind,
                colors,
            } => {
                self.chart_kind = kind;
                self.chart_colors = colors;
                self.insert_draft = title;
                self.insert_aux_draft = labels
                    .iter()
                    .zip(values)
                    .map(|(label, value)| format!("{label}, {value}"))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            InlineElement::SmartArt { title, items, layout } => {
                self.diagram_layout = layout;
                self.insert_draft = title;
                self.insert_aux_draft = items.join("\n");
            }
            InlineElement::Equation { text } | InlineElement::TextBox { text } => {
                self.insert_draft = text;
            }
            InlineElement::Shape {
                kind,
                fill,
                width_pt,
                height_pt,
            } => {
                self.shape_kind = kind;
                self.shape_fill = Color32::from_rgb(fill[0], fill[1], fill[2]);
                self.shape_size = [width_pt, height_pt];
            }
            InlineElement::Icon { kind } => self.icon_kind = kind,
            InlineElement::Image { .. } => return,
        }
    }

    fn apply_element_dialog(&mut self, dialog: InsertDialog) -> bool {
        if dialog == InsertDialog::Hyperlink {
            return self.insert_hyperlink(self.insert_draft.clone(), self.hyperlink_url.clone());
        }
        let element = match dialog {
            InsertDialog::Table => parse_table_draft(&self.insert_draft),
            InsertDialog::Chart => parse_chart_draft(&self.insert_draft, &self.insert_aux_draft),
            InsertDialog::SmartArt => {
                parse_smartart_draft(&self.insert_draft, &self.insert_aux_draft)
            }
            InsertDialog::Equation => {
                if self.insert_draft.trim().is_empty() {
                    Err("Enter an equation or mathematical expression.".to_string())
                } else {
                    Ok(InlineElement::Equation {
                        text: self.insert_draft.clone(),
                    })
                }
            }
            InsertDialog::TextBox => {
                if self.insert_draft.trim().is_empty() {
                    Err("Enter text to show inside the box.".to_string())
                } else {
                    Ok(InlineElement::TextBox {
                        text: self.insert_draft.clone(),
                    })
                }
            }
            InsertDialog::Shape => {
                let [width_pt, height_pt] = self.shape_size;
                if !width_pt.is_finite() || !height_pt.is_finite() || width_pt <= 0.0 || height_pt <= 0.0 {
                    Err("Shape width and height must be positive numbers.".to_string())
                } else {
                    Ok(InlineElement::Shape {
                        kind: self.shape_kind,
                        fill: [
                            self.shape_fill.r(),
                            self.shape_fill.g(),
                            self.shape_fill.b(),
                        ],
                        width_pt: width_pt.clamp(24.0, 1440.0),
                        height_pt: height_pt.clamp(20.0, 1440.0),
                    })
                }
            }
            InsertDialog::Icon => Ok(InlineElement::Icon {
                kind: self.icon_kind,
            }),
            InsertDialog::Hyperlink => unreachable!(),
        };
        let mut element = match element {
            Ok(element) => element,
            Err(error) => {
                self.set_notice(error, true);
                return false;
            }
        };
        match &mut element {
            InlineElement::Table { style, .. } => *style = self.table_style,
            InlineElement::Chart { kind, colors, .. } => {
                *kind = self.chart_kind;
                *colors = self.chart_colors.clone();
            }
            InlineElement::SmartArt { layout, .. } => *layout = self.diagram_layout,
            _ => {}
        }
        if let Some(position) = self.editing_block {
            let unchanged = self.edit_element_original.as_ref().is_some_and(|original| {
                self.document.inline_element_at(position) == Some(original)
            });
            if !unchanged {
                self.set_notice("The selected object changed or no longer exists.", true);
                return false;
            }
            self.record_history();
            let replaced = self.document.replace_inline_element(position, element);
            debug_assert!(replaced);
            self.caret = position + 1;
            self.anchor = Some(position);
            self.editing_block = None;
            self.selected_block = Some(position);
            self.edit_element_original = None;
            self.refresh_dirty();
            self.set_notice("Object updated", false);
        } else {
            self.insert_element(element);
            self.set_notice("Object inserted", false);
        }
        true
    }

    fn delete_selection(&mut self) {
        if !self.has_selection() {
            return;
        }
        self.record_history();
        let (start, end) = self.selection();
        self.caret = self.document.delete_range(start, end);
        self.anchor = None;
        self.selected_block = None;
        self.refresh_dirty();
    }

    fn apply_editor_action(&mut self, action: EditorAction, ctx: &egui::Context) {
        match action {
            EditorAction::Selection { caret, anchor } => {
                self.caret = caret.min(self.document.len());
                self.anchor = anchor;
                let (start, end) = self.selection();
                self.selected_block = if end == start + 1
                    && self.document.inline_element_at(start).is_some()
                {
                    Some(start)
                } else {
                    None
                };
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
                    self.refresh_dirty();
                }
            }
            EditorAction::Delete => {
                if self.has_selection() {
                    self.delete_selection();
                } else if self.caret < self.document.len() {
                    self.record_history();
                    self.document.delete_range(self.caret, self.caret + 1);
                    self.refresh_dirty();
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
            EditorAction::OpenLink(url) => {
                if is_supported_link(&url) {
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                } else {
                    self.set_notice("This link type cannot be opened.", true);
                }
            }
            EditorAction::EditInlineElement(position) => {
                if self.document.inline_element_at(position).is_some() {
                    self.selected_block = Some(position);
                    self.edit_selected_element();
                }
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

    fn reset_after_document_swap(&mut self) {
        self.texture_cache.clear();
        self.selected_block = None;
        self.editing_block = None;
        self.edit_element_original = None;
        self.close_insert_dialog();
        self.editing_page_text = None;
        self.show_templates = false;
        self.pending = None;
        self.pending_open_path = None;
        self.cursor_move = None;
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
        self.reset_after_document_swap();
        self.set_notice("New document created", false);
    }

    fn request_template_document(&mut self) {
        if self.dirty {
            self.pending_open_path = None;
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
        self.reset_after_document_swap();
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
            self.pending_open_path = None;
            self.pending = Some(PendingAction::New);
        } else {
            self.new_document();
        }
    }

    fn request_open(&mut self) {
        if self.dirty {
            self.pending_open_path = None;
            self.pending = Some(PendingAction::Open);
        } else {
            self.pending_open_path = None;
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
                self.reset_after_document_swap();
                self.set_notice("Document opened", false);
            }
            Err(error) => {
                self.pending = None;
                self.pending_open_path = None;
                self.set_notice(error, true);
            }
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
            PendingAction::Open => {
                if let Some(path) = self.pending_open_path.take() {
                    self.open_path(path);
                } else {
                    self.open_document();
                }
            }
            PendingAction::Exit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn dialog_open(&self) -> bool {
        self.pending.is_some()
            || self.show_templates
            || self.editing_page_text.is_some()
            || self.insert_dialog.is_some()
            || self.show_about
            || self.show_shortcuts
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.focus_mode && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.focus_mode = false;
        }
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
            self.zoom_pct = (self.zoom_pct + 10).min(200);
        }
        if zoom_out {
            self.zoom_pct = self.zoom_pct.saturating_sub(10).max(60);
        }
        if zoom_reset {
            self.zoom_pct = 100;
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
                        if ui
                            .add(
                                Button::new(RichText::new(label).size(12.5))
                                    .min_size(Vec2::new(96.0, 29.0)),
                            )
                            .clicked()
                        {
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
        const RIBBON_MARGIN_Y: f32 = 7.0;
        let (scroll_id, content_width, content_height) = match self.tab {
            Tab::Home => ("ribbon-home", ribbon_row_width(&HOME_GROUPS), HOME_RIBBON_HEIGHT),
            Tab::Insert => (
                "ribbon-insert",
                ribbon_row_width(&INSERT_GROUPS),
                INSERT_RIBBON_HEIGHT,
            ),
            Tab::Layout => (
                "ribbon-layout",
                ribbon_row_width(&LAYOUT_GROUPS),
                LAYOUT_RIBBON_HEIGHT,
            ),
            Tab::View => ("ribbon-view", ribbon_row_width(&VIEW_GROUPS), VIEW_RIBBON_HEIGHT),
        };
        egui::TopBottomPanel::top("ribbon")
            .exact_height(content_height + 2.0 * RIBBON_MARGIN_Y)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(248, 250, 253))
                    .inner_margin(egui::Margin::symmetric(14, RIBBON_MARGIN_Y as i8))
                    .stroke(Stroke::new(1.0_f32, Color32::from_gray(225))),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(RIBBON_GAP, 4.0);
                egui::ScrollArea::horizontal()
                    .id_salt(scroll_id)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let left = ((ui.available_width() - content_width) * 0.5).max(0.0);
                        ui.horizontal_top(|ui| {
                            ui.add_space(left);
                            match self.tab {
                                Tab::Home => self.home_ribbon(ui),
                                Tab::Insert => self.insert_ribbon(ui),
                                Tab::Layout => self.layout_ribbon(ui),
                                Tab::View => self.view_ribbon(ui),
                            }
                        });
                    });
            });
    }

    fn home_ribbon(&mut self, ui: &mut egui::Ui) {
        ribbon_group(ui, "Clipboard", HOME_GROUPS[0], HOME_RIBBON_HEIGHT, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ribbon_big(ui, RIcon::Paste, "Paste", false, true)
                    .on_hover_text("Paste from clipboard")
                    .clicked()
                {
                    match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_text()) {
                        Ok(text) => self.insert(text),
                        Err(_) => self.set_notice("The clipboard does not contain text", true),
                    }
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    if ribbon_pill(
                        ui,
                        Some(RIcon::Copy),
                        None,
                        "Copy",
                        false,
                        self.has_selection(),
                        66.0,
                        false,
                    )
                    .on_hover_text("Copy selection")
                    .clicked()
                    {
                        let (start, end) = self.selection();
                        ui.ctx().copy_text(self.document.selected_text(start, end));
                    }
                    if ribbon_pill(
                        ui,
                        Some(RIcon::Cut),
                        None,
                        "Cut",
                        false,
                        self.has_selection(),
                        66.0,
                        false,
                    )
                    .on_hover_text("Cut selection")
                    .clicked()
                    {
                        let (start, end) = self.selection();
                        ui.ctx().copy_text(self.document.selected_text(start, end));
                        self.delete_selection();
                    }
                });
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Cursor / Navigation", HOME_GROUPS[1], HOME_RIBBON_HEIGHT, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if ribbon_pill(
                        ui,
                        Some(RIcon::ArrowUp),
                        None,
                        "Up",
                        false,
                        true,
                        66.0,
                        false,
                    )
                    .on_hover_text("Move cursor up")
                    .clicked()
                    {
                        self.cursor_move = Some(editor::CursorMove::Up);
                    }
                    if ribbon_pill(
                        ui,
                        Some(RIcon::ArrowDown),
                        None,
                        "Down",
                        false,
                        true,
                        66.0,
                        false,
                    )
                    .on_hover_text("Move cursor down")
                    .clicked()
                    {
                        self.cursor_move = Some(editor::CursorMove::Down);
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if ribbon_pill(
                        ui,
                        Some(RIcon::ArrowLeft),
                        None,
                        "Left",
                        false,
                        true,
                        66.0,
                        false,
                    )
                    .on_hover_text("Move cursor left")
                    .clicked()
                    {
                        self.cursor_move = Some(editor::CursorMove::Left);
                    }
                    if ribbon_pill(
                        ui,
                        Some(RIcon::ArrowRight),
                        None,
                        "Right",
                        false,
                        true,
                        66.0,
                        false,
                    )
                    .on_hover_text("Move cursor right")
                    .clicked()
                    {
                        self.cursor_move = Some(editor::CursorMove::Right);
                    }
                });
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Font", HOME_GROUPS[2], HOME_RIBBON_HEIGHT, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let mut font = self.typing_style.font;
                    ribbon_select(ui, "font-family", font.name(), 132.0, |ui| {
                        for candidate in FontFamily::ALL {
                            if ui
                                .selectable_value(&mut font, candidate, candidate.name())
                                .changed()
                            {
                                self.format_text(|style| style.font = font);
                            }
                        }
                    });
                    let mut size = self.typing_style.size;
                    ribbon_select(ui, "font-size", &format!("{}", size as i32), 54.0, |ui| {
                        for candidate in FONT_SIZES {
                            if ui
                                .selectable_value(&mut size, candidate, format!("{}", candidate as i32))
                                .changed()
                            {
                                self.format_text(|style| style.size = size);
                            }
                        }
                    });
                    if ribbon_pill(ui, None, None, "A▲", false, true, 28.0, false)
                        .on_hover_text("Increase font size")
                        .clicked()
                    {
                        self.step_font_size(1);
                    }
                    if ribbon_pill(ui, None, None, "A▼", false, true, 28.0, false)
                        .on_hover_text("Decrease font size")
                        .clicked()
                    {
                        self.step_font_size(-1);
                    }
                    if ribbon_pill(
                        ui,
                        Some(RIcon::Eraser),
                        None,
                        "Clear formatting",
                        false,
                        true,
                        0.0,
                        false,
                    )
                    .on_hover_text("Clear character formatting in selection")
                    .clicked()
                    {
                        self.clear_character_formatting();
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ribbon_letter(ui, "B", RibbonLetter::Bold, self.typing_style.bold)
                        .on_hover_text("Bold (Ctrl+B)")
                        .clicked()
                    {
                        let value = !self.typing_style.bold;
                        self.format_text(|style| style.bold = value);
                    }
                    if ribbon_letter(ui, "I", RibbonLetter::Italic, self.typing_style.italic)
                        .on_hover_text("Italic (Ctrl+I)")
                        .clicked()
                    {
                        let value = !self.typing_style.italic;
                        self.format_text(|style| style.italic = value);
                    }
                    if ribbon_letter(ui, "U", RibbonLetter::Underline, self.typing_style.underline)
                        .on_hover_text("Underline (Ctrl+U)")
                        .clicked()
                    {
                        let value = !self.typing_style.underline;
                        self.format_text(|style| style.underline = value);
                    }
                    if ribbon_letter(
                        ui,
                        "S",
                        RibbonLetter::Strike,
                        self.typing_style.strikethrough,
                    )
                    .on_hover_text("Strikethrough")
                    .clicked()
                    {
                        let value = !self.typing_style.strikethrough;
                        self.format_text(|style| style.strikethrough = value);
                    }
                    let color = Color32::from_rgb(
                        self.typing_style.color[0],
                        self.typing_style.color[1],
                        self.typing_style.color[2],
                    );
                    ribbon_color_menu(ui, "text-color", "A", color, 46.0, |ui| {
                        let picked = ribbon_palette_grid(
                            ui,
                            &[
                                ("Black", [0, 0, 0]),
                                ("Dark gray", [72, 80, 90]),
                                ("Blue", [35, 93, 171]),
                                ("Red", [196, 48, 48]),
                                ("Green", [38, 130, 72]),
                                ("Orange", [218, 126, 32]),
                                ("Purple", [124, 66, 170]),
                                ("White", [255, 255, 255]),
                            ],
                        );
                        if let Some(rgb) = picked {
                            self.format_text(|style| style.color = rgb);
                            ui.memory_mut(|memory| memory.close_popup());
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Custom color").size(12.0));
                            let mut custom = color;
                            if ui.color_edit_button_srgba(&mut custom).changed() {
                                self.format_text(|style| {
                                    style.color = [custom.r(), custom.g(), custom.b()];
                                });
                            }
                        });
                    });
                    let highlight = self.typing_style.highlight.unwrap_or([255, 235, 120]);
                    let highlight_color =
                        Color32::from_rgb(highlight[0], highlight[1], highlight[2]);
                    ribbon_color_menu(ui, "highlight-color", "HL", highlight_color, 52.0, |ui| {
                        if ui.button("No highlight").clicked() {
                            self.format_text(|style| style.highlight = None);
                            ui.memory_mut(|memory| memory.close_popup());
                        }
                        let picked = ribbon_palette_grid(
                            ui,
                            &[
                                ("Yellow", [255, 235, 120]),
                                ("Green", [190, 240, 190]),
                                ("Blue", [190, 215, 250]),
                                ("Pink", [250, 200, 220]),
                                ("Gray", [224, 228, 234]),
                            ],
                        );
                        if let Some(rgb) = picked {
                            self.format_text(|style| style.highlight = Some(rgb));
                            ui.memory_mut(|memory| memory.close_popup());
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Custom color").size(12.0));
                            let mut custom = highlight_color;
                            if ui.color_edit_button_srgba(&mut custom).changed() {
                                self.format_text(|style| {
                                    style.highlight =
                                        Some([custom.r(), custom.g(), custom.b()]);
                                });
                            }
                        });
                    });
                    ribbon_menu(ui, "No fill", 0.0, |ui| {
                        if ui.button("No highlight").clicked() {
                            self.format_text(|style| style.highlight = None);
                            ui.close_menu();
                        }
                        ui.separator();
                        for (label, rgb) in [
                            ("Yellow", [255, 235, 120]),
                            ("Green", [190, 240, 190]),
                            ("Blue", [190, 215, 250]),
                            ("Pink", [250, 200, 220]),
                        ] {
                            if ui.button(label).clicked() {
                                self.format_text(|style| style.highlight = Some(rgb));
                                ui.close_menu();
                            }
                        }
                    });
                });
            });
        });
        let paragraph_index = self.document.location(self.caret).0;
        let paragraph = self.document.paragraphs[paragraph_index].clone();
        ribbon_divider(ui);
        ribbon_group(ui, "Paragraph", HOME_GROUPS[3], HOME_RIBBON_HEIGHT, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (align, label, tooltip) in [
                        (Align::Left, "Left", "Align left"),
                        (Align::Center, "Center", "Center"),
                        (Align::Right, "Right", "Align right"),
                        (Align::Justify, "Justify", "Justify"),
                    ] {
                        if ribbon_pill(
                            ui,
                            None,
                            None,
                            label,
                            paragraph.align == align,
                            true,
                            0.0,
                            false,
                        )
                        .on_hover_text(tooltip)
                        .clicked()
                        {
                            self.format_paragraphs(|p| p.align = align);
                        }
                    }
                    if ribbon_pill(
                        ui,
                        None,
                        None,
                        "• List",
                        paragraph.list == ListStyle::Bullet,
                        true,
                        0.0,
                        false,
                    )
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
                    if ribbon_pill(
                        ui,
                        None,
                        None,
                        "1. List",
                        paragraph.list == ListStyle::Numbered,
                        true,
                        0.0,
                        false,
                    )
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
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if ribbon_pill(
                        ui,
                        Some(RIcon::IndentDecrease),
                        None,
                        "",
                        false,
                        paragraph.indent > 0,
                        28.0,
                        false,
                    )
                    .on_hover_text("Decrease indent")
                    .clicked()
                    {
                        self.format_paragraphs(|p| p.indent = p.indent.saturating_sub(1));
                    }
                    if ribbon_pill(
                        ui,
                        Some(RIcon::IndentIncrease),
                        None,
                        "",
                        false,
                        paragraph.indent < 8,
                        28.0,
                        false,
                    )
                    .on_hover_text("Increase indent")
                    .clicked()
                    {
                        self.format_paragraphs(|p| p.indent = (p.indent + 1).min(8));
                    }
                    ribbon_label(ui, "Line:");
                    ui.add_space(2.0);
                    let mut spacing = paragraph.line_spacing;
                    ribbon_select(ui, "line-spacing", &format!("{spacing:.2}"), 64.0, |ui| {
                        for candidate in [1.0, 1.15, 1.25, 1.5, 2.0] {
                            if ui
                                .selectable_value(&mut spacing, candidate, format!("{candidate:.2}"))
                                .changed()
                            {
                                self.format_paragraphs(|p| p.line_spacing = spacing);
                            }
                        }
                    });
                    ribbon_label(ui, "Before");
                    ui.add_space(2.0);
                    let mut space_before = paragraph.space_before;
                    ribbon_select(
                        ui,
                        "paragraph-space-before",
                        &format!("{space_before:.0}"),
                        48.0,
                        |ui| {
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
                        },
                    );
                    ribbon_label(ui, "After");
                    ui.add_space(2.0);
                    let mut space_after = paragraph.space_after;
                    ribbon_select(
                        ui,
                        "paragraph-space-after",
                        &format!("{space_after:.0}"),
                        48.0,
                        |ui| {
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
                        },
                    );
                });
            });
        });
    }

    fn step_font_size(&mut self, direction: i32) {
        let current = self.typing_style.size;
        let next = if direction > 0 {
            FONT_SIZES
                .iter()
                .copied()
                .find(|&size| size > current + 0.01)
                .unwrap_or(current)
        } else {
            FONT_SIZES
                .iter()
                .copied()
                .rev()
                .find(|&size| size < current - 0.01)
                .unwrap_or(current)
        };
        if (next - current).abs() > 0.01 {
            self.format_text(|style| style.size = next);
        }
    }
    fn insert_ribbon(&mut self, ui: &mut egui::Ui) {
        const H: f32 = INSERT_RIBBON_HEIGHT;
        ribbon_group(ui, "Header & Footer", INSERT_GROUPS[0], H, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                if ribbon_pill(ui, Some(RIcon::Header), None, "Header", false, true, 0.0, false)
                    .on_hover_text("Edit the page header")
                    .clicked()
                {
                    self.edit_page_text(PageTextTarget::Header);
                }
                if ribbon_pill(ui, Some(RIcon::Footer), None, "Footer", false, true, 0.0, false)
                    .on_hover_text("Edit the page footer")
                    .clicked()
                {
                    self.edit_page_text(PageTextTarget::Footer);
                }
                if ribbon_pill(
                    ui,
                    Some(RIcon::PageNumber),
                    None,
                    "Page number",
                    self.document.page_numbers,
                    true,
                    0.0,
                    false,
                )
                .on_hover_text("Show or hide page numbers")
                .clicked()
                {
                    self.toggle_page_numbers();
                }
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Tables", INSERT_GROUPS[1], H, |ui| {
            if ribbon_pill(ui, Some(RIcon::Table), None, "Table", false, true, 0.0, false)
                .on_hover_text("Create a table (double-click it later to edit cells)")
                .clicked()
            {
                self.open_insert_dialog(InsertDialog::Table);
            }
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Illustrations & Media", INSERT_GROUPS[2], H, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    if ribbon_pill(ui, Some(RIcon::Image), None, "Image", false, true, 0.0, false)
                        .on_hover_text("Insert an image from your computer")
                        .clicked()
                    {
                        self.insert_image();
                    }
                    if ribbon_pill(ui, Some(RIcon::Chart), None, "Chart", false, true, 0.0, false)
                        .on_hover_text("Create a bar chart from your data")
                        .clicked()
                    {
                        self.open_insert_dialog(InsertDialog::Chart);
                    }
                    if ribbon_pill(ui, Some(RIcon::Star), None, "Icon", false, true, 0.0, false)
                        .on_hover_text("Insert a star, check mark, or heart icon")
                        .clicked()
                    {
                        self.open_insert_dialog(InsertDialog::Icon);
                    }
                });
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    if ribbon_pill(ui, Some(RIcon::Shapes), None, "Shapes", false, true, 0.0, false)
                        .on_hover_text("Insert a shape")
                        .clicked()
                    {
                        self.open_insert_dialog(InsertDialog::Shape);
                    }
                    if ribbon_pill(ui, Some(RIcon::SmartArt), None, "SmartArt", false, true, 0.0, false)
                        .on_hover_text("Create a process diagram with your own steps")
                        .clicked()
                    {
                        self.open_insert_dialog(InsertDialog::SmartArt);
                    }
                });
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Links", INSERT_GROUPS[3], H, |ui| {
            if ribbon_pill(ui, Some(RIcon::Link), None, "Hyperlink", false, true, 0.0, false)
                .on_hover_text("Link selected text or insert linked text")
                .clicked()
            {
                self.open_insert_dialog(InsertDialog::Hyperlink);
            }
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Text", INSERT_GROUPS[4], H, |ui| {
            if ribbon_pill(ui, Some(RIcon::TextBox), None, "Text box", false, true, 0.0, false)
                .on_hover_text("Insert a bordered text box")
                .clicked()
            {
                self.open_insert_dialog(InsertDialog::TextBox);
            }
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Symbols", INSERT_GROUPS[5], H, |ui| {
            const COL_A: f32 = 134.0;
            const COL_B: f32 = 112.0;
            const COL_C: f32 = 140.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 11.0;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    if ribbon_pill(ui, None, Some("π"), "Equation", false, true, COL_A, false)
                        .on_hover_text("Insert a mathematical expression")
                        .clicked()
                    {
                        self.open_insert_dialog(InsertDialog::Equation);
                    }
                    ribbon_menu(ui, "Σ  Math symbols", COL_A, |ui| {
                        for (symbol, name) in [
                            ("π", "Pi"),
                            ("√", "Square root"),
                            ("∞", "Infinity"),
                            ("≤", "Less than or equal"),
                            ("≥", "Greater than or equal"),
                            ("≠", "Not equal"),
                            ("±", "Plus or minus"),
                            ("×", "Multiply"),
                            ("÷", "Divide"),
                            ("∑", "Summation"),
                        ] {
                            if ui.button(format!("{symbol}   {name}")).clicked() {
                                self.insert(symbol.to_string());
                                ui.close_menu();
                            }
                        }
                    });
                    ribbon_menu(ui, "Date & Time", COL_A, |ui| {
                        if ui.button("Insert date").clicked() {
                            self.insert(chrono::Local::now().format("%B %d, %Y").to_string());
                            ui.close_menu();
                        }
                        if ui.button("Insert time (24-hour)").clicked() {
                            self.insert(chrono::Local::now().format("%H:%M").to_string());
                            ui.close_menu();
                        }
                        if ui.button("Insert time (12-hour)").clicked() {
                            self.insert(chrono::Local::now().format("%I:%M %p").to_string());
                            ui.close_menu();
                        }
                        if ui.button("Insert date + time").clicked() {
                            self.insert(chrono::Local::now().format("%B %d, %Y %H:%M").to_string());
                            ui.close_menu();
                        }
                    });
                });
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    if ribbon_pill(ui, None, Some("©"), "Copyright", false, true, COL_B, false)
                        .on_hover_text("Insert the copyright symbol")
                        .clicked()
                    {
                        self.insert("©".to_string());
                    }
                    if ribbon_pill(ui, None, Some("™"), "Trademark", false, true, COL_B, false)
                        .on_hover_text("Insert the trademark symbol")
                        .clicked()
                    {
                        self.insert("™".to_string());
                    }
                });
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    if ribbon_pill(ui, None, Some("—"), "Em dash", false, true, COL_C, false)
                        .on_hover_text("Insert an em dash")
                        .clicked()
                    {
                        self.insert("—".to_string());
                    }
                    if ribbon_pill(ui, None, Some("–"), "En dash", false, true, COL_C, false)
                        .on_hover_text("Insert an en dash")
                        .clicked()
                    {
                        self.insert("–".to_string());
                    }
                    if ribbon_pill(ui, None, Some("•"), "Bullet", false, true, COL_C, false)
                        .on_hover_text("Insert a bullet character")
                        .clicked()
                    {
                        self.insert("•".to_string());
                    }
                    if ribbon_pill(ui, None, None, "Non-breaking space", false, true, COL_C, false)
                        .on_hover_text("Insert a space that does not break across lines")
                        .clicked()
                    {
                        self.insert("\u{00a0}".to_string());
                    }
                    if ribbon_pill(ui, None, None, "Horizontal line", false, true, COL_C, false)
                        .on_hover_text("Insert a horizontal divider line")
                        .clicked()
                    {
                        self.insert("\n────────────────────────────────────────\n".to_string());
                    }
                });
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Selected Object", INSERT_GROUPS[6], H, |ui| {
            let selected = self.has_selected_element();
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                if ribbon_pill(ui, None, None, "Edit object", false, selected, 0.0, false)
                    .on_hover_text("Click an object once, then edit it here")
                    .clicked()
                {
                    self.edit_selected_element();
                }
                if ribbon_pill(ui, None, None, "Delete object", false, selected, 0.0, false)
                    .on_hover_text("Remove the selected object")
                    .clicked()
                {
                    self.delete_selection();
                }
            });
        });
    }

    fn layout_ribbon(&mut self, ui: &mut egui::Ui) {
        const H: f32 = LAYOUT_RIBBON_HEIGHT;
        let current = self.document.page_layout;
        ribbon_group(ui, "Page setup", LAYOUT_GROUPS[0], H, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                labeled_ribbon_control(ui, Some(RIcon::PageSize), "Size", 100.0, |ui| {
                    let mut size = current.size;
                    ribbon_select(ui, "page-size", size.name(), 100.0, |ui| {
                        for candidate in PageSize::PRESETS {
                            if ui
                                .selectable_value(&mut size, candidate, candidate.name())
                                .changed()
                            {
                                self.update_page_layout(|layout| layout.size = size);
                            }
                        }
                    });
                });
                labeled_ribbon_control(ui, Some(RIcon::Orientation), "Orientation", 100.0, |ui| {
                    let mut orientation = current.orientation;
                    ribbon_select(
                        ui,
                        "page-orientation",
                        match orientation {
                            PageOrientation::Portrait => "Portrait",
                            PageOrientation::Landscape => "Landscape",
                        },
                        100.0,
                        |ui| {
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
                        },
                    );
                });
                labeled_ribbon_control(ui, Some(RIcon::Margins), "Margins", 100.0, |ui| {
                    let close = |a: f32, b: f32| (a - b).abs() < 0.75;
                    let margin = if close(current.margin_top, current.margin_bottom)
                        && close(current.margin_left, current.margin_right)
                    {
                        if close(current.margin_top, 36.0) && close(current.margin_left, 36.0) {
                            "Narrow"
                        } else if close(current.margin_top, 54.0)
                            && close(current.margin_left, 54.0)
                        {
                            "Moderate"
                        } else if close(current.margin_top, 96.0)
                            && close(current.margin_left, 96.0)
                        {
                            "Wide"
                        } else if (close(current.margin_top, 61.5)
                            || close(current.margin_top, 66.0))
                            && close(current.margin_left, 66.0)
                        {
                            "Normal"
                        } else {
                            "Custom"
                        }
                    } else {
                        "Custom"
                    };
                    ribbon_select(ui, "page-margins", margin, 100.0, |ui| {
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
        ribbon_divider(ui);
        ribbon_group(ui, "Columns", LAYOUT_GROUPS[1], H, |ui| {
            labeled_ribbon_control(ui, None, "Text Columns", 150.0, |ui| {
                let mut columns = current.columns;
                ribbon_select(
                    ui,
                    "page-columns",
                    match columns {
                        1 => "One",
                        2 => "Two",
                        _ => "Three",
                    },
                    150.0,
                    |ui| {
                        for (candidate, label) in [(1, "One"), (2, "Two"), (3, "Three")] {
                            if ui
                                .selectable_value(&mut columns, candidate, label)
                                .changed()
                            {
                                self.update_page_layout(|layout| layout.columns = columns);
                            }
                        }
                    },
                );
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Breaks", LAYOUT_GROUPS[2], H, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                if ribbon_pill(
                    ui,
                    Some(RIcon::PageBreak),
                    None,
                    "Page break",
                    false,
                    true,
                    140.0,
                    false,
                )
                .on_hover_text("Start the next paragraph on a new page")
                .clicked()
                {
                    self.insert_document_break(BreakBefore::Page);
                }
                if ribbon_pill(
                    ui,
                    Some(RIcon::SectionBreak),
                    None,
                    "Section break",
                    false,
                    true,
                    140.0,
                    false,
                )
                .on_hover_text("Start a new section on a new page")
                .clicked()
                {
                    self.insert_document_break(BreakBefore::Section);
                }
            });
        });
    }

    fn view_ribbon(&mut self, ui: &mut egui::Ui) {
        ribbon_group(ui, "Zoom", VIEW_GROUPS[0], VIEW_RIBBON_HEIGHT, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ribbon_pill(ui, None, None, "100%", self.zoom_pct == 100, true, 52.0, false)
                    .on_hover_text("Reset zoom to 100%")
                    .clicked()
                {
                    self.zoom_pct = 100;
                }
                if ribbon_pill(ui, None, None, "Fit width", false, true, 78.0, false)
                    .on_hover_text("Fit the page width to the window")
                    .clicked()
                {
                    let available = ui.ctx().screen_rect().width();
                    let (page_width, _) = self.document.page_layout.dimensions_pt();
                    let fit = ((available - 90.0) / (page_width * 96.0 / 72.0)).clamp(0.6, 2.0);
                    self.set_zoom_pct(fit * 100.0);
                }
                let mut zoom = self.zoom_factor();
                let slider = ui.add_sized(
                    Vec2::new(112.0, 24.0),
                    Slider::new(&mut zoom, 0.6..=2.0).show_value(false),
                );
                if slider.changed() {
                    self.set_zoom_pct(zoom * 100.0);
                }
                ui.label(
                    RichText::new(format!("{}%", self.zoom_pct))
                        .strong()
                        .color(Color32::BLACK),
                );
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Workspace", VIEW_GROUPS[1], VIEW_RIBBON_HEIGHT, |ui| {
            if ribbon_pill(ui, None, None, "Ruler", self.show_ruler, true, 0.0, false)
                .on_hover_text("Show or hide the ruler")
                .clicked()
            {
                self.show_ruler = !self.show_ruler;
            }
            if ribbon_pill(ui, None, None, "Gridlines", self.show_gridlines, true, 0.0, false)
                .on_hover_text("Show a grid on the document backdrop")
                .clicked()
            {
                self.show_gridlines = !self.show_gridlines;
            }
            if ribbon_pill(ui, None, None, "Dark canvas", self.dark_canvas, true, 0.0, false)
                .on_hover_text("Use a dark backdrop behind the page")
                .clicked()
            {
                self.dark_canvas = !self.dark_canvas;
            }
            if ribbon_pill(ui, None, None, "Focus mode", self.focus_mode, true, 0.0, false)
                .on_hover_text("Hide all chrome to focus on your document")
                .clicked()
            {
                self.focus_mode = !self.focus_mode;
            }
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Help", VIEW_GROUPS[2], VIEW_RIBBON_HEIGHT, |ui| {
            if ribbon_pill(ui, None, None, "Shortcuts", false, true, 0.0, false).clicked() {
                self.show_shortcuts = true;
            }
            if ribbon_pill(ui, None, None, "About", false, true, 0.0, false).clicked() {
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
                let (page_width_pt, _) = self.document.page_layout.dimensions_pt();
                let page_pixels = page_width_pt * 96.0 / 72.0 * self.zoom_factor();
                let page_width = page_pixels.min((rect.width() - 40.0).max(40.0));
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
                // Scale the ruler to the displayed page width so the whole page
                // (and its inch marks) stays visible at any zoom level.
                let pixels_per_inch = page_width / (page_width_pt / 72.0).max(0.01);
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
                        ui.label(RichText::new(format!("{}%", self.zoom_pct)).size(11.5));
                        let mut zoom = self.zoom_factor();
                        if ui
                            .add(Slider::new(&mut zoom, 0.6..=2.0).show_value(false))
                            .changed()
                        {
                            self.set_zoom_pct(zoom * 100.0);
                        }
                        if ui.small_button("100%").clicked() {
                            self.zoom_pct = 100;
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
                    if matches!(pending, PendingAction::Exit) {
                        // The native close request is checked again on the next
                        // frame. Mark this document discarded so it cannot
                        // reopen the same confirmation after issuing Close.
                        self.dirty = false;
                    }
                    self.continue_pending(ctx, pending);
                }
                Some(2) => {
                    self.pending = None;
                    self.pending_open_path = None;
                }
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
        if let Some(dialog) = self.insert_dialog {
            let editing = self.editing_block.is_some();
            let title = match (dialog, editing) {
                (InsertDialog::Equation, false) => "Insert equation",
                (InsertDialog::Equation, true) => "Edit equation",
                (InsertDialog::Hyperlink, _) => "Insert hyperlink",
                (InsertDialog::TextBox, false) => "Insert text box",
                (InsertDialog::TextBox, true) => "Edit text box",
                (InsertDialog::Table, false) => "Insert table",
                (InsertDialog::Table, true) => "Edit table",
                (InsertDialog::Chart, false) => "Insert chart",
                (InsertDialog::Chart, true) => "Edit chart",
                (InsertDialog::SmartArt, false) => "Insert process diagram",
                (InsertDialog::SmartArt, true) => "Edit process diagram",
                (InsertDialog::Shape, false) => "Insert shape",
                (InsertDialog::Shape, true) => "Edit shape",
                (InsertDialog::Icon, false) => "Insert icon",
                (InsertDialog::Icon, true) => "Edit icon",
            };
            let dialog_error = self
                .notice
                .as_ref()
                .filter(|notice| notice.error)
                .map(|notice| notice.text.clone());
            let mut open = true;
            let mut apply = false;
            let mut cancel = false;
            egui::Window::new(title)
                .open(&mut open)
                .resizable(false)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(430.0);
                    match dialog {
                        InsertDialog::Equation => {
                            ui.label("Enter an equation or mathematical expression.");
                            ui.text_edit_singleline(&mut self.insert_draft);
                            ui.horizontal(|ui| {
                                for symbol in ["π", "√", "∞", "≤", "≥", "≠", "±", "∑"]
                                {
                                    if ui.small_button(symbol).clicked() {
                                        self.insert_draft.push_str(symbol);
                                    }
                                }
                            });
                        }
                        InsertDialog::Hyperlink => {
                            ui.label("Link text (or select document text before opening):");
                            ui.text_edit_singleline(&mut self.insert_draft);
                            ui.label("Web address:");
                            ui.text_edit_singleline(&mut self.hyperlink_url);
                        }
                        InsertDialog::TextBox => {
                            ui.label("Text to show inside the bordered box:");
                            ui.add(
                                egui::TextEdit::multiline(&mut self.insert_draft)
                                    .desired_rows(4)
                                    .desired_width(f32::INFINITY)
                                    .lock_focus(true),
                            );
                        }
                        InsertDialog::Table => {
                            ui.horizontal(|ui| {
                                ui.label("Table style:");
                                ui.selectable_value(&mut self.table_style, TableStyle::Grid, "Grid");
                                ui.selectable_value(&mut self.table_style, TableStyle::Banded, "Banded");
                                ui.selectable_value(&mut self.table_style, TableStyle::Plain, "Plain");
                                ui.selectable_value(&mut self.table_style, TableStyle::Accent, "Accent");
                            });
                            let mut cells = parse_table_draft(&self.insert_draft)
                                .ok()
                                .and_then(|element| match element {
                                    InlineElement::Table { cells, .. } => Some(cells),
                                    _ => None,
                                })
                                .unwrap_or_else(|| vec![vec![String::new(), String::new()]]);
                            let columns = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
                            for row in &mut cells {
                                row.resize(columns, String::new());
                            }
                            egui::Grid::new("table-cell-editor")
                                .striped(true)
                                .show(ui, |ui| {
                                    for row in &mut cells {
                                        for cell in row {
                                            ui.add(
                                                egui::TextEdit::singleline(cell)
                                                    .desired_width(100.0),
                                            );
                                        }
                                        ui.end_row();
                                    }
                                });
                            ui.horizontal(|ui| {
                                if ui.button("Add row").clicked() && cells.len() < 50 {
                                    cells.push(vec![String::new(); columns]);
                                }
                                if ui.button("Remove row").clicked() && cells.len() > 1 {
                                    cells.pop();
                                }
                                if ui.button("Add column").clicked() && columns < 16 {
                                    for row in &mut cells {
                                        row.push(String::new());
                                    }
                                }
                                if ui.button("Remove column").clicked() && columns > 1 {
                                    for row in &mut cells {
                                        row.pop();
                                    }
                                }
                            });
                            self.insert_draft = cells
                                .iter()
                                .map(|row| row.join("\t"))
                                .collect::<Vec<_>>()
                                .join("\n");
                        }
                        InsertDialog::Chart => {
                            ui.horizontal(|ui| {
                                ui.label("Chart type:");
                                ui.selectable_value(&mut self.chart_kind, ChartKind::Column, "Column");
                                ui.selectable_value(&mut self.chart_kind, ChartKind::Bar, "Bar");
                                ui.selectable_value(&mut self.chart_kind, ChartKind::Line, "Line");
                                ui.selectable_value(&mut self.chart_kind, ChartKind::Pie, "Pie");
                            });
                            ui.label("Chart title:");
                            ui.text_edit_singleline(&mut self.insert_draft);
                            let mut points: Vec<(String, f32)> = self
                                .insert_aux_draft
                                .lines()
                                .filter_map(|line| {
                                    let (label, value) = line.rsplit_once(',')?;
                                    Some((label.trim().to_owned(), value.trim().parse().ok()?))
                                })
                                .collect();
                            if points.is_empty() {
                                points = vec![("A".into(), 4.0), ("B".into(), 7.0), ("C".into(), 5.0)];
                            }
                            while self.chart_colors.len() < points.len() {
                                self.chart_colors.push(chart_default_color(self.chart_colors.len()));
                            }
                            self.chart_colors.truncate(points.len());
                            ui.label("Series color (used in the chart):");
                            for (index, (label, value)) in points.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(format!("Series {}", index + 1));
                                    ui.add(egui::TextEdit::singleline(label).desired_width(110.0));
                                    ui.add(egui::DragValue::new(value).speed(0.1));
                                    let [r, g, b] = self.chart_colors[index];
                                    let mut color = Color32::from_rgb(r, g, b);
                                    ui.color_edit_button_srgba(&mut color);
                                    self.chart_colors[index] = [color.r(), color.g(), color.b()];
                                });
                            }
                            ui.horizontal(|ui| {
                                if ui.button("Add chart entry").clicked() && points.len() < 24 {
                                    let label = if points.len() < 26 {
                                        ((b'A' + points.len() as u8) as char).to_string()
                                    } else {
                                        format!("Item {}", points.len() + 1)
                                    };
                                    points.push((label, 1.0));
                                    self.chart_colors.push(chart_default_color(self.chart_colors.len()));
                                }
                                if ui.button("Remove series").clicked() && points.len() > 1 {
                                    points.pop();
                                    self.chart_colors.pop();
                                }
                            });
                            self.insert_aux_draft = points
                                .iter()
                                .map(|(label, value)| format!("{label}, {value}"))
                                .collect::<Vec<_>>()
                                .join("\n");
                        }
                        InsertDialog::SmartArt => {
                            ui.horizontal(|ui| {
                                ui.label("Diagram layout:");
                                ui.selectable_value(&mut self.diagram_layout, DiagramLayout::VerticalProcess, "Vertical");
                                ui.selectable_value(&mut self.diagram_layout, DiagramLayout::HorizontalProcess, "Horizontal");
                                ui.selectable_value(&mut self.diagram_layout, DiagramLayout::Cycle, "Cycle");
                            });
                            ui.label("Diagram title:");
                            ui.text_edit_singleline(&mut self.insert_draft);
                            let mut items: Vec<String> = self
                                .insert_aux_draft
                                .lines()
                                .map(str::to_owned)
                                .collect();
                            if items.is_empty() {
                                items = vec!["Plan".into(), "Create".into(), "Review".into()];
                            }
                            let mut move_up = None;
                            let mut move_down = None;
                            let mut remove = None;
                            for (index, item) in items.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.add(egui::TextEdit::singleline(item).desired_width(250.0));
                                    if ui.small_button("↑").clicked() { move_up = Some(index); }
                                    if ui.small_button("↓").clicked() { move_down = Some(index); }
                                    if ui.small_button("−").clicked() { remove = Some(index); }
                                });
                            }
                            if let Some(index) = move_up.filter(|index| *index > 0) {
                                items.swap(index, index - 1);
                            }
                            if let Some(index) = move_down.filter(|index| *index + 1 < items.len()) {
                                items.swap(index, index + 1);
                            }
                            if let Some(index) = remove.filter(|_| items.len() > 1) {
                                items.remove(index);
                            }
                            if ui.button("Add step").clicked() && items.len() < 16 {
                                // Keep a non-empty label so `str::lines()` retains
                                // the new final row on the next frame.
                                items.push("New step".to_owned());
                            }
                            self.insert_aux_draft = items.join("\n");
                        }
                        InsertDialog::Shape => {
                            ui.label("Shape type:");
                            ui.horizontal(|ui| {
                                ui.selectable_value(
                                    &mut self.shape_kind,
                                    ShapeKind::Rectangle,
                                    "Rectangle",
                                );
                                ui.selectable_value(
                                    &mut self.shape_kind,
                                    ShapeKind::Ellipse,
                                    "Ellipse",
                                );
                                ui.selectable_value(
                                    &mut self.shape_kind,
                                    ShapeKind::Arrow,
                                    "Arrow",
                                );
                            });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label("Width:");
                                ui.add(
                                    egui::DragValue::new(&mut self.shape_size[0])
                                        .range(24.0..=1440.0)
                                        .speed(1.0)
                                        .suffix(" pt"),
                                );
                                ui.label("Height:");
                                ui.add(
                                    egui::DragValue::new(&mut self.shape_size[1])
                                        .range(20.0..=1440.0)
                                        .speed(1.0)
                                        .suffix(" pt"),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("Fill color:");
                                ui.color_edit_button_srgba(&mut self.shape_fill);
                            });
                        }
                        InsertDialog::Icon => {
                            ui.label("Icon:");
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut self.icon_kind, IconKind::Star, "Star");
                                ui.selectable_value(
                                    &mut self.icon_kind,
                                    IconKind::Check,
                                    "Check",
                                );
                                ui.selectable_value(
                                    &mut self.icon_kind,
                                    IconKind::Heart,
                                    "Heart",
                                );
                            });
                        }
                    }
                    if let Some(error) = &dialog_error {
                        ui.add_space(4.0);
                        ui.colored_label(Color32::from_rgb(185, 45, 45), error);
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui
                            .button(if editing { "Update" } else { "Insert" })
                            .clicked()
                        {
                            apply = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if apply {
                if self.apply_element_dialog(dialog) {
                    self.close_insert_dialog();
                }
            } else if cancel || !open {
                self.close_insert_dialog();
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
                                ui.label(
                                    RichText::new(shortcut)
                                        .strong()
                                        .color(Color32::from_rgb(55, 63, 73)),
                                );
                            });
                        });
                        ui.separator();
                    }
                });
        }
    }
}

impl eframe::App for RustWordApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        // Leave arrow keys in the event queue: the focused page's editor handles
        // navigation and selection, including Shift+Arrow.
        let _ = (ctx, raw_input);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|input| input.viewport().close_requested()) && self.dirty {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.pending.is_none() {
                self.pending = Some(PendingAction::Exit);
            }
        }
        if !self.dialog_open() {
            self.handle_shortcuts(ctx);
        }
        let compact = ctx.screen_rect().height() < 420.0;
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.title()));
        if !self.focus_mode {
            self.title_bar(ctx);
            self.tabs(ctx);
            if !compact {
                self.ribbon(ctx);
                self.ruler(ctx);
            }
            self.status_bar(ctx);
        }
        let backdrop = if self.dark_canvas {
            DARK_CANVAS_BACKDROP
        } else {
            LIGHT_CANVAS_BACKDROP
        };
        let grid = if self.dark_canvas {
            DARK_CANVAS_GRID
        } else {
            LIGHT_CANVAS_GRID
        };
        let cursor_move = self.cursor_move.take();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(backdrop))
            .show(ctx, |ui| {
                if self.show_gridlines {
                    paint_canvas_grid(ui, grid);
                }
                let request_focus =
                    !self.dialog_open() && !ctx.memory(|memory| memory.any_popup_open());
                let result = editor::show(
                    ui,
                    &self.document,
                    self.caret,
                    self.anchor,
                    self.zoom_factor(),
                    cursor_move,
                    &mut self.texture_cache,
                    request_focus,
                );
                let status_changed =
                    self.pages != result.pages || self.current_page != result.current_page;
                self.pages = result.pages;
                self.current_page = result.current_page;
                let mut edited = false;
                if !self.dialog_open() {
                    for action in result.actions {
                        edited = true;
                        self.apply_editor_action(action, ctx);
                    }
                }
                if status_changed || edited {
                    ctx.request_repaint();
                }
            });
        if self.focus_mode {
            egui::Area::new(egui::Id::new("focus-mode-exit"))
                .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-12.0, 10.0))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(250, 251, 253))
                        .stroke(Stroke::new(1.0_f32, RIBBON_BORDER))
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            if ribbon_pill(ui, None, None, "Exit focus mode", false, true, 0.0, false)
                                .on_hover_text("Exit focus mode (Esc)")
                                .clicked()
                            {
                                self.focus_mode = false;
                            }
                        });
                });
        }
        self.dialogs(ctx);

        let dropped = ctx.input(|input| input.raw.dropped_files.clone());
        if !self.dialog_open()
            && let Some(dropped) = dropped.first().and_then(|file| file.path.clone())
        {
            if self.dirty {
                self.pending_open_path = Some(dropped);
                self.pending = Some(PendingAction::Open);
            } else {
                self.open_path(dropped);
            }
        }
    }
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
        ui.spacing_mut().interact_size.y = 29.0;
        egui::menu::menu_button(ui, RichText::new("File").strong(), add_contents)
    })
    .inner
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

const FONT_SIZES: [f32; 14] = [
    8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 36.0, 48.0, 72.0,
];
const RIBBON_GAP: f32 = 4.0;
const HOME_GROUPS: [f32; 4] = [136.0, 144.0, 400.0, 384.0];
const INSERT_GROUPS: [f32; 7] = [132.0, 84.0, 188.0, 112.0, 100.0, 412.0, 120.0];
const LAYOUT_GROUPS: [f32; 3] = [324.0, 158.0, 148.0];
const VIEW_GROUPS: [f32; 3] = [334.0, 356.0, 176.0];
const HOME_RIBBON_HEIGHT: f32 = 80.0;
const INSERT_RIBBON_HEIGHT: f32 = 170.0;
const LAYOUT_RIBBON_HEIGHT: f32 = 80.0;
const VIEW_RIBBON_HEIGHT: f32 = 48.0;
const LIGHT_CANVAS_BACKDROP: Color32 = Color32::from_rgb(232, 235, 240);
const DARK_CANVAS_BACKDROP: Color32 = Color32::from_rgb(38, 42, 49);
const LIGHT_CANVAS_GRID: Color32 = Color32::from_rgb(214, 220, 229);
const DARK_CANVAS_GRID: Color32 = Color32::from_rgb(56, 62, 72);

fn ribbon_row_width(groups: &[f32]) -> f32 {
    let separators = groups.len().saturating_sub(1) as f32;
    groups.iter().sum::<f32>() + separators * (6.0 + 2.0 * RIBBON_GAP)
}

const RIBBON_TEXT: Color32 = Color32::from_rgb(38, 50, 68);
const RIBBON_MUTED: Color32 = Color32::from_rgb(245, 247, 250);
const RIBBON_DISABLED: Color32 = Color32::from_rgb(154, 164, 178);
const RIBBON_ACCENT: Color32 = Color32::from_rgb(35, 93, 171);
const RIBBON_HOVER_BG: Color32 = Color32::from_rgb(226, 237, 250);
const RIBBON_HOVER_BORDER: Color32 = Color32::from_rgb(166, 196, 232);
const RIBBON_BORDER: Color32 = Color32::from_rgb(205, 215, 228);
const RIBBON_BUTTON: Color32 = Color32::from_rgb(252, 253, 255);
const RIBBON_ICON_BLUE: Color32 = Color32::from_rgb(64, 132, 210);
const RIBBON_ICON_AMBER: Color32 = Color32::from_rgb(222, 150, 54);

#[derive(Clone, Copy)]
enum RIcon {
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    Chart,
    Copy,
    Cut,
    Eraser,
    Footer,
    Header,
    Image,
    IndentDecrease,
    IndentIncrease,
    Link,
    Margins,
    Orientation,
    PageBreak,
    PageNumber,
    PageSize,
    Paste,
    SectionBreak,
    Shapes,
    SmartArt,
    Star,
    Table,
    TextBox,
}

#[derive(Clone, Copy)]
enum RibbonLetter {
    Bold,
    Italic,
    Strike,
    Underline,
}

fn ribbon_fg(selected: bool, enabled: bool) -> Color32 {
    if !enabled {
        RIBBON_DISABLED
    } else if selected {
        Color32::WHITE
    } else {
        RIBBON_TEXT
    }
}

fn paint_ribbon_button_frame(
    painter: &egui::Painter,
    rect: egui::Rect,
    selected: bool,
    enabled: bool,
    hovered: bool,
    radius: f32,
) {
    let (fill, stroke) = if selected {
        (RIBBON_ACCENT, RIBBON_ACCENT)
    } else if hovered {
        (RIBBON_HOVER_BG, RIBBON_HOVER_BORDER)
    } else if enabled {
        (RIBBON_BUTTON, RIBBON_BORDER)
    } else {
        (RIBBON_MUTED, Color32::from_rgb(228, 232, 238))
    };
    if !selected {
        painter.rect_filled(
            rect.translate(Vec2::new(0.0, 1.0)),
            radius,
            Color32::from_rgba_unmultiplied(30, 50, 80, 16),
        );
    }
    painter.rect_filled(rect, radius, fill);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0_f32, stroke),
        egui::StrokeKind::Inside,
    );
}

fn ribbon_group(
    ui: &mut egui::Ui,
    title: &str,
    width: f32,
    height: f32,
    content: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    const LABEL_HEIGHT: f32 = 17.0;
    let content_height = (height - LABEL_HEIGHT).max(0.0);
    let response = ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        Layout::top_down(UiAlign::Min),
        |ui| {
            ui.set_min_size(Vec2::new(width, height));
            ui.set_max_size(Vec2::new(width, height));
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
            ui.allocate_ui_with_layout(
                Vec2::new(width, content_height),
                Layout::left_to_right(UiAlign::TOP),
                |ui| {
                    ui.set_min_size(Vec2::new(width, content_height));
                    ui.set_max_size(Vec2::new(width, content_height));
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    ui.add_space(4.0);
                    content(ui);
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(width, LABEL_HEIGHT),
                Layout::top_down(UiAlign::Center),
                |ui| {
                    ui.set_min_size(Vec2::new(width, LABEL_HEIGHT));
                    ui.label(
                        RichText::new(title)
                            .size(11.0)
                            .color(Color32::from_rgb(98, 110, 126)),
                    );
                },
            );
        },
    );
    response.response
}

fn ribbon_divider(ui: &mut egui::Ui) {
    ui.separator();
}

fn paint_canvas_grid(ui: &egui::Ui, color: Color32) {
    const STEP: f32 = 24.0;
    let rect = ui.max_rect();
    let stroke = Stroke::new(1.0_f32, color);
    let painter = ui.painter();
    let mut x = rect.left() - rect.left().rem_euclid(STEP);
    while x <= rect.right() {
        painter.line_segment(
            [
                egui::Pos2::new(x, rect.top()),
                egui::Pos2::new(x, rect.bottom()),
            ],
            stroke,
        );
        x += STEP;
    }
    let mut y = rect.top() - rect.top().rem_euclid(STEP);
    while y <= rect.bottom() {
        painter.line_segment(
            [
                egui::Pos2::new(rect.left(), y),
                egui::Pos2::new(rect.right(), y),
            ],
            stroke,
        );
        y += STEP;
    }
}

fn ribbon_pill(
    ui: &mut egui::Ui,
    icon: Option<RIcon>,
    glyph: Option<&str>,
    label: &str,
    selected: bool,
    enabled: bool,
    width: f32,
    dropdown: bool,
) -> egui::Response {
    const HEIGHT: f32 = 27.0;
    let text_color = ribbon_fg(selected, enabled);
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(12.5), text_color);
    let glyph_galley = glyph.map(|glyph| {
        painter.layout_no_wrap(
            glyph.to_owned(),
            FontId::proportional(14.0),
            text_color,
        )
    });
    let mut content_width = 0.0;
    if let Some(glyph) = &glyph_galley {
        content_width += glyph.size().x + 5.0;
    }
    if icon.is_some() {
        content_width += 15.0 + 5.0;
    }
    content_width += galley.size().x;
    if dropdown {
        content_width += 10.0;
    }
    let w = if width > 0.0 {
        width
    } else {
        (content_width + if dropdown { 12.0 } else { 16.0 }).max(34.0)
    };
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(w, HEIGHT), sense);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let hovered = enabled && response.hovered();
        paint_ribbon_button_frame(painter, rect, selected, enabled, hovered, 6.0);
        let center_y = rect.center().y;
        let mut x = if width > 0.0 {
            rect.center().x - content_width / 2.0
        } else if dropdown {
            rect.left() + 6.0
        } else {
            rect.left() + 8.0
        };
        if let Some(icon) = icon {
            let icon_rect =
                egui::Rect::from_center_size(egui::pos2(x + 7.5, center_y), Vec2::splat(15.0));
            paint_ribbon_icon(painter, icon, icon_rect, text_color);
            x += 15.0 + 5.0;
        }
        if let Some(glyph) = &glyph_galley {
            painter.galley(
                egui::pos2(x, center_y - glyph.size().y / 2.0),
                glyph.clone(),
                text_color,
            );
            x += glyph.size().x + 5.0;
        }
        painter.galley(
            egui::pos2(x, center_y - galley.size().y / 2.0),
            galley.clone(),
            text_color,
        );
        x += galley.size().x;
        if dropdown {
            let cx = x + 6.0;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(cx - 3.2, center_y - 1.6),
                    egui::pos2(cx + 3.2, center_y - 1.6),
                    egui::pos2(cx, center_y + 2.2),
                ],
                text_color,
                Stroke::NONE,
            ));
        }
    }
    response
}

fn ribbon_big(
    ui: &mut egui::Ui,
    icon: RIcon,
    label: &str,
    selected: bool,
    enabled: bool,
) -> egui::Response {
    const WIDTH: f32 = 58.0;
    const HEIGHT: f32 = 64.0;
    let text_color = ribbon_fg(selected, enabled);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(WIDTH, HEIGHT), sense);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let hovered = enabled && response.hovered();
        paint_ribbon_button_frame(painter, rect, selected, enabled, hovered, 6.0);
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 25.0),
            Vec2::splat(30.0),
        );
        paint_ribbon_icon(painter, icon, icon_rect, text_color);
        let galley =
            painter.layout_no_wrap(label.to_owned(), FontId::proportional(12.0), text_color);
        painter.galley(
            egui::pos2(
                rect.center().x - galley.size().x / 2.0,
                rect.bottom() - galley.size().y - 6.0,
            ),
            galley,
            text_color,
        );
    }
    response
}

fn ribbon_letter(
    ui: &mut egui::Ui,
    label: &str,
    style: RibbonLetter,
    active: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(28.0, 27.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let text_color = ribbon_fg(active, true);
        let painter = ui.painter();
        paint_ribbon_button_frame(painter, rect, active, true, response.hovered(), 6.0);
        let font = FontId::proportional(if matches!(style, RibbonLetter::Bold) {
            14.5
        } else {
            14.0
        });
        let galley = painter.layout_no_wrap(label.to_owned(), font, text_color);
        let origin = egui::pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        );
        painter.galley(origin, galley.clone(), text_color);
        let width = 1.5_f32;
        match style {
            RibbonLetter::Bold => {
                painter.galley(origin + Vec2::new(0.8, 0.0), galley, text_color);
            }
            RibbonLetter::Italic => {
                let x = rect.center().x;
                let top = rect.center().y - 5.5;
                let bottom = rect.center().y + 5.5;
                painter.line_segment(
                    [egui::pos2(x - 1.0, top), egui::pos2(x - 1.0, bottom)],
                    Stroke::new(width, text_color),
                );
                painter.line_segment(
                    [egui::pos2(x - 3.0, top), egui::pos2(x + 1.2, top)],
                    Stroke::new(width, text_color),
                );
                painter.line_segment(
                    [egui::pos2(x - 3.2, bottom), egui::pos2(x + 1.0, bottom)],
                    Stroke::new(width, text_color),
                );
                painter.line_segment(
                    [egui::pos2(x + 1.2, top), egui::pos2(x - 3.2, bottom)],
                    Stroke::new(width, text_color),
                );
            }
            RibbonLetter::Underline => {
                let y = rect.bottom() - 4.5;
                painter.line_segment(
                    [
                        egui::pos2(rect.center().x - 6.5, y),
                        egui::pos2(rect.center().x + 6.5, y),
                    ],
                    Stroke::new(width, text_color),
                );
            }
            RibbonLetter::Strike => {
                let y = rect.center().y;
                painter.line_segment(
                    [
                        egui::pos2(rect.center().x - 7.0, y),
                        egui::pos2(rect.center().x + 7.0, y),
                    ],
                    Stroke::new(width, text_color),
                );
            }
        }
    }
    response
}

fn ribbon_menu(ui: &mut egui::Ui, label: &str, width: f32, add_contents: impl FnOnce(&mut egui::Ui)) {
    let popup_id = ui.make_persistent_id(("ribbon-menu", label));
    let selected = ui.memory(|memory| memory.is_popup_open(popup_id));
    let response = ribbon_pill(ui, None, None, label, selected, true, width, true);
    if response.clicked() {
        ui.memory_mut(|memory| memory.toggle_popup(popup_id));
        ui.ctx().request_repaint();
    }
    egui::popup::popup_below_widget(
        ui,
        popup_id,
        &response,
        egui::popup::PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_min_width(190.0);
            ui.spacing_mut().button_padding = Vec2::new(8.0, 5.0);
            add_contents(ui);
        },
    );
}

fn ribbon_color_menu(
    ui: &mut egui::Ui,
    id_label: &str,
    label: &str,
    swatch: Color32,
    width: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    const HEIGHT: f32 = 27.0;
    let popup_id = ui.make_persistent_id(("ribbon-color-menu", id_label));
    let open = ui.memory(|memory| memory.is_popup_open(popup_id));
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        paint_ribbon_button_frame(painter, rect, open, true, response.hovered(), 6.0);
        let text_color = ribbon_fg(open, true);
        let font_size = if label.len() > 1 { 11.0 } else { 14.0 };
        let galley =
            painter.layout_no_wrap(label.to_owned(), FontId::proportional(font_size), text_color);
        let divider_x = rect.right() - 17.0;
        let main_center_x = (rect.left() + divider_x) / 2.0;
        let label_y = rect.center().y - 4.5 - galley.size().y / 2.0;
        painter.galley(
            egui::pos2(main_center_x - galley.size().x / 2.0, label_y),
            galley,
            text_color,
        );
        let bar = egui::Rect::from_center_size(
            egui::pos2(main_center_x, rect.center().y + 6.5),
            Vec2::new(14.0, 3.5),
        );
        painter.rect_filled(bar, 1.0, swatch);
        painter.rect_stroke(
            bar,
            1.0,
            Stroke::new(
                1.0_f32,
                if open {
                    Color32::WHITE
                } else {
                    Color32::from_rgb(150, 162, 178)
                },
            ),
            egui::StrokeKind::Inside,
        );
        painter.line_segment(
            [
                egui::pos2(divider_x, rect.top() + 5.0),
                egui::pos2(divider_x, rect.bottom() - 5.0),
            ],
            Stroke::new(
                1.0_f32,
                if open {
                    Color32::from_white_alpha(130)
                } else {
                    RIBBON_BORDER
                },
            ),
        );
        let cx = rect.right() - 8.5;
        let cy = rect.center().y + 0.3;
        painter.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(cx - 3.2, cy - 1.6),
                egui::pos2(cx + 3.2, cy - 1.6),
                egui::pos2(cx, cy + 2.2),
            ],
            text_color,
            Stroke::NONE,
        ));
    }
    if response.clicked() {
        ui.memory_mut(|memory| memory.toggle_popup(popup_id));
        ui.ctx().request_repaint();
    }
    egui::popup::popup_below_widget(
        ui,
        popup_id,
        &response,
        egui::popup::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_min_width(190.0);
            ui.spacing_mut().button_padding = Vec2::new(8.0, 5.0);
            add_contents(ui);
        },
    );
}

fn ribbon_palette_grid(ui: &mut egui::Ui, colors: &[(&str, [u8; 3])]) -> Option<[u8; 3]> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for (name, rgb) in colors {
            let (rect, response) =
                ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
            if ui.is_rect_visible(rect) {
                let painter = ui.painter();
                painter.rect_filled(rect, 4.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                painter.rect_stroke(
                    rect,
                    4.0,
                    Stroke::new(
                        if response.hovered() { 2.0_f32 } else { 1.0_f32 },
                        if response.hovered() {
                            RIBBON_ACCENT
                        } else {
                            Color32::from_rgb(165, 175, 190)
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
            }
            if response.on_hover_text(*name).clicked() {
                picked = Some(*rgb);
            }
        }
    });
    picked
}

fn ribbon_select(
    ui: &mut egui::Ui,
    id_salt: &str,
    label: &str,
    width: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    const HEIGHT: f32 = 27.0;
    let popup_id = ui.make_persistent_id(("ribbon-select", id_salt));
    let open = ui.memory(|memory| memory.is_popup_open(popup_id));
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        paint_ribbon_button_frame(painter, rect, open, true, response.hovered(), 6.0);
        let text_color = ribbon_fg(open, true);
        let max_text_width = (width - 9.0 - 18.0).max(0.0);
        let galley = painter.layout(
            label.to_owned(),
            FontId::proportional(12.5),
            text_color,
            max_text_width,
        );
        painter.galley(
            egui::pos2(rect.left() + 9.0, rect.center().y - galley.size().y / 2.0),
            galley,
            text_color,
        );
        let cx = rect.right() - 12.5;
        let cy = rect.center().y + 0.3;
        painter.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(cx - 3.2, cy - 1.6),
                egui::pos2(cx + 3.2, cy - 1.6),
                egui::pos2(cx, cy + 2.2),
            ],
            text_color,
            Stroke::NONE,
        ));
    }
    if response.clicked() {
        ui.memory_mut(|memory| memory.toggle_popup(popup_id));
        ui.ctx().request_repaint();
    }
    egui::popup::popup_below_widget(
        ui,
        popup_id,
        &response,
        egui::popup::PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_min_width(width.max(140.0));
            ui.spacing_mut().button_padding = Vec2::new(8.0, 5.0);
            add_contents(ui);
        },
    );
}

fn ribbon_label(ui: &mut egui::Ui, text: &str) {
    const HEIGHT: f32 = 27.0;
    ui.horizontal(|ui| {
        ui.set_min_height(HEIGHT);
        ui.label(RichText::new(text).size(12.5));
    });
}

fn labeled_ribbon_control(
    ui: &mut egui::Ui,
    icon: Option<RIcon>,
    label: &str,
    width: f32,
    content: impl FnOnce(&mut egui::Ui),
) {
    const LABEL_HEIGHT: f32 = 18.0;
    ui.allocate_ui_with_layout(
        Vec2::new(width, LABEL_HEIGHT + 4.0 + 27.0),
        Layout::top_down(UiAlign::Min),
        |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.allocate_ui_with_layout(
                Vec2::new(width, LABEL_HEIGHT),
                Layout::left_to_right(UiAlign::Center),
                |ui| {
                    ui.set_min_size(Vec2::new(width, LABEL_HEIGHT));
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if let Some(icon) = icon {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::splat(15.0), egui::Sense::hover());
                        paint_ribbon_icon(ui.painter(), icon, rect, RIBBON_TEXT);
                    }
                    ui.label(RichText::new(label).size(12.0).color(RIBBON_TEXT));
                },
            );
            content(ui);
        },
    );
}

fn paint_ribbon_icon(
    painter: &egui::Painter,
    icon: RIcon,
    rect: egui::Rect,
    color: Color32,
) {
    let s = rect.width() / 16.0;
    let on_accent = color == Color32::WHITE;
    let blue = if on_accent {
        Color32::from_rgb(214, 230, 250)
    } else {
        RIBBON_ICON_BLUE
    };
    let amber = if on_accent {
        Color32::from_rgb(255, 226, 170)
    } else {
        RIBBON_ICON_AMBER
    };
    let base = 1.55_f32;
    let point = |x: f32, y: f32| egui::pos2(rect.left() + x * s, rect.top() + y * s);
    let stroke = |width: f32, color: Color32| Stroke::new(width * s, color);
    let line = |points: &[(f32, f32)], width: f32, color: Color32| {
        let points: Vec<egui::Pos2> = points.iter().map(|&(x, y)| point(x, y)).collect();
        painter.add(egui::Shape::line(points, stroke(width, color)));
    };
    let closed_line = |points: &[(f32, f32)], width: f32, color: Color32| {
        let points: Vec<egui::Pos2> = points.iter().map(|&(x, y)| point(x, y)).collect();
        painter.add(egui::epaint::PathShape::closed_line(
            points,
            stroke(width, color),
        ));
    };
    let fill_poly = |points: &[(f32, f32)], color: Color32| {
        let points: Vec<egui::Pos2> = points.iter().map(|&(x, y)| point(x, y)).collect();
        painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    };
    let rect_fill = |x0: f32, y0: f32, x1: f32, y1: f32, radius: f32, color: Color32| {
        painter.rect_filled(
            egui::Rect::from_min_max(point(x0, y0), point(x1, y1)),
            radius * s,
            color,
        );
    };
    let rect_stroke = |x0: f32, y0: f32, x1: f32, y1: f32, radius: f32, width: f32, color: Color32| {
        painter.rect_stroke(
            egui::Rect::from_min_max(point(x0, y0), point(x1, y1)),
            radius * s,
            stroke(width, color),
            egui::StrokeKind::Inside,
        );
    };
    let circle_fill = |cx: f32, cy: f32, radius: f32, color: Color32| {
        painter.circle_filled(point(cx, cy), radius * s, color);
    };
    let circle_stroke = |cx: f32, cy: f32, radius: f32, width: f32, color: Color32| {
        painter.circle_stroke(point(cx, cy), radius * s, stroke(width, color));
    };
    let dash = |points: &[(f32, f32)], width: f32, color: Color32| {
        for pair in points.windows(2) {
            line(&[pair[0], pair[1]], width, color);
        }
    };

    match icon {
        RIcon::Paste => {
            rect_stroke(3.0, 2.6, 13.0, 14.4, 1.4, base, color);
            rect_fill(5.2, 1.2, 10.8, 4.1, 1.1, amber);
            line(&[(5.4, 6.6), (10.6, 6.6)], 1.35, color);
            line(&[(5.4, 9.2), (10.6, 9.2)], 1.35, color);
            line(&[(5.4, 11.8), (9.0, 11.8)], 1.35, color);
        }
        RIcon::Copy => {
            rect_stroke(1.6, 1.8, 9.8, 11.4, 1.2, base, color);
            rect_fill(5.2, 4.8, 14.0, 14.2, 1.2, blue);
            rect_stroke(5.2, 4.8, 14.0, 14.2, 1.2, base, color);
        }
        RIcon::Cut => {
            circle_stroke(4.1, 12.0, 2.3, base, color);
            circle_stroke(4.1, 4.0, 2.3, base, color);
            line(&[(5.9, 10.5), (13.6, 2.4)], 1.55, color);
            line(&[(5.9, 5.5), (13.6, 13.6)], 1.55, color);
        }
        RIcon::ArrowUp => {
            line(&[(8.0, 13.2), (8.0, 3.6)], base, color);
            fill_poly(&[(4.0, 7.6), (12.0, 7.6), (8.0, 3.0)], color);
        }
        RIcon::ArrowDown => {
            line(&[(8.0, 2.8), (8.0, 12.4)], base, color);
            fill_poly(&[(4.0, 8.4), (12.0, 8.4), (8.0, 13.0)], color);
        }
        RIcon::ArrowLeft => {
            line(&[(13.2, 8.0), (3.6, 8.0)], base, color);
            fill_poly(&[(7.6, 4.0), (7.6, 12.0), (3.0, 8.0)], color);
        }
        RIcon::ArrowRight => {
            line(&[(2.8, 8.0), (12.4, 8.0)], base, color);
            fill_poly(&[(8.4, 4.0), (8.4, 12.0), (13.0, 8.0)], color);
        }
        RIcon::Eraser => {
            let body = [(9.4, 2.4), (14.0, 7.0), (8.6, 12.4), (4.0, 7.8)];
            fill_poly(&body, blue);
            closed_line(&body, base, color);
            line(&[(2.2, 14.2), (13.8, 14.2)], 1.45, color);
        }
        RIcon::Image => {
            rect_stroke(1.8, 2.8, 14.2, 13.2, 1.2, base, color);
            circle_fill(5.2, 6.2, 1.5, amber);
            fill_poly(&[(2.4, 12.2), (6.2, 7.8), (9.4, 12.2)], blue);
            fill_poly(&[(7.8, 12.2), (10.6, 9.2), (13.6, 12.2)], blue);
        }
        RIcon::IndentIncrease => {
            for y in [3.4, 8.0, 12.6] {
                line(&[(6.4, y), (14.2, y)], 1.45, color);
            }
            fill_poly(&[(2.0, 5.6), (5.6, 8.0), (2.0, 10.4)], color);
        }
        RIcon::IndentDecrease => {
            for y in [3.4, 8.0, 12.6] {
                line(&[(6.4, y), (14.2, y)], 1.45, color);
            }
            fill_poly(&[(5.6, 5.6), (2.0, 8.0), (5.6, 10.4)], color);
        }
        RIcon::PageBreak => {
            rect_stroke(4.0, 1.8, 12.0, 6.6, 0.8, base, color);
            rect_stroke(4.0, 9.4, 12.0, 14.2, 0.8, base, color);
            dash(
                &[
                    (1.4, 8.0),
                    (3.0, 8.0),
                    (4.4, 8.0),
                    (6.0, 8.0),
                    (7.4, 8.0),
                    (9.0, 8.0),
                    (10.4, 8.0),
                    (12.0, 8.0),
                    (13.4, 8.0),
                    (14.6, 8.0),
                ],
                1.7,
                blue,
            );
        }
        RIcon::SectionBreak => {
            rect_stroke(1.8, 2.2, 6.8, 13.8, 0.8, base, color);
            rect_stroke(9.2, 2.2, 14.2, 13.8, 0.8, base, color);
            dash(
                &[
                    (8.0, 2.4),
                    (8.0, 3.9),
                    (8.0, 5.3),
                    (8.0, 6.9),
                    (8.0, 8.3),
                    (8.0, 9.9),
                    (8.0, 11.3),
                    (8.0, 12.9),
                    (8.0, 13.8),
                ],
                1.7,
                blue,
            );
        }
        RIcon::PageSize => {
            rect_stroke(3.4, 1.8, 12.6, 14.2, 1.0, base, color);
            line(&[(5.8, 8.0), (10.2, 8.0)], 1.45, blue);
            fill_poly(&[(4.0, 8.0), (6.2, 6.4), (6.2, 9.6)], blue);
            fill_poly(&[(12.0, 8.0), (9.8, 6.4), (9.8, 9.6)], blue);
        }
        RIcon::Orientation => {
            rect_stroke(1.8, 5.6, 10.2, 13.8, 1.0, base, color);
            rect_fill(5.8, 2.2, 13.8, 11.2, 1.0, blue);
            rect_stroke(5.8, 2.2, 13.8, 11.2, 1.0, base, color);
        }
        RIcon::Margins => {
            rect_stroke(1.8, 1.8, 14.2, 14.2, 1.0, base, color);
            rect_fill(4.8, 4.8, 11.2, 11.2, 0.8, blue);
            rect_stroke(4.8, 4.8, 11.2, 11.2, 0.8, 1.2, color);
        }
        RIcon::Header => {
            rect_stroke(3.0, 1.8, 13.0, 14.2, 1.0, base, color);
            rect_fill(3.8, 2.6, 12.2, 5.4, 0.6, blue);
            line(&[(5.2, 7.6), (10.8, 7.6)], 1.35, color);
            line(&[(5.2, 10.0), (10.8, 10.0)], 1.35, color);
            line(&[(5.2, 12.2), (9.2, 12.2)], 1.35, color);
        }
        RIcon::Footer => {
            rect_stroke(3.0, 1.8, 13.0, 14.2, 1.0, base, color);
            rect_fill(3.8, 10.6, 12.2, 13.4, 0.6, blue);
            line(&[(5.2, 4.4), (10.8, 4.4)], 1.35, color);
            line(&[(5.2, 6.8), (10.8, 6.8)], 1.35, color);
            line(&[(5.2, 9.0), (9.2, 9.0)], 1.35, color);
        }
        RIcon::PageNumber => {
            rect_stroke(3.0, 1.8, 13.0, 14.2, 1.0, base, color);
            line(&[(7.0, 6.4), (8.6, 5.2), (8.6, 11.2)], 1.7, blue);
            line(&[(6.4, 11.2), (10.8, 11.2)], 1.7, blue);
        }
        RIcon::Table => {
            rect_stroke(1.8, 2.4, 14.2, 13.6, 1.0, base, color);
            rect_fill(2.6, 3.2, 13.4, 5.9, 0.4, blue);
            line(&[(1.8, 6.0), (14.2, 6.0)], 1.35, color);
            line(&[(1.8, 9.8), (14.2, 9.8)], 1.35, color);
            line(&[(6.0, 2.4), (6.0, 13.6)], 1.35, color);
            line(&[(10.0, 2.4), (10.0, 13.6)], 1.35, color);
        }
        RIcon::Chart => {
            line(&[(1.8, 2.2), (1.8, 13.8), (14.2, 13.8)], 1.5, color);
            rect_fill(3.6, 8.6, 5.6, 13.4, 0.4, blue);
            rect_fill(6.8, 4.6, 8.8, 13.4, 0.4, color);
            rect_fill(10.0, 7.0, 12.0, 13.4, 0.4, blue);
        }
        RIcon::Star => {
            let center = (8.0_f32, 8.6_f32);
            let mut points = Vec::with_capacity(10);
            for index in 0..10 {
                let radius = if index % 2 == 0 { 6.6 } else { 2.9 };
                let angle =
                    -std::f32::consts::FRAC_PI_2 + index as f32 * std::f32::consts::PI / 5.0;
                points.push((
                    center.0 + radius * angle.cos(),
                    center.1 + radius * angle.sin(),
                ));
            }
            let screen: Vec<egui::Pos2> =
                points.iter().map(|&(x, y)| point(x, y)).collect();
            painter.add(egui::Shape::convex_polygon(screen, amber, Stroke::NONE));
            closed_line(&points, 1.2, color);
        }
        RIcon::Shapes => {
            circle_fill(5.4, 10.6, 3.7, blue);
            circle_stroke(5.4, 10.6, 3.7, 1.3, color);
            rect_fill(8.0, 2.4, 14.0, 8.4, 0.8, blue);
            rect_stroke(8.0, 2.4, 14.0, 8.4, 0.8, 1.3, color);
        }
        RIcon::SmartArt => {
            rect_fill(1.6, 6.0, 5.8, 10.0, 0.7, blue);
            line(&[(5.8, 8.0), (8.2, 8.0), (8.2, 4.6), (10.6, 4.6)], 1.4, color);
            line(&[(8.2, 8.0), (8.2, 11.4), (10.6, 11.4)], 1.4, color);
            rect_stroke(10.6, 2.6, 14.4, 6.6, 0.7, 1.4, color);
            rect_stroke(10.6, 9.4, 14.4, 13.4, 0.7, 1.4, color);
        }
        RIcon::TextBox => {
            rect_stroke(1.8, 3.0, 14.2, 13.0, 1.0, base, blue);
            line(&[(5.2, 6.2), (10.8, 6.2)], 1.7, color);
            line(&[(8.0, 6.2), (8.0, 11.0)], 1.7, color);
        }
        RIcon::Link => {
            circle_stroke(5.6, 10.4, 3.5, 1.7, color);
            circle_stroke(10.4, 5.6, 3.5, 1.7, color);
            line(&[(6.6, 9.4), (9.4, 6.6)], 1.7, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_draft_parsers_validate_input_and_normalize_rows() {
        let table = parse_table_draft("A\tB\nC").unwrap();
        assert!(matches!(
            table,
            InlineElement::Table { ref cells } if cells == &vec![vec!["A".to_string(), "B".to_string()], vec!["C".to_string(), String::new()]]
        ));
        assert!(parse_table_draft("  \n \t ").is_err());

        assert!(matches!(
            parse_chart_draft("Sales", "North, -2.5\nSouth, 3"),
            Ok(InlineElement::Chart { ref values, .. }) if values == &[-2.5, 3.0]
        ));
        assert!(parse_chart_draft("Sales", "North, NaN").is_err());
        assert!(parse_chart_draft("Sales", "North 4").is_err());
        assert!(parse_chart_draft("", "North, 4").is_err());

        assert!(matches!(
            parse_smartart_draft("Flow", "Plan\n\nReview"),
            Ok(InlineElement::SmartArt { ref items, .. }) if items == &["Plan".to_string(), "Review".to_string()]
        ));
        assert!(parse_smartart_draft("Flow", "  ").is_err());
    }

    #[test]
    fn hyperlinks_must_use_an_openable_scheme() {
        assert!(is_supported_link("https://example.com"));
        assert!(is_supported_link(" HTTP://example.com "));
        assert!(is_supported_link("mailto:user@example.com"));
        assert!(!is_supported_link("javascript:alert(1)"));
        assert!(!is_supported_link("example.com"));
    }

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
    fn ribbon_group_does_not_expand_to_fill_the_available_width() {
        let context = egui::Context::default();
        let mut group_width = 0.0;
        let _ = context.run(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                ui.horizontal(|ui| {
                    let group = ribbon_group(ui, "Clipboard", 170.0, 90.0, |ui| {
                        ui.add(Button::new("Paste").min_size(Vec2::new(52.0, 28.0)));
                    });
                    group_width = group.rect.width();
                });
            });
        });

        assert!(
            (group_width - 170.0).abs() < 1.0,
            "group width should be the width allocated by the ribbon"
        );
    }

    #[test]
    fn ribbon_groups_wrap_within_the_available_width() {
        let context = egui::Context::default();
        let mut group_rects = Vec::new();
        let mut container_rect = egui::Rect::NOTHING;
        let _ = context.run(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(520.0, 400.0),
                    Layout::top_down(UiAlign::Min),
                    |ui| {
                container_rect = ui.max_rect();
                ui.horizontal_wrapped(|ui| {
                    for index in 0..4 {
                        let response = ribbon_group(ui, "Group", 200.0, 90.0, |ui| {
                            ui.add(Button::new(format!("Button {index}")));
                        });
                        group_rects.push(response.rect);
                    }
                });
                    },
                );
            });
        });
        assert_eq!(group_rects.len(), 4);
        for rect in &group_rects {
            assert!(
                rect.right() <= container_rect.right() + 0.5,
                "group {rect:?} overflows ribbon width {:?}",
                container_rect
            );
        }
        let rows: Vec<i32> = group_rects
            .iter()
            .map(|rect| rect.top().round() as i32)
            .collect();
        assert!(
            rows.iter().any(|row| *row != rows[0]),
            "groups should wrap onto a new row: {rows:?}"
        );
    }

    #[test]
    fn ribbon_tabs_fit_a_1280_point_window_on_one_row() {
        let available = 1280.0 - 28.0;
        for (tab, groups) in [
            ("Home", &HOME_GROUPS[..]),
            ("Insert", &INSERT_GROUPS[..]),
            ("Layout", &LAYOUT_GROUPS[..]),
            ("View", &VIEW_GROUPS[..]),
        ] {
            let width = ribbon_row_width(groups);
            assert!(
                width <= available,
                "{tab} ribbon needs {width}pt but only {available}pt are available"
            );
        }
    }

    #[test]
    fn symbols_column_fits_the_insert_ribbon_height() {
        const PILL_HEIGHT: f32 = 27.0;
        const LABEL_HEIGHT: f32 = 17.0;
        let symbols_height = 5.0 * PILL_HEIGHT + 4.0 * 3.0;
        assert!(
            symbols_height <= INSERT_RIBBON_HEIGHT - LABEL_HEIGHT,
            "the Symbols column needs {symbols_height}pt but only {}pt fit",
            INSERT_RIBBON_HEIGHT - LABEL_HEIGHT
        );
    }

    #[test]
    fn ribbon_icons_and_controls_paint_inside_the_ribbon() {
        let context = egui::Context::default();
        context.set_fonts(crate::fonts::load_fonts());
        let mut pill_width = 0.0;
        let full = context.run(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(980.0, 260.0),
                    Layout::top_down(UiAlign::Min),
                    |ui| {
                        ui.horizontal(|ui| {
                            for icon in [
                                RIcon::ArrowDown,
                                RIcon::ArrowLeft,
                                RIcon::ArrowRight,
                                RIcon::ArrowUp,
                                RIcon::Chart,
                                RIcon::Copy,
                                RIcon::Cut,
                                RIcon::Eraser,
                                RIcon::Footer,
                                RIcon::Header,
                                RIcon::Image,
                                RIcon::IndentDecrease,
                                RIcon::IndentIncrease,
                                RIcon::Link,
                                RIcon::Margins,
                                RIcon::Orientation,
                                RIcon::PageBreak,
                                RIcon::PageNumber,
                                RIcon::PageSize,
                                RIcon::Paste,
                                RIcon::SectionBreak,
                                RIcon::Shapes,
                                RIcon::SmartArt,
                                RIcon::Star,
                                RIcon::Table,
                                RIcon::TextBox,
                            ] {
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::splat(22.0),
                                    egui::Sense::hover(),
                                );
                                paint_ribbon_icon(ui.painter(), icon, rect, RIBBON_TEXT);
                            }
                        });
                        ui.horizontal(|ui| {
                            let pill = ribbon_pill(
                                ui,
                                Some(RIcon::Image),
                                None,
                                "Image",
                                false,
                                true,
                                0.0,
                                false,
                            );
                            pill_width = pill.rect.width();
                            let disabled = ribbon_pill(
                                ui,
                                None,
                                None,
                                "Disabled",
                                false,
                                false,
                                0.0,
                                false,
                            );
                            assert!(!disabled.clicked());
                            let big = ribbon_big(ui, RIcon::Paste, "Paste", false, true);
                            assert_eq!(big.rect.size(), Vec2::new(58.0, 64.0));
                            for (label, style) in [
                                ("B", RibbonLetter::Bold),
                                ("I", RibbonLetter::Italic),
                                ("U", RibbonLetter::Underline),
                                ("S", RibbonLetter::Strike),
                            ] {
                                let _ = ribbon_letter(ui, label, style, false);
                            }
                            ribbon_menu(ui, "Date", 0.0, |ui| {
                                ui.button("Today");
                            });
                            ribbon_color_menu(ui, "test-color", "A", RIBBON_ACCENT, 46.0, |ui| {
                                ui.button("Custom");
                            });
                        });
                    },
                );
            });
        });
        assert!(pill_width >= 34.0, "the pill should fit its icon and label");
        let mut painted = 0;
        for clipped in &full.shapes {
            let bounds = clipped.shape.visual_bounding_rect();
            if bounds.is_finite() && bounds.width() > 0.0 && bounds.height() > 0.0 {
                painted += 1;
            }
        }
        assert!(painted >= 26, "every ribbon icon should paint something");
    }
}

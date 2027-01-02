use crate::document::{
    AcademicNote, Align, BreakBefore, ChangeMark, ChartKind, CitationSource, DiagramLayout,
    Document, DocumentProperties, DocumentVersion, FontFamily, IconKind, IndexEntry, InlineElement,
    ListStyle, MergedCell, PageLayout, PageOrientation, PageSize, ReviewComment, ShapeKind,
    TableCellAlignment, TableCellFormat, TableCellVerticalAlignment, TableStyle, TextStyle,
    ordered,
};
use crate::editor::{self, EditorAction};
use crate::file;
use crate::proofing::{self, Language as ProofingLanguage};
use eframe::egui::{
    self, Align as UiAlign, Button, Color32, FontId, Key, Layout, Modifiers, RichText, Slider,
    Stroke, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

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
    Design,
    Layout,
    View,
    Review,
    References,
    Collaboration,
    Security,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReferenceDialog {
    Footnote,
    Endnote,
    Citation,
    FigureCaption,
    TableCaption,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SecurityDialog {
    ProtectFile,
    UnlockFile,
    SetEditPassword,
    UnlockEditing,
}

#[derive(Clone, Copy)]
enum TableOperation {
    InsertRow(usize),
    DeleteRow(usize),
    InsertColumn(usize),
    DeleteColumn(usize),
    DeleteTable,
    ClearCell(usize, usize),
    Merge(usize, usize, usize, usize),
    Split(usize, usize),
}

fn is_supported_link(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
}

fn chars_match_ignore_case(left: char, right: char) -> bool {
    left == right || left.to_lowercase().eq(right.to_lowercase())
}

fn caption_count(document: &Document, label: &str) -> usize {
    let prefix = format!("{label} ");
    document
        .plain_text()
        .lines()
        .filter(|line| {
            line.trim_start()
                .strip_prefix(&prefix)
                .and_then(|rest| rest.split_once(':'))
                .is_some_and(|(number, _)| {
                    !number.is_empty() && number.chars().all(|ch| ch.is_ascii_digit())
                })
        })
        .count()
}

struct Notice {
    text: String,
    error: bool,
    created: Instant,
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
    if cells.is_empty()
        || cells
            .iter()
            .all(|row| row.iter().all(|cell| cell.trim().is_empty()))
    {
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
        header_row: true,
        total_row: false,
        first_column: false,
        last_column: false,
        banded_rows: true,
        banded_columns: false,
        cell_width_pt: 90.0,
        row_height_pt: 26.0,
        border_width_pt: 1.0,
        border_color: [150, 150, 150],
        column_widths_pt: Vec::new(),
        row_heights_pt: Vec::new(),
        merged_cells: Vec::new(),
        cell_formats: Vec::new(),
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
        [35, 93, 171],
        [231, 174, 41],
        [55, 145, 111],
        [164, 91, 160],
        [218, 99, 73],
        [75, 151, 190],
        [126, 136, 63],
        [102, 102, 102],
    ];
    PALETTE[index % PALETTE.len()]
}

fn compare_line_alignment(
    current: &[&str],
    compared: &[&str],
) -> Vec<(Option<usize>, Option<usize>)> {
    let rows = current.len() + 1;
    let cols = compared.len() + 1;
    if rows.saturating_mul(cols) > 1_000_000 {
        return (0..current.len().max(compared.len()))
            .map(|index| {
                (
                    (index < current.len()).then_some(index),
                    (index < compared.len()).then_some(index),
                )
            })
            .collect();
    }
    let mut lcs = vec![0u32; rows * cols];
    for i in (0..current.len()).rev() {
        for j in (0..compared.len()).rev() {
            lcs[i * cols + j] = if current[i] == compared[j] {
                1 + lcs[(i + 1) * cols + j + 1]
            } else {
                lcs[(i + 1) * cols + j].max(lcs[i * cols + j + 1])
            };
        }
    }
    let mut aligned = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < current.len() || j < compared.len() {
        if i < current.len() && j < compared.len() && current[i] == compared[j] {
            aligned.push((Some(i), Some(j)));
            i += 1;
            j += 1;
        } else if i < current.len()
            && (j == compared.len() || lcs[(i + 1) * cols + j] >= lcs[i * cols + j + 1])
        {
            aligned.push((Some(i), None));
            i += 1;
        } else {
            aligned.push((None, Some(j)));
            j += 1;
        }
    }
    aligned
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
    scroll_document_caret: bool,
    insert_dialog: Option<InsertDialog>,
    insert_draft: String,
    insert_aux_draft: String,
    hyperlink_url: String,
    selected_block: Option<usize>,
    selected_table_cell: Option<(usize, usize)>,
    table_cell_anchor: Option<(usize, usize)>,
    editing_block: Option<usize>,
    edit_element_original: Option<InlineElement>,
    table_picker_size: [usize; 2],
    shape_kind: ShapeKind,
    shape_size: [f32; 2],
    shape_fill: Color32,
    icon_kind: IconKind,
    table_style: TableStyle,
    table_cell_width_pt: f32,
    table_row_height_pt: f32,
    table_border_width_pt: f32,
    table_border_color: Color32,
    table_cell_default: TableCellFormat,
    chart_kind: ChartKind,
    diagram_layout: DiagramLayout,
    chart_colors: Vec<[u8; 3]>,
    show_find_replace: bool,
    find_text: String,
    replace_text: String,
    proofing_language: ProofingLanguage,
    ignored_misspellings: HashSet<(ProofingLanguage, String)>,
    show_comments: bool,
    comment_draft: String,
    comment_anchor: (usize, usize),
    show_compare: bool,
    compare_document: Option<Document>,
    reference_dialog: Option<ReferenceDialog>,
    reference_text: String,
    source_author: String,
    source_title: String,
    source_year: String,
    source_publisher: String,
    collaboration: Option<crate::collaboration::Session>,
    collaboration_port: u16,
    collaboration_address: String,
    collaboration_public_address: String,
    collaboration_relay_url: String,
    collaboration_last_sent: Option<Document>,
    show_version_history: bool,
    security_dialog: Option<SecurityDialog>,
    security_password: String,
    security_password_confirm: String,
    security_open_read_only: bool,
    protected_password: Option<String>,
    editing_unlocked: bool,
    remove_edit_restriction_after_unlock: bool,
    show_properties: bool,
    property_title: String,
    property_author: String,
    property_subject: String,
    property_keywords: String,
    automatic_formatting: bool,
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
            style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(226, 237, 250);
            style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(226, 237, 250);
            style.visuals.widgets.hovered.fg_stroke.color = Color32::from_rgb(38, 50, 68);
            style.visuals.widgets.active.bg_fill = Color32::from_rgb(206, 224, 247);
            style.visuals.widgets.active.weak_bg_fill = Color32::from_rgb(206, 224, 247);
            style.visuals.widgets.active.fg_stroke.color = Color32::from_rgb(38, 50, 68);
            style.visuals.widgets.open.bg_fill = Color32::from_rgb(232, 237, 244);
            style.visuals.widgets.open.weak_bg_fill = Color32::from_rgb(232, 237, 244);
            style.visuals.widgets.open.fg_stroke.color = Color32::BLACK;
            style.visuals.selection.bg_fill = Color32::from_rgb(185, 211, 246);
            style.visuals.hyperlink_color = Color32::from_rgb(32, 91, 170);
            style.spacing.scroll.bar_width = 7.0;
            style.spacing.scroll.floating = true;
            style.spacing.scroll.floating_width = 4.0;
            style.spacing.scroll.floating_allocated_width = 4.0;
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
            scroll_document_caret: false,
            insert_dialog: None,
            insert_draft: String::new(),
            insert_aux_draft: String::new(),
            hyperlink_url: String::new(),
            selected_block: None,
            selected_table_cell: None,
            table_cell_anchor: None,
            editing_block: None,
            edit_element_original: None,
            table_picker_size: [3, 3],
            shape_kind: ShapeKind::Rectangle,
            shape_size: [120.0, 56.0],
            shape_fill: Color32::from_rgb(75, 135, 205),
            icon_kind: IconKind::Star,
            table_style: TableStyle::Grid,
            table_cell_width_pt: 90.0,
            table_row_height_pt: 26.0,
            table_border_width_pt: 1.0,
            table_border_color: Color32::from_gray(150),
            table_cell_default: TableCellFormat::default(),
            chart_kind: ChartKind::Column,
            diagram_layout: DiagramLayout::VerticalProcess,
            chart_colors: Vec::new(),
            show_find_replace: false,
            find_text: String::new(),
            replace_text: String::new(),
            proofing_language: ProofingLanguage::EnglishUs,
            ignored_misspellings: HashSet::new(),
            show_comments: false,
            comment_draft: String::new(),
            comment_anchor: (0, 0),
            show_compare: false,
            compare_document: None,
            reference_dialog: None,
            reference_text: String::new(),
            source_author: String::new(),
            source_title: String::new(),
            source_year: String::new(),
            source_publisher: String::new(),
            collaboration: None,
            collaboration_port: crate::collaboration::SharingConfig::default().default_port,
            collaboration_address: String::new(),
            collaboration_public_address: String::new(),
            collaboration_relay_url: crate::collaboration::SharingConfig::default().relay_url,
            collaboration_last_sent: None,
            show_version_history: false,
            security_dialog: None,
            security_password: String::new(),
            security_password_confirm: String::new(),
            security_open_read_only: false,
            protected_password: None,
            editing_unlocked: true,
            remove_edit_restriction_after_unlock: false,
            show_properties: false,
            property_title: String::new(),
            property_author: String::new(),
            property_subject: String::new(),
            property_keywords: String::new(),
            automatic_formatting: true,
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
        if self.is_edit_locked() {
            return;
        }
        if let Some(entry) = self.undo.pop() {
            self.redo.push(self.snapshot());
            self.restore(entry);
            self.refresh_dirty();
        }
    }

    fn redo(&mut self) {
        if self.is_edit_locked() {
            return;
        }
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

    fn active_table_cell(&self) -> Option<(usize, usize, usize)> {
        let position = self.selected_block?;
        let Some(InlineElement::Table { cells, .. }) = self.document.inline_element_at(position)
        else {
            return None;
        };
        let (row, column) = self.selected_table_cell?;
        (row < cells.len() && column < cells[row].len()).then_some((position, row, column))
    }

    fn active_cell_format(&self) -> Option<TableCellFormat> {
        let (position, row, column) = self.active_table_cell()?;
        let InlineElement::Table { cell_formats, .. } =
            self.document.inline_element_at(position)?
        else {
            return None;
        };
        Some(
            cell_formats
                .get(row)
                .and_then(|row| row.get(column))
                .cloned()
                .unwrap_or_default(),
        )
    }

    fn current_cell_format(&self) -> TableCellFormat {
        self.active_cell_format()
            .unwrap_or_else(|| self.table_cell_default.clone())
    }

    fn update_selected_cell_format(&mut self, update: impl FnOnce(&mut TableCellFormat)) -> bool {
        let Some((position, row, column)) = self.active_table_cell() else {
            return false;
        };
        let Some(mut element) = self.document.inline_element_at(position).cloned() else {
            return false;
        };
        let InlineElement::Table {
            cells,
            cell_formats,
            ..
        } = &mut element
        else {
            return false;
        };
        if row >= cells.len() || column >= cells[row].len() {
            return false;
        }
        if cell_formats.len() < cells.len() {
            cell_formats.resize_with(cells.len(), Vec::new);
        }
        for (index, formats) in cell_formats.iter_mut().enumerate().take(cells.len()) {
            if formats.len() < cells[index].len() {
                formats.resize_with(cells[index].len(), TableCellFormat::default);
            }
        }
        let before = cell_formats[row][column].clone();
        update(&mut cell_formats[row][column]);
        if before == cell_formats[row][column] {
            return true;
        }
        self.record_history();
        self.document.replace_inline_element(position, element);
        self.refresh_dirty();
        true
    }

    fn toggle_table_cell_prefix(
        &mut self,
        position: usize,
        row: usize,
        column: usize,
        numbered: bool,
    ) {
        let Some(mut element) = self.document.inline_element_at(position).cloned() else {
            return;
        };
        let InlineElement::Table { cells, .. } = &mut element else {
            return;
        };
        let Some(value) = cells.get_mut(row).and_then(|row| row.get_mut(column)) else {
            return;
        };
        let chosen = if numbered { "1. " } else { "• " };
        let disable = value.starts_with(chosen);
        for prefix in ["• ", "1. "] {
            if value.starts_with(prefix) {
                value.drain(..prefix.len());
            }
        }
        if !disable {
            value.insert_str(0, chosen);
        }
        self.record_history();
        self.document.replace_inline_element(position, element);
        self.refresh_dirty();
    }

    fn replace_selected_table_cell_text(&mut self, value: String) -> bool {
        let Some((position, row, column)) = self.active_table_cell() else {
            return false;
        };
        let Some(mut element) = self.document.inline_element_at(position).cloned() else {
            return false;
        };
        let InlineElement::Table { cells, .. } = &mut element else {
            return false;
        };
        let Some(cell) = cells.get_mut(row).and_then(|row| row.get_mut(column)) else {
            return false;
        };
        if *cell == value {
            return true;
        }
        *cell = value;
        self.record_history();
        self.document.replace_inline_element(position, element);
        self.refresh_dirty();
        true
    }

    fn move_table_cell_cursor(
        &mut self,
        direction: editor::CursorMove,
        ctx: &egui::Context,
    ) -> bool {
        let Some((position, row, column)) = self.active_table_cell() else {
            return false;
        };
        let Some(InlineElement::Table { cells, .. }) = self.document.inline_element_at(position)
        else {
            return false;
        };
        let rows = cells.len();
        let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
        if rows == 0 || columns == 0 {
            return false;
        }
        let (row, column) = match direction {
            editor::CursorMove::Up => (row.saturating_sub(1), column),
            editor::CursorMove::Down => ((row + 1).min(rows - 1), column),
            editor::CursorMove::Left if column > 0 => (row, column - 1),
            editor::CursorMove::Left if row > 0 => (row - 1, columns - 1),
            editor::CursorMove::Left => (row, column),
            editor::CursorMove::Right if column + 1 < columns => (row, column + 1),
            editor::CursorMove::Right if row + 1 < rows => (row + 1, 0),
            editor::CursorMove::Right => (row, column),
        };
        self.selected_table_cell = Some((row, column));
        ctx.memory_mut(|memory| {
            memory.request_focus(egui::Id::new((
                "document-table-cell",
                position,
                row,
                column,
            )))
        });
        true
    }

    fn format_text_or_table_cell(&mut self, update: impl Fn(&mut TextStyle) + Copy) {
        if self.active_table_cell().is_some() {
            self.update_selected_cell_format(|cell| {
                let mut style = TextStyle::default();
                style.bold = cell.bold;
                style.italic = cell.italic;
                style.underline = cell.underline;
                style.strikethrough = cell.strikethrough;
                style.highlight = cell.highlight;
                style.font = cell.font;
                style.size = cell.font_size;
                style.color = cell.text_color.unwrap_or(style.color);
                update(&mut style);
                cell.bold = style.bold;
                cell.italic = style.italic;
                cell.underline = style.underline;
                cell.strikethrough = style.strikethrough;
                cell.highlight = style.highlight;
                cell.font = style.font;
                cell.font_size = style.size;
                cell.text_color = Some(style.color);
            });
        } else {
            self.format_text(update);
        }
    }

    fn clear_character_formatting(&mut self) {
        if self.active_table_cell().is_some() {
            self.update_selected_cell_format(|cell| {
                cell.bold = false;
                cell.italic = false;
                cell.underline = false;
                cell.strikethrough = false;
                cell.highlight = None;
                cell.font = FontFamily::SegoeUI;
                cell.font_size = 10.0;
                cell.text_color = None;
            });
            return;
        }
        let defaults = TextStyle::default();
        if self.has_selection() {
            let (start, end) = self.selection();
            self.record_history();
            self.document
                .apply_style(start, end, |style| *style = defaults);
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
            if self.document.track_changes {
                caret = self.document.mark_deleted_range(start, end);
            } else {
                caret = self.document.delete_range(start, end);
            }
        }
        let mut text = if self.automatic_formatting {
            smart_punctuation(&text)
        } else {
            text
        };
        let marker = if self.automatic_formatting && text == " " && start == end {
            self.document
                .paragraphs
                .iter()
                .enumerate()
                .find_map(|(index, paragraph)| {
                    let pstart = self.document.global_position(index, 0);
                    let pend = pstart + paragraph.chars.len();
                    if caret < pstart || caret > pend {
                        return None;
                    }
                    let marker = paragraph
                        .chars
                        .iter()
                        .map(|item| item.ch)
                        .collect::<String>();
                    match marker.as_str() {
                        "#" => Some((index, Some(1), ListStyle::None)),
                        "##" => Some((index, Some(2), ListStyle::None)),
                        "###" => Some((index, Some(3), ListStyle::None)),
                        "-" | "*" => Some((index, None, ListStyle::Bullet)),
                        "1." | "1)" => Some((index, None, ListStyle::Numbered)),
                        _ => None,
                    }
                })
        } else {
            None
        };
        if marker.is_some() {
            let (index, heading, list) = marker.unwrap();
            let pstart = self.document.global_position(index, 0);
            let plen = self.document.paragraphs[index].chars.len();
            caret = self.document.delete_range(pstart, pstart + plen);
            let paragraph = &mut self.document.paragraphs[index];
            paragraph.heading_level = heading;
            paragraph.list = list;
            if list != ListStyle::None {
                paragraph.indent = 1;
            }
            text.clear();
        }
        let inserted_start = caret;
        caret = self.document.insert_text(caret, &text, style);
        if self.document.track_changes {
            self.document
                .mark_change(inserted_start, caret, ChangeMark::Inserted);
        }
        self.caret = caret;
        self.anchor = None;
        self.selected_block = None;
        self.refresh_dirty();
    }

    fn insert_element(&mut self, element: InlineElement) {
        self.record_history();
        let inserted_table = matches!(&element, InlineElement::Table { .. });
        if self.has_selection() {
            let (start, end) = self.selection();
            self.caret = self.document.delete_range(start, end);
        }
        self.caret = self
            .document
            .insert_element(self.caret, element, self.typing_style);
        self.selected_block = Some(self.caret - 1);
        self.anchor = Some(self.caret - 1);
        if inserted_table {
            self.selected_table_cell = Some((0, 0));
            self.table_cell_anchor = Some((0, 0));
        } else {
            self.selected_table_cell = None;
            self.table_cell_anchor = None;
        }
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
        let Some(start) = self.selected_block else {
            return;
        };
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
            InlineElement::Table {
                cells,
                style,
                cell_width_pt,
                row_height_pt,
                border_width_pt,
                border_color,
                ..
            } => {
                self.table_style = style;
                self.table_cell_width_pt = cell_width_pt.clamp(30.0, 600.0);
                self.table_row_height_pt = row_height_pt.clamp(16.0, 180.0);
                self.table_border_width_pt = border_width_pt.clamp(0.0, 6.0);
                self.table_border_color =
                    Color32::from_rgb(border_color[0], border_color[1], border_color[2]);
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
            InlineElement::SmartArt {
                title,
                items,
                layout,
            } => {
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

    fn table_ribbon_menu(&mut self, ui: &mut egui::Ui, id: &str) {
        let mut insert_size = None;
        let mut open_custom = false;
        let mut open_builder = false;
        let mut edit_table = false;
        let mut picked_style = None;
        let mut table_operation = None;
        let mut border_update = None;
        let mut table_flags_update = None;
        let mut cell_format_update = None;
        let mut default_cell_format_update = None;
        let mut preview = (self.table_picker_size[0], self.table_picker_size[1]);
        let selected_table = self.selected_block.filter(|position| {
            matches!(
                self.document.inline_element_at(*position),
                Some(InlineElement::Table { .. })
            )
        });
        let selected_cell = self.selected_table_cell;
        let cell_anchor = self.table_cell_anchor;
        let popup_id = ui.make_persistent_id(("table-ribbon-menu", id));
        let popup_open = ui.memory(|memory| memory.is_popup_open(popup_id));
        let response = ribbon_pill(
            ui,
            Some(RIcon::Table),
            None,
            "Table",
            popup_open,
            true,
            68.0,
            true,
        );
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
                let screen = ui.ctx().screen_rect();
                let popup_width = (screen.width() - 28.0).clamp(220.0, 460.0);
                ui.set_min_width(popup_width);
                ui.set_max_width(popup_width);
                let max_height = (screen.height() - 70.0).clamp(120.0, 680.0);
                egui::ScrollArea::vertical()
                    .max_height(max_height)
                    .show(ui, |ui| {
                        ui.set_min_width((popup_width - 20.0).max(180.0));
                        ui.label(
                            RichText::new(if selected_table.is_some() {
                                "Table design and layout"
                            } else {
                                "Insert table"
                            })
                            .strong(),
                        );
                        if selected_table.is_none() {
                            ui.label("Choose a size:");
                            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
                            let picker_rows = ((ui.ctx().screen_rect().height() - 340.0) / 26.0)
                                .floor()
                                .clamp(3.0, 8.0)
                                as usize;
                            egui::Grid::new(("table-size-picker", id)).show(ui, |ui| {
                                for row in 1..=picker_rows {
                                    for column in 1..=8 {
                                        let response = ui.add_sized(
                                            Vec2::splat(16.0),
                                            Button::new("")
                                                .fill(if row <= preview.0 && column <= preview.1 {
                                                    Color32::from_rgb(190, 215, 245)
                                                } else {
                                                    Color32::WHITE
                                                })
                                                .stroke(Stroke::new(1.0_f32, RIBBON_BORDER)),
                                        );
                                        if response.hovered() {
                                            preview = (row, column);
                                        }
                                        if response.clicked() {
                                            insert_size = Some((row, column));
                                        }
                                    }
                                    ui.end_row();
                                }
                            });
                            ui.label(format!("{} × {}", preview.1, preview.0));
                            ui.separator();
                            if ui.button("Insert Table…").clicked() {
                                open_custom = true;
                            }
                            if ui.button("Custom table…").clicked() {
                                open_builder = true;
                            }
                            ui.separator();
                        }
                        ui.label(RichText::new("Table styles").strong());
                        ui.horizontal_wrapped(|ui| {
                            for (style, label) in [
                                (TableStyle::Grid, "Grid"),
                                (TableStyle::Banded, "Banded rows"),
                                (TableStyle::Plain, "Plain"),
                                (TableStyle::Accent, "Accent header"),
                            ] {
                                if ui
                                    .selectable_label(self.table_style == style, label)
                                    .clicked()
                                {
                                    picked_style = Some(style);
                                }
                            }
                        });
                        if selected_table.is_some() {
                            ui.separator();
                            if let Some(position) = selected_table {
                                if let Some(InlineElement::Table {
                                    cells,
                                    header_row,
                                    total_row,
                                    first_column,
                                    last_column,
                                    banded_rows,
                                    banded_columns,
                                    border_width_pt,
                                    border_color,
                                    cell_formats,
                                    ..
                                }) = self.document.inline_element_at(position)
                                {
                                    let rows = cells.len();
                                    let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
                                    ui.label(
                                        RichText::new(format!(
                                            "Table · {rows} rows × {columns} columns"
                                        ))
                                        .strong(),
                                    );
                                    let (
                                        mut header,
                                        mut total,
                                        mut first,
                                        mut last,
                                        mut band_rows,
                                        mut band_columns,
                                    ) = (
                                        *header_row,
                                        *total_row,
                                        *first_column,
                                        *last_column,
                                        *banded_rows,
                                        *banded_columns,
                                    );
                                    let mut flags_changed = false;
                                    ui.horizontal(|ui| {
                                        flags_changed |=
                                            ui.checkbox(&mut header, "Header row").changed();
                                        flags_changed |=
                                            ui.checkbox(&mut first, "First column").changed();
                                    });
                                    ui.horizontal(|ui| {
                                        flags_changed |=
                                            ui.checkbox(&mut total, "Total row").changed();
                                        flags_changed |=
                                            ui.checkbox(&mut last, "Last column").changed();
                                    });
                                    ui.horizontal(|ui| {
                                        flags_changed |=
                                            ui.checkbox(&mut band_rows, "Banded rows").changed();
                                        flags_changed |= ui
                                            .checkbox(&mut band_columns, "Banded columns")
                                            .changed();
                                    });
                                    if flags_changed {
                                        table_flags_update = Some((
                                            header,
                                            total,
                                            first,
                                            last,
                                            band_rows,
                                            band_columns,
                                        ));
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        let row = selected_cell.map_or(0, |cell| cell.0);
                                        if ui.button("Insert above").clicked() {
                                            table_operation = Some(TableOperation::InsertRow(row));
                                        }
                                        if ui.button("Insert below").clicked() {
                                            table_operation =
                                                Some(TableOperation::InsertRow(row + 1));
                                        }
                                        if ui.button("Delete row").clicked() {
                                            table_operation = Some(TableOperation::DeleteRow(row));
                                        }
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        let column = selected_cell.map_or(0, |cell| cell.1);
                                        if ui.button("Insert left").clicked() {
                                            table_operation =
                                                Some(TableOperation::InsertColumn(column));
                                        }
                                        if ui.button("Insert right").clicked() {
                                            table_operation =
                                                Some(TableOperation::InsertColumn(column + 1));
                                        }
                                        if ui.button("Delete column").clicked() {
                                            table_operation =
                                                Some(TableOperation::DeleteColumn(column));
                                        }
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.button("Merge cells").clicked() {
                                            if let (
                                                Some((start_row, start_col)),
                                                Some((end_row, end_col)),
                                            ) = (cell_anchor, selected_cell)
                                            {
                                                table_operation = Some(TableOperation::Merge(
                                                    start_row, end_row, start_col, end_col,
                                                ));
                                            }
                                        }
                                        if ui.button("Split cell").clicked() {
                                            if let Some((row, column)) = selected_cell {
                                                table_operation =
                                                    Some(TableOperation::Split(row, column));
                                            }
                                        }
                                        if ui.button("Clear cell").clicked() {
                                            if let Some((row, column)) = selected_cell {
                                                table_operation =
                                                    Some(TableOperation::ClearCell(row, column));
                                            }
                                        }
                                        if ui.button("Delete table").clicked() {
                                            table_operation = Some(TableOperation::DeleteTable);
                                        }
                                    });
                                    let mut width = *border_width_pt;
                                    let mut color = Color32::from_rgb(
                                        border_color[0],
                                        border_color[1],
                                        border_color[2],
                                    );
                                    let mut changed = false;
                                    ui.horizontal(|ui| {
                                        ui.label("Border width");
                                        changed |= ui
                                            .add(Slider::new(&mut width, 0.0..=6.0).suffix(" pt"))
                                            .changed();
                                    });
                                    ui.horizontal(|ui| {
                                        if ui.button("All borders").clicked() {
                                            width = 1.0;
                                            changed = true;
                                        }
                                        if ui.button("No borders").clicked() {
                                            width = 0.0;
                                            changed = true;
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("Border color");
                                        changed |= ui.color_edit_button_srgba(&mut color).changed();
                                    });
                                    if changed {
                                        border_update =
                                            Some((width, [color.r(), color.g(), color.b()]));
                                    }
                                    if let Some((row, column)) =
                                        selected_cell.filter(|(row, column)| {
                                            *row < cells.len() && *column < columns
                                        })
                                    {
                                        ui.separator();
                                        ui.label(
                                            RichText::new(format!(
                                                "Cell {} × {}",
                                                row + 1,
                                                column + 1
                                            ))
                                            .strong(),
                                        );
                                        let mut format = cell_formats
                                            .get(row)
                                            .and_then(|row| row.get(column))
                                            .cloned()
                                            .unwrap_or_default();
                                        let mut cell_changed = false;
                                        ui.horizontal(|ui| {
                                            ui.label("Align");
                                            if ui
                                                .selectable_label(
                                                    format.alignment == TableCellAlignment::Left,
                                                    "Left",
                                                )
                                                .clicked()
                                            {
                                                format.alignment = TableCellAlignment::Left;
                                                cell_changed = true;
                                            }
                                            if ui
                                                .selectable_label(
                                                    format.alignment == TableCellAlignment::Center,
                                                    "Center",
                                                )
                                                .clicked()
                                            {
                                                format.alignment = TableCellAlignment::Center;
                                                cell_changed = true;
                                            }
                                            if ui
                                                .selectable_label(
                                                    format.alignment == TableCellAlignment::Right,
                                                    "Right",
                                                )
                                                .clicked()
                                            {
                                                format.alignment = TableCellAlignment::Right;
                                                cell_changed = true;
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("Vertical");
                                            cell_changed |= ui
                                                .selectable_value(
                                                    &mut format.vertical_alignment,
                                                    TableCellVerticalAlignment::Top,
                                                    "Top",
                                                )
                                                .changed();
                                            cell_changed |= ui
                                                .selectable_value(
                                                    &mut format.vertical_alignment,
                                                    TableCellVerticalAlignment::Center,
                                                    "Middle",
                                                )
                                                .changed();
                                            cell_changed |= ui
                                                .selectable_value(
                                                    &mut format.vertical_alignment,
                                                    TableCellVerticalAlignment::Bottom,
                                                    "Bottom",
                                                )
                                                .changed();
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("Fill");
                                            let mut background =
                                                format.background.map_or(Color32::WHITE, |rgb| {
                                                    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
                                                });
                                            if ui.color_edit_button_srgba(&mut background).changed()
                                            {
                                                format.background = Some([
                                                    background.r(),
                                                    background.g(),
                                                    background.b(),
                                                ]);
                                                cell_changed = true;
                                            }
                                            if ui.small_button("Clear").clicked() {
                                                format.background = None;
                                                cell_changed = true;
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            cell_changed |=
                                                ui.checkbox(&mut format.bold, "Bold").changed();
                                            cell_changed |=
                                                ui.checkbox(&mut format.italic, "Italic").changed();
                                            cell_changed |= ui
                                                .add(
                                                    Slider::new(&mut format.font_size, 7.0..=40.0)
                                                        .suffix(" pt"),
                                                )
                                                .changed();
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("Text color");
                                            let mut text_color =
                                                format.text_color.map_or(Color32::BLACK, |rgb| {
                                                    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
                                                });
                                            if ui.color_edit_button_srgba(&mut text_color).changed()
                                            {
                                                format.text_color = Some([
                                                    text_color.r(),
                                                    text_color.g(),
                                                    text_color.b(),
                                                ]);
                                                cell_changed = true;
                                            }
                                            if ui.small_button("Auto").clicked() {
                                                format.text_color = None;
                                                cell_changed = true;
                                            }
                                        });
                                        let mut sides = format.borders.unwrap_or([true; 4]);
                                        ui.horizontal(|ui| {
                                            cell_changed |=
                                                ui.checkbox(&mut sides[0], "Top").changed();
                                            cell_changed |=
                                                ui.checkbox(&mut sides[1], "Bottom").changed();
                                            cell_changed |=
                                                ui.checkbox(&mut sides[2], "Left").changed();
                                            cell_changed |=
                                                ui.checkbox(&mut sides[3], "Right").changed();
                                        });
                                        format.borders = Some(sides);
                                        if cell_changed {
                                            cell_format_update =
                                                Some((position, row, column, format));
                                        }
                                    }
                                }
                            }
                            if ui.button("Edit selected table…").clicked() {
                                edit_table = true;
                            }
                        } else {
                            ui.separator();
                            ui.label(RichText::new("New cell defaults").strong());
                            let mut format = self.table_cell_default.clone();
                            let mut changed = false;
                            ui.horizontal(|ui| {
                                ui.label("Align");
                                changed |= ui
                                    .selectable_value(
                                        &mut format.alignment,
                                        TableCellAlignment::Left,
                                        "Left",
                                    )
                                    .changed();
                                changed |= ui
                                    .selectable_value(
                                        &mut format.alignment,
                                        TableCellAlignment::Center,
                                        "Center",
                                    )
                                    .changed();
                                changed |= ui
                                    .selectable_value(
                                        &mut format.alignment,
                                        TableCellAlignment::Right,
                                        "Right",
                                    )
                                    .changed();
                            });
                            ui.horizontal(|ui| {
                                changed |= ui.checkbox(&mut format.bold, "Bold").changed();
                                changed |= ui.checkbox(&mut format.italic, "Italic").changed();
                                changed |= ui
                                    .add(
                                        Slider::new(&mut format.font_size, 7.0..=40.0)
                                            .suffix(" pt"),
                                    )
                                    .changed();
                            });
                            ui.horizontal(|ui| {
                                ui.label("Fill");
                                let mut fill = format.background.map_or(Color32::WHITE, |rgb| {
                                    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
                                });
                                if ui.color_edit_button_srgba(&mut fill).changed() {
                                    format.background = Some([fill.r(), fill.g(), fill.b()]);
                                    changed = true;
                                }
                                if ui.small_button("Clear").clicked() {
                                    format.background = None;
                                    changed = true;
                                }
                                ui.label("Text");
                                let mut text_color =
                                    format.text_color.map_or(Color32::BLACK, |rgb| {
                                        Color32::from_rgb(rgb[0], rgb[1], rgb[2])
                                    });
                                if ui.color_edit_button_srgba(&mut text_color).changed() {
                                    format.text_color =
                                        Some([text_color.r(), text_color.g(), text_color.b()]);
                                    changed = true;
                                }
                                if ui.small_button("Auto").clicked() {
                                    format.text_color = None;
                                    changed = true;
                                }
                            });
                            if changed {
                                default_cell_format_update = Some(format);
                            }
                        }
                    });
            },
        );
        self.table_picker_size = [preview.0, preview.1];

        if let Some(style) = picked_style {
            self.table_style = style;
            if let Some(position) = selected_table {
                self.set_selected_table_style(position, style);
            }
        }
        if let Some(position) = selected_table {
            if table_operation.is_some() || border_update.is_some() {
                self.update_selected_table(position, table_operation, border_update);
            }
            if let Some(flags) = table_flags_update {
                self.update_selected_table_flags(position, flags);
            }
        }
        if let Some((position, row, column, format)) = cell_format_update {
            self.apply_editor_action(
                EditorAction::FormatTableCell {
                    position,
                    row,
                    column,
                    format,
                },
                ui.ctx(),
            );
        }
        if let Some(format) = default_cell_format_update {
            self.table_cell_default = format;
        }
        if let Some((rows, columns)) = insert_size {
            self.insert_element(InlineElement::Table {
                cells: vec![vec![String::new(); columns]; rows],
                style: self.table_style,
                header_row: true,
                total_row: false,
                first_column: false,
                last_column: false,
                banded_rows: true,
                banded_columns: false,
                cell_width_pt: self.table_cell_width_pt,
                row_height_pt: self.table_row_height_pt,
                border_width_pt: self.table_border_width_pt,
                border_color: [
                    self.table_border_color.r(),
                    self.table_border_color.g(),
                    self.table_border_color.b(),
                ],
                column_widths_pt: Vec::new(),
                row_heights_pt: Vec::new(),
                merged_cells: Vec::new(),
                cell_formats: vec![vec![self.table_cell_default.clone(); columns]; rows],
            });
            self.set_notice(format!("Table inserted · {rows} × {columns} · Click a cell to edit; select it for table tools"), false);
        }
        if open_custom || open_builder {
            self.open_insert_dialog(InsertDialog::Table);
            if open_builder {
                self.insert_draft = "\t\n\t".to_string();
            }
        }
        if edit_table {
            self.edit_selected_element();
        }
    }

    fn set_selected_table_style(&mut self, position: usize, style: TableStyle) {
        let Some(mut element) = self.document.inline_element_at(position).cloned() else {
            return;
        };
        let InlineElement::Table {
            style: current_style,
            ..
        } = &mut element
        else {
            return;
        };
        if *current_style == style {
            return;
        }
        *current_style = style;
        self.record_history();
        self.document.replace_inline_element(position, element);
        self.refresh_dirty();
    }

    fn update_selected_table(
        &mut self,
        position: usize,
        operation: Option<TableOperation>,
        border: Option<(f32, [u8; 3])>,
    ) {
        if matches!(operation, Some(TableOperation::DeleteTable)) {
            self.record_history();
            self.document.delete_range(position, position + 1);
            self.caret = position.min(self.document.len());
            self.anchor = None;
            self.selected_block = None;
            self.selected_table_cell = None;
            self.table_cell_anchor = None;
            self.refresh_dirty();
            return;
        }
        let Some(mut element) = self.document.inline_element_at(position).cloned() else {
            return;
        };
        let InlineElement::Table {
            cells,
            border_width_pt,
            border_color,
            row_height_pt,
            row_heights_pt,
            cell_width_pt,
            column_widths_pt,
            merged_cells,
            cell_formats,
            ..
        } = &mut element
        else {
            return;
        };
        let mut changed = false;
        let columns = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
        match operation {
            Some(TableOperation::InsertRow(index)) if cells.len() < 50 => {
                let index = index.min(cells.len());
                cells.insert(index, vec![String::new(); columns]);
                if !cell_formats.is_empty() {
                    cell_formats.insert(index, vec![TableCellFormat::default(); columns]);
                }
                if !row_heights_pt.is_empty() {
                    row_heights_pt.insert(index, *row_height_pt);
                }
                merged_cells.clear();
                changed = true;
                self.selected_table_cell = Some((index, 0));
                self.table_cell_anchor = self.selected_table_cell;
            }
            Some(TableOperation::DeleteRow(index)) if cells.len() > 1 && index < cells.len() => {
                cells.remove(index);
                if index < cell_formats.len() {
                    cell_formats.remove(index);
                }
                if index < row_heights_pt.len() {
                    row_heights_pt.remove(index);
                }
                merged_cells.clear();
                changed = true;
                let row = index.min(cells.len() - 1);
                self.selected_table_cell = Some((row, 0));
                self.table_cell_anchor = self.selected_table_cell;
            }
            Some(TableOperation::InsertColumn(index)) if columns < 24 => {
                let index = index.min(columns);
                for row in cells.iter_mut() {
                    row.insert(index, String::new());
                }
                for row in cell_formats.iter_mut() {
                    if !row.is_empty() {
                        row.insert(index, TableCellFormat::default());
                    }
                }
                if !column_widths_pt.is_empty() {
                    column_widths_pt.insert(index, *cell_width_pt);
                }
                merged_cells.clear();
                changed = true;
                self.selected_table_cell = Some((0, index));
                self.table_cell_anchor = self.selected_table_cell;
            }
            Some(TableOperation::DeleteColumn(index)) if columns > 1 && index < columns => {
                for row in cells.iter_mut() {
                    if index < row.len() {
                        row.remove(index);
                    }
                }
                for row in cell_formats.iter_mut() {
                    if index < row.len() {
                        row.remove(index);
                    }
                }
                if index < column_widths_pt.len() {
                    column_widths_pt.remove(index);
                }
                merged_cells.clear();
                changed = true;
                let column = index.min(columns - 2);
                self.selected_table_cell = Some((0, column));
                self.table_cell_anchor = self.selected_table_cell;
            }
            Some(TableOperation::Merge(r0, r1, c0, c1)) => {
                let top = r0.min(r1).min(cells.len().saturating_sub(1));
                let bottom = r0.max(r1).min(cells.len().saturating_sub(1));
                let left = c0.min(c1).min(columns.saturating_sub(1));
                let right = c0.max(c1).min(columns.saturating_sub(1));
                if bottom > top || right > left {
                    let mut parts = Vec::new();
                    for row in top..=bottom {
                        for column in left..=right {
                            if let Some(cell) = cells.get(row).and_then(|cells| cells.get(column)) {
                                if !cell.is_empty() {
                                    parts.push(cell.clone());
                                }
                            }
                        }
                    }
                    cells[top][left] = parts.join("\n");
                    for row in top..=bottom {
                        for column in left..=right {
                            if row != top || column != left {
                                cells[row][column].clear();
                                if let Some(format) = cell_formats
                                    .get_mut(row)
                                    .and_then(|row| row.get_mut(column))
                                {
                                    *format = TableCellFormat::default();
                                }
                            }
                        }
                    }
                    merged_cells.retain(|merged| {
                        merged.row > bottom
                            || merged.row + merged.row_span - 1 < top
                            || merged.column > right
                            || merged.column + merged.column_span - 1 < left
                    });
                    merged_cells.push(MergedCell {
                        row: top,
                        column: left,
                        row_span: bottom - top + 1,
                        column_span: right - left + 1,
                    });
                    self.selected_table_cell = Some((top, left));
                    self.table_cell_anchor = self.selected_table_cell;
                    changed = true;
                }
            }
            Some(TableOperation::Split(row, column)) => {
                if let Some(index) = merged_cells.iter().position(|merged| {
                    row >= merged.row
                        && row < merged.row + merged.row_span
                        && column >= merged.column
                        && column < merged.column + merged.column_span
                }) {
                    merged_cells.remove(index);
                    changed = true;
                }
            }
            Some(TableOperation::ClearCell(row, column))
                if row < cells.len() && column < columns =>
            {
                cells[row][column].clear();
                if let Some(format) = cell_formats
                    .get_mut(row)
                    .and_then(|row| row.get_mut(column))
                {
                    *format = TableCellFormat::default();
                }
                changed = true;
            }
            _ => {}
        }
        if let Some((width, color)) = border {
            *border_width_pt = width.clamp(0.0, 6.0);
            *border_color = color;
            changed = true;
        }
        if !changed {
            return;
        }
        self.record_history();
        self.document.replace_inline_element(position, element);
        self.selected_block = Some(position);
        self.refresh_dirty();
    }

    fn update_selected_table_flags(
        &mut self,
        position: usize,
        flags: (bool, bool, bool, bool, bool, bool),
    ) {
        let Some(mut element) = self.document.inline_element_at(position).cloned() else {
            return;
        };
        let InlineElement::Table {
            header_row,
            total_row,
            first_column,
            last_column,
            banded_rows,
            banded_columns,
            ..
        } = &mut element
        else {
            return;
        };
        (
            *header_row,
            *total_row,
            *first_column,
            *last_column,
            *banded_rows,
            *banded_columns,
        ) = flags;
        self.record_history();
        self.document.replace_inline_element(position, element);
        self.refresh_dirty();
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
                if !width_pt.is_finite()
                    || !height_pt.is_finite()
                    || width_pt <= 0.0
                    || height_pt <= 0.0
                {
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
        if let (
            Some(InlineElement::Table {
                header_row,
                total_row,
                first_column,
                last_column,
                banded_rows,
                banded_columns,
                column_widths_pt,
                row_heights_pt,
                merged_cells,
                cell_formats,
                ..
            }),
            InlineElement::Table {
                cells,
                header_row: next_header,
                total_row: next_total,
                first_column: next_first,
                last_column: next_last,
                banded_rows: next_banded_rows,
                banded_columns: next_banded_columns,
                column_widths_pt: next_widths,
                row_heights_pt: next_heights,
                merged_cells: next_merged,
                cell_formats: next_formats,
                ..
            },
        ) = (self.edit_element_original.as_ref(), &mut element)
        {
            *next_header = *header_row;
            *next_total = *total_row;
            *next_first = *first_column;
            *next_last = *last_column;
            *next_banded_rows = *banded_rows;
            *next_banded_columns = *banded_columns;
            *next_widths = column_widths_pt.clone();
            *next_heights = row_heights_pt.iter().copied().take(cells.len()).collect();
            *next_formats = cells
                .iter()
                .enumerate()
                .map(|(row, cells)| {
                    (0..cells.len())
                        .map(|column| {
                            cell_formats
                                .get(row)
                                .and_then(|row| row.get(column))
                                .cloned()
                                .unwrap_or_default()
                        })
                        .collect()
                })
                .collect();
            *next_merged = merged_cells
                .iter()
                .filter(|merged| {
                    merged.row + merged.row_span <= cells.len()
                        && cells
                            .iter()
                            .all(|row| merged.column + merged.column_span <= row.len())
                })
                .cloned()
                .collect();
        }
        if self.editing_block.is_none() {
            if let InlineElement::Table {
                cells,
                cell_formats,
                ..
            } = &mut element
            {
                *cell_formats = cells
                    .iter()
                    .map(|row| vec![self.table_cell_default.clone(); row.len()])
                    .collect();
            }
        }
        match &mut element {
            InlineElement::Table {
                style,
                cell_width_pt,
                row_height_pt,
                border_width_pt,
                border_color,
                ..
            } => {
                *style = self.table_style;
                *cell_width_pt = self.table_cell_width_pt.clamp(30.0, 600.0);
                *row_height_pt = self.table_row_height_pt.clamp(16.0, 180.0);
                *border_width_pt = self.table_border_width_pt.clamp(0.0, 6.0);
                *border_color = [
                    self.table_border_color.r(),
                    self.table_border_color.g(),
                    self.table_border_color.b(),
                ];
            }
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
        if self.document.track_changes {
            self.caret = self.document.mark_deleted_range(start, end);
        } else {
            self.caret = self.document.delete_range(start, end);
        }
        self.anchor = None;
        self.selected_block = None;
        self.refresh_dirty();
    }

    fn remove_range(&mut self, start: usize, end: usize) -> usize {
        if self.document.track_changes {
            self.document.mark_deleted_range(start, end)
        } else {
            self.document.delete_range(start, end)
        }
    }

    fn find_next(&mut self) -> bool {
        let query: Vec<char> = self.find_text.chars().collect();
        if query.is_empty() {
            return false;
        }
        let text: Vec<char> = self.document.plain_text().chars().collect();
        let from = self.caret.min(text.len());
        let matches_at = |start: usize| {
            text.get(start..start + query.len()).is_some_and(|slice| {
                slice
                    .iter()
                    .zip(&query)
                    .all(|(a, b)| chars_match_ignore_case(*a, *b))
            })
        };
        let found = (from..=text.len().saturating_sub(query.len()))
            .find(|at| matches_at(*at))
            .or_else(|| {
                (0..from.min(text.len().saturating_sub(query.len()) + 1)).find(|at| matches_at(*at))
            });
        if let Some(start) = found {
            self.anchor = Some(start);
            self.caret = start + query.len();
            self.selected_block = None;
            self.scroll_document_caret = true;
            true
        } else {
            false
        }
    }

    fn replace_current(&mut self) -> bool {
        if self.find_text.is_empty() {
            return false;
        }
        let (start, end) = self.selection();
        let selected: String = self
            .document
            .plain_text()
            .chars()
            .skip(start)
            .take(end - start)
            .collect();
        let selected_chars: Vec<char> = selected.chars().collect();
        let find_chars: Vec<char> = self.find_text.chars().collect();
        if selected_chars.len() != find_chars.len()
            || !selected_chars
                .iter()
                .zip(&find_chars)
                .all(|(a, b)| chars_match_ignore_case(*a, *b))
        {
            return self.find_next();
        }
        self.record_history();
        let insert_at = self.remove_range(start, end);
        let new_end = self
            .document
            .insert_text(insert_at, &self.replace_text, self.typing_style);
        if self.document.track_changes {
            self.document
                .mark_change(insert_at, new_end, ChangeMark::Inserted);
        }
        self.anchor = Some(insert_at);
        self.caret = new_end;
        self.scroll_document_caret = true;
        self.refresh_dirty();
        true
    }

    fn replace_all(&mut self) -> usize {
        let query: Vec<char> = self.find_text.chars().collect();
        if query.is_empty() {
            return 0;
        }
        let mut count = 0;
        let mut pos = 0;
        let text: Vec<char> = self.document.plain_text().chars().collect();
        let mut starts = Vec::new();
        while pos + query.len() <= text.len() {
            if text[pos..pos + query.len()]
                .iter()
                .zip(&query)
                .all(|(a, b)| chars_match_ignore_case(*a, *b))
            {
                starts.push(pos);
                pos += query.len();
            } else {
                pos += 1;
            }
        }
        if starts.is_empty() {
            return 0;
        }
        self.record_history();
        for start in starts.into_iter().rev() {
            let end = start + query.len();
            let insert_at = self.remove_range(start, end);
            let new_end =
                self.document
                    .insert_text(insert_at, &self.replace_text, self.typing_style);
            if self.document.track_changes {
                self.document
                    .mark_change(insert_at, new_end, ChangeMark::Inserted);
            }
            count += 1;
        }
        self.caret = self.document.len();
        self.anchor = None;
        self.scroll_document_caret = true;
        self.refresh_dirty();
        count
    }

    fn begin_comment(&mut self) {
        let (mut start, mut end) = self.selection();
        if start == end {
            (start, end) = self.document.word_bounds(self.caret);
        }
        self.comment_anchor = (start, end);
        self.comment_draft.clear();
        self.show_comments = true;
    }

    fn add_comment(&mut self) {
        if self.comment_draft.trim().is_empty() {
            return;
        }
        self.record_history();
        self.document.comments.push(ReviewComment {
            start: self.comment_anchor.0,
            end: self.comment_anchor.1,
            text: self.comment_draft.trim().to_owned(),
            resolved: false,
        });
        self.refresh_dirty();
        self.comment_draft.clear();
    }

    fn accept_changes(&mut self) {
        if !self.document.has_tracked_changes() {
            return;
        }
        self.record_history();
        self.document.accept_changes();
        self.refresh_dirty();
    }

    fn begin_suggestion(&mut self) {
        self.begin_comment();
        self.comment_draft = "Suggestion: ".to_owned();
    }

    fn start_collaboration_host(&mut self) {
        match crate::collaboration::Session::host(self.collaboration_port) {
            Ok(session) => {
                self.collaboration = Some(session);
                self.collaboration_last_sent = None;
                self.set_notice("Sharing is ready. Copy a browser link; internet guests need a public route to this port.", false);
            }
            Err(error) => self.set_notice(error, true),
        }
    }

    fn start_remote_collaboration_host(&mut self) {
        match crate::collaboration::Session::host_remote(self.collaboration_relay_url.trim()) {
            Ok(session) => {
                self.collaboration = Some(session);
                self.collaboration_last_sent = None;
                self.set_notice("Remote relay room is ready. Copy the invitation and send it to the other user.", false);
            }
            Err(error) => self.set_notice(error, true),
        }
    }

    fn browser_share_link(&self) -> Option<String> {
        let session = self.collaboration.as_ref()?;
        if let Some(invitation) = session.remote_invite() {
            return Some(invitation.to_owned());
        }
        let token = session.browser_token()?;
        let active_port = session.port();
        let public_address = self.collaboration_public_address.trim();
        if public_address.starts_with("http://") || public_address.starts_with("https://") {
            let base = collaboration_browser_base(public_address, active_port);
            return Some(format!("{base}/?token={token}"));
        }
        let host = if public_address.is_empty() {
            crate::collaboration::local_ipv4_address().unwrap_or_else(|| "127.0.0.1".to_owned())
        } else {
            public_address.to_owned()
        };
        let base = if host.contains(':') {
            format!("http://{host}")
        } else {
            crate::collaboration::generate_share_url(&host, active_port)
        };
        Some(format!("{base}/?token={token}"))
    }

    fn join_collaboration(&mut self) {
        match crate::collaboration::Session::join(&self.collaboration_address) {
            Ok(session) => {
                self.collaboration = Some(session);
                self.collaboration_last_sent = None;
                self.set_notice("Connected to the shared document.", false);
            }
            Err(error) => self.set_notice(error, true),
        }
    }

    fn sync_collaboration(&mut self, ctx: &egui::Context) {
        let received = self
            .collaboration
            .as_ref()
            .and_then(|session| session.receive_latest());
        if let Some(mut document) = received {
            if self.is_edit_locked() {
                if document != self.document {
                    self.collaboration_last_sent = None;
                    self.set_notice(
                        "This document is locked; the collaborator update was declined.",
                        true,
                    );
                }
            } else {
                document.read_only = self.document.read_only;
                document.edit_password = self.document.edit_password.clone();
                if document != self.document {
                    self.document = document;
                    self.caret = self.caret.min(self.document.len());
                    self.anchor = None;
                    self.selected_block = None;
                    self.selected_table_cell = None;
                    self.undo.clear();
                    self.redo.clear();
                    self.refresh_dirty();
                    self.collaboration_last_sent = Some(self.document.clone());
                    self.set_notice("A collaborator updated the shared document.", false);
                }
            }
        }
        if let Some(session) = &self.collaboration {
            let current = self.document.clone();
            if !session.awaiting_initial()
                && self.collaboration_last_sent.as_ref() != Some(&current)
                && session.send(current.clone())
            {
                self.collaboration_last_sent = Some(current);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
    }

    fn save_version(&mut self, label: String) {
        let mut content = self.document.clone();
        content.versions.clear();
        match serde_json::to_string(&content) {
            Ok(content_json) => {
                self.document.versions.push(DocumentVersion {
                    label: if label.trim().is_empty() {
                        "Version".into()
                    } else {
                        label.trim().to_owned()
                    },
                    created_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                    content_json,
                });
                self.refresh_dirty();
            }
            Err(error) => self.set_notice(format!("Could not create version: {error}"), true),
        }
    }

    fn restore_version(&mut self, index: usize) {
        let Some(version) = self.document.versions.get(index).cloned() else {
            return;
        };
        match serde_json::from_str::<Document>(&version.content_json) {
            Ok(mut restored) => {
                self.record_history();
                restored.versions = self.document.versions.clone();
                self.document = restored;
                self.caret = self.caret.min(self.document.len());
                self.anchor = None;
                self.refresh_dirty();
                self.collaboration_last_sent = None;
                self.set_notice(format!("Restored {}", version.label), false);
            }
            Err(error) => self.set_notice(format!("Could not restore this version: {error}"), true),
        }
    }

    fn reject_changes(&mut self) {
        if !self.document.has_tracked_changes() {
            return;
        }
        self.record_history();
        self.document.reject_changes();
        self.refresh_dirty();
    }

    fn choose_compare_document(&mut self) {
        let Some(path) = file_dialog()
            .add_filter("Supported documents", &["rwd", "rtf", "txt", "md"])
            .pick_file()
        else {
            return;
        };
        match file::load(&path) {
            Ok(document) => {
                self.compare_document = Some(document);
                self.show_compare = true;
            }
            Err(error) => self.set_notice(error, true),
        }
    }

    fn apply_editor_action(&mut self, action: EditorAction, ctx: &egui::Context) {
        if self.is_edit_locked()
            && !matches!(
                &action,
                EditorAction::Selection { .. }
                    | EditorAction::SelectTableCell { .. }
                    | EditorAction::IgnoreMisspelling { .. }
                    | EditorAction::OpenLink(_)
            )
        {
            return;
        }
        match action {
            EditorAction::Selection { caret, anchor } => {
                self.caret = caret.min(self.document.len());
                self.anchor = anchor;
                let (start, end) = self.selection();
                self.selected_block =
                    if end == start + 1 && self.document.inline_element_at(start).is_some() {
                        Some(start)
                    } else {
                        None
                    };
                self.typing_style = self.document.style_at(self.selection().0);
            }
            EditorAction::Insert(text) => self.insert(text),
            EditorAction::IgnoreMisspelling { start, end } => {
                let text = self.document.plain_text();
                let word: String = text
                    .chars()
                    .skip(start)
                    .take(end.saturating_sub(start))
                    .collect();
                if !word.is_empty() {
                    self.ignored_misspellings
                        .insert((self.proofing_language, word));
                }
            }
            EditorAction::SelectTableCell {
                position,
                row,
                column,
                extend,
            } => {
                if matches!(
                    self.document.inline_element_at(position),
                    Some(InlineElement::Table { .. })
                ) {
                    if self.selected_block != Some(position) || !extend {
                        self.table_cell_anchor = Some((row, column));
                    }
                    self.selected_block = Some(position);
                    self.selected_table_cell = Some((row, column));
                    self.anchor = Some(position);
                    self.caret = position + 1;
                }
            }
            EditorAction::FormatTableCell {
                position,
                row,
                column,
                format,
            } => {
                let Some(mut element) = self.document.inline_element_at(position).cloned() else {
                    return;
                };
                let InlineElement::Table {
                    cells,
                    cell_formats,
                    ..
                } = &mut element
                else {
                    return;
                };
                if row >= cells.len() || column >= cells[row].len() {
                    return;
                }
                if cell_formats.len() < cells.len() {
                    cell_formats.resize_with(cells.len(), Vec::new);
                }
                for (row_index, formats) in cell_formats.iter_mut().enumerate().take(cells.len()) {
                    if formats.len() < cells[row_index].len() {
                        formats.resize_with(cells[row_index].len(), TableCellFormat::default);
                    }
                }
                if cell_formats[row][column] == format {
                    return;
                }
                self.record_history();
                cell_formats[row][column] = format;
                let borders = cell_formats[row][column].borders.unwrap_or([true; 4]);
                for (neighbor_row, neighbor_column, neighbor_side, enabled) in [
                    (row.wrapping_sub(1), column, 1, borders[0]),
                    (row + 1, column, 0, borders[1]),
                    (row, column.wrapping_sub(1), 3, borders[2]),
                    (row, column + 1, 2, borders[3]),
                ] {
                    if neighbor_row >= cells.len() || neighbor_column >= cells[neighbor_row].len() {
                        continue;
                    }
                    let neighbor = &mut cell_formats[neighbor_row][neighbor_column];
                    let mut neighbor_borders = neighbor.borders.unwrap_or([true; 4]);
                    neighbor_borders[neighbor_side] = enabled;
                    neighbor.borders = Some(neighbor_borders);
                }
                self.document.replace_inline_element(position, element);
                self.selected_block = Some(position);
                self.selected_table_cell = Some((row, column));
                self.refresh_dirty();
            }
            EditorAction::EditTableCell {
                position,
                row,
                column,
                value,
            } => {
                let Some(mut element) = self.document.inline_element_at(position).cloned() else {
                    return;
                };
                let InlineElement::Table { cells, .. } = &mut element else {
                    return;
                };
                if row >= cells.len() || column >= cells[row].len() || cells[row][column] == value {
                    return;
                }
                self.record_history();
                cells[row][column] = value;
                self.document.replace_inline_element(position, element);
                self.selected_block = Some(position);
                self.refresh_dirty();
            }
            EditorAction::StartTableResize(position) => {
                if self.document.inline_element_at(position).is_some() {
                    self.record_history();
                    self.selected_block = Some(position);
                }
            }
            EditorAction::ResizeTable {
                position,
                cell_width_pt,
                row_height_pt,
            } => {
                let Some(mut element) = self.document.inline_element_at(position).cloned() else {
                    return;
                };
                let InlineElement::Table {
                    cell_width_pt: width,
                    row_height_pt: height,
                    column_widths_pt,
                    row_heights_pt,
                    ..
                } = &mut element
                else {
                    return;
                };
                let cell_width_pt = cell_width_pt.clamp(30.0, 600.0);
                let row_height_pt = row_height_pt.clamp(16.0, 180.0);
                if (*width - cell_width_pt).abs() < 0.01 && (*height - row_height_pt).abs() < 0.01 {
                    return;
                }
                *width = cell_width_pt;
                *height = row_height_pt;
                column_widths_pt.clear();
                row_heights_pt.clear();
                self.document.replace_inline_element(position, element);
                self.selected_block = Some(position);
                self.refresh_dirty();
            }
            EditorAction::ResizeTableColumn {
                position,
                column,
                width_pt,
            } => {
                let Some(mut element) = self.document.inline_element_at(position).cloned() else {
                    return;
                };
                let InlineElement::Table {
                    cells,
                    cell_width_pt,
                    column_widths_pt,
                    ..
                } = &mut element
                else {
                    return;
                };
                let count = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
                if column >= count {
                    return;
                }
                if column_widths_pt.len() < count {
                    column_widths_pt.resize(count, *cell_width_pt);
                }
                column_widths_pt[column] = width_pt.clamp(30.0, 600.0);
                self.document.replace_inline_element(position, element);
                self.selected_block = Some(position);
                self.refresh_dirty();
            }
            EditorAction::ResizeTableRow {
                position,
                row,
                height_pt,
            } => {
                let Some(mut element) = self.document.inline_element_at(position).cloned() else {
                    return;
                };
                let InlineElement::Table {
                    cells,
                    row_height_pt,
                    row_heights_pt,
                    ..
                } = &mut element
                else {
                    return;
                };
                if row >= cells.len() {
                    return;
                }
                if row_heights_pt.len() < cells.len() {
                    row_heights_pt.resize(cells.len(), *row_height_pt);
                }
                row_heights_pt[row] = height_pt.clamp(16.0, 180.0);
                self.document.replace_inline_element(position, element);
                self.selected_block = Some(position);
                self.refresh_dirty();
            }
            EditorAction::AddTableRowForTab(position) => {
                let Some(mut element) = self.document.inline_element_at(position).cloned() else {
                    return;
                };
                let InlineElement::Table {
                    cells,
                    row_height_pt,
                    row_heights_pt,
                    ..
                } = &mut element
                else {
                    return;
                };
                if cells.len() >= 50 {
                    return;
                }
                self.record_history();
                let columns = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
                cells.push(vec![String::new(); columns]);
                if !row_heights_pt.is_empty() {
                    row_heights_pt.push(*row_height_pt);
                }
                self.document.replace_inline_element(position, element);
                self.selected_block = Some(position);
                self.refresh_dirty();
            }
            EditorAction::InsertTableRow { position, row } => {
                self.update_selected_table(position, Some(TableOperation::InsertRow(row)), None);
            }
            EditorAction::MoveTable { position, target } => {
                let Some(element) = self.document.inline_element_at(position).cloned() else {
                    return;
                };
                if !matches!(element, InlineElement::Table { .. }) {
                    return;
                }
                let target = target.min(self.document.len());
                if target == position || target == position + 1 {
                    return;
                }
                self.record_history();
                let style = self.document.style_at(position);
                self.document.delete_range(position, position + 1);
                let adjusted_target = if target > position {
                    target - 1
                } else {
                    target
                };
                let new_position = adjusted_target.min(self.document.len());
                self.document.insert_element(new_position, element, style);
                self.caret = new_position + 1;
                self.anchor = Some(new_position);
                self.selected_block = Some(new_position);
                self.refresh_dirty();
            }
            EditorAction::Backspace => {
                if self.has_selection() {
                    self.delete_selection();
                } else if self.caret > 0 {
                    self.record_history();
                    self.caret = self.remove_range(self.caret - 1, self.caret);
                    self.anchor = None;
                    self.refresh_dirty();
                }
            }
            EditorAction::Delete => {
                if self.has_selection() {
                    self.delete_selection();
                } else if self.caret < self.document.len() {
                    self.record_history();
                    self.caret = self.remove_range(self.caret, self.caret + 1);
                    self.anchor = None;
                    self.refresh_dirty();
                }
            }
            EditorAction::DeleteSelection => self.delete_selection(),
            EditorAction::ToggleBold => {
                let value = if self.active_table_cell().is_some() {
                    !self.active_cell_format().is_some_and(|cell| cell.bold)
                } else {
                    !self.typing_style.bold
                };
                self.format_text_or_table_cell(|style| style.bold = value);
            }
            EditorAction::ToggleItalic => {
                let value = if self.active_table_cell().is_some() {
                    !self.active_cell_format().is_some_and(|cell| cell.italic)
                } else {
                    !self.typing_style.italic
                };
                self.format_text_or_table_cell(|style| style.italic = value);
            }
            EditorAction::ToggleUnderline => {
                let value = !self.active_cell_format().is_some_and(|cell| cell.underline);
                self.format_text_or_table_cell(|style| style.underline = value);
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
            created: Instant::now(),
        });
    }

    fn toast(&mut self, ctx: &egui::Context) {
        let Some(notice) = self.notice.as_ref() else {
            return;
        };
        let notice = (notice.text.clone(), notice.error, notice.created);
        let lifetime = if notice.1 {
            std::time::Duration::from_secs(8)
        } else {
            std::time::Duration::from_secs(4)
        };
        let elapsed = notice.2.elapsed();
        if elapsed >= lifetime {
            self.notice = None;
            return;
        }
        ctx.request_repaint_after(lifetime - elapsed);
        let (fill, border, icon, icon_color) = if notice.1 {
            (
                Color32::from_rgb(255, 246, 245),
                Color32::from_rgb(232, 174, 168),
                "!",
                Color32::from_rgb(185, 54, 48),
            )
        } else {
            (
                Color32::from_rgb(244, 249, 246),
                Color32::from_rgb(183, 215, 195),
                "✓",
                Color32::from_rgb(38, 130, 72),
            )
        };
        let mut dismiss = false;
        egui::Area::new(egui::Id::new("rustword-toast"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-18.0, -40.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0_f32, border))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(480.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(icon).strong().color(icon_color).size(16.0));
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(&notice.0)
                                    .size(12.5)
                                    .color(Color32::from_rgb(45, 55, 68)),
                            );
                            if ui.small_button("×").on_hover_text("Dismiss").clicked() {
                                dismiss = true;
                            }
                        });
                    });
            });
        if dismiss {
            self.notice = None;
        }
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
        self.protected_password = None;
        self.editing_unlocked = true;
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
        self.protected_password = None;
        self.editing_unlocked = true;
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
            .add_filter(
                "All supported documents",
                &["rwd", "docx", "rtf", "txt", "md"],
            )
            .add_filter("RustWord document", &["rwd"])
            .add_filter("Word document", &["docx"])
            .add_filter("Rich Text Format", &["rtf"])
            .add_filter("Plain text", &["txt", "md"])
            .pick_file()
        else {
            return;
        };
        self.open_path(path);
    }

    fn open_path(&mut self, path: PathBuf) {
        if file::is_password_protected(&path) {
            self.pending_open_path = Some(path);
            self.open_security_dialog(SecurityDialog::UnlockFile);
            return;
        }
        match file::load(&path) {
            Ok(document) => self.install_open_document(path, document, None),
            Err(error) => {
                self.pending = None;
                self.pending_open_path = None;
                self.set_notice(error, true);
            }
        }
    }

    fn install_open_document(
        &mut self,
        path: PathBuf,
        document: Document,
        password: Option<String>,
    ) {
        self.document = document;
        self.clean_document = Some(self.document.clone());
        self.path = Some(path);
        self.protected_password = password;
        self.editing_unlocked = self.document.edit_password.is_none();
        self.dirty = false;
        self.caret = 0;
        self.anchor = None;
        self.typing_style = self.document.style_at(0);
        self.undo.clear();
        self.redo.clear();
        self.reset_after_document_swap();
        self.set_notice("Document opened", false);
    }

    fn save_document(&mut self) -> bool {
        if self.path.is_none() {
            return self.save_document_as();
        }
        self.save_to_path()
    }

    fn save_document_as(&mut self) -> bool {
        let mut dialog = save_dialog();
        if self.protected_password.is_some() {
            dialog = dialog.add_filter("Password-protected RustWord document", &["rwd"]);
        } else {
            dialog = dialog
                .add_filter("RustWord document", &["rwd"])
                .add_filter("Word document", &["docx"])
                .add_filter("Word-compatible Rich Text", &["rtf"])
                .add_filter("Plain text", &["txt", "md"])
                .add_filter("PDF document", &["pdf"])
                .add_filter("HTML document", &["html"]);
        }
        let Some(mut path) = dialog
            .set_file_name(
                self.path
                    .as_deref()
                    .and_then(Path::file_stem)
                    .and_then(|n| n.to_str())
                    .unwrap_or("Document1"),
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
        if self.dirty {
            self.save_version(format!(
                "Saved {}",
                chrono::Local::now().format("%Y-%m-%d %H:%M")
            ));
        }
        let saved = if let Some(password) = &self.protected_password {
            file::save_with_password(&path, &self.document, password)
        } else {
            file::save(&path, &self.document)
        };
        match saved {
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

    fn export_format(&mut self, extension: &str, label: &str) {
        let filename = format!("Document1.{extension}");
        let Some(mut path) = save_dialog()
            .add_filter(label, &[extension])
            .set_file_name(&filename)
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension(extension);
        }
        match file::save(&path, &self.document) {
            Ok(()) => self.set_notice(format!("Exported to {}", path.display()), false),
            Err(error) => self.set_notice(error, true),
        }
    }

    fn mail_merge(&mut self) {
        let Some(csv_path) = rfd::FileDialog::new()
            .set_title("Choose recipient CSV")
            .add_filter("CSV file", &["csv"])
            .pick_file()
        else {
            return;
        };
        let csv = match std::fs::read_to_string(&csv_path) {
            Ok(value) => value,
            Err(error) => {
                self.set_notice(format!("Could not read CSV: {error}"), true);
                return;
            }
        };
        let records = match parse_csv(&csv) {
            Ok(value) if value.len() > 1 => value,
            Ok(_) => {
                self.set_notice(
                    "The CSV needs a header row and at least one recipient.",
                    true,
                );
                return;
            }
            Err(error) => {
                self.set_notice(error, true);
                return;
            }
        };
        let Some(folder) = rfd::FileDialog::new()
            .set_title("Choose output folder")
            .pick_folder()
        else {
            return;
        };
        let headers = &records[0];
        let mut written = 0;
        for (number, row) in records.iter().skip(1).enumerate() {
            let mut merged = self.document.clone();
            let replacements: Vec<(String, String)> = headers
                .iter()
                .zip(row)
                .map(|(key, value)| (format!("{{{{{}}}}}", key.trim()), value.clone()))
                .collect();
            for paragraph in &mut merged.paragraphs {
                let mut content = paragraph.chars.iter().map(|ch| ch.ch).collect::<String>();
                for (token, value) in &replacements {
                    content = content.replace(token, value);
                }
                if content != paragraph.chars.iter().map(|ch| ch.ch).collect::<String>() {
                    let style = paragraph
                        .chars
                        .first()
                        .map(|ch| ch.style)
                        .unwrap_or_default();
                    paragraph.chars = content
                        .chars()
                        .map(|ch| crate::document::StyledChar {
                            ch,
                            style,
                            hyperlink: None,
                            element: None,
                            change: None,
                        })
                        .collect();
                }
            }
            let recipient = headers
                .iter()
                .position(|h| {
                    matches!(
                        h.trim().to_ascii_lowercase().as_str(),
                        "name" | "first_name" | "firstname"
                    )
                })
                .and_then(|index| row.get(index))
                .cloned()
                .unwrap_or_else(|| format!("recipient-{}", number + 1));
            let filename = safe_filename(&recipient, number + 1);
            match file::save(&folder.join(format!("{filename}.docx")), &merged) {
                Ok(()) => written += 1,
                Err(error) => {
                    self.set_notice(
                        format!("Mail merge stopped after {written} files: {error}"),
                        true,
                    );
                    return;
                }
            }
        }
        self.set_notice(
            format!(
                "Created {written} merged DOCX files in {}.",
                folder.display()
            ),
            false,
        );
    }

    fn start_dictation(&mut self) {
        #[cfg(target_os = "windows")]
        self.set_notice(
            "Click in the document and press Windows+H to dictate with Windows Voice Typing.",
            false,
        );
        #[cfg(not(target_os = "windows"))]
        self.set_notice(
            "Use your operating system's dictation shortcut while the document has focus.",
            false,
        );
    }

    fn print_document(&mut self) {
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let path =
            std::env::temp_dir().join(format!("rustword-print-{}-{stamp}.pdf", std::process::id()));
        if let Err(error) = file::save(&path, &self.document) {
            self.set_notice(error, true);
            return;
        }
        #[cfg(target_os = "windows")]
        let result = {
            let quoted_path = path.display().to_string().replace('\'', "''");
            let command = format!("Start-Process -FilePath '{quoted_path}' -Verb Print");
            std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-Command"])
                .arg(command)
                .spawn()
        };
        #[cfg(not(target_os = "windows"))]
        let result = std::process::Command::new("lp").arg(&path).spawn();
        match result {
            Ok(_) => self.set_notice("Sent the PDF to the system print handler.", false),
            Err(error) => self.set_notice(format!("Could not start printing: {error}"), true),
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
            || self.show_find_replace
            || self.show_comments
            || self.show_compare
            || self.reference_dialog.is_some()
            || self.show_version_history
            || self.security_dialog.is_some()
            || self.show_properties
    }

    fn is_edit_locked(&self) -> bool {
        self.document.read_only || (self.document.edit_password.is_some() && !self.editing_unlocked)
    }

    fn open_security_dialog(&mut self, dialog: SecurityDialog) {
        self.security_password.clear();
        self.security_password_confirm.clear();
        self.security_open_read_only = false;
        self.remove_edit_restriction_after_unlock = false;
        self.security_dialog = Some(dialog);
    }

    fn apply_security_dialog(&mut self, dialog: SecurityDialog) -> bool {
        match dialog {
            SecurityDialog::ProtectFile => {
                if self.security_password.len() < 10 {
                    self.set_notice("Use a password with at least 10 characters.", true);
                    return false;
                }
                if self.security_password != self.security_password_confirm {
                    self.set_notice("The passwords do not match.", true);
                    return false;
                }
                let verifier = match file::create_password_verifier(&self.security_password) {
                    Ok(verifier) => verifier,
                    Err(error) => {
                        self.set_notice(error, true);
                        return false;
                    }
                };
                let previous_document = self.document.clone();
                let previous = self.protected_password.clone();
                self.record_history();
                self.document.edit_password = Some(verifier);
                self.document.read_only = false;
                self.editing_unlocked = true;
                self.refresh_dirty();
                self.protected_password = Some(self.security_password.clone());
                let is_native = self
                    .path
                    .as_deref()
                    .and_then(Path::extension)
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("rwd"));
                let saved = if is_native {
                    self.save_to_path()
                } else {
                    self.save_document_as()
                };
                if !saved {
                    self.document = previous_document;
                    self.protected_password = previous;
                    self.refresh_dirty();
                    return false;
                }
                self.set_notice(
                    "Password protection is on. Next time, enter it once and choose read-only or edit.",
                    false,
                );
                true
            }
            SecurityDialog::UnlockFile => {
                let Some(path) = self.pending_open_path.take() else {
                    self.set_notice("The protected document path is no longer available.", true);
                    return false;
                };
                match file::load_with_password(&path, &self.security_password) {
                    Ok(mut document) => {
                        let can_edit_with_file_password =
                            document.edit_password.as_ref().is_none_or(|verifier| {
                                file::verify_password(&self.security_password, verifier)
                            });
                        document.read_only = self.security_open_read_only;
                        self.install_open_document(
                            path,
                            document,
                            Some(self.security_password.clone()),
                        );
                        self.editing_unlocked = can_edit_with_file_password;
                        true
                    }
                    Err(error) => {
                        self.pending_open_path = Some(path);
                        self.set_notice(error, true);
                        false
                    }
                }
            }
            SecurityDialog::SetEditPassword => {
                if self.security_password.len() < 10 {
                    self.set_notice("Use a password with at least 10 characters.", true);
                    return false;
                }
                if self.security_password != self.security_password_confirm {
                    self.set_notice("The passwords do not match.", true);
                    return false;
                }
                match file::create_password_verifier(&self.security_password) {
                    Ok(verifier) => {
                        self.record_history();
                        self.document.edit_password = Some(verifier);
                        self.editing_unlocked = true;
                        self.refresh_dirty();
                        true
                    }
                    Err(error) => {
                        self.set_notice(error, true);
                        false
                    }
                }
            }
            SecurityDialog::UnlockEditing => {
                let Some(verifier) = self.document.edit_password.as_ref() else {
                    return true;
                };
                if file::verify_password(&self.security_password, verifier) {
                    if self.remove_edit_restriction_after_unlock {
                        self.record_history();
                        self.document.edit_password = None;
                        self.refresh_dirty();
                    }
                    self.remove_edit_restriction_after_unlock = false;
                    self.editing_unlocked = true;
                    true
                } else {
                    self.set_notice("The editing password is incorrect.", true);
                    false
                }
            }
        }
    }

    fn remove_personal_properties(&mut self) {
        if self.document.properties.author.is_empty()
            && self.document.properties.subject.is_empty()
            && self.document.properties.keywords.is_empty()
        {
            self.set_notice(
                "No personal information is stored in document properties.",
                false,
            );
            return;
        }
        self.record_history();
        self.document.properties.author.clear();
        self.document.properties.subject.clear();
        self.document.properties.keywords.clear();
        self.refresh_dirty();
        self.set_notice(
            "Personal information removed from document properties.",
            false,
        );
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
                        if ui.button("Export as DOCX…").clicked() {
                            ui.close_menu();
                            self.export_format("docx", "Word document");
                        }
                        if ui.button("Export as PDF…").clicked() {
                            ui.close_menu();
                            self.export_format("pdf", "PDF document");
                        }
                        if ui.button("Print…").clicked() {
                            ui.close_menu();
                            self.print_document();
                        }
                        if ui.button("Mail merge from CSV…").clicked() {
                            ui.close_menu();
                            self.mail_merge();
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
                        (Tab::Design, "Design"),
                        (Tab::Layout, "Layout"),
                        (Tab::View, "View"),
                        (Tab::Review, "Review"),
                        (Tab::References, "References"),
                        (Tab::Collaboration, "Collaborate"),
                        (Tab::Security, "Security"),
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
        const RIBBON_MARGIN_Y: f32 = 3.0;
        let (scroll_id, content_width, content_height) = match self.tab {
            Tab::Home => (
                "ribbon-home",
                ribbon_row_width(&HOME_GROUPS),
                HOME_RIBBON_HEIGHT,
            ),
            Tab::Insert => (
                "ribbon-insert",
                ribbon_row_width(&INSERT_GROUPS),
                INSERT_RIBBON_HEIGHT,
            ),
            Tab::Design => (
                "ribbon-design",
                ribbon_row_width(&DESIGN_GROUPS),
                DESIGN_RIBBON_HEIGHT,
            ),
            Tab::Layout => (
                "ribbon-layout",
                ribbon_row_width(&LAYOUT_GROUPS),
                LAYOUT_RIBBON_HEIGHT,
            ),
            Tab::View => (
                "ribbon-view",
                ribbon_row_width(&VIEW_GROUPS),
                VIEW_RIBBON_HEIGHT,
            ),
            Tab::Review => (
                "ribbon-review",
                ribbon_row_width(&REVIEW_GROUPS),
                REVIEW_RIBBON_HEIGHT,
            ),
            Tab::References => (
                "ribbon-references",
                ribbon_row_width(&REFERENCES_GROUPS),
                REFERENCES_RIBBON_HEIGHT,
            ),
            Tab::Collaboration => (
                "ribbon-collaboration",
                ribbon_row_width(&COLLABORATION_GROUPS),
                COLLABORATION_RIBBON_HEIGHT,
            ),
            Tab::Security => (
                "ribbon-security",
                ribbon_row_width(&SECURITY_GROUPS),
                SECURITY_RIBBON_HEIGHT,
            ),
        };
        egui::TopBottomPanel::top("ribbon")
            .exact_height(content_height + 2.0 * RIBBON_MARGIN_Y)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(248, 250, 253))
                    .inner_margin(egui::Margin::symmetric(14, RIBBON_MARGIN_Y as i8))
                    .stroke(Stroke::NONE),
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
                                Tab::Design => self.design_ribbon(ui),
                                Tab::Layout => self.layout_ribbon(ui),
                                Tab::View => self.view_ribbon(ui),
                                Tab::Review => self.review_ribbon(ui),
                                Tab::References => self.references_ribbon(ui),
                                Tab::Collaboration => self.collaboration_ribbon(ui),
                                Tab::Security => self.security_ribbon(ui),
                            }
                        });
                    });
            });
    }

    fn home_ribbon(&mut self, ui: &mut egui::Ui) {
        let cell_format = self.current_cell_format();
        let in_table_cell = self.active_table_cell().is_some();
        let cell_text = self
            .active_table_cell()
            .and_then(|(position, row, column)| {
                let InlineElement::Table { cells, .. } =
                    self.document.inline_element_at(position)?
                else {
                    return None;
                };
                cells.get(row)?.get(column).cloned()
            })
            .unwrap_or_default();
        ribbon_group(ui, "Clipboard", HOME_GROUPS[0], HOME_RIBBON_HEIGHT, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ribbon_big(ui, RIcon::Paste, "Paste", false, true)
                    .on_hover_text("Paste from clipboard")
                    .clicked()
                {
                    match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_text()) {
                        Ok(text) => {
                            if !self.replace_selected_table_cell_text(text.clone()) {
                                self.insert(text);
                            }
                        }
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
                        self.has_selection() || in_table_cell,
                        66.0,
                        false,
                    )
                    .on_hover_text("Copy selection")
                    .clicked()
                    {
                        if self.has_selection() {
                            let (start, end) = self.selection();
                            ui.ctx().copy_text(self.document.selected_text(start, end));
                        } else if in_table_cell {
                            ui.ctx().copy_text(cell_text.clone());
                        }
                    }
                    if ribbon_pill(
                        ui,
                        Some(RIcon::Cut),
                        None,
                        "Cut",
                        false,
                        self.has_selection() || in_table_cell,
                        66.0,
                        false,
                    )
                    .on_hover_text("Cut selection")
                    .clicked()
                    {
                        if self.has_selection() {
                            let (start, end) = self.selection();
                            ui.ctx().copy_text(self.document.selected_text(start, end));
                            self.delete_selection();
                        } else if in_table_cell {
                            ui.ctx().copy_text(cell_text.clone());
                            self.replace_selected_table_cell_text(String::new());
                        }
                    }
                });
            });
        });
        ribbon_divider(ui);
        ribbon_group(
            ui,
            "Cursor / Navigation",
            HOME_GROUPS[1],
            HOME_RIBBON_HEIGHT,
            |ui| {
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
                            if !self.move_table_cell_cursor(editor::CursorMove::Up, ui.ctx()) {
                                self.cursor_move = Some(editor::CursorMove::Up);
                            }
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
                            if !self.move_table_cell_cursor(editor::CursorMove::Down, ui.ctx()) {
                                self.cursor_move = Some(editor::CursorMove::Down);
                            }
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
                            if !self.move_table_cell_cursor(editor::CursorMove::Left, ui.ctx()) {
                                self.cursor_move = Some(editor::CursorMove::Left);
                            }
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
                            if !self.move_table_cell_cursor(editor::CursorMove::Right, ui.ctx()) {
                                self.cursor_move = Some(editor::CursorMove::Right);
                            }
                        }
                    });
                });
            },
        );
        ribbon_divider(ui);
        ribbon_group(ui, "Font", HOME_GROUPS[2], HOME_RIBBON_HEIGHT, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let mut font = if in_table_cell {
                        cell_format.font
                    } else {
                        self.typing_style.font
                    };
                    ribbon_select(ui, "font-family", font.name(), 132.0, |ui| {
                        for candidate in FontFamily::ALL {
                            if ui
                                .selectable_value(&mut font, candidate, candidate.name())
                                .changed()
                            {
                                self.format_text_or_table_cell(|style| style.font = font);
                            }
                        }
                    });
                    let mut size = if in_table_cell {
                        cell_format.font_size
                    } else {
                        self.typing_style.size
                    };
                    ribbon_select(ui, "font-size", &format!("{}", size as i32), 54.0, |ui| {
                        for candidate in FONT_SIZES {
                            if ui
                                .selectable_value(
                                    &mut size,
                                    candidate,
                                    format!("{}", candidate as i32),
                                )
                                .changed()
                            {
                                self.format_text_or_table_cell(|style| style.size = size);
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
                    if ribbon_letter(
                        ui,
                        "B",
                        RibbonLetter::Bold,
                        if in_table_cell {
                            cell_format.bold
                        } else {
                            self.typing_style.bold
                        },
                    )
                    .on_hover_text("Bold (Ctrl+B)")
                    .clicked()
                    {
                        let value = !(if in_table_cell {
                            cell_format.bold
                        } else {
                            self.typing_style.bold
                        });
                        self.format_text_or_table_cell(|style| style.bold = value);
                    }
                    if ribbon_letter(
                        ui,
                        "I",
                        RibbonLetter::Italic,
                        if in_table_cell {
                            cell_format.italic
                        } else {
                            self.typing_style.italic
                        },
                    )
                    .on_hover_text("Italic (Ctrl+I)")
                    .clicked()
                    {
                        let value = !(if in_table_cell {
                            cell_format.italic
                        } else {
                            self.typing_style.italic
                        });
                        self.format_text_or_table_cell(|style| style.italic = value);
                    }
                    if ribbon_letter(
                        ui,
                        "U",
                        RibbonLetter::Underline,
                        if in_table_cell {
                            cell_format.underline
                        } else {
                            self.typing_style.underline
                        },
                    )
                    .on_hover_text("Underline (Ctrl+U)")
                    .clicked()
                    {
                        let value = !(if in_table_cell {
                            cell_format.underline
                        } else {
                            self.typing_style.underline
                        });
                        self.format_text_or_table_cell(|style| style.underline = value);
                    }
                    if ribbon_letter(
                        ui,
                        "S",
                        RibbonLetter::Strike,
                        if in_table_cell {
                            cell_format.strikethrough
                        } else {
                            self.typing_style.strikethrough
                        },
                    )
                    .on_hover_text("Strikethrough")
                    .clicked()
                    {
                        let value = !(if in_table_cell {
                            cell_format.strikethrough
                        } else {
                            self.typing_style.strikethrough
                        });
                        self.format_text_or_table_cell(|style| style.strikethrough = value);
                    }
                    let text_rgb = if in_table_cell {
                        cell_format.text_color.unwrap_or(self.typing_style.color)
                    } else {
                        self.typing_style.color
                    };
                    let color = Color32::from_rgb(text_rgb[0], text_rgb[1], text_rgb[2]);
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
                            self.format_text_or_table_cell(|style| style.color = rgb);
                            ui.memory_mut(|memory| memory.close_popup());
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Custom color").size(12.0));
                            let mut custom = color;
                            if ui.color_edit_button_srgba(&mut custom).changed() {
                                self.format_text_or_table_cell(|style| {
                                    style.color = [custom.r(), custom.g(), custom.b()];
                                });
                            }
                        });
                    });
                    let highlight = (if in_table_cell {
                        cell_format.highlight
                    } else {
                        self.typing_style.highlight
                    })
                    .unwrap_or([255, 235, 120]);
                    let highlight_color =
                        Color32::from_rgb(highlight[0], highlight[1], highlight[2]);
                    ribbon_color_menu(ui, "highlight-color", "HL", highlight_color, 52.0, |ui| {
                        if ui.button("No highlight").clicked() {
                            self.format_text_or_table_cell(|style| style.highlight = None);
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
                            self.format_text_or_table_cell(|style| style.highlight = Some(rgb));
                            ui.memory_mut(|memory| memory.close_popup());
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Custom color").size(12.0));
                            let mut custom = highlight_color;
                            if ui.color_edit_button_srgba(&mut custom).changed() {
                                self.format_text_or_table_cell(|style| {
                                    style.highlight = Some([custom.r(), custom.g(), custom.b()]);
                                });
                            }
                        });
                    });
                    ribbon_menu(ui, "No fill", 0.0, |ui| {
                        if ui.button("No highlight").clicked() {
                            self.format_text_or_table_cell(|style| style.highlight = None);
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
                                self.format_text_or_table_cell(|style| style.highlight = Some(rgb));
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
                let displayed_alignment = if in_table_cell {
                    match cell_format.alignment {
                        TableCellAlignment::Left => Align::Left,
                        TableCellAlignment::Center => Align::Center,
                        TableCellAlignment::Right => Align::Right,
                    }
                } else {
                    paragraph.align
                };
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
                            displayed_alignment == align,
                            true,
                            0.0,
                            false,
                        )
                        .on_hover_text(tooltip)
                        .clicked()
                        {
                            if self.active_table_cell().is_some() {
                                let cell_alignment = match align {
                                    Align::Center => TableCellAlignment::Center,
                                    Align::Right => TableCellAlignment::Right,
                                    _ => TableCellAlignment::Left,
                                };
                                self.update_selected_cell_format(|cell| {
                                    cell.alignment = cell_alignment
                                });
                            } else {
                                self.format_paragraphs(|p| p.align = align);
                            }
                        }
                    }
                    if ribbon_pill(
                        ui,
                        None,
                        None,
                        "• List",
                        if in_table_cell {
                            cell_text.starts_with("• ")
                        } else {
                            paragraph.list == ListStyle::Bullet
                        },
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
                        if let Some((position, row, column)) = self.active_table_cell() {
                            self.toggle_table_cell_prefix(position, row, column, false);
                        } else {
                            self.format_paragraphs(|p| p.list = next);
                        }
                    }
                    if ribbon_pill(
                        ui,
                        None,
                        None,
                        "1. List",
                        if in_table_cell {
                            cell_text.starts_with("1. ")
                        } else {
                            paragraph.list == ListStyle::Numbered
                        },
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
                        if let Some((position, row, column)) = self.active_table_cell() {
                            self.toggle_table_cell_prefix(position, row, column, true);
                        } else {
                            self.format_paragraphs(|p| p.list = next);
                        }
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
                        if in_table_cell {
                            cell_format.indent > 0
                        } else {
                            paragraph.indent > 0
                        },
                        28.0,
                        false,
                    )
                    .on_hover_text("Decrease indent")
                    .clicked()
                    {
                        if in_table_cell {
                            self.update_selected_cell_format(|cell| {
                                cell.indent = cell.indent.saturating_sub(1)
                            });
                        } else {
                            self.format_paragraphs(|p| p.indent = p.indent.saturating_sub(1));
                        }
                    }
                    if ribbon_pill(
                        ui,
                        Some(RIcon::IndentIncrease),
                        None,
                        "",
                        false,
                        if in_table_cell {
                            cell_format.indent < 8
                        } else {
                            paragraph.indent < 8
                        },
                        28.0,
                        false,
                    )
                    .on_hover_text("Increase indent")
                    .clicked()
                    {
                        if in_table_cell {
                            self.update_selected_cell_format(|cell| {
                                cell.indent = (cell.indent + 1).min(8)
                            });
                        } else {
                            self.format_paragraphs(|p| p.indent = (p.indent + 1).min(8));
                        }
                    }
                    ribbon_label(ui, "Line:");
                    ui.add_space(2.0);
                    let mut spacing = if in_table_cell {
                        cell_format.line_spacing
                    } else {
                        paragraph.line_spacing
                    };
                    ribbon_select(ui, "line-spacing", &format!("{spacing:.2}"), 64.0, |ui| {
                        for candidate in [1.0, 1.15, 1.25, 1.5, 2.0] {
                            if ui
                                .selectable_value(
                                    &mut spacing,
                                    candidate,
                                    format!("{candidate:.2}"),
                                )
                                .changed()
                            {
                                if in_table_cell {
                                    self.update_selected_cell_format(|cell| {
                                        cell.line_spacing = spacing
                                    });
                                } else {
                                    self.format_paragraphs(|p| p.line_spacing = spacing);
                                }
                            }
                        }
                    });
                    ribbon_label(ui, "Before");
                    ui.add_space(2.0);
                    let mut space_before = if in_table_cell {
                        cell_format.space_before
                    } else {
                        paragraph.space_before
                    };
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
                                    if in_table_cell {
                                        self.update_selected_cell_format(|cell| {
                                            cell.space_before = space_before
                                        });
                                    } else {
                                        self.format_paragraphs(|p| p.space_before = space_before);
                                    }
                                }
                            }
                        },
                    );
                    ribbon_label(ui, "After");
                    ui.add_space(2.0);
                    let mut space_after = if in_table_cell {
                        cell_format.space_after
                    } else {
                        paragraph.space_after
                    };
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
                                    if in_table_cell {
                                        self.update_selected_cell_format(|cell| {
                                            cell.space_after = space_after
                                        });
                                    } else {
                                        self.format_paragraphs(|p| p.space_after = space_after);
                                    }
                                }
                            }
                        },
                    );
                });
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Table", HOME_GROUPS[4], HOME_RIBBON_HEIGHT, |ui| {
            self.table_ribbon_menu(ui, "home-table-menu");
        });
    }

    fn design_ribbon(&mut self, ui: &mut egui::Ui) {
        const H: f32 = DESIGN_RIBBON_HEIGHT;
        ribbon_group(ui, "Document styles", DESIGN_GROUPS[0], H, |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    for (preset, icon) in [
                        ("Normal", RIcon::TextBox),
                        ("Title", RIcon::Header),
                        ("Subtitle", RIcon::PageNumber),
                        ("Quote", RIcon::Link),
                    ] {
                        if ribbon_pill(ui, Some(icon), None, preset, false, true, 0.0, false)
                            .clicked()
                        {
                            self.apply_style_preset(preset);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    for (preset, icon) in [
                        ("Heading 1", RIcon::Header),
                        ("Heading 2", RIcon::Header),
                        ("Heading 3", RIcon::Header),
                    ] {
                        if ribbon_pill(ui, Some(icon), None, preset, false, true, 0.0, false)
                            .clicked()
                        {
                            self.apply_style_preset(preset);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.automatic_formatting, "Automatic formatting")
                        .on_hover_text(
                            "Turn markdown heading/list shortcuts and smart punctuation on or off.",
                        );
                });
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Themes", DESIGN_GROUPS[1], H, |ui| {
            let themes = [
                ("Ocean Blue", [35, 93, 171]),
                ("Forest", [38, 119, 91]),
                ("Warm", [179, 86, 50]),
                ("Slate", [72, 83, 101]),
            ];
            ui.vertical(|ui| {
                for row in themes.chunks(2) {
                    ui.horizontal(|ui| {
                        for (name, color) in row {
                            if theme_preview_button(ui, name, *color, self.document.theme == *name)
                            {
                                self.apply_document_theme(name);
                            }
                        }
                    });
                }
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Automation", DESIGN_GROUPS[2], H, |ui| {
            ui.vertical(|ui| {
                if ribbon_pill(
                    ui,
                    Some(RIcon::Table),
                    None,
                    "Mail merge from CSV…",
                    false,
                    true,
                    0.0,
                    false,
                )
                .clicked()
                {
                    self.mail_merge();
                }
                ui.horizontal(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(
                        Vec2::splat(16.0),
                        egui::Sense::hover(),
                    );
                    paint_ribbon_icon(ui.painter(), RIcon::Shapes, icon_rect, RIBBON_TEXT);
                    ui.menu_button("Macros", |ui| {
                        if ui.button("Title case selection").clicked() {
                            ui.close_menu();
                            self.run_text_macro(true);
                        }
                        if ui.button("Collapse spaces in selection").clicked() {
                            ui.close_menu();
                            self.run_text_macro(false);
                        }
                    });
                });
                if ribbon_pill(
                    ui,
                    Some(RIcon::TextBox),
                    None,
                    "Dictate (Windows+H)",
                    false,
                    true,
                    0.0,
                    false,
                )
                .clicked()
                {
                    self.start_dictation();
                }
            });
        });
    }

    fn run_text_macro(&mut self, title_case: bool) {
        let (start, end) = self.selection();
        if start == end {
            self.set_notice("Select text first so the macro knows what to change.", true);
            return;
        }
        let selected: String = self
            .document
            .paragraphs
            .iter()
            .flat_map(|paragraph| paragraph.chars.iter().map(|item| item.ch))
            .skip(start)
            .take(end - start)
            .collect();
        let transformed = if title_case {
            let mut at_word_start = true;
            selected
                .chars()
                .map(|ch| {
                    if ch.is_alphanumeric() {
                        let result = if at_word_start {
                            ch.to_uppercase().collect::<String>()
                        } else {
                            ch.to_lowercase().collect::<String>()
                        };
                        at_word_start = false;
                        result
                    } else {
                        at_word_start = true;
                        ch.to_string()
                    }
                })
                .collect()
        } else {
            selected.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        self.insert(transformed);
        self.set_notice("Macro completed on the selected text.", false);
    }

    fn apply_style_preset(&mut self, preset: &str) {
        let accent = document_theme_color(&self.document.theme);
        let (heading, size, bold, italic, color, indent) = match preset {
            "Title" => (None, 26.0, true, false, accent, 0),
            "Subtitle" => (None, 16.0, false, false, [100, 108, 120], 0),
            "Heading 1" => (Some(1), 20.0, true, false, accent, 0),
            "Heading 2" => (Some(2), 16.0, true, false, accent, 0),
            "Heading 3" => (Some(3), 13.0, true, false, accent, 0),
            "Quote" => (None, 11.0, false, true, [90, 96, 105], 1),
            _ => (None, 11.0, false, false, [34, 40, 49], 0),
        };
        let (start, end) = self.selection();
        let paragraphs = self.document.paragraph_indices(start, end);
        self.record_history();
        for index in paragraphs {
            let paragraph_start = self.document.global_position(index, 0);
            let (paragraph_start, length) = {
                let Some(paragraph) = self.document.paragraphs.get_mut(index) else {
                    continue;
                };
                paragraph.heading_level = heading;
                paragraph.indent = indent;
                (paragraph_start, paragraph.chars.len())
            };
            self.document
                .apply_style(paragraph_start, paragraph_start + length, |style| {
                    style.size = size;
                    style.bold = bold;
                    style.italic = italic;
                    style.underline = false;
                    style.strikethrough = false;
                    style.color = color;
                    style.highlight = None;
                });
        }
        self.typing_style.size = size;
        self.typing_style.bold = bold;
        self.typing_style.italic = italic;
        self.typing_style.color = color;
        self.refresh_dirty();
    }

    fn apply_document_theme(&mut self, theme: &str) {
        if self.document.theme == theme {
            return;
        }
        self.record_history();
        self.document.theme = theme.to_owned();
        let color = document_theme_color(theme);
        let headings: Vec<(usize, usize)> = self
            .document
            .paragraphs
            .iter()
            .enumerate()
            .filter(|(_, paragraph)| paragraph.heading_level.is_some())
            .map(|(index, paragraph)| {
                (
                    self.document.global_position(index, 0),
                    paragraph.chars.len(),
                )
            })
            .collect();
        for (start, length) in headings {
            self.document
                .apply_style(start, start + length, |style| style.color = color);
        }
        self.refresh_dirty();
        self.set_notice(
            format!("{theme} theme applied to document headings."),
            false,
        );
    }

    fn step_font_size(&mut self, direction: i32) {
        let current = self
            .active_cell_format()
            .map_or(self.typing_style.size, |cell| cell.font_size);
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
            self.format_text_or_table_cell(|style| style.size = next);
        }
    }
    fn insert_ribbon(&mut self, ui: &mut egui::Ui) {
        const H: f32 = INSERT_RIBBON_HEIGHT;
        ribbon_group(ui, "Header & Footer", INSERT_GROUPS[0], H, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                if ribbon_pill(
                    ui,
                    Some(RIcon::Header),
                    None,
                    "Header",
                    false,
                    true,
                    0.0,
                    false,
                )
                .on_hover_text("Edit the page header")
                .clicked()
                {
                    self.edit_page_text(PageTextTarget::Header);
                }
                if ribbon_pill(
                    ui,
                    Some(RIcon::Footer),
                    None,
                    "Footer",
                    false,
                    true,
                    0.0,
                    false,
                )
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
            self.table_ribbon_menu(ui, "insert-table-menu");
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Illustrations & Media", INSERT_GROUPS[2], H, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    if ribbon_pill(
                        ui,
                        Some(RIcon::Image),
                        None,
                        "Image",
                        false,
                        true,
                        0.0,
                        false,
                    )
                    .on_hover_text("Insert an image from your computer")
                    .clicked()
                    {
                        self.insert_image();
                    }
                    if ribbon_pill(
                        ui,
                        Some(RIcon::Chart),
                        None,
                        "Chart",
                        false,
                        true,
                        0.0,
                        false,
                    )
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
                    if ribbon_pill(
                        ui,
                        Some(RIcon::Shapes),
                        None,
                        "Shapes",
                        false,
                        true,
                        0.0,
                        false,
                    )
                    .on_hover_text("Insert a shape")
                    .clicked()
                    {
                        self.open_insert_dialog(InsertDialog::Shape);
                    }
                    if ribbon_pill(
                        ui,
                        Some(RIcon::SmartArt),
                        None,
                        "SmartArt",
                        false,
                        true,
                        0.0,
                        false,
                    )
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
            if ribbon_pill(
                ui,
                Some(RIcon::Link),
                None,
                "Hyperlink",
                false,
                true,
                0.0,
                false,
            )
            .on_hover_text("Link selected text or insert linked text")
            .clicked()
            {
                self.open_insert_dialog(InsertDialog::Hyperlink);
            }
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Text", INSERT_GROUPS[4], H, |ui| {
            if ribbon_pill(
                ui,
                Some(RIcon::TextBox),
                None,
                "Text box",
                false,
                true,
                0.0,
                false,
            )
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
                    if ribbon_pill(
                        ui,
                        None,
                        None,
                        "Non-breaking space",
                        false,
                        true,
                        COL_C,
                        false,
                    )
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

    fn review_ribbon(&mut self, ui: &mut egui::Ui) {
        const H: f32 = REVIEW_RIBBON_HEIGHT;
        ribbon_group(ui, "Find", REVIEW_GROUPS[0], H, |ui| {
            ui.vertical(|ui| {
                if ribbon_pill(ui, Some(RIcon::TextBox), None, "Find and replace…", false, true, 0.0, false).clicked() {
                    self.show_find_replace = true;
                }
                if ribbon_pill(ui, Some(RIcon::Link), None, "Add comment…", false, true, 0.0, false).clicked() {
                    self.begin_comment();
                }
                if ribbon_pill(ui, Some(RIcon::TextBox), None, "Comments", false, true, 0.0, false).clicked() {
                    self.show_comments = true;
                }
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Changes", REVIEW_GROUPS[1], H, |ui| {
            ui.vertical(|ui| {
                if ribbon_pill(ui, Some(RIcon::Header), None, "Track changes", self.document.track_changes, true, 0.0, false).clicked()
                {
                    let before = self.snapshot();
                    self.document.track_changes = !self.document.track_changes;
                    self.undo.push(before);
                    self.redo.clear();
                    self.refresh_dirty();
                }
                ui.horizontal(|ui| {
                    if ribbon_pill(ui, Some(RIcon::ArrowRight), None, "Accept all", false, true, 0.0, false).clicked() {
                        self.accept_changes();
                    }
                    if ribbon_pill(ui, Some(RIcon::Cut), None, "Reject all", false, true, 0.0, false).clicked() {
                        self.reject_changes();
                    }
                });
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Compare", REVIEW_GROUPS[2], H, |ui| {
            if ribbon_pill(ui, Some(RIcon::Copy), None, "Compare documents…", false, true, 0.0, false).clicked() {
                self.choose_compare_document();
            }
        });
    }

    fn references_ribbon(&mut self, ui: &mut egui::Ui) {
        const H: f32 = REFERENCES_RIBBON_HEIGHT;
        ribbon_group(ui, "Table of contents", REFERENCES_GROUPS[0], H, |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                    paint_ribbon_icon(ui.painter(), RIcon::Header, icon_rect, RIBBON_TEXT);
                    ui.menu_button("Mark heading", |ui| {
                    for (level, title) in [(1, "Heading 1"), (2, "Heading 2"), (3, "Heading 3")] {
                        if ui.button(title).clicked() {
                            self.mark_heading(level);
                            ui.close_menu();
                        }
                    }
                    });
                });
                if ribbon_pill(ui, Some(RIcon::PageNumber), None, "Insert table of contents", false, true, 0.0, false).clicked() {
                    self.insert_table_of_contents();
                }
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Notes", REFERENCES_GROUPS[1], H, |ui| {
            ui.vertical(|ui| {
                if ribbon_pill(ui, Some(RIcon::PageNumber), None, "Insert footnote...", false, true, 0.0, false).clicked() {
                    self.open_reference_dialog(ReferenceDialog::Footnote);
                }
                if ribbon_pill(ui, Some(RIcon::PageBreak), None, "Insert endnote...", false, true, 0.0, false).clicked() {
                    self.open_reference_dialog(ReferenceDialog::Endnote);
                }
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Citations", REFERENCES_GROUPS[2], H, |ui| {
            ui.vertical(|ui| {
                if ribbon_pill(ui, Some(RIcon::Link), None, "Insert citation...", false, true, 0.0, false).clicked() {
                    self.open_reference_dialog(ReferenceDialog::Citation);
                }
                if ribbon_pill(ui, Some(RIcon::TextBox), None, "Bibliography", false, true, 0.0, false).clicked() {
                    self.insert_bibliography();
                }
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Captions", REFERENCES_GROUPS[3], H, |ui| {
            ui.vertical(|ui| {
                if ribbon_pill(ui, Some(RIcon::Image), None, "Figure caption...", false, true, 0.0, false).clicked() {
                    self.open_reference_dialog(ReferenceDialog::FigureCaption);
                }
                if ribbon_pill(ui, Some(RIcon::Table), None, "Table caption...", false, true, 0.0, false).clicked() {
                    self.open_reference_dialog(ReferenceDialog::TableCaption);
                }
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Index", REFERENCES_GROUPS[4], H, |ui| {
            ui.vertical(|ui| {
                if ribbon_pill(ui, Some(RIcon::TextBox), None, "Mark entry", false, true, 0.0, false).clicked() {
                    self.mark_index_entry();
                }
                if ribbon_pill(ui, Some(RIcon::PageNumber), None, "Insert index", false, true, 0.0, false).clicked() {
                    self.insert_index();
                }
            });
        });
    }

    fn collaboration_ribbon(&mut self, ui: &mut egui::Ui) {
        const H: f32 = COLLABORATION_RIBBON_HEIGHT;
        ribbon_group(ui, "Share document", COLLABORATION_GROUPS[0], H, |ui| {
            ui.horizontal(|ui| {
                ui.label("Port");
                ui.add(
                    egui::DragValue::new(&mut self.collaboration_port)
                        .range(1024..=65535)
                        .speed(1),
                );
                if ribbon_pill(ui, Some(RIcon::Link), None, "Host", false, true, 64.0, false)
                    .on_hover_text("Start hosting this document on your local network")
                    .clicked()
                {
                    self.start_collaboration_host();
                }
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.collaboration_address)
                        .desired_width(145.0)
                        .hint_text("IP:port or sharing link"),
                );
                if ribbon_pill(ui, Some(RIcon::ArrowRight), None, "Join", false, true, 68.0, false)
                    .on_hover_text("Join with a collaborator's LAN address and port")
                    .clicked()
                {
                    self.join_collaboration();
                }
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Live session", COLLABORATION_GROUPS[1], H, |ui| {
            ui.vertical(|ui| {
                if let Some(session) = &self.collaboration {
                    ui.label(match session.mode() {
                        crate::collaboration::SharingMode::Lan => "LAN session",
                        crate::collaboration::SharingMode::Remote => "Remote relay session",
                    });
                    ui.label(if session.connected() {
                        "Connected · syncing document"
                    } else {
                        "Waiting for a collaborator…"
                    })
                    .on_hover_text(session.description());
                    if ribbon_pill(ui, Some(RIcon::Cut), None, "Disconnect", false, true, 0.0, false).clicked() {
                        self.collaboration = None;
                        self.collaboration_last_sent = None;
                    }
                } else {
                    ui.label("No active session");
                }
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Browser / relay", COLLABORATION_GROUPS[2], H, |ui| {
            let can_copy = self
                .collaboration
                .as_ref()
                .is_some_and(|session| session.browser_token().is_some() || session.remote_invite().is_some());
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.collaboration_public_address)
                        .desired_width(145.0)
                        .hint_text("Public host[:port]"),
                )
                .on_hover_text("Leave empty for a local network link. For internet guests, enter a public host and forward this port, or use an HTTPS reverse proxy.");
                if ribbon_pill(ui, Some(RIcon::Link), None, "Copy link", false, can_copy, 0.0, false).clicked() {
                    if let Some(link) = self.browser_share_link() {
                        ui.ctx().copy_text(link.clone());
                        self.set_notice(format!("Browser sharing link copied: {link}"), false);
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.collaboration_relay_url)
                        .desired_width(145.0)
                        .hint_text("wss://relay.example.com"),
                )
                .on_hover_text("Use a deployed RustWord relay URL. Set RUSTWORD_RELAY_URL to prefill it.");
                if ribbon_pill(ui, Some(RIcon::Link), None, "Host remote", false, true, 0.0, false).clicked() {
                    self.start_remote_collaboration_host();
                }
            });
        });
        ribbon_divider(ui);
        ribbon_group(
            ui,
            "Comments and changes",
            COLLABORATION_GROUPS[3],
            H,
            |ui| {
                ui.horizontal(|ui| {
                if ribbon_pill(ui, Some(RIcon::Header), None, "Track modifications", self.document.track_changes, true, 0.0, false).clicked()
                    {
                        let before = self.snapshot();
                        self.document.track_changes = !self.document.track_changes;
                        self.undo.push(before);
                        self.redo.clear();
                        self.refresh_dirty();
                    }
                });
                ui.horizontal(|ui| {
                    if ribbon_pill(ui, Some(RIcon::TextBox), None, "Comment…", false, true, 0.0, false).clicked() {
                        self.begin_comment();
                    }
                    if ribbon_pill(ui, Some(RIcon::Star), None, "Suggestion…", false, true, 0.0, false).clicked() {
                        self.begin_suggestion();
                    }
                });
            },
        );
        ribbon_divider(ui);
        ribbon_group(ui, "Version history", COLLABORATION_GROUPS[4], H, |ui| {
            ui.horizontal(|ui| {
                if ribbon_pill(ui, Some(RIcon::PageNumber), None, "Save version", false, true, 0.0, false).clicked() {
                    self.save_version(format!("Version {}", self.document.versions.len() + 1));
                }
                if ribbon_pill(ui, Some(RIcon::PageBreak), None, "History", false, true, 0.0, false).clicked() {
                    self.show_version_history = true;
                }
            });
            ui.label(format!("{} saved version(s)", self.document.versions.len()));
        });
    }

    fn security_ribbon(&mut self, ui: &mut egui::Ui) {
        const H: f32 = SECURITY_RIBBON_HEIGHT;
        ribbon_group(ui, "File protection", SECURITY_GROUPS[0], H, |ui| {
            ui.vertical(|ui| {
                if ribbon_pill(ui, Some(RIcon::Link), None, "Password protect…", false, true, 0.0, false).clicked() {
                    self.open_security_dialog(SecurityDialog::ProtectFile);
                }
                if self.protected_password.is_some() && ribbon_pill(ui, Some(RIcon::Cut), None, "Remove password", false, true, 0.0, false).clicked() {
                    self.protected_password = None;
                    self.record_history();
                    self.document.edit_password = None;
                    self.editing_unlocked = true;
                    self.refresh_dirty();
                    self.set_notice(
                        "Password and editing lock will be removed on the next save.",
                        false,
                    );
                }
            });
            ui.label(if self.protected_password.is_some() {
                "Encrypted .rwd document"
            } else {
                "Native .rwd files"
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Editing access", SECURITY_GROUPS[1], H, |ui| {
            ui.vertical(|ui| {
                let read_only = self.document.read_only;
                if ribbon_pill(ui, Some(RIcon::PageSize), None, "Read-only", read_only, true, 0.0, false).clicked() {
                    self.record_history();
                    self.document.read_only = !read_only;
                    if read_only && self.document.edit_password.is_none() {
                        self.editing_unlocked = true;
                    }
                    self.refresh_dirty();
                }
                if self.document.edit_password.is_some() {
                    if self.editing_unlocked {
                        if ribbon_pill(ui, Some(RIcon::PageBreak), None, "Lock editing", false, true, 0.0, false).clicked() {
                            self.editing_unlocked = false;
                        }
                    } else if ribbon_pill(ui, Some(RIcon::Link), None, "Unlock editing…", false, true, 0.0, false).clicked() {
                        self.open_security_dialog(SecurityDialog::UnlockEditing);
                    }
                    if ribbon_pill(ui, Some(RIcon::Cut), None, "Remove restriction", false, true, 0.0, false).clicked() {
                        self.open_security_dialog(SecurityDialog::UnlockEditing);
                        self.remove_edit_restriction_after_unlock = true;
                    }
                } else if ribbon_pill(ui, Some(RIcon::Link), None, "Restrict editing…", false, true, 0.0, false).clicked() {
                    self.open_security_dialog(SecurityDialog::SetEditPassword);
                }
            });
            ui.label(if self.is_edit_locked() {
                "Editing is currently locked"
            } else {
                "Editing is available"
            });
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Document properties", SECURITY_GROUPS[2], H, |ui| {
            ui.vertical(|ui| {
                if ribbon_pill(ui, Some(RIcon::TextBox), None, "Edit properties…", false, true, 0.0, false).clicked() {
                    self.property_title = self.document.properties.title.clone();
                    self.property_author = self.document.properties.author.clone();
                    self.property_subject = self.document.properties.subject.clone();
                    self.property_keywords = self.document.properties.keywords.clone();
                    self.show_properties = true;
                }
                if ribbon_pill(ui, Some(RIcon::Eraser), None, "Remove personal info", false, true, 0.0, false).clicked() {
                    self.remove_personal_properties();
                }
            });
            ui.label("Title, author, subject, keywords");
        });
    }

    fn mark_heading(&mut self, level: u8) {
        let (start, end) = self.selection();
        let (start, end) = if self.has_selection() {
            (start, end)
        } else {
            (self.caret, self.caret)
        };
        let paragraphs = self.document.paragraph_indices(start, end);
        self.record_history();
        let heading_level = level.clamp(1, 3);
        let size = match heading_level {
            1 => 20.0,
            2 => 16.0,
            _ => 13.0,
        };
        for paragraph in paragraphs {
            if let Some(current) = self.document.paragraphs.get_mut(paragraph) {
                current.heading_level = Some(heading_level);
            }
            if let Some(current) = self.document.paragraphs.get(paragraph) {
                let paragraph_start = self.document.global_position(paragraph, 0);
                let paragraph_end = paragraph_start + current.chars.len();
                self.document
                    .apply_style(paragraph_start, paragraph_end, |style| {
                        style.bold = true;
                        style.size = size;
                    });
            }
        }
        self.anchor = None;
        self.refresh_dirty();
    }

    fn insert_table_of_contents(&mut self) {
        let mut entries = Vec::new();
        let mut base = 0usize;
        for (index, paragraph) in self.document.paragraphs.iter().enumerate() {
            if let Some(level) = paragraph.heading_level {
                let title = paragraph
                    .chars
                    .iter()
                    .map(|item| item.ch)
                    .collect::<String>()
                    .trim()
                    .to_owned();
                if !title.is_empty() {
                    let page = base / 2500 + 1;
                    entries.push(format!(
                        "{}{}  ................................  {}",
                        "  ".repeat(level.saturating_sub(1) as usize),
                        title,
                        page
                    ));
                }
            }
            base += paragraph.chars.len() + usize::from(index + 1 < self.document.paragraphs.len());
        }
        if entries.is_empty() {
            self.set_notice(
                "Mark headings with Heading 1, 2, or 3 before building the contents.",
                true,
            );
            return;
        }
        entries.insert(0, "Table of contents".to_owned());
        self.insert(format!("{}\n\n", entries.join("\n")));
    }

    fn open_reference_dialog(&mut self, dialog: ReferenceDialog) {
        self.reference_text.clear();
        if dialog == ReferenceDialog::Citation {
            self.source_author.clear();
            self.source_title.clear();
            self.source_year.clear();
            self.source_publisher.clear();
        }
        self.reference_dialog = Some(dialog);
    }

    fn add_academic_note(&mut self, endnote: bool, text: String) {
        let number = self
            .document
            .academic_notes
            .iter()
            .filter(|note| note.endnote == endnote)
            .count()
            + 1;
        self.insert(format!("[{}]", number));
        self.document.academic_notes.push(AcademicNote {
            endnote,
            number,
            text: text.clone(),
        });
        let label = if endnote { "Endnotes" } else { "Footnotes" };
        let has_section = self.document.plain_text().lines().any(|line| line == label);
        let suffix = if has_section {
            format!("\n{}. {}", number, text)
        } else {
            format!("\n\n{}\n{}. {}", label, number, text)
        };
        let end = self.document.len();
        self.document.insert_text(end, &suffix, self.typing_style);
        self.refresh_dirty();
    }

    fn insert_bibliography(&mut self) {
        if self.document.citation_sources.is_empty() {
            self.set_notice("Add a citation source first.", true);
            return;
        }
        let mut sources = self.document.citation_sources.clone();
        sources.sort_by_key(|source| source.author.to_lowercase());
        let mut lines = vec!["Bibliography".to_owned()];
        lines.extend(sources.iter().map(|source| {
            let publisher = if source.publisher.trim().is_empty() {
                String::new()
            } else {
                format!(" {}.", source.publisher.trim())
            };
            format!(
                "{}. ({}). {}.{}",
                source.author.trim(),
                source.year.trim(),
                source.title.trim(),
                publisher
            )
        }));
        self.insert(format!("{}\n\n", lines.join("\n")));
    }

    fn mark_index_entry(&mut self) {
        if !self.has_selection() {
            self.set_notice("Select a word or phrase to mark it for the index.", true);
            return;
        }
        let (start, end) = self.selection();
        let term = self.document.selected_text(start, end).trim().to_owned();
        if term.is_empty() {
            return;
        }
        if self
            .document
            .index_entries
            .iter()
            .any(|entry| entry.term.eq_ignore_ascii_case(&term))
        {
            self.set_notice("That index entry is already marked.", false);
            return;
        }
        self.record_history();
        self.document.index_entries.push(IndexEntry {
            term,
            page: start / 2500 + 1,
        });
        self.refresh_dirty();
    }

    fn insert_index(&mut self) {
        if self.document.index_entries.is_empty() {
            self.set_notice("Mark at least one index entry first.", true);
            return;
        }
        let mut entries = self.document.index_entries.clone();
        entries.sort_by_key(|entry| entry.term.to_lowercase());
        let mut lines = vec!["Index".to_owned()];
        lines.extend(entries.iter().map(|entry| {
            format!(
                "{}  ................................  {}",
                entry.term, entry.page
            )
        }));
        self.insert(format!("{}\n\n", lines.join("\n")));
    }

    fn apply_reference_dialog(&mut self, dialog: ReferenceDialog) -> bool {
        match dialog {
            ReferenceDialog::Footnote | ReferenceDialog::Endnote => {
                if self.reference_text.trim().is_empty() {
                    self.set_notice("Enter note text first.", true);
                    return false;
                }
                self.add_academic_note(
                    dialog == ReferenceDialog::Endnote,
                    self.reference_text.trim().to_owned(),
                );
                true
            }
            ReferenceDialog::Citation => {
                if self.source_author.trim().is_empty()
                    || self.source_title.trim().is_empty()
                    || self.source_year.trim().is_empty()
                {
                    self.set_notice("Author, title, and year are required.", true);
                    return false;
                }
                let source = CitationSource {
                    author: self.source_author.trim().to_owned(),
                    title: self.source_title.trim().to_owned(),
                    year: self.source_year.trim().to_owned(),
                    publisher: self.source_publisher.trim().to_owned(),
                };
                self.insert(format!("[{}, {}]", source.author, source.year));
                self.document.citation_sources.push(source);
                self.refresh_dirty();
                true
            }
            ReferenceDialog::FigureCaption | ReferenceDialog::TableCaption => {
                if self.reference_text.trim().is_empty() {
                    self.set_notice("Enter a caption first.", true);
                    return false;
                }
                let (label, count) = if dialog == ReferenceDialog::TableCaption {
                    ("Table", caption_count(&self.document, "Table") + 1)
                } else {
                    ("Figure", caption_count(&self.document, "Figure") + 1)
                };
                let position = self
                    .selected_block
                    .map_or(self.caret, |position| position + 1);
                self.caret = position.min(self.document.len());
                self.anchor = None;
                self.insert(format!(
                    "\n{} {}: {}\n",
                    label,
                    count,
                    self.reference_text.trim()
                ));
                true
            }
        }
    }

    fn view_ribbon(&mut self, ui: &mut egui::Ui) {
        ribbon_group(ui, "Zoom", VIEW_GROUPS[0], VIEW_RIBBON_HEIGHT, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ribbon_pill(
                    ui,
                    Some(RIcon::PageSize),
                    None,
                    "100%",
                    self.zoom_pct == 100,
                    true,
                    70.0,
                    false,
                )
                .on_hover_text("Reset zoom to 100%")
                .clicked()
                {
                    self.zoom_pct = 100;
                }
                if ribbon_pill(ui, Some(RIcon::Margins), None, "Fit width", false, true, 100.0, false)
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
            if ribbon_pill(ui, Some(RIcon::PageSize), None, "Ruler", self.show_ruler, true, 0.0, false)
                .on_hover_text("Show or hide the ruler")
                .clicked()
            {
                self.show_ruler = !self.show_ruler;
            }
            if ribbon_pill(
                ui,
                Some(RIcon::Shapes),
                None,
                "Gridlines",
                self.show_gridlines,
                true,
                0.0,
                false,
            )
            .on_hover_text("Show a grid on the document backdrop")
            .clicked()
            {
                self.show_gridlines = !self.show_gridlines;
            }
            if ribbon_pill(
                ui,
                Some(RIcon::Header),
                None,
                "Dark canvas",
                self.dark_canvas,
                true,
                0.0,
                false,
            )
            .on_hover_text("Use a dark backdrop behind the page")
            .clicked()
            {
                self.dark_canvas = !self.dark_canvas;
            }
            if ribbon_pill(
                ui,
                Some(RIcon::Header),
                None,
                "Focus mode",
                self.focus_mode,
                true,
                0.0,
                false,
            )
            .on_hover_text("Hide all chrome to focus on your document")
            .clicked()
            {
                self.focus_mode = !self.focus_mode;
            }
        });
        ribbon_divider(ui);
        ribbon_group(ui, "Help", VIEW_GROUPS[2], VIEW_RIBBON_HEIGHT, |ui| {
            if ribbon_pill(ui, Some(RIcon::TextBox), None, "Shortcuts", false, true, 0.0, false).clicked() {
                self.show_shortcuts = true;
            }
            if ribbon_pill(ui, Some(RIcon::Star), None, "About", false, true, 0.0, false).clicked() {
                self.show_about = true;
            }
        });
    }

    fn ruler(&self, ctx: &egui::Context) {
        if !self.show_ruler {
            return;
        }
        egui::TopBottomPanel::top("ruler")
            .exact_height(25.0)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(236, 239, 244))
                    .inner_margin(egui::Margin::ZERO)
                    .stroke(Stroke::NONE),
            )
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_rgb(236, 239, 244));
                let (page_width_pt, _) = self.document.page_layout.dimensions_pt();
                let page_pixels = page_width_pt * 96.0 / 72.0 * self.zoom_factor();
                let page_width = page_pixels.min((rect.width() - 40.0).max(40.0));
                let start = rect.center().x - page_width / 2.0;
                let ruler = egui::Rect::from_min_size(
                    egui::Pos2::new(start, rect.top() + 2.0),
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
                    ui.separator();
                    egui::ComboBox::from_id_salt("proofing-language-status")
                        .selected_text(self.proofing_language.label())
                        .width(112.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.proofing_language,
                                ProofingLanguage::EnglishUs,
                                "English (US)",
                            );
                            ui.selectable_value(
                                &mut self.proofing_language,
                                ProofingLanguage::French,
                                "French (France)",
                            );
                            ui.selectable_value(
                                &mut self.proofing_language,
                                ProofingLanguage::Arabic,
                                "Arabic",
                            );
                        });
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
                                ui.selectable_value(
                                    &mut self.table_style,
                                    TableStyle::Grid,
                                    "Grid",
                                );
                                ui.selectable_value(
                                    &mut self.table_style,
                                    TableStyle::Banded,
                                    "Banded",
                                );
                                ui.selectable_value(
                                    &mut self.table_style,
                                    TableStyle::Plain,
                                    "Plain",
                                );
                                ui.selectable_value(
                                    &mut self.table_style,
                                    TableStyle::Accent,
                                    "Accent",
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("Cell width:");
                                ui.add(
                                    Slider::new(&mut self.table_cell_width_pt, 30.0..=600.0)
                                        .suffix(" pt"),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("Row height:");
                                ui.add(
                                    Slider::new(&mut self.table_row_height_pt, 16.0..=180.0)
                                        .suffix(" pt"),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("Border:");
                                ui.add(
                                    Slider::new(&mut self.table_border_width_pt, 0.0..=6.0)
                                        .suffix(" pt"),
                                );
                                ui.color_edit_button_srgba(&mut self.table_border_color);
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
                                                    .desired_width(self.table_cell_width_pt * 0.75),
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
                                ui.selectable_value(
                                    &mut self.chart_kind,
                                    ChartKind::Column,
                                    "Column",
                                );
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
                                points =
                                    vec![("A".into(), 4.0), ("B".into(), 7.0), ("C".into(), 5.0)];
                            }
                            while self.chart_colors.len() < points.len() {
                                self.chart_colors
                                    .push(chart_default_color(self.chart_colors.len()));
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
                                    self.chart_colors
                                        .push(chart_default_color(self.chart_colors.len()));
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
                                ui.selectable_value(
                                    &mut self.diagram_layout,
                                    DiagramLayout::VerticalProcess,
                                    "Vertical",
                                );
                                ui.selectable_value(
                                    &mut self.diagram_layout,
                                    DiagramLayout::HorizontalProcess,
                                    "Horizontal",
                                );
                                ui.selectable_value(
                                    &mut self.diagram_layout,
                                    DiagramLayout::Cycle,
                                    "Cycle",
                                );
                            });
                            ui.label("Diagram title:");
                            ui.text_edit_singleline(&mut self.insert_draft);
                            let mut items: Vec<String> =
                                self.insert_aux_draft.lines().map(str::to_owned).collect();
                            if items.is_empty() {
                                items = vec!["Plan".into(), "Create".into(), "Review".into()];
                            }
                            let mut move_up = None;
                            let mut move_down = None;
                            let mut remove = None;
                            for (index, item) in items.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.add(egui::TextEdit::singleline(item).desired_width(250.0));
                                    if ui.small_button("↑").clicked() {
                                        move_up = Some(index);
                                    }
                                    if ui.small_button("↓").clicked() {
                                        move_down = Some(index);
                                    }
                                    if ui.small_button("−").clicked() {
                                        remove = Some(index);
                                    }
                                });
                            }
                            if let Some(index) = move_up.filter(|index| *index > 0) {
                                items.swap(index, index - 1);
                            }
                            if let Some(index) = move_down.filter(|index| *index + 1 < items.len())
                            {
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
                                ui.selectable_value(&mut self.icon_kind, IconKind::Check, "Check");
                                ui.selectable_value(&mut self.icon_kind, IconKind::Heart, "Heart");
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
        if let Some(dialog) = self.reference_dialog {
            let title = match dialog {
                ReferenceDialog::Footnote => "Insert footnote",
                ReferenceDialog::Endnote => "Insert endnote",
                ReferenceDialog::Citation => "Insert citation",
                ReferenceDialog::FigureCaption => "Insert figure caption",
                ReferenceDialog::TableCaption => "Insert table caption",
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
                    ui.set_width(390.0);
                    match dialog {
                        ReferenceDialog::Footnote | ReferenceDialog::Endnote => {
                            ui.label("Note text");
                            ui.add(egui::TextEdit::multiline(&mut self.reference_text).desired_rows(4).desired_width(f32::INFINITY));
                            ui.label("The note is numbered and added to a notes section at the end of this document.");
                        }
                        ReferenceDialog::Citation => {
                            ui.label("Author"); ui.text_edit_singleline(&mut self.source_author);
                            ui.label("Title"); ui.text_edit_singleline(&mut self.source_title);
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| { ui.label("Year"); ui.text_edit_singleline(&mut self.source_year); });
                                ui.vertical(|ui| { ui.label("Publisher"); ui.text_edit_singleline(&mut self.source_publisher); });
                            });
                        }
                        ReferenceDialog::FigureCaption | ReferenceDialog::TableCaption => {
                            ui.label("Caption text");
                            ui.text_edit_singleline(&mut self.reference_text);
                        }
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Insert").clicked() { apply = true; }
                        if ui.button("Cancel").clicked() { cancel = true; }
                    });
                });
            if apply {
                if self.apply_reference_dialog(dialog) {
                    self.reference_dialog = None;
                }
            } else if cancel || !open {
                self.reference_dialog = None;
            }
        }
        if self.show_find_replace {
            let mut open = true;
            let mut next = false;
            let mut replace = false;
            let mut replace_all = false;
            egui::Window::new("Find and replace")
                .open(&mut open)
                .resizable(false)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(360.0);
                    ui.label("Find (case insensitive):");
                    ui.text_edit_singleline(&mut self.find_text);
                    ui.label("Replace with:");
                    ui.text_edit_singleline(&mut self.replace_text);
                    ui.horizontal(|ui| {
                        if ui.button("Find next").clicked() {
                            next = true;
                        }
                        if ui.button("Replace").clicked() {
                            replace = true;
                        }
                        if ui.button("Replace all").clicked() {
                            replace_all = true;
                        }
                    });
                });
            if next && !self.find_next() {
                self.set_notice("No matching text found", false);
            }
            if replace && !self.replace_current() {
                self.set_notice("No matching text found", false);
            }
            if replace_all {
                let count = self.replace_all();
                self.set_notice(format!("Replaced {count} occurrence(s)"), false);
            }
            if !open {
                self.show_find_replace = false;
            }
        }
        if self.show_comments {
            let mut open = true;
            let mut add = false;
            let mut remove = None;
            let mut resolve = None;
            let mut jump = None;
            egui::Window::new("Comments")
                .open(&mut open)
                .resizable(true)
                .default_width(420.0)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label("Add a comment to the current selection:");
                    ui.add(
                        egui::TextEdit::multiline(&mut self.comment_draft)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                    if ui.button("Add comment").clicked() {
                        add = true;
                    }
                    ui.separator();
                    for (index, comment) in self.document.comments.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(if comment.resolved { "Resolved" } else { "Open" })
                                    .strong(),
                            );
                            ui.label(format!(
                                "{} ({}–{}): {}",
                                index + 1,
                                comment.start,
                                comment.end,
                                comment.text
                            ));
                            if ui.small_button("Go to").clicked() {
                                jump = Some(index);
                            }
                            if ui
                                .small_button(if comment.resolved {
                                    "Reopen"
                                } else {
                                    "Resolve"
                                })
                                .clicked()
                            {
                                resolve = Some(index);
                            }
                            if ui.small_button("Delete").clicked() {
                                remove = Some(index);
                            }
                        });
                    }
                });
            if add {
                self.add_comment();
            }
            if let Some(index) = jump {
                if let Some(comment) = self.document.comments.get(index) {
                    self.anchor = Some(comment.start);
                    self.caret = comment.end;
                    self.scroll_document_caret = true;
                }
            }
            if let Some(index) = resolve {
                self.record_history();
                if let Some(comment) = self.document.comments.get_mut(index) {
                    comment.resolved = !comment.resolved;
                }
                self.refresh_dirty();
            }
            if let Some(index) = remove {
                self.record_history();
                if index < self.document.comments.len() {
                    self.document.comments.remove(index);
                }
                self.refresh_dirty();
            }
            if !open {
                self.show_comments = false;
            }
        }
        if self.show_version_history {
            let mut open = true;
            let mut restore = None;
            let versions = self.document.versions.clone();
            egui::Window::new("Version history")
                .open(&mut open)
                .resizable(true)
                .default_width(480.0)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(
                        "Versions are created when you save and when you choose Save version.",
                    );
                    ui.separator();
                    if versions.is_empty() {
                        ui.label("No saved versions yet.");
                    } else {
                        egui::ScrollArea::vertical()
                            .max_height(360.0)
                            .show(ui, |ui| {
                                for (index, version) in versions.iter().enumerate().rev() {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&version.label).strong());
                                            ui.label(version.created_at.as_str());
                                        });
                                        if ui.button("Restore").clicked() {
                                            restore = Some(index);
                                        }
                                    });
                                    ui.separator();
                                }
                            });
                    }
                });
            if let Some(index) = restore {
                self.restore_version(index);
                self.show_version_history = false;
            } else if !open {
                self.show_version_history = false;
            }
        }
        if self.show_compare {
            let mut open = true;
            egui::Window::new("Compare documents")
                .open(&mut open)
                .resizable(true)
                .default_size(Vec2::new(860.0, 560.0))
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    if let Some(other) = &self.compare_document {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Current document").strong());
                            ui.separator();
                            ui.label(RichText::new("Compared document").strong());
                        });
                        let current_text = self.document.plain_text();
                        let previous_text = other.plain_text();
                        let current: Vec<&str> = current_text.lines().collect();
                        let previous: Vec<&str> = previous_text.lines().collect();
                        let aligned = compare_line_alignment(&current, &previous);
                        egui::ScrollArea::both().show(ui, |ui| {
                            egui::Grid::new("document-compare-grid")
                                .striped(true)
                                .show(ui, |ui| {
                                    for (left_index, right_index) in aligned {
                                        let left = left_index
                                            .and_then(|index| current.get(index))
                                            .copied()
                                            .unwrap_or("");
                                        let right = right_index
                                            .and_then(|index| previous.get(index))
                                            .copied()
                                            .unwrap_or("");
                                        let same = left == right;
                                        ui.colored_label(
                                            if same {
                                                Color32::DARK_GRAY
                                            } else {
                                                Color32::from_rgb(30, 125, 70)
                                            },
                                            if left_index.is_some() {
                                                left
                                            } else {
                                                "(no corresponding line)"
                                            },
                                        );
                                        ui.colored_label(
                                            if same {
                                                Color32::DARK_GRAY
                                            } else {
                                                Color32::from_rgb(180, 55, 55)
                                            },
                                            if right_index.is_some() {
                                                right
                                            } else {
                                                "(no corresponding line)"
                                            },
                                        );
                                        ui.end_row();
                                    }
                                });
                        });
                    }
                });
            if !open {
                self.show_compare = false;
            }
        }
        if let Some(dialog) = self.security_dialog {
            let title = match dialog {
                SecurityDialog::ProtectFile => "Password protect document",
                SecurityDialog::UnlockFile => "Open protected document",
                SecurityDialog::SetEditPassword => "Restrict editing",
                SecurityDialog::UnlockEditing => "Unlock editing",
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
                    ui.set_width(340.0);
                    ui.label(match dialog {
                        SecurityDialog::ProtectFile => {
                            "Encrypts the native .rwd file. Use at least 10 characters."
                        }
                        SecurityDialog::UnlockFile => {
                            "Enter the password used to encrypt this .rwd document."
                        }
                        SecurityDialog::SetEditPassword => {
                            "Choose a password required before editing. Use at least 10 characters."
                        }
                        SecurityDialog::UnlockEditing => "Enter the editing password to continue.",
                    });
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.security_password)
                            .password(true)
                            .desired_width(f32::INFINITY)
                            .hint_text("Password"),
                    );
                    if dialog == SecurityDialog::UnlockFile {
                        ui.checkbox(&mut self.security_open_read_only, "Open read-only");
                    }
                    if matches!(
                        dialog,
                        SecurityDialog::ProtectFile | SecurityDialog::SetEditPassword
                    ) {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.security_password_confirm)
                                .password(true)
                                .desired_width(f32::INFINITY)
                                .hint_text("Confirm password"),
                        );
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui
                            .button(match dialog {
                                SecurityDialog::UnlockFile | SecurityDialog::UnlockEditing => {
                                    "Unlock"
                                }
                                _ => "Apply",
                            })
                            .clicked()
                        {
                            apply = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if apply && self.apply_security_dialog(dialog) {
                self.security_dialog = None;
                self.security_password.clear();
                self.security_password_confirm.clear();
            } else if cancel || !open {
                self.security_dialog = None;
                self.security_password.clear();
                self.security_password_confirm.clear();
                self.remove_edit_restriction_after_unlock = false;
            }
        }

        if self.show_properties {
            let mut open = true;
            let mut apply = false;
            let mut cancel = false;
            egui::Window::new("Document properties")
                .open(&mut open)
                .resizable(false)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(390.0);
                    ui.label("Title");
                    ui.text_edit_singleline(&mut self.property_title);
                    ui.label("Author");
                    ui.text_edit_singleline(&mut self.property_author);
                    ui.label("Subject");
                    ui.text_edit_singleline(&mut self.property_subject);
                    ui.label("Keywords");
                    ui.text_edit_singleline(&mut self.property_keywords);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Save properties").clicked() {
                            apply = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if apply {
                let properties = DocumentProperties {
                    title: self.property_title.trim().to_owned(),
                    author: self.property_author.trim().to_owned(),
                    subject: self.property_subject.trim().to_owned(),
                    keywords: self.property_keywords.trim().to_owned(),
                };
                if properties != self.document.properties {
                    self.record_history();
                    self.document.properties = properties;
                    self.refresh_dirty();
                }
                self.show_properties = false;
            } else if cancel || !open {
                self.show_properties = false;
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
        let locked_document = self.is_edit_locked().then(|| self.document.clone());
        self.sync_collaboration(ctx);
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
        let scroll_to_caret = std::mem::take(&mut self.scroll_document_caret);
        let plain_text = self.document.plain_text();
        let misspellings: Vec<_> = proofing::misspelled_ranges(&plain_text, self.proofing_language)
            .into_iter()
            .filter(|(start, end)| {
                let word: String = plain_text
                    .chars()
                    .skip(*start)
                    .take(end.saturating_sub(*start))
                    .collect();
                !self
                    .ignored_misspellings
                    .contains(&(self.proofing_language, word))
            })
            .collect();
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
                    scroll_to_caret,
                    &misspellings,
                    self.proofing_language,
                    self.selected_block,
                    self.selected_table_cell,
                    self.table_cell_anchor,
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
                            if ribbon_pill(
                                ui,
                                None,
                                None,
                                "Exit focus mode",
                                false,
                                true,
                                0.0,
                                false,
                            )
                            .on_hover_text("Exit focus mode (Esc)")
                            .clicked()
                            {
                                self.focus_mode = false;
                            }
                        });
                });
        }
        self.dialogs(ctx);
        if let Some(original) = locked_document
            && self.is_edit_locked()
        {
            let mut content_candidate = self.document.clone();
            content_candidate.read_only = original.read_only;
            content_candidate.edit_password = original.edit_password.clone();
            content_candidate.properties = original.properties.clone();
            if content_candidate != original {
                let read_only = self.document.read_only;
                let edit_password = self.document.edit_password.clone();
                let properties = self.document.properties.clone();
                self.document = original;
                self.document.read_only = read_only;
                self.document.edit_password = edit_password;
                self.document.properties = properties;
                self.refresh_dirty();
            }
        }
        self.toast(ctx);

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
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(35, 93, 171);
        visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(35, 93, 171);
        visuals.widgets.hovered.fg_stroke.color = Color32::WHITE;
        visuals.widgets.active.bg_fill = Color32::from_rgb(35, 93, 171);
        visuals.widgets.active.weak_bg_fill = Color32::from_rgb(35, 93, 171);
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
const HOME_GROUPS: [f32; 5] = [136.0, 144.0, 400.0, 384.0, 92.0];
const INSERT_GROUPS: [f32; 7] = [132.0, 84.0, 188.0, 112.0, 100.0, 412.0, 120.0];
const DESIGN_GROUPS: [f32; 3] = [350.0, 330.0, 225.0];
const LAYOUT_GROUPS: [f32; 3] = [324.0, 158.0, 148.0];
const VIEW_GROUPS: [f32; 3] = [334.0, 356.0, 176.0];
const REVIEW_GROUPS: [f32; 3] = [184.0, 230.0, 150.0];
const REFERENCES_GROUPS: [f32; 5] = [186.0, 154.0, 166.0, 162.0, 112.0];
const COLLABORATION_GROUPS: [f32; 5] = [255.0, 180.0, 270.0, 270.0, 190.0];
const SECURITY_GROUPS: [f32; 3] = [330.0, 375.0, 330.0];
const HOME_RIBBON_HEIGHT: f32 = 80.0;
const INSERT_RIBBON_HEIGHT: f32 = 170.0;
const DESIGN_RIBBON_HEIGHT: f32 = 108.0;
const LAYOUT_RIBBON_HEIGHT: f32 = 80.0;
const VIEW_RIBBON_HEIGHT: f32 = 48.0;
const REVIEW_RIBBON_HEIGHT: f32 = 120.0;
const REFERENCES_RIBBON_HEIGHT: f32 = 88.0;
const COLLABORATION_RIBBON_HEIGHT: f32 = 100.0;
const SECURITY_RIBBON_HEIGHT: f32 = 108.0;
const LIGHT_CANVAS_BACKDROP: Color32 = Color32::from_rgb(232, 235, 240);
const DARK_CANVAS_BACKDROP: Color32 = Color32::from_rgb(38, 42, 49);
const LIGHT_CANVAS_GRID: Color32 = Color32::from_rgb(214, 220, 229);
const DARK_CANVAS_GRID: Color32 = Color32::from_rgb(56, 62, 72);

fn document_theme_color(theme: &str) -> [u8; 3] {
    match theme {
        "Forest" => [38, 119, 91],
        "Warm" => [179, 86, 50],
        "Slate" => [72, 83, 101],
        _ => [35, 93, 171],
    }
}

fn theme_preview_button(ui: &mut egui::Ui, name: &str, color: [u8; 3], selected: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(146.0, 28.0), egui::Sense::click());
    paint_ribbon_button_frame(ui.painter(), rect, selected, true, response.hovered(), 5.0);
    let accent = Color32::from_rgb(color[0], color[1], color[2]);
    let swatch = egui::Rect::from_min_size(
        rect.left_center() + Vec2::new(8.0, -7.0),
        Vec2::new(26.0, 14.0),
    );
    ui.painter().rect_filled(swatch, 3.0, accent);
    ui.painter().rect_filled(
        egui::Rect::from_min_size(swatch.left_top(), Vec2::new(8.0, 14.0)),
        3.0,
        Color32::from_rgb(226, 232, 240),
    );
    ui.painter().rect_filled(
        egui::Rect::from_min_size(
            swatch.left_top() + Vec2::new(8.0, 0.0),
            Vec2::new(8.0, 14.0),
        ),
        0.0,
        accent,
    );
    ui.painter().text(
        rect.left_center() + Vec2::new(41.0, 0.0),
        egui::Align2::LEFT_CENTER,
        name,
        FontId::proportional(12.0),
        ribbon_fg(selected, true),
    );
    response.clicked()
}

fn smart_punctuation(text: &str) -> String {
    text.replace("...", "…").replace("--", "—")
}

fn safe_filename(value: &str, fallback_number: usize) -> String {
    let cleaned: String = value
        .trim()
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if cleaned.trim_matches('_').is_empty() {
        format!("recipient-{fallback_number}")
    } else {
        cleaned
    }
}

fn collaboration_browser_base(address: &str, port: u16) -> String {
    let base = address.trim().trim_end_matches('/');
    let Some((scheme, authority)) = base.split_once("://") else {
        return base.to_owned();
    };
    let authority = authority.split('/').next().unwrap_or_default();
    let has_explicit_port = if authority.starts_with('[') {
        authority.find(']').is_some_and(|end| authority[end + 1..].starts_with(':'))
    } else {
        authority.rsplit_once(':').is_some_and(|(_, suffix)| suffix.parse::<u16>().is_ok())
    };
    // Plain HTTP goes straight to RustWord and must use its sharing port.
    // HTTPS is expected to be terminated by a reverse proxy on its default port.
    if scheme.eq_ignore_ascii_case("http") && !has_explicit_port {
        format!("{scheme}://{authority}:{port}")
    } else {
        base.to_owned()
    }
}

fn parse_csv(input: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = input.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                row.push(std::mem::take(&mut field));
            }
            '\n' | '\r' if !quoted => {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                if row.iter().any(|cell| !cell.is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            other => field.push(other),
        }
    }
    if quoted {
        return Err("The CSV has an unclosed quoted field.".into());
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    if let Some(header) = rows.first() {
        if rows
            .iter()
            .skip(1)
            .any(|candidate| candidate.len() != header.len())
        {
            return Err(
                "Each CSV recipient row must have the same number of columns as the header.".into(),
            );
        }
    }
    Ok(rows)
}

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
        painter.layout_no_wrap(glyph.to_owned(), FontId::proportional(14.0), text_color)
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

fn ribbon_menu(
    ui: &mut egui::Ui,
    label: &str,
    width: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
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
        let galley = painter.layout_no_wrap(
            label.to_owned(),
            FontId::proportional(font_size),
            text_color,
        );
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
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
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

fn paint_ribbon_icon(painter: &egui::Painter, icon: RIcon, rect: egui::Rect, color: Color32) {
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
    let rect_stroke =
        |x0: f32, y0: f32, x1: f32, y1: f32, radius: f32, width: f32, color: Color32| {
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
            let screen: Vec<egui::Pos2> = points.iter().map(|&(x, y)| point(x, y)).collect();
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
            line(
                &[(5.8, 8.0), (8.2, 8.0), (8.2, 4.6), (10.6, 4.6)],
                1.4,
                color,
            );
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
    fn french_dictionary_checks_common_words_and_affixes() {
        assert!(
            proofing::misspelled_ranges("bonjour, le monde", ProofingLanguage::French).is_empty()
        );
        assert!(proofing::misspelled_ranges("les chats", ProofingLanguage::French).is_empty());
        assert!(proofing::misspelled_ranges("l'homme", ProofingLanguage::French).is_empty());
        assert!(
            proofing::misspelled_ranges("bonjourr", ProofingLanguage::French).contains(&(0, 8))
        );
    }

    #[test]
    fn insert_draft_parsers_validate_input_and_normalize_rows() {
        let table = parse_table_draft("A\tB\nC").unwrap();
        assert!(matches!(
            table,
            InlineElement::Table { ref cells, .. } if cells == &vec![vec!["A".to_string(), "B".to_string()], vec!["C".to_string(), String::new()]]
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
            ("Design", &DESIGN_GROUPS[..]),
            ("Layout", &LAYOUT_GROUPS[..]),
            ("View", &VIEW_GROUPS[..]),
            ("Review", &REVIEW_GROUPS[..]),
            ("References", &REFERENCES_GROUPS[..]),
            ("Collaborate", &COLLABORATION_GROUPS[..]),
            ("Security", &SECURITY_GROUPS[..]),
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
    fn csv_parser_handles_quoted_commas_and_escaped_quotes() {
        let rows = parse_csv("Name,Note\r\nAmina,\"said \"\"hello, friend\"\"\"\r\n").unwrap();
        assert_eq!(rows[1], vec!["Amina", "said \"hello, friend\""]);
        assert!(parse_csv("A,B\n1\n").is_err());
        assert!(parse_csv("A\n\"unfinished").is_err());
    }

    #[test]
    fn automatic_formatting_converts_common_markdown_markers() {
        assert_eq!(smart_punctuation("Wait... really--yes"), "Wait… really—yes");
        assert_eq!(safe_filename("Amina / Smith", 1), "Amina___Smith");
    }

    #[test]
    fn browser_share_links_keep_or_add_the_host_port() {
        assert_eq!(
            collaboration_browser_base("http://192.168.1.114", 47831),
            "http://192.168.1.114:47831"
        );
        assert_eq!(
            collaboration_browser_base("http://192.168.1.114:5000/", 47831),
            "http://192.168.1.114:5000"
        );
        assert_eq!(
            collaboration_browser_base("https://share.example.com", 47831),
            "https://share.example.com"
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
                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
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
                            let disabled =
                                ribbon_pill(ui, None, None, "Disabled", false, false, 0.0, false);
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
                                let _ = ui.button("Today");
                            });
                            ribbon_color_menu(ui, "test-color", "A", RIBBON_ACCENT, 46.0, |ui| {
                                let _ = ui.button("Custom");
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

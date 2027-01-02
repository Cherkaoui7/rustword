use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum PageSize {
    A4,
    Letter,
    Legal,
    Custom { width_pt: f32, height_pt: f32 },
}

impl PageSize {
    pub const PRESETS: [PageSize; 3] = [PageSize::A4, PageSize::Letter, PageSize::Legal];

    pub fn name(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::Letter => "Letter",
            Self::Legal => "Legal",
            Self::Custom { .. } => "Custom",
        }
    }

    pub fn dimensions_pt(self) -> (f32, f32) {
        match self {
            Self::A4 => (595.28, 841.89),
            Self::Letter => (612.0, 792.0),
            Self::Legal => (612.0, 1008.0),
            Self::Custom {
                width_pt,
                height_pt,
            } => (width_pt, height_pt),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum PageOrientation {
    Portrait,
    Landscape,
}

impl Default for PageOrientation {
    fn default() -> Self {
        Self::Portrait
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct PageLayout {
    pub size: PageSize,
    pub orientation: PageOrientation,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub margin_left: f32,
    pub margin_right: f32,
    pub columns: u8,
}

impl Default for PageLayout {
    fn default() -> Self {
        Self {
            size: PageSize::A4,
            orientation: PageOrientation::Portrait,
            margin_top: 61.5,
            margin_bottom: 61.5,
            margin_left: 66.0,
            margin_right: 66.0,
            columns: 1,
        }
    }
}

impl PageLayout {
    pub fn dimensions_pt(self) -> (f32, f32) {
        let (width, height) = self.size.dimensions_pt();
        match self.orientation {
            PageOrientation::Portrait => (width.min(height), width.max(height)),
            PageOrientation::Landscape => (width.max(height), width.min(height)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum BreakBefore {
    #[default]
    None,
    Page,
    Section,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum FontFamily {
    #[default]
    SegoeUI,
    Arial,
    TimesNewRoman,
    Georgia,
    CourierNew,
}

impl FontFamily {
    pub const ALL: [FontFamily; 5] = [
        FontFamily::SegoeUI,
        FontFamily::Arial,
        FontFamily::TimesNewRoman,
        FontFamily::Georgia,
        FontFamily::CourierNew,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::SegoeUI => "Segoe UI",
            Self::Arial => "Arial",
            Self::TimesNewRoman => "Times New Roman",
            Self::Georgia => "Georgia",
            Self::CourierNew => "Courier New",
        }
    }

    pub fn from_name(name: &str) -> Self {
        let lower = name.to_lowercase();
        if lower.contains("arial") {
            Self::Arial
        } else if lower.contains("times") {
            Self::TimesNewRoman
        } else if lower.contains("georgia") {
            Self::Georgia
        } else if lower.contains("courier") || lower.contains("mono") {
            Self::CourierNew
        } else {
            Self::SegoeUI
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct TextStyle {
    pub font: FontFamily,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub color: [u8; 3],
    pub highlight: Option<[u8; 3]>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font: FontFamily::SegoeUI,
            size: 11.0,
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            color: [34, 40, 49],
            highlight: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ListStyle {
    None,
    Bullet,
    Numbered,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StyledChar {
    pub ch: char,
    pub style: TextStyle,
    #[serde(default)]
    pub hyperlink: Option<String>,
    #[serde(default)]
    pub element: Option<InlineElement>,
    #[serde(default)]
    pub change: Option<ChangeMark>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ChangeMark {
    Inserted,
    Deleted,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReviewComment {
    pub start: usize,
    pub end: usize,
    pub text: String,
    #[serde(default)]
    pub resolved: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
    Arrow,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum IconKind {
    Star,
    Check,
    Heart,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TableStyle {
    #[default]
    Grid,
    Banded,
    Plain,
    Accent,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum ChartKind {
    #[default]
    Column,
    Bar,
    Line,
    Pie,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum DiagramLayout {
    #[default]
    VerticalProcess,
    HorizontalProcess,
    Cycle,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MergedCell {
    pub row: usize,
    pub column: usize,
    pub row_span: usize,
    pub column_span: usize,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TableCellAlignment {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TableCellVerticalAlignment {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TableCellFormat {
    #[serde(default)]
    pub background: Option<[u8; 3]>,
    #[serde(default)]
    pub text_color: Option<[u8; 3]>,
    #[serde(default)]
    pub alignment: TableCellAlignment,
    #[serde(default)]
    pub vertical_alignment: TableCellVerticalAlignment,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub strikethrough: bool,
    #[serde(default)]
    pub highlight: Option<[u8; 3]>,
    #[serde(default)]
    pub font: FontFamily,
    #[serde(default)]
    pub indent: u8,
    #[serde(default = "default_cell_line_spacing")]
    pub line_spacing: f32,
    #[serde(default)]
    pub space_before: f32,
    #[serde(default)]
    pub space_after: f32,
    #[serde(default = "default_table_cell_font_size")]
    pub font_size: f32,
    #[serde(default)]
    pub borders: Option<[bool; 4]>,
}

impl Default for TableCellFormat {
    fn default() -> Self {
        Self {
            background: None,
            text_color: None,
            alignment: TableCellAlignment::Center,
            vertical_alignment: TableCellVerticalAlignment::Center,
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            highlight: None,
            font: FontFamily::SegoeUI,
            indent: 0,
            line_spacing: 1.25,
            space_before: 0.0,
            space_after: 0.0,
            font_size: 10.0,
            borders: None,
        }
    }
}

fn default_cell_line_spacing() -> f32 {
    1.25
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum InlineElement {
    Image {
        pixel_width: u32,
        pixel_height: u32,
        rgba: Arc<Vec<u8>>,
        width_pt: f32,
        height_pt: f32,
    },
    Shape {
        kind: ShapeKind,
        fill: [u8; 3],
        width_pt: f32,
        height_pt: f32,
    },
    Table {
        cells: Vec<Vec<String>>,
        #[serde(default)]
        style: TableStyle,
        #[serde(default = "default_true")]
        header_row: bool,
        #[serde(default)]
        total_row: bool,
        #[serde(default)]
        first_column: bool,
        #[serde(default)]
        last_column: bool,
        #[serde(default = "default_true")]
        banded_rows: bool,
        #[serde(default)]
        banded_columns: bool,
        #[serde(default = "default_table_cell_width")]
        cell_width_pt: f32,
        #[serde(default = "default_table_row_height")]
        row_height_pt: f32,
        #[serde(default = "default_table_border_width")]
        border_width_pt: f32,
        #[serde(default = "default_table_border_color")]
        border_color: [u8; 3],
        #[serde(default)]
        column_widths_pt: Vec<f32>,
        #[serde(default)]
        row_heights_pt: Vec<f32>,
        #[serde(default)]
        merged_cells: Vec<MergedCell>,
        #[serde(default)]
        cell_formats: Vec<Vec<TableCellFormat>>,
    },
    Chart {
        title: String,
        labels: Vec<String>,
        values: Vec<f32>,
        #[serde(default)]
        kind: ChartKind,
        #[serde(default)]
        colors: Vec<[u8; 3]>,
    },
    SmartArt {
        title: String,
        items: Vec<String>,
        #[serde(default)]
        layout: DiagramLayout,
    },
    Equation {
        text: String,
    },
    Icon {
        kind: IconKind,
    },
    TextBox {
        text: String,
    },
}

fn default_table_cell_width() -> f32 {
    90.0
}
fn default_table_row_height() -> f32 {
    26.0
}
fn default_table_border_width() -> f32 {
    1.0
}
fn default_table_border_color() -> [u8; 3] {
    [150, 150, 150]
}
fn default_true() -> bool {
    true
}
fn default_table_cell_font_size() -> f32 {
    10.0
}

impl InlineElement {
    pub fn plain_text(&self) -> String {
        match self {
            Self::Image { .. } => "[Image]".to_string(),
            Self::Shape { kind, .. } => format!(
                "[{}]",
                match kind {
                    ShapeKind::Rectangle => "Rectangle",
                    ShapeKind::Ellipse => "Ellipse",
                    ShapeKind::Arrow => "Arrow",
                }
            ),
            Self::Table { cells, .. } => cells
                .iter()
                .map(|row| row.join(" | "))
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Chart {
                title,
                labels,
                values,
                ..
            } => {
                let points = labels
                    .iter()
                    .zip(values)
                    .map(|(label, value)| format!("{label}: {value}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                if points.is_empty() {
                    format!("[Chart: {title}]")
                } else {
                    format!("{title}\n{points}")
                }
            }
            Self::SmartArt { title, items, .. } => {
                format!("{title}\n{}", items.join(" -> "))
            }
            Self::Equation { text } | Self::TextBox { text } => text.clone(),
            Self::Icon { kind } => format!(
                "[{} icon]",
                match kind {
                    IconKind::Star => "Star",
                    IconKind::Check => "Check",
                    IconKind::Heart => "Heart",
                }
            ),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Paragraph {
    pub chars: Vec<StyledChar>,
    pub align: Align,
    pub list: ListStyle,
    pub indent: u8,
    pub line_spacing: f32,
    #[serde(default)]
    pub heading_level: Option<u8>,
    #[serde(default)]
    pub space_before: f32,
    #[serde(default)]
    pub space_after: f32,
    #[serde(default)]
    pub break_before: BreakBefore,
    #[serde(default)]
    pub break_change: Option<ChangeMark>,
}

impl Default for Paragraph {
    fn default() -> Self {
        Self {
            chars: Vec::new(),
            align: Align::Left,
            list: ListStyle::None,
            indent: 0,
            line_spacing: 1.25,
            heading_level: None,
            space_before: 0.0,
            space_after: 0.0,
            break_before: BreakBefore::None,
            break_change: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CitationSource {
    pub author: String,
    pub title: String,
    pub year: String,
    #[serde(default)]
    pub publisher: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcademicNote {
    pub endnote: bool,
    pub number: usize,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexEntry {
    pub term: String,
    pub page: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocumentVersion {
    pub label: String,
    pub created_at: String,
    pub content_json: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PasswordVerifier {
    pub salt: Vec<u8>,
    pub hash: Vec<u8>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocumentProperties {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub keywords: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Document {
    pub paragraphs: Vec<Paragraph>,
    #[serde(default = "default_document_theme")]
    pub theme: String,
    #[serde(default)]
    pub page_layout: PageLayout,
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub footer: String,
    #[serde(default)]
    pub page_numbers: bool,
    #[serde(default)]
    pub track_changes: bool,
    #[serde(default)]
    pub comments: Vec<ReviewComment>,
    #[serde(default)]
    pub citation_sources: Vec<CitationSource>,
    #[serde(default)]
    pub academic_notes: Vec<AcademicNote>,
    #[serde(default)]
    pub index_entries: Vec<IndexEntry>,
    #[serde(default)]
    pub versions: Vec<DocumentVersion>,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub edit_password: Option<PasswordVerifier>,
    #[serde(default)]
    pub properties: DocumentProperties,
}

fn default_document_theme() -> String {
    "Ocean Blue".to_owned()
}

impl Default for Document {
    fn default() -> Self {
        Self {
            paragraphs: vec![Paragraph::default()],
            theme: default_document_theme(),
            page_layout: PageLayout::default(),
            header: String::new(),
            footer: String::new(),
            page_numbers: false,
            track_changes: false,
            comments: Vec::new(),
            citation_sources: Vec::new(),
            academic_notes: Vec::new(),
            index_entries: Vec::new(),
            versions: Vec::new(),
            read_only: false,
            edit_password: None,
            properties: DocumentProperties::default(),
        }
    }
}

impl Document {
    fn comments_inserted_at(&mut self, position: usize, count: usize) {
        if count == 0 {
            return;
        }
        for comment in &mut self.comments {
            if position <= comment.start {
                comment.start += count;
                comment.end += count;
            } else if position < comment.end {
                comment.end += count;
            }
        }
    }

    fn comments_deleted_range(&mut self, start: usize, end: usize) {
        if start >= end {
            return;
        }
        let count = end - start;
        let map = |position: usize| {
            if position <= start {
                position
            } else if position >= end {
                position - count
            } else {
                start
            }
        };
        for comment in &mut self.comments {
            comment.start = map(comment.start);
            comment.end = map(comment.end).max(comment.start);
        }
    }

    pub fn from_text(text: &str, style: TextStyle) -> Self {
        let mut document = Self::default();
        document.paragraphs.clear();
        for line in text.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
            document.paragraphs.push(Paragraph {
                chars: line
                    .chars()
                    .map(|ch| StyledChar {
                        ch,
                        style,
                        hyperlink: None,
                        element: None,
                        change: None,
                    })
                    .collect(),
                ..Paragraph::default()
            });
        }
        if document.paragraphs.is_empty() {
            document.paragraphs.push(Paragraph::default());
        }
        document
    }

    pub fn len(&self) -> usize {
        self.paragraphs
            .iter()
            .map(|p| p.chars.len() + 1)
            .sum::<usize>()
            .saturating_sub(1)
    }

    pub fn is_empty(&self) -> bool {
        self.paragraphs.len() == 1 && self.paragraphs[0].chars.is_empty()
    }

    pub fn plain_text(&self) -> String {
        self.plain_text_with_markers(false)
    }

    pub fn plain_text_with_markers(&self, markers: bool) -> String {
        let mut result = String::new();
        for (index, paragraph) in self.paragraphs.iter().enumerate() {
            if index > 0 {
                result.push('\n');
            }
            if markers {
                match self.list_marker(index) {
                    Some(marker) => {
                        result.push_str(&marker);
                        result.push('\t');
                    }
                    None => {}
                }
            }
            result.extend(paragraph.chars.iter().map(|c| c.ch));
        }
        result
    }

    pub fn word_count(&self) -> usize {
        let mut count = 0;
        let mut in_word = false;
        for paragraph in &self.paragraphs {
            for styled in &paragraph.chars {
                if styled.change == Some(ChangeMark::Deleted) {
                    continue;
                }
                if styled.ch.is_whitespace() {
                    in_word = false;
                } else if !in_word {
                    in_word = true;
                    count += 1;
                }
            }
            in_word = false;
        }
        count
    }

    pub fn char_count(&self) -> usize {
        self.paragraphs
            .iter()
            .map(|p| {
                p.chars
                    .iter()
                    .filter(|styled| styled.change != Some(ChangeMark::Deleted))
                    .count()
            })
            .sum()
    }

    pub fn location(&self, mut position: usize) -> (usize, usize) {
        position = position.min(self.len());
        for (index, paragraph) in self.paragraphs.iter().enumerate() {
            if position <= paragraph.chars.len() {
                return (index, position);
            }
            position -= paragraph.chars.len() + 1;
        }
        let last = self.paragraphs.len() - 1;
        (last, self.paragraphs[last].chars.len())
    }

    pub fn global_position(&self, paragraph: usize, local: usize) -> usize {
        self.paragraphs[..paragraph]
            .iter()
            .map(|p| p.chars.len() + 1)
            .sum::<usize>()
            + local
    }

    pub fn insert_text(&mut self, mut position: usize, text: &str, style: TextStyle) -> usize {
        position = position.min(self.len());
        for ch in text.chars() {
            match ch {
                '\r' => {}
                '\n' => {
                    self.comments_inserted_at(position, 1);
                    let (p, local) = self.location(position);
                    let tail = self.paragraphs[p].chars.split_off(local);
                    let format = self.paragraphs[p].clone();
                    self.paragraphs.insert(
                        p + 1,
                        Paragraph {
                            chars: tail,
                            align: format.align,
                            list: format.list,
                            indent: format.indent,
                            line_spacing: format.line_spacing,
                            heading_level: format.heading_level,
                            space_before: format.space_before,
                            space_after: format.space_after,
                            break_before: BreakBefore::None,
                            break_change: if self.track_changes {
                                Some(ChangeMark::Inserted)
                            } else {
                                None
                            },
                        },
                    );
                    position += 1;
                }
                _ => {
                    self.comments_inserted_at(position, 1);
                    let (p, local) = self.location(position);
                    self.paragraphs[p].chars.insert(
                        local,
                        StyledChar {
                            ch,
                            style,
                            hyperlink: None,
                            element: None,
                            change: None,
                        },
                    );
                    position += 1;
                }
            }
        }
        position
    }

    pub fn delete_range(&mut self, start: usize, end: usize) -> usize {
        let (start, end) = ordered(start.min(self.len()), end.min(self.len()));
        if start == end {
            return start;
        }
        self.comments_deleted_range(start, end);
        let (start_p, start_local) = self.location(start);
        let (end_p, end_local) = self.location(end);
        if start_p == end_p {
            self.paragraphs[start_p].chars.drain(start_local..end_local);
        } else {
            self.paragraphs[start_p].chars.truncate(start_local);
            let tail = self.paragraphs[end_p].chars[end_local..].to_vec();
            self.paragraphs[start_p].chars.extend(tail);
            self.paragraphs.drain(start_p + 1..=end_p);
        }
        start
    }

    pub fn mark_change(&mut self, start: usize, end: usize, change: ChangeMark) {
        let start = start.min(self.len());
        let end = end.min(self.len());
        for position in start..end {
            let (paragraph, local) = self.location(position);
            if local
                == self
                    .paragraphs
                    .get(paragraph)
                    .map_or(usize::MAX, |p| p.chars.len())
                && paragraph + 1 < self.paragraphs.len()
            {
                self.paragraphs[paragraph + 1].break_change = Some(change);
            } else if let Some(styled) = self
                .paragraphs
                .get_mut(paragraph)
                .and_then(|p| p.chars.get_mut(local))
            {
                styled.change = Some(change);
            }
        }
    }

    pub fn mark_deleted_range(&mut self, start: usize, end: usize) -> usize {
        let start = start.min(self.len());
        let end = end.min(self.len());
        let inserted: Vec<usize> = (start..end)
            .filter(|position| {
                let (paragraph, local) = self.location(*position);
                self.paragraphs
                    .get(paragraph)
                    .and_then(|p| p.chars.get(local))
                    .is_some_and(|styled| styled.change == Some(ChangeMark::Inserted))
            })
            .collect();
        let inserted_breaks: Vec<usize> = (start..end)
            .filter(|position| {
                let (paragraph, local) = self.location(*position);
                local
                    == self
                        .paragraphs
                        .get(paragraph)
                        .map_or(usize::MAX, |p| p.chars.len())
                    && self
                        .paragraphs
                        .get(paragraph + 1)
                        .is_some_and(|p| p.break_change == Some(ChangeMark::Inserted))
            })
            .collect();
        let mut physical: Vec<usize> = inserted.iter().chain(&inserted_breaks).copied().collect();
        physical.sort_unstable();
        physical.dedup();
        let before_end = physical.iter().filter(|position| **position < end).count();
        for position in physical.into_iter().rev() {
            self.delete_range(position, position + 1);
        }
        let new_end = end.saturating_sub(before_end);
        self.mark_change(start, new_end, ChangeMark::Deleted);
        new_end
    }

    pub fn accept_changes(&mut self) {
        let mut positions = Vec::new();
        let mut base = 0;
        for paragraph in &self.paragraphs {
            for (local, styled) in paragraph.chars.iter().enumerate() {
                if styled.change == Some(ChangeMark::Deleted) {
                    positions.push(base + local);
                }
            }
            if paragraph.break_change == Some(ChangeMark::Deleted) && base > 0 {
                positions.push(base - 1);
            }
            base += paragraph.chars.len() + 1;
        }
        for position in positions.into_iter().rev() {
            self.delete_range(position, position + 1);
        }
        for paragraph in &mut self.paragraphs {
            paragraph.break_change = None;
            for styled in &mut paragraph.chars {
                styled.change = None;
            }
        }
    }

    pub fn has_tracked_changes(&self) -> bool {
        self.paragraphs.iter().any(|paragraph| {
            paragraph.break_change.is_some()
                || paragraph.chars.iter().any(|styled| styled.change.is_some())
        })
    }

    pub fn reject_changes(&mut self) {
        let mut positions = Vec::new();
        let mut base = 0;
        for paragraph in &self.paragraphs {
            for (local, styled) in paragraph.chars.iter().enumerate() {
                if styled.change == Some(ChangeMark::Inserted) {
                    positions.push(base + local);
                }
            }
            if paragraph.break_change == Some(ChangeMark::Inserted) && base > 0 {
                positions.push(base - 1);
            }
            base += paragraph.chars.len() + 1;
        }
        for position in positions.into_iter().rev() {
            self.delete_range(position, position + 1);
        }
        for paragraph in &mut self.paragraphs {
            paragraph.break_change = None;
            for styled in &mut paragraph.chars {
                styled.change = None;
            }
        }
    }

    pub fn apply_style(&mut self, start: usize, end: usize, update: impl Fn(&mut TextStyle)) {
        let (start, end) = ordered(start.min(self.len()), end.min(self.len()));
        if start == end {
            return;
        }
        let mut base = 0;
        for paragraph in &mut self.paragraphs {
            let paragraph_end = base + paragraph.chars.len();
            let from = start.max(base).saturating_sub(base);
            let to = end.min(paragraph_end).saturating_sub(base);
            if from < to {
                for styled in &mut paragraph.chars[from..to] {
                    update(&mut styled.style);
                }
            }
            base = paragraph_end + 1;
        }
    }

    pub fn insert_element(
        &mut self,
        position: usize,
        element: InlineElement,
        style: TextStyle,
    ) -> usize {
        let next = self.insert_text(position, "\u{fffc}", style);
        let (paragraph, local) = self.location(next - 1);
        self.paragraphs[paragraph].chars[local].element = Some(element);
        next
    }

    pub fn inline_element_at(&self, position: usize) -> Option<&InlineElement> {
        let (paragraph, local) = self.location(position);
        self.paragraphs
            .get(paragraph)?
            .chars
            .get(local)?
            .element
            .as_ref()
    }

    pub fn replace_inline_element(&mut self, position: usize, element: InlineElement) -> bool {
        let (paragraph, local) = self.location(position);
        let Some(styled) = self
            .paragraphs
            .get_mut(paragraph)
            .and_then(|paragraph| paragraph.chars.get_mut(local))
        else {
            return false;
        };
        if styled.element.is_none() {
            return false;
        }
        styled.element = Some(element);
        true
    }

    pub fn apply_hyperlink(&mut self, start: usize, end: usize, url: Option<String>) {
        let (start, end) = ordered(start.min(self.len()), end.min(self.len()));
        if start == end {
            return;
        }
        let mut base = 0;
        for paragraph in &mut self.paragraphs {
            let paragraph_end = base + paragraph.chars.len();
            let from = start.max(base).saturating_sub(base);
            let to = end.min(paragraph_end).saturating_sub(base);
            if from < to {
                for styled in &mut paragraph.chars[from..to] {
                    styled.hyperlink.clone_from(&url);
                }
            }
            base = paragraph_end + 1;
        }
    }

    pub fn style_at(&self, position: usize) -> TextStyle {
        if self.is_empty() {
            return TextStyle::default();
        }
        let (p, local) = self.location(position);
        let paragraph = &self.paragraphs[p];
        if local < paragraph.chars.len() {
            paragraph.chars[local].style
        } else if local > 0 {
            paragraph.chars[local - 1].style
        } else {
            self.paragraphs
                .iter()
                .flat_map(|p| &p.chars)
                .next()
                .map(|c| c.style)
                .unwrap_or_default()
        }
    }

    pub fn selected_text(&self, start: usize, end: usize) -> String {
        let (start, end) = ordered(start.min(self.len()), end.min(self.len()));
        let mut selected = String::new();
        let mut position = 0;
        for (paragraph_index, paragraph) in self.paragraphs.iter().enumerate() {
            for styled in &paragraph.chars {
                if position >= start && position < end {
                    selected.push_str(
                        &styled
                            .element
                            .as_ref()
                            .map_or_else(|| styled.ch.to_string(), InlineElement::plain_text),
                    );
                }
                position += 1;
            }
            if paragraph_index + 1 < self.paragraphs.len() {
                if position >= start && position < end {
                    selected.push('\n');
                }
                position += 1;
            }
        }
        selected
    }

    pub fn paragraph_indices(&self, start: usize, end: usize) -> Vec<usize> {
        let (start, end) = ordered(start.min(self.len()), end.min(self.len()));
        let start_p = self.location(start).0;
        let mut end_p = self.location(end).0;
        if end > start {
            let (candidate, local) = self.location(end);
            if local == 0 && candidate > start_p {
                end_p = candidate - 1;
            }
        }
        (start_p..=end_p).collect()
    }

    pub fn update_paragraphs(&mut self, start: usize, end: usize, update: impl Fn(&mut Paragraph)) {
        for index in self.paragraph_indices(start, end) {
            update(&mut self.paragraphs[index]);
        }
    }

    #[cfg(test)]
    pub fn insert_break(&mut self, position: usize, kind: BreakBefore) -> usize {
        let position = position.min(self.len());
        let (paragraph, local) = self.location(position);
        if local == 0 {
            self.paragraphs[paragraph].break_before = kind;
            return position;
        }
        if local == self.paragraphs[paragraph].chars.len() && paragraph + 1 < self.paragraphs.len()
        {
            self.paragraphs[paragraph + 1].break_before = kind;
            return self.global_position(paragraph + 1, 0);
        }

        let next = self.insert_text(position, "\n", self.style_at(position));
        let (paragraph, _) = self.location(next);
        self.paragraphs[paragraph].break_before = kind;
        next
    }

    pub fn word_bounds(&self, position: usize) -> (usize, usize) {
        let chars: Vec<char> = self.plain_text().chars().collect();
        if chars.is_empty() {
            return (0, 0);
        }
        let mut at = position.min(chars.len().saturating_sub(1));
        if chars[at].is_whitespace() && at > 0 {
            at -= 1;
        }
        let is_word = chars[at].is_alphanumeric() || chars[at] == '_';
        let same = |ch: char| (ch.is_alphanumeric() || ch == '_') == is_word && !ch.is_whitespace();
        let mut start = at;
        while start > 0 && same(chars[start - 1]) {
            start -= 1;
        }
        let mut end = at + 1;
        while end < chars.len() && same(chars[end]) {
            end += 1;
        }
        (start, end)
    }

    pub fn previous_word(&self, position: usize) -> usize {
        let chars: Vec<char> = self.plain_text().chars().collect();
        let mut at = position.min(chars.len());
        while at > 0 && chars[at - 1].is_whitespace() {
            at -= 1;
        }
        while at > 0 && !chars[at - 1].is_whitespace() {
            at -= 1;
        }
        at
    }

    pub fn next_word(&self, position: usize) -> usize {
        let chars: Vec<char> = self.plain_text().chars().collect();
        let mut at = position.min(chars.len());
        while at < chars.len() && !chars[at].is_whitespace() {
            at += 1;
        }
        while at < chars.len() && chars[at].is_whitespace() {
            at += 1;
        }
        at
    }

    pub fn list_marker(&self, paragraph: usize) -> Option<String> {
        match self.paragraphs[paragraph].list {
            ListStyle::None => None,
            ListStyle::Bullet => Some("•".to_string()),
            ListStyle::Numbered => {
                let indent = self.paragraphs[paragraph].indent;
                let mut number = 1;
                for index in (0..paragraph).rev() {
                    let p = &self.paragraphs[index];
                    if p.list == ListStyle::Numbered && p.indent == indent {
                        number += 1;
                    } else {
                        break;
                    }
                }
                Some(format!("{number}."))
            }
        }
    }

    pub fn sanitize(&mut self) {
        if self.paragraphs.is_empty() {
            self.paragraphs.push(Paragraph::default());
        }
        self.paragraphs[0].break_change = None;
        for p in &mut self.paragraphs {
            p.indent = p.indent.min(8);
            if !p.line_spacing.is_finite() || p.line_spacing <= 0.0 {
                p.line_spacing = 1.25;
            }
            if !p.space_before.is_finite() || p.space_before < 0.0 {
                p.space_before = 0.0;
            }
            if !p.space_after.is_finite() || p.space_after < 0.0 {
                p.space_after = 0.0;
            }
            for c in &mut p.chars {
                if !c.style.size.is_finite() || c.style.size <= 0.0 {
                    c.style.size = 11.0;
                }
                match &mut c.element {
                    Some(InlineElement::Image {
                        width_pt,
                        height_pt,
                        ..
                    })
                    | Some(InlineElement::Shape {
                        width_pt,
                        height_pt,
                        ..
                    }) => {
                        if !width_pt.is_finite() || *width_pt <= 0.0 {
                            *width_pt = 120.0;
                        }
                        if !height_pt.is_finite() || *height_pt <= 0.0 {
                            *height_pt = 80.0;
                        }
                        *width_pt = width_pt.clamp(24.0, 1440.0);
                        *height_pt = height_pt.clamp(20.0, 1440.0);
                    }
                    Some(InlineElement::Chart { values, .. }) => {
                        for value in values {
                            if !value.is_finite() {
                                *value = 0.0;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let document_len = self.len();
        for comment in &mut self.comments {
            comment.start = comment.start.min(document_len);
            comment.end = comment.end.min(document_len).max(comment.start);
        }
        if let PageSize::Custom {
            width_pt,
            height_pt,
        } = self.page_layout.size
        {
            if !width_pt.is_finite()
                || !height_pt.is_finite()
                || width_pt < 72.0
                || height_pt < 72.0
            {
                self.page_layout.size = PageSize::A4;
            }
        }
        for margin in [
            &mut self.page_layout.margin_top,
            &mut self.page_layout.margin_bottom,
            &mut self.page_layout.margin_left,
            &mut self.page_layout.margin_right,
        ] {
            if !margin.is_finite() {
                *margin = 72.0;
            } else {
                *margin = margin.clamp(0.0, 500.0);
            }
        }
        self.page_layout.columns = self.page_layout.columns.clamp(1, 3);
    }

    pub fn push_styled_char(&mut self, ch: char, style: TextStyle) {
        if ch == '\n' {
            self.paragraphs.push(Paragraph::default());
        } else {
            self.paragraphs
                .last_mut()
                .expect("document always has a paragraph")
                .chars
                .push(StyledChar {
                    ch,
                    style,
                    hyperlink: None,
                    element: None,
                    change: None,
                });
        }
    }
}

pub fn ordered(a: usize, b: usize) -> (usize, usize) {
    if a <= b { (a, b) } else { (b, a) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_editing_uses_character_offsets() {
        let mut doc = Document::from_text("Hello, 世界", TextStyle::default());
        let end = doc.insert_text(7, "🦀", TextStyle::default());
        assert_eq!(end, 8);
        assert_eq!(doc.plain_text(), "Hello, 🦀世界");
        doc.delete_range(5, 8);
        assert_eq!(doc.plain_text(), "Hello世界");
    }

    #[test]
    fn deleting_across_paragraphs_merges_them() {
        let mut doc = Document::from_text("first\nsecond", TextStyle::default());
        doc.delete_range(3, 9);
        assert_eq!(doc.paragraphs.len(), 1);
        assert_eq!(doc.plain_text(), "firond");
    }

    #[test]
    fn formatting_only_touches_the_selection() {
        let mut doc = Document::from_text("one\ntwo", TextStyle::default());
        doc.apply_style(2, 5, |style| style.bold = true);
        assert!(!doc.paragraphs[0].chars[0].style.bold);
        assert!(doc.paragraphs[0].chars[2].style.bold);
        assert!(doc.paragraphs[1].chars[0].style.bold);
        assert!(!doc.paragraphs[1].chars[1].style.bold);
    }

    #[test]
    fn numbered_lists_restart_after_other_content() {
        let mut doc = Document::from_text("a\nb\nplain\nc", TextStyle::default());
        doc.paragraphs[0].list = ListStyle::Numbered;
        doc.paragraphs[1].list = ListStyle::Numbered;
        doc.paragraphs[3].list = ListStyle::Numbered;
        assert_eq!(doc.list_marker(0).as_deref(), Some("1."));
        assert_eq!(doc.list_marker(1).as_deref(), Some("2."));
        assert_eq!(doc.list_marker(3).as_deref(), Some("1."));
    }

    #[test]
    fn inserting_newline_splits_and_preserves_paragraph_formatting() {
        let mut doc = Document::from_text("ab", TextStyle::default());
        doc.paragraphs[0].align = Align::Center;
        doc.paragraphs[0].indent = 2;
        doc.paragraphs[0].line_spacing = 1.5;
        doc.paragraphs[0].space_before = 6.0;
        doc.paragraphs[0].space_after = 12.0;

        doc.insert_text(1, "\n", TextStyle::default());

        assert_eq!(doc.plain_text(), "a\nb");
        assert_eq!(doc.paragraphs.len(), 2);
        assert_eq!(doc.paragraphs[1].align, Align::Center);
        assert_eq!(doc.paragraphs[1].indent, 2);
        assert_eq!(doc.paragraphs[1].line_spacing, 1.5);
        assert_eq!(doc.paragraphs[1].space_before, 6.0);
        assert_eq!(doc.paragraphs[1].space_after, 12.0);
    }

    #[test]
    fn page_and_section_breaks_mark_the_next_paragraph() {
        let mut doc = Document::from_text("first\nsecond", TextStyle::default());
        let second = doc.insert_break(5, BreakBefore::Page);
        assert_eq!(second, 6);
        assert_eq!(doc.paragraphs.len(), 2);
        assert_eq!(doc.paragraphs[1].break_before, BreakBefore::Page);

        doc.insert_break(0, BreakBefore::Section);
        assert_eq!(doc.paragraphs[0].break_before, BreakBefore::Section);
        assert_eq!(doc.plain_text(), "first\nsecond");
    }

    #[test]
    fn page_layout_defaults_and_orientation_dimensions() {
        let mut document = Document::default();
        assert_eq!(document.page_layout.size, PageSize::A4);
        assert_eq!(document.page_layout.columns, 1);
        let (width, height) = document.page_layout.dimensions_pt();
        document.page_layout.orientation = PageOrientation::Landscape;
        let (landscape_width, landscape_height) = document.page_layout.dimensions_pt();
        assert_eq!((landscape_width, landscape_height), (height, width));
    }

    #[test]
    fn crlf_text_is_normalized_to_one_newline_per_line() {
        let doc = Document::from_text("first\r\nsecond\rthird", TextStyle::default());
        assert_eq!(doc.paragraphs.len(), 3);
        assert_eq!(doc.plain_text(), "first\nsecond\nthird");
    }

    #[test]
    fn older_document_data_defaults_page_elements() {
        let document: Document = serde_json::from_str(r#"{"paragraphs":[{"chars":[],"align":"Left","list":"None","indent":0,"line_spacing":1.25}]}"#).unwrap();
        assert!(document.header.is_empty());
        assert!(document.footer.is_empty());
        assert!(!document.page_numbers);
        assert_eq!(document.paragraphs[0].space_before, 0.0);
        assert_eq!(document.paragraphs[0].space_after, 0.0);
        assert_eq!(document.page_layout, PageLayout::default());
        assert_eq!(document.paragraphs[0].break_before, BreakBefore::None);
    }

    #[test]
    fn inline_elements_keep_document_offsets_and_round_trip() {
        let mut document = Document::from_text("start end", TextStyle::default());
        let caret = document.insert_element(
            6,
            InlineElement::Table {
                cells: vec![vec!["A".into(), "B".into()], vec!["1".into(), "2".into()]],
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
            },
            TextStyle::default(),
        );

        assert_eq!(caret, 7);
        assert_eq!(document.len(), 10);
        assert_eq!(document.location(6), (0, 6));
        assert!(matches!(
            document.paragraphs[0].chars[6].element,
            Some(InlineElement::Table { .. })
        ));

        let encoded = serde_json::to_string(&document).unwrap();
        let decoded: Document = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, document);
    }

    #[test]
    fn image_elements_round_trip_and_clone_cheaply() {
        let mut document = Document::default();
        document.insert_element(
            0,
            InlineElement::Image {
                pixel_width: 1,
                pixel_height: 1,
                rgba: Arc::new(vec![10, 20, 30, 255]),
                width_pt: 48.0,
                height_pt: 48.0,
            },
            TextStyle::default(),
        );
        let encoded = serde_json::to_string(&document).unwrap();
        let decoded: Document = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, document);
        let cloned = document.clone();
        let Some(InlineElement::Image { rgba, .. }) = cloned.inline_element_at(0) else {
            panic!("expected image element");
        };
        let Some(InlineElement::Image { rgba: original, .. }) = document.inline_element_at(0)
        else {
            panic!("expected image element");
        };
        assert!(
            Arc::ptr_eq(rgba, original),
            "clones should share image data"
        );
    }

    #[test]
    fn hyperlinks_apply_only_to_the_requested_characters() {
        let mut document = Document::from_text("one two", TextStyle::default());
        document.apply_hyperlink(4, 7, Some("https://example.com".into()));

        assert_eq!(document.paragraphs[0].chars[3].hyperlink, None);
        assert_eq!(
            document.paragraphs[0].chars[4].hyperlink.as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            document.paragraphs[0].chars[6].hyperlink.as_deref(),
            Some("https://example.com")
        );
    }

    #[test]
    fn sanitizes_malformed_inline_dimensions_and_chart_values() {
        let mut document = Document::default();
        document.insert_element(
            0,
            InlineElement::Shape {
                kind: ShapeKind::Rectangle,
                fill: [0, 0, 0],
                width_pt: f32::INFINITY,
                height_pt: -2.0,
            },
            TextStyle::default(),
        );
        document.insert_element(
            1,
            InlineElement::Chart {
                title: "Test".into(),
                labels: vec!["A".into()],
                values: vec![f32::NAN],
                kind: ChartKind::Column,
                colors: vec![[0, 0, 0]],
            },
            TextStyle::default(),
        );

        document.sanitize();

        assert!(matches!(
            document.paragraphs[0].chars[0].element,
            Some(InlineElement::Shape {
                width_pt: 120.0,
                height_pt: 80.0,
                ..
            })
        ));
        assert!(matches!(
            document.paragraphs[0].chars[1].element,
            Some(InlineElement::Chart { ref values, .. }) if values == &[0.0]
        ));
    }
}

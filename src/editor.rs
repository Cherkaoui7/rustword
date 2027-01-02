use crate::document::{
    Align, BreakBefore, ChangeMark, ChartKind, DiagramLayout, Document, IconKind, InlineElement,
    ShapeKind, TableStyle, TextStyle, ordered,
};
use eframe::egui::{
    self, Align as UiAlign, Color32, FontId, Galley, Key, Modifiers, Pos2, Rect, Sense, Stroke,
    Vec2,
};
use std::sync::Arc;
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
};

const MARGIN_X: f32 = 88.0;
const MARGIN_Y: f32 = 82.0;

#[derive(Clone)]
struct Glyph {
    position: usize,
    rect: Rect,
    galley: Arc<Galley>,
    color: Color32,
    highlight: Option<Color32>,
    underline: bool,
    strikethrough: bool,
    page: usize,
    line: usize,
    hyperlink: Option<String>,
    element: Option<InlineElement>,
    commented: bool,
}

#[derive(Clone)]
struct Line {
    page: usize,
    y: f32,
    height: f32,
    left: f32,
    right: f32,
    start: usize,
    end: usize,
}

pub struct Layout {
    glyphs: Vec<Glyph>,
    lines: Vec<Line>,
    pub pages: usize,
    width: f32,
    height: f32,
    margin_top: f32,
    margin_bottom: f32,
    margin_left: f32,
    margin_right: f32,
    columns: u8,
    column_width: f32,
    column_gap: f32,
}

#[derive(Clone)]
struct Item {
    position: usize,
    ch: char,
    style: TextStyle,
    galley: Arc<Galley>,
    width: f32,
    height: f32,
    hyperlink: Option<String>,
    element: Option<InlineElement>,
    change: Option<ChangeMark>,
}

#[derive(Debug)]
pub enum EditorAction {
    Selection { caret: usize, anchor: Option<usize> },
    Insert(String),
    Backspace,
    Delete,
    DeleteSelection,
    ToggleBold,
    ToggleItalic,
    ToggleUnderline,
    SelectAll,
    OpenLink(String),
    EditInlineElement(usize),
    EditTableCell { position: usize, row: usize, column: usize, value: String },
    StartTableResize(usize),
    ResizeTable { position: usize, cell_width_pt: f32, row_height_pt: f32 },
    MoveTable { position: usize, target: usize },
    ResizeTableColumn { position: usize, column: usize, width_pt: f32 },
    ResizeTableRow { position: usize, row: usize, height_pt: f32 },
    AddTableRowForTab(usize),
    InsertTableRow { position: usize, row: usize },
    SelectTableCell { position: usize, row: usize, column: usize, extend: bool },
    FormatTableCell { position: usize, row: usize, column: usize, format: crate::document::TableCellFormat },
    IgnoreMisspelling { start: usize, end: usize },
}

#[derive(Clone, Copy)]
pub enum CursorMove {
    Left,
    Right,
    Up,
    Down,
}

pub struct EditorResult {
    pub actions: Vec<EditorAction>,
    pub pages: usize,
    pub current_page: usize,
}

impl Layout {
    fn position_at(&self, page: usize, point: Vec2) -> usize {
        let mut page_lines: Vec<(usize, &Line)> = self
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.page == page)
            .collect();
        if page_lines.is_empty() {
            return 0;
        }
        page_lines.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
        let line_index = page_lines
            .iter()
            .find(|(_, line)| point.y >= line.y && point.y <= line.y + line.height)
            .or_else(|| {
                page_lines.iter().min_by(|a, b| {
                    let da = distance_to_line(point.y, a.1);
                    let db = distance_to_line(point.y, b.1);
                    da.total_cmp(&db)
                })
            })
            .map(|(index, _)| *index)
            .unwrap_or(0);
        self.position_on_line(line_index, point.x)
    }

    fn position_on_line(&self, line_index: usize, x: f32) -> usize {
        let line = &self.lines[line_index];
        if x <= line.left {
            return line.start;
        }
        if x >= line.right {
            return line.end;
        }
        let mut glyphs: Vec<&Glyph> = self
            .glyphs
            .iter()
            .filter(|glyph| glyph.line == line_index && glyph.position != usize::MAX)
            .collect();
        glyphs.sort_by_key(|glyph| glyph.position);
        for glyph in glyphs {
            if x >= glyph.rect.left() && x <= glyph.rect.right() {
                return if x < glyph.rect.center().x {
                    glyph.position
                } else {
                    glyph.position + 1
                };
            }
        }
        line.end
    }

    fn current_line(&self, position: usize) -> usize {
        if let Some((index, _)) = self
            .glyphs
            .iter()
            .enumerate()
            .filter(|(_, glyph)| glyph.position == position)
            .min_by(|a, b| a.1.rect.left().total_cmp(&b.1.rect.left()))
        {
            return self.glyphs[index].line;
        }
        self.lines
            .iter()
            .position(|line| position >= line.start && position <= line.end)
            .unwrap_or_else(|| self.lines.len().saturating_sub(1))
    }

    fn line_edge(&self, position: usize, end: bool) -> usize {
        let line = &self.lines[self.current_line(position)];
        if end { line.end } else { line.start }
    }

    fn vertical(&self, position: usize, down: bool) -> usize {
        let index = self.current_line(position);
        let target = if down {
            index.saturating_add(1)
        } else {
            index.saturating_sub(1)
        };
        if target >= self.lines.len() || target == index {
            return position;
        }
        let x = self.caret_rect(position).center().x;
        self.position_on_line(target, x)
    }

    pub fn caret_rect(&self, position: usize) -> Rect {
        if self.lines.is_empty() {
            return Rect::from_min_size(Pos2::new(MARGIN_X, MARGIN_Y), Vec2::new(1.5, 20.0));
        }
        let line_index = self.current_line(position);
        let line = &self.lines[line_index];
        let mut x = if position <= line.start {
            line.left
        } else {
            line.right
        };
        let mut glyphs: Vec<&Glyph> = self
            .glyphs
            .iter()
            .filter(|glyph| glyph.line == line_index && glyph.position != usize::MAX)
            .collect();
        glyphs.sort_by_key(|glyph| glyph.position);
        for glyph in glyphs {
            if glyph.position == position {
                x = glyph.rect.left();
                break;
            }
            if glyph.position + 1 == position {
                x = glyph.rect.right();
                break;
            }
        }
        Rect::from_min_size(
            Pos2::new(x, line.y + 1.0),
            Vec2::new(1.5, (line.height - 2.0).max(8.0)),
        )
    }

    fn page_for_position(&self, position: usize) -> usize {
        if self.lines.is_empty() {
            0
        } else {
            self.lines[self.current_line(position)].page
        }
    }

    fn hyperlink_at(&self, page: usize, point: Pos2) -> Option<String> {
        self.glyphs
            .iter()
            .find(|glyph| {
                glyph.page == page && glyph.hyperlink.is_some() && glyph.rect.contains(point)
            })
            .and_then(|glyph| glyph.hyperlink.clone())
    }

    fn element_at(&self, page: usize, point: Pos2) -> Option<usize> {
        self.glyphs
            .iter()
            .find(|glyph| {
                glyph.page == page && glyph.element.is_some() && glyph.rect.contains(point)
            })
            .map(|glyph| glyph.position)
    }
}

fn distance_to_line(y: f32, line: &Line) -> f32 {
    if y < line.y {
        line.y - y
    } else if y > line.y + line.height {
        y - line.y - line.height
    } else {
        0.0
    }
}

fn color32(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

fn chart_color(colors: &[[u8; 3]], index: usize, fallback: Color32) -> Color32 {
    colors.get(index).copied().map(color32).unwrap_or(fallback)
}

pub fn font_id(style: TextStyle, zoom: f32) -> FontId {
    let variant = match (style.bold, style.italic) {
        (false, false) => "Regular",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (true, true) => "BoldItalic",
    };
    FontId::new(
        style.size * 96.0 / 72.0 * zoom,
        egui::FontFamily::Name(Arc::from(format!("{}-{variant}", style.font.name()))),
    )
}

fn inline_element_size(element: &InlineElement, galley: &Galley, zoom: f32) -> (f32, f32) {
    let scale = 96.0 / 72.0 * zoom;
    match element {
        InlineElement::Image {
            width_pt,
            height_pt,
            ..
        }
        | InlineElement::Shape {
            width_pt,
            height_pt,
            ..
        } => (width_pt.max(24.0) * scale, height_pt.max(20.0) * scale),
        InlineElement::Table { cells, cell_width_pt, row_height_pt, column_widths_pt, row_heights_pt, .. } => {
            let rows = cells.len().max(1) as f32;
            let columns = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
            let width = (0..columns).map(|column| {
                column_widths_pt.get(column).copied().unwrap_or(*cell_width_pt).clamp(30.0, 600.0)
            }).sum::<f32>();
            let height = (0..rows as usize).map(|row| {
                row_heights_pt.get(row).copied().unwrap_or(*row_height_pt).clamp(16.0, 180.0)
            }).sum::<f32>();
            (
                width.max(120.0) * scale,
                height * scale,
            )
        }
        InlineElement::Chart { .. } => (250.0 * scale, 150.0 * scale),
        InlineElement::SmartArt { items, layout, .. } => match layout {
            DiagramLayout::VerticalProcess => (300.0 * scale, (items.len().max(1) as f32 * 34.0 + 24.0) * scale),
            DiagramLayout::HorizontalProcess => ((items.len().max(1) as f32 * 105.0 + 20.0) * scale, 105.0 * scale),
            DiagramLayout::Cycle => (300.0 * scale, 180.0 * scale),
        },
        InlineElement::Equation { .. } => ((galley.size().x + 8.0).max(28.0 * zoom), 28.0 * zoom),
        InlineElement::Icon { .. } => (24.0 * scale, 24.0 * scale),
        InlineElement::TextBox { text } => {
            let lines = text.lines().count().max(1) as f32;
            (220.0 * scale, (lines * 18.0 + 24.0).max(60.0) * scale)
        }
    }
}

fn paint_inline_element(
    painter: &egui::Painter,
    rect: Rect,
    element: &InlineElement,
    galley: &Galley,
    zoom: f32,
    texture_cache: &mut HashMap<u64, (egui::TextureHandle, Arc<Vec<u8>>)>,
    ctx: &egui::Context,
) {
    let ink = Color32::from_rgb(35, 93, 171);
    match element {
        InlineElement::Image {
            pixel_width,
            pixel_height,
            rgba,
            ..
        } => {
            let expected = (*pixel_width as usize)
                .checked_mul(*pixel_height as usize)
                .and_then(|pixels| pixels.checked_mul(4));
            if expected == Some(rgba.len()) && *pixel_width > 0 && *pixel_height > 0 {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                pixel_width.hash(&mut hasher);
                pixel_height.hash(&mut hasher);
                rgba.as_ptr().hash(&mut hasher);
                rgba.len().hash(&mut hasher);
                let key = hasher.finish();
                let (texture, _keep_alive) = texture_cache.entry(key).or_insert_with(|| {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [*pixel_width as usize, *pixel_height as usize],
                        rgba.as_slice(),
                    );
                    (
                        ctx.load_texture(
                            format!("document-image-{key}"),
                            image,
                            egui::TextureOptions::LINEAR,
                        ),
                        Arc::clone(rgba),
                    )
                });
                painter.image(
                    texture.id(),
                    rect,
                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                painter.rect_filled(rect, 2.0, Color32::from_gray(230));
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Image unavailable",
                    FontId::proportional(11.0 * zoom),
                    Color32::DARK_GRAY,
                );
            }
        }
        InlineElement::Shape { kind, fill, .. } => {
            let fill = color32(*fill);
            match kind {
                ShapeKind::Rectangle => {
                    painter.rect_filled(rect, 4.0, fill);
                    painter.rect_stroke(
                        rect,
                        4.0,
                        Stroke::new(1.0_f32, ink),
                        egui::StrokeKind::Inside,
                    );
                }
                ShapeKind::Ellipse => {
                    painter.add(egui::Shape::Ellipse(egui::epaint::EllipseShape {
                        center: rect.center(),
                        radius: rect.size() / 2.0,
                        fill,
                        stroke: Stroke::new(1.0_f32, ink),
                    }));
                }
                ShapeKind::Arrow => {
                    let shaft_top = rect.center().y - rect.height() * 0.22;
                    let shaft_bottom = rect.center().y + rect.height() * 0.22;
                    let neck_x = rect.right() - rect.width() * 0.28;
                    let shaft = Rect::from_min_max(
                        Pos2::new(rect.left(), shaft_top),
                        Pos2::new(neck_x, shaft_bottom),
                    );
                    painter.rect_filled(shaft, 0.0, fill);
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            Pos2::new(neck_x, rect.top()),
                            Pos2::new(rect.right(), rect.center().y),
                            Pos2::new(neck_x, rect.bottom()),
                        ],
                        fill,
                        Stroke::NONE,
                    ));
                    painter.add(egui::Shape::Path(
                        egui::epaint::PathShape::closed_line(
                            vec![
                                Pos2::new(rect.left(), shaft_top),
                                Pos2::new(neck_x, shaft_top),
                                Pos2::new(neck_x, rect.top()),
                                Pos2::new(rect.right(), rect.center().y),
                                Pos2::new(neck_x, rect.bottom()),
                                Pos2::new(neck_x, shaft_bottom),
                                Pos2::new(rect.left(), shaft_bottom),
                            ],
                            Stroke::new(1.0_f32, ink),
                        ),
                    ));
                }
            }
        }
        InlineElement::Table {
            cells, style, header_row, total_row, first_column, last_column,
            banded_rows, banded_columns, border_width_pt, border_color,
            cell_width_pt, row_height_pt, column_widths_pt, row_heights_pt, merged_cells, cell_formats, ..
        } => {
            let rows = cells.len().max(1);
            let cols = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
            let scale = 96.0 / 72.0 * zoom;
            let mut widths: Vec<f32> = (0..cols).map(|col| column_widths_pt.get(col).copied().unwrap_or(*cell_width_pt).clamp(30.0, 600.0) * scale).collect();
            let mut heights: Vec<f32> = (0..rows).map(|row| row_heights_pt.get(row).copied().unwrap_or(*row_height_pt).clamp(16.0, 180.0) * scale).collect();
            let responsive_x = (rect.width() / widths.iter().sum::<f32>().max(1.0)).min(1.0);
            let responsive_y = (rect.height() / heights.iter().sum::<f32>().max(1.0)).min(1.0);
            for width in &mut widths { *width *= responsive_x; }
            for height in &mut heights { *height *= responsive_y; }
            painter.rect_filled(rect, 0.0, Color32::WHITE);
            for row in 0..rows {
                for col in 0..cols {
                    let merged = merged_cells.iter().find(|merged| {
                        row >= merged.row && row < merged.row + merged.row_span
                            && col >= merged.column && col < merged.column + merged.column_span
                    });
                    if merged.is_some_and(|merged| merged.row != row || merged.column != col) { continue; }
                    let row_span = merged.map_or(1, |merged| merged.row_span);
                    let column_span = merged.map_or(1, |merged| merged.column_span);
                    let left = rect.left() + widths.iter().take(col).sum::<f32>();
                    let top = rect.top() + heights.iter().take(row).sum::<f32>();
                    let cell = Rect::from_min_size(
                        Pos2::new(left, top),
                        Vec2::new(widths.iter().skip(col).take(column_span).sum(), heights.iter().skip(row).take(row_span).sum()),
                    );
                    let is_header = *header_row && row == 0;
                    let is_total = *total_row && row + 1 == rows;
                    let is_first = *first_column && col == 0;
                    let is_last = *last_column && col + 1 == cols;
                    let fill = if *style == TableStyle::Plain {
                        None
                    } else if (is_header || is_first) && *style == TableStyle::Accent {
                        Some(ink)
                    } else if is_total {
                        Some(Color32::from_rgb(226, 236, 249))
                    } else if is_header || is_first || is_last {
                        Some(Color32::from_rgb(226, 236, 249))
                    } else if *banded_rows && row % 2 == 1 {
                        Some(Color32::from_rgb(239, 244, 251))
                    } else if *banded_columns && col % 2 == 1 {
                        Some(Color32::from_rgb(239, 244, 251))
                    } else {
                        None
                    };
                    let fill = cell_formats.get(row).and_then(|row| row.get(col))
                        .and_then(|format| format.background)
                        .map(|rgb| Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                        .or(fill);
                    if let Some(fill) = fill {
                        painter.rect_filled(cell, 0.0, fill);
                    }
                    if *border_width_pt > 0.0 {
                        let sides = cell_formats.get(row).and_then(|row| row.get(col))
                            .and_then(|format| format.borders).unwrap_or([true; 4]);
                        let stroke = Stroke::new(
                            border_width_pt.clamp(0.0, 6.0) * 96.0 / 72.0 * zoom,
                            Color32::from_rgb(border_color[0], border_color[1], border_color[2]),
                        );
                        if sides[0] { painter.line_segment([cell.left_top(), cell.right_top()], stroke); }
                        if sides[1] { painter.line_segment([cell.left_bottom(), cell.right_bottom()], stroke); }
                        if sides[2] { painter.line_segment([cell.left_top(), cell.left_bottom()], stroke); }
                        if sides[3] { painter.line_segment([cell.right_top(), cell.right_bottom()], stroke); }
                    }
                }
            }
        }
        InlineElement::Chart {
            title,
            labels,
            values,
            kind,
            colors,
        } => {
            painter.text(
                Pos2::new(rect.center().x, rect.top() + 8.0 * zoom),
                egui::Align2::CENTER_TOP,
                title,
                FontId::proportional(12.0 * zoom),
                Color32::from_gray(35),
            );
            let chart = Rect::from_min_max(Pos2::new(rect.left() + 20.0 * zoom, rect.top() + 30.0 * zoom), Pos2::new(rect.right() - 8.0 * zoom, rect.bottom() - 20.0 * zoom));
            let max_value = values.iter().copied().map(f32::abs).fold(0.0, f32::max).max(f32::EPSILON);
            match kind {
                ChartKind::Column | ChartKind::Bar => {
                    let count = values.len().max(1);
                    let slot = if *kind == ChartKind::Column { chart.width() / count as f32 } else { chart.height() / count as f32 };
                    for (index, value) in values.iter().enumerate() {
                        let (bar, label_pos, align) = if *kind == ChartKind::Column {
                            let h = value.abs() / max_value * chart.height();
                            (Rect::from_min_max(Pos2::new(chart.left() + index as f32 * slot + slot * 0.2, chart.bottom() - h), Pos2::new(chart.left() + (index as f32 + 1.0) * slot - slot * 0.2, chart.bottom())), Pos2::new(chart.left() + (index as f32 + 0.5) * slot, chart.bottom() + 2.0 * zoom), egui::Align2::CENTER_TOP)
                        } else {
                            let w = value.abs() / max_value * chart.width();
                            (Rect::from_min_max(Pos2::new(chart.left(), chart.top() + index as f32 * slot + slot * 0.2), Pos2::new(chart.left() + w, chart.top() + (index as f32 + 1.0) * slot - slot * 0.2)), Pos2::new(chart.left() + w + 3.0 * zoom, chart.top() + (index as f32 + 0.5) * slot), egui::Align2::LEFT_CENTER)
                        };
                        painter.rect_filled(bar, 2.0, chart_color(colors, index, ink));
                        if let Some(label) = labels.get(index) { painter.text(label_pos, align, label, FontId::proportional(9.0 * zoom), Color32::DARK_GRAY); }
                    }
                }
                ChartKind::Line => {
                    let points: Vec<Pos2> = values.iter().enumerate().map(|(i, value)| Pos2::new(chart.left() + (i as f32 + 0.5) * chart.width() / values.len().max(1) as f32, chart.bottom() - value.abs() / max_value * chart.height())).collect();
                    for (i, pair) in points.windows(2).enumerate() { painter.line_segment([pair[0], pair[1]], Stroke::new(2.0 * zoom, chart_color(colors, i, ink))); }
                    for (i, point) in points.iter().enumerate() { let color = chart_color(colors, i, ink); painter.circle_filled(*point, 3.0 * zoom, color); if let Some(label) = labels.get(i) { painter.text(Pos2::new(point.x, chart.bottom() + 2.0 * zoom), egui::Align2::CENTER_TOP, label, FontId::proportional(9.0 * zoom), color); } }
                }
                ChartKind::Pie => {
                    let total: f32 = values.iter().map(|v| v.abs()).sum::<f32>().max(f32::EPSILON);
                    let center = chart.center(); let radius = chart.height().min(chart.width()) * 0.42;
                    let mut angle = -std::f32::consts::FRAC_PI_2;
                    for (i, value) in values.iter().enumerate() { let next = angle + std::f32::consts::TAU * value.abs() / total; let mut vertices = vec![center]; for step in 0..=16 { let a = angle + (next-angle) * step as f32 / 16.0; vertices.push(Pos2::new(center.x + radius*a.cos(), center.y + radius*a.sin())); } painter.add(egui::Shape::convex_polygon(vertices, chart_color(colors, i, ink), Stroke::new(1.0_f32, Color32::WHITE))); angle = next; }
                    let legend_x = center.x + radius + 7.0 * zoom;
                    let legend_y = rect.top() + 29.0 * zoom;
                    let shown = values.len().min(7);
                    let row_height = (rect.height() - 34.0 * zoom) / (shown + usize::from(values.len() > shown)).max(1) as f32;
                    for (index, value) in values.iter().take(shown).enumerate() {
                        let y = legend_y + index as f32 * row_height;
                        let color = chart_color(colors, index, ink);
                        painter.rect_filled(
                            Rect::from_min_size(Pos2::new(legend_x, y + 1.0 * zoom), Vec2::splat(8.0 * zoom)),
                            1.0,
                            color,
                        );
                        let label = labels.get(index).map_or("", String::as_str);
                        painter.text(
                            Pos2::new(legend_x + 12.0 * zoom, y),
                            egui::Align2::LEFT_TOP,
                            format!("{label}: {value}"),
                            FontId::proportional(8.5 * zoom),
                            Color32::from_gray(45),
                        );
                    }
                    if values.len() > shown {
                        painter.text(
                            Pos2::new(legend_x + 12.0 * zoom, legend_y + shown as f32 * row_height),
                            egui::Align2::LEFT_TOP,
                            format!("+{} more", values.len() - shown),
                            FontId::proportional(8.0 * zoom),
                            Color32::DARK_GRAY,
                        );
                    }
                }
            }
        }
        InlineElement::SmartArt { title, items, layout } => {
            painter.text(
                Pos2::new(rect.center().x, rect.top() + 4.0 * zoom),
                egui::Align2::CENTER_TOP,
                title,
                FontId::proportional(11.0 * zoom),
                Color32::DARK_GRAY,
            );
            let row_height = 28.0 * zoom;
            let gap = 6.0 * zoom;
            let top = rect.top() + 22.0 * zoom;
            let left = rect.left() + 10.0 * zoom;
            let item_width = (rect.width() - 20.0 * zoom).max(20.0);
            let center = rect.center();
            let mut cycle_items = Vec::with_capacity(items.len());
            for (index, label) in items.iter().enumerate() {
                let item = match layout {
                    DiagramLayout::VerticalProcess => Rect::from_min_size(Pos2::new(left, top + index as f32 * (row_height + gap)), Vec2::new(item_width, row_height)),
                    DiagramLayout::HorizontalProcess => {
                        let width = (rect.width() - 20.0 * zoom - gap * (items.len().saturating_sub(1)) as f32) / items.len().max(1) as f32;
                        Rect::from_min_size(Pos2::new(rect.left() + 10.0 * zoom + index as f32 * (width + gap), rect.top() + 40.0 * zoom), Vec2::new(width.max(25.0), row_height))
                    }
                    DiagramLayout::Cycle => {
                        let angle = -std::f32::consts::FRAC_PI_2 + index as f32 * std::f32::consts::TAU / items.len().max(1) as f32;
                        Rect::from_center_size(Pos2::new(center.x + angle.cos() * rect.width() * 0.30, center.y + 12.0 * zoom + angle.sin() * rect.height() * 0.28), Vec2::new((rect.width() * 0.30).min(100.0 * zoom).max(48.0 * zoom), row_height))
                    }
                };
                if *layout == DiagramLayout::Cycle {
                    cycle_items.push(item);
                }
                painter.rect_filled(item, 4.0, Color32::from_rgb(226, 236, 249));
                painter.rect_stroke(
                    item,
                    4.0,
                    Stroke::new(1.0_f32, ink),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    item.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(10.0 * zoom),
                    Color32::from_gray(35),
                );
                if *layout == DiagramLayout::VerticalProcess && index + 1 < items.len() {
                    let from = Pos2::new(item.center().x, item.bottom());
                    let to = Pos2::new(item.center().x, item.bottom() + gap);
                    painter.line_segment([from, to], Stroke::new(1.5_f32, ink));
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            Pos2::new(to.x - 3.5 * zoom, to.y - 3.0 * zoom),
                            Pos2::new(to.x + 3.5 * zoom, to.y - 3.0 * zoom),
                            to,
                        ],
                        ink,
                        Stroke::NONE,
                    ));
                } else if *layout == DiagramLayout::HorizontalProcess && index + 1 < items.len() {
                    let from = Pos2::new(item.right(), item.center().y);
                    let to = Pos2::new(from.x + gap, from.y);
                    painter.line_segment([from, to], Stroke::new(1.5_f32, ink));
                    painter.add(egui::Shape::convex_polygon(vec![Pos2::new(to.x - 3.0 * zoom, to.y - 3.0 * zoom), Pos2::new(to.x - 3.0 * zoom, to.y + 3.0 * zoom), to], ink, Stroke::NONE));
                }
            }
            if *layout == DiagramLayout::Cycle && cycle_items.len() > 1 {
                for index in 0..cycle_items.len() {
                    let from = cycle_items[index];
                    let to = cycle_items[(index + 1) % cycle_items.len()];
                    let direction = to.center() - from.center();
                    let length = direction.length().max(1.0);
                    let unit = direction / length;
                    let edge_distance = |node: Rect, ray: Vec2| {
                        let half = node.size() * 0.5;
                        (half.x / ray.x.abs().max(0.001))
                            .min(half.y / ray.y.abs().max(0.001))
                    };
                    let start = from.center() + unit * (edge_distance(from, unit) + 1.5 * zoom);
                    let end = to.center() - unit * (edge_distance(to, unit) - 4.0 * zoom);
                    let normal = Vec2::new(-unit.y, unit.x);
                    let bend = (length * 0.18).min(28.0 * zoom);
                    let control_a = start + unit * (length * 0.32) + normal * bend;
                    let control_b = end - unit * (length * 0.32) + normal * bend;
                    let mut points = Vec::with_capacity(17);
                    for step in 0..=16 {
                        let t = step as f32 / 16.0;
                        let u = 1.0 - t;
                        let point = start.to_vec2() * (u * u * u)
                            + control_a.to_vec2() * (3.0 * u * u * t)
                            + control_b.to_vec2() * (3.0 * u * t * t)
                            + end.to_vec2() * (t * t * t);
                        points.push(Pos2::new(point.x, point.y));
                    }
                    painter.add(egui::Shape::line(points.clone(), Stroke::new(1.8 * zoom, ink)));
                    if let Some(tip) = points.last().copied() {
                        let tangent = (tip - points[points.len() - 2]).normalized();
                        let back = tip - tangent * (8.0 * zoom);
                        let wing = Vec2::new(-tangent.y, tangent.x) * (4.0 * zoom);
                        painter.add(egui::Shape::convex_polygon(
                            vec![tip, back + wing, back - wing],
                            ink,
                            Stroke::NONE,
                        ));
                    }
                }
                // Paint the nodes after the connectors so arrow strokes stay outside.
                for (item, label) in cycle_items.iter().zip(items) {
                    painter.rect_filled(*item, 4.0, Color32::from_rgb(226, 236, 249));
                    painter.rect_stroke(*item, 4.0, Stroke::new(1.0_f32, ink), egui::StrokeKind::Inside);
                    painter.text(item.center(), egui::Align2::CENTER_CENTER, label, FontId::proportional(10.0 * zoom), Color32::from_gray(35));
                }
            }
        }
        InlineElement::Equation { .. } => {
            let position = Pos2::new(
                rect.left() + 4.0 * zoom,
                rect.center().y - galley.size().y / 2.0,
            );
            painter.galley(position, Arc::new(galley.clone()), ink);
        }
        InlineElement::Icon { kind } => match kind {
            IconKind::Star => {
                let size = rect.width().min(rect.height());
                let points: Vec<Pos2> = (0..10)
                    .map(|index| {
                        let angle = -std::f32::consts::FRAC_PI_2
                            + index as f32 * std::f32::consts::PI / 5.0;
                        let radius = if index % 2 == 0 {
                            size * 0.48
                        } else {
                            size * 0.21
                        };
                        rect.center() + Vec2::angled(angle) * radius
                    })
                    .collect();
                let fill = Color32::from_rgb(245, 190, 45);
                let mut mesh = egui::Mesh::default();
                mesh.colored_vertex(rect.center(), fill);
                for point in &points {
                    mesh.colored_vertex(*point, fill);
                }
                for index in 0..points.len() as u32 {
                    mesh.add_triangle(0, 1 + index, 1 + (index + 1) % points.len() as u32);
                }
                painter.add(egui::Shape::mesh(mesh));
                painter.add(egui::Shape::Path(
                    egui::epaint::PathShape::closed_line(
                        points,
                        Stroke::new(1.0_f32, Color32::from_rgb(180, 125, 25)),
                    ),
                ));
            }
            IconKind::Check => {
                painter.line_segment(
                    [
                        Pos2::new(rect.left() + rect.width() * 0.15, rect.center().y),
                        Pos2::new(
                            rect.left() + rect.width() * 0.42,
                            rect.bottom() - rect.height() * 0.15,
                        ),
                    ],
                    Stroke::new(3.0 * zoom, Color32::from_rgb(35, 150, 90)),
                );
                painter.line_segment(
                    [
                        Pos2::new(
                            rect.left() + rect.width() * 0.42,
                            rect.bottom() - rect.height() * 0.15,
                        ),
                        Pos2::new(
                            rect.right() - rect.width() * 0.1,
                            rect.top() + rect.height() * 0.12,
                        ),
                    ],
                    Stroke::new(3.0 * zoom, Color32::from_rgb(35, 150, 90)),
                );
            }
            IconKind::Heart => {
                let red = Color32::from_rgb(205, 55, 75);
                let radius = rect.width().min(rect.height()) * 0.24;
                painter.circle_filled(
                    Pos2::new(
                        rect.center().x - radius * 0.65,
                        rect.center().y - radius * 0.3,
                    ),
                    radius,
                    red,
                );
                painter.circle_filled(
                    Pos2::new(
                        rect.center().x + radius * 0.65,
                        rect.center().y - radius * 0.3,
                    ),
                    radius,
                    red,
                );
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        Pos2::new(
                            rect.left() + rect.width() * 0.12,
                            rect.center().y - radius * 0.1,
                        ),
                        Pos2::new(
                            rect.right() - rect.width() * 0.12,
                            rect.center().y - radius * 0.1,
                        ),
                        Pos2::new(rect.center().x, rect.bottom() - rect.height() * 0.08),
                    ],
                    red,
                    Stroke::NONE,
                ));
            }
        },
        InlineElement::TextBox { text } => {
            painter.rect_filled(rect, 3.0, Color32::WHITE);
            painter.rect_stroke(
                rect,
                3.0,
                Stroke::new(1.0_f32, ink),
                egui::StrokeKind::Inside,
            );
            painter.with_clip_rect(rect.shrink(1.0)).text(
                rect.shrink(8.0 * zoom).left_top(),
                egui::Align2::LEFT_TOP,
                text,
                FontId::proportional(11.0 * zoom),
                Color32::from_gray(35),
            );
        }
    }
}

fn build_layout(ui: &mut egui::Ui, document: &Document, zoom: f32) -> Layout {
    let page_layout = document.page_layout;
    let (page_width_pt, page_height_pt) = page_layout.dimensions_pt();
    let points_to_pixels = 96.0 / 72.0 * zoom;
    let width = page_width_pt * points_to_pixels;
    let height = page_height_pt * points_to_pixels;
    let margin_top = page_layout.margin_top * points_to_pixels;
    let margin_bottom = page_layout.margin_bottom * points_to_pixels;
    let margin_left = page_layout.margin_left * points_to_pixels;
    let margin_right = page_layout.margin_right * points_to_pixels;
    let columns = page_layout.columns.clamp(1, 3);
    let column_gap = if columns > 1 {
        24.0 * points_to_pixels
    } else {
        0.0
    };
    let column_width = (width - margin_left - margin_right - column_gap * (columns - 1) as f32)
        .max(40.0)
        / columns as f32;
    ui.fonts(|fonts| {
        let mut glyphs = Vec::new();
        let mut lines: Vec<Line> = Vec::new();
        let mut page = 0;
        let mut column = 0;
        let mut y = margin_top;

        for (paragraph_index, paragraph) in document.paragraphs.iter().enumerate() {
            if paragraph.break_before == BreakBefore::Page {
                page += 1;
                column = 0;
                y = margin_top;
            } else if paragraph.break_before == BreakBefore::Section {
                // A section boundary starts a fresh page and resets section flow.
                page += 1;
                column = 0;
                y = margin_top;
            }
            let paragraph_start = document.global_position(paragraph_index, 0);
            let marker = document.list_marker(paragraph_index);
            let indent = paragraph.indent as f32 * 28.0 * zoom;
            let first_style = paragraph
                .chars
                .first()
                .map(|c| c.style)
                .unwrap_or_else(|| document.style_at(paragraph_start));
            let marker_galley = marker.as_ref().map(|text| {
                fonts.layout_no_wrap(text.clone(), font_id(first_style, zoom), Color32::BLACK)
            });
            let marker_width = marker_galley
                .as_ref()
                .map(|galley| galley.size().x + 14.0 * zoom)
                .unwrap_or(0.0);
            let available = (column_width - indent - marker_width).max(40.0);
            let space_before = paragraph.space_before.max(0.0) * 96.0 / 72.0 * zoom;
            if y + space_before > height - margin_bottom && y > margin_top + 1.0 {
                advance_flow_column(&mut page, &mut column, &mut y, columns, margin_top);
            }
            y += space_before;

            let mut items = Vec::new();
            for (local, styled) in paragraph.chars.iter().enumerate() {
                let id = font_id(styled.style, zoom);
                let element = styled.element.clone();
                let display = match (&element, styled.ch) {
                    (Some(InlineElement::Equation { text }), _) => text.clone(),
                    (Some(_), _) => String::new(),
                    (None, '\t') => "    ".to_string(),
                    (None, ch) => ch.to_string(),
                };
                let link_color = Color32::from_rgb(35, 93, 171);
                let galley = fonts.layout_no_wrap(
                    display,
                    id.clone(),
                    if styled.hyperlink.is_some() {
                        link_color
                    } else {
                        color32(styled.style.color)
                    },
                );
                let width = if styled.ch == '\t' {
                    galley.size().x.max(24.0 * zoom)
                } else {
                    galley.size().x
                };
                let base_height =
                    (styled.style.size * 96.0 / 72.0 * zoom * 1.18).max(galley.size().y);
                let (mut width, mut height) = element
                    .as_ref()
                    .map(|element| inline_element_size(element, &galley, zoom))
                    .unwrap_or((width, base_height));
                if element.is_some() && width > available {
                    let fit = (available / width).max(0.05);
                    width *= fit;
                    height *= fit;
                }
                items.push(Item {
                    position: paragraph_start + local,
                    ch: styled.ch,
                    style: styled.style,
                    galley,
                    width,
                    height,
                    hyperlink: styled.hyperlink.clone(),
                    element,
                    change: styled.change,
                });
            }

            let mut token_lines: Vec<Vec<Item>> = vec![Vec::new()];
            let mut token: Vec<Item> = Vec::new();
            let mut tokens: Vec<Vec<Item>> = Vec::new();
            for item in items {
                let whitespace = item.ch == ' ' || item.ch == '\t';
                if whitespace {
                    if !token.is_empty() {
                        tokens.push(std::mem::take(&mut token));
                    }
                    tokens.push(vec![item]);
                } else {
                    token.push(item);
                }
            }
            if !token.is_empty() {
                tokens.push(token);
            }

            let mut line_width = 0.0;
            for mut token in tokens {
                let token_width: f32 = token.iter().map(|item| item.width).sum();
                if token_width <= available {
                    if line_width + token_width > available
                        && !token_lines.last().is_none_or(Vec::is_empty)
                    {
                        token_lines.push(Vec::new());
                        line_width = 0.0;
                    }
                    line_width += token_width;
                    token_lines.last_mut().unwrap().extend(token);
                } else {
                    for item in token.drain(..) {
                        if line_width + item.width > available
                            && !token_lines.last().is_none_or(Vec::is_empty)
                        {
                            token_lines.push(Vec::new());
                            line_width = 0.0;
                        }
                        line_width += item.width;
                        token_lines.last_mut().unwrap().push(item);
                    }
                }
            }

            let line_count = token_lines.len();
            for (line_number, mut line_items) in token_lines.into_iter().enumerate() {
                let line_height = line_items
                    .iter()
                    .map(|item| item.height)
                    .fold(first_style.size * 96.0 / 72.0 * zoom * 1.18, f32::max)
                    * paragraph.line_spacing.max(0.7);
                if y + line_height > height - margin_bottom && y > margin_top + 1.0 {
                    advance_flow_column(&mut page, &mut column, &mut y, columns, margin_top);
                }
                let mut content_width: f32 = line_items.iter().map(|item| item.width).sum();
                if paragraph.align == Align::Justify && line_number + 1 < line_count {
                    let space_count = line_items
                        .iter()
                        .enumerate()
                        .filter(|(index, item)| {
                            index + 1 < line_items.len() && (item.ch == ' ' || item.ch == '\t')
                        })
                        .count();
                    if space_count > 0 {
                        let extra_space = (available - content_width).max(0.0) / space_count as f32;
                        let interior_count = line_items.len().saturating_sub(1);
                        for item in line_items.iter_mut().take(interior_count) {
                            if item.ch == ' ' || item.ch == '\t' {
                                item.width += extra_space;
                            }
                        }
                        content_width = line_items.iter().map(|item| item.width).sum();
                    }
                }
                let trailing = line_items
                    .last()
                    .filter(|item| item.ch == ' ' || item.ch == '\t')
                    .map(|item| item.width)
                    .unwrap_or(0.0);
                let visible_width = content_width - trailing;
                let offset = match paragraph.align {
                    Align::Left | Align::Justify => 0.0,
                    Align::Center => (available - visible_width).max(0.0) / 2.0,
                    Align::Right => (available - visible_width).max(0.0),
                };
                let column_left = margin_left + column as f32 * (column_width + column_gap);
                let left = column_left + indent + marker_width + offset;
                let start = line_items
                    .first()
                    .map(|item| item.position)
                    .unwrap_or(paragraph_start);
                let end = line_items
                    .last()
                    .map(|item| item.position + 1)
                    .unwrap_or(paragraph_start);
                let line_index = lines.len();
                lines.push(Line {
                    page,
                    y,
                    height: line_height,
                    left,
                    right: left + content_width,
                    start,
                    end,
                });
                if let Some(galley) = marker_galley.clone() {
                    let marker_rect = Rect::from_min_size(
                        Pos2::new(
                            column_left + indent,
                            y + (line_height - galley.size().y) / 2.0,
                        ),
                        galley.size(),
                    );
                    glyphs.push(Glyph {
                        position: usize::MAX,
                        rect: marker_rect,
                        galley,
                        color: color32(first_style.color),
                        highlight: None,
                        underline: false,
                        strikethrough: false,
                        page,
                        line: line_index,
                        hyperlink: None,
                        element: None,
                        commented: false,
                    });
                }
                let mut x = left;
                for item in line_items {
                    let is_element = item.element.is_some();
                    let item_height = if is_element {
                        item.height
                    } else {
                        item.galley.size().y
                    };
                    let rect = Rect::from_min_size(
                        Pos2::new(x, y + (line_height - item_height) / 2.0),
                        Vec2::new(item.width, item_height),
                    );
                    glyphs.push(Glyph {
                        position: item.position,
                        rect,
                        color: if item.hyperlink.is_some() {
                            Color32::from_rgb(35, 93, 171)
                        } else if item.change == Some(ChangeMark::Inserted) {
                            Color32::from_rgb(20, 130, 75)
                        } else if item.change == Some(ChangeMark::Deleted) {
                            Color32::from_rgb(190, 45, 45)
                        } else {
                            color32(item.style.color)
                        },
                        highlight: item.style.highlight.map(color32),
                        galley: item.galley,
                        underline: item.style.underline || item.hyperlink.is_some() || item.change == Some(ChangeMark::Inserted),
                        strikethrough: item.style.strikethrough || item.change == Some(ChangeMark::Deleted),
                        page,
                        line: line_index,
                        hyperlink: item.hyperlink,
                        element: item.element,
                        commented: document.comments.iter().any(|comment| !comment.resolved && item.position >= comment.start && item.position < comment.end),
                    });
                    x += item.width;
                }
                y += line_height;
            }
            y += paragraph.space_after.max(0.0) * 96.0 / 72.0 * zoom;
        }
        Layout {
            glyphs,
            lines,
            pages: page + 1,
            width,
            height,
            margin_top,
            margin_bottom,
            margin_left,
            margin_right,
            columns,
            column_width,
            column_gap,
        }
    })
}

fn advance_flow_column(
    page: &mut usize,
    column: &mut u8,
    y: &mut f32,
    columns: u8,
    margin_top: f32,
) {
    *column += 1;
    if *column >= columns {
        *column = 0;
        *page += 1;
    }
    *y = margin_top;
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    document: &Document,
    caret: usize,
    anchor: Option<usize>,
    zoom: f32,
    cursor_move: Option<CursorMove>,
    texture_cache: &mut HashMap<u64, (egui::TextureHandle, Arc<Vec<u8>>)>,
    request_focus: bool,
    scroll_to_caret: bool,
    misspellings: &[(usize, usize)],
    proofing_language: crate::proofing::Language,
    selected_block: Option<usize>,
    selected_table_cell: Option<(usize, usize)>,
    table_cell_anchor: Option<(usize, usize)>,
) -> EditorResult {
    // Keep the whole page inside the central panel: shrink the effective zoom
    // when the window is narrower than the selected page zoom.
    let (page_width_pt, _) = document.page_layout.dimensions_pt();
    let page_width_px = page_width_pt * 96.0 / 72.0 * zoom;
    let available_width = (ui.available_width() - 40.0).max(160.0);
    let zoom = if page_width_px > available_width {
        (zoom * available_width / page_width_px).max(0.15)
    } else {
        zoom
    };
    let layout = build_layout(ui, document, zoom);
    let mut actions = Vec::new();
    let selection = ordered(anchor.unwrap_or(caret), caret);
    let move_target = cursor_move.map(|direction| match direction {
        CursorMove::Left if selection.0 != selection.1 => selection.0,
        CursorMove::Left => caret.saturating_sub(1),
        CursorMove::Right if selection.0 != selection.1 => selection.1,
        CursorMove::Right => (caret + 1).min(document.len()),
        CursorMove::Up => layout.vertical(caret, false),
        CursorMove::Down => layout.vertical(caret, true),
    });
    if let Some(position) = move_target {
        actions.push(EditorAction::Selection {
            caret: position,
            anchor: None,
        });
    }
    let selection = move_target.map_or(selection, |position| (position, position));
    let has_selection = selection.0 != selection.1;
    let mut focused = false;
    let mut caret_screen_rect = None;
    let mut focused_page_rect = None;

    egui::ScrollArea::both()
        .id_salt("document-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(22.0);
            for page in 0..layout.pages {
                let page_container_width = ui.available_width().max(layout.width);
                ui.allocate_ui_with_layout(
                    Vec2::new(page_container_width, layout.height),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        let (rect, response) = ui.allocate_exact_size(
                            Vec2::new(layout.width, layout.height),
                            Sense::click_and_drag(),
                        );
                        let table_cell_focused = layout.glyphs.iter().filter(|glyph| glyph.page == page).any(|glyph| {
                            let Some(InlineElement::Table { cells, .. }) = &glyph.element else { return false };
                            let columns = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
                            (0..cells.len().max(1)).any(|row| {
                                (0..columns).any(|column| {
                                    ui.memory(|memory| memory.has_focus(egui::Id::new(("document-table-cell", glyph.position, row, column))))
                                })
                            })
                        });
                        let moved_here = move_target
                            .is_some_and(|position| layout.page_for_position(position) == page);
                        let should_focus = moved_here
                            || (request_focus
                                && !table_cell_focused
                                && layout.page_for_position(move_target.unwrap_or(caret)) == page);
                        if should_focus {
                            response.request_focus();
                        }
                        if response.has_focus() {
                            ui.memory_mut(|memory| {
                                memory.set_focus_lock_filter(
                                    response.id,
                                    egui::EventFilter {
                                        horizontal_arrows: true,
                                        vertical_arrows: true,
                                        ..Default::default()
                                    },
                                );
                            });
                        }
                        if response.has_focus() || should_focus {
                            focused = true;
                            focused_page_rect = Some(rect);
                        }
                        let painter = ui.painter_at(rect);
                        painter.rect_filled(
                            rect.translate(Vec2::new(0.0, 5.0)),
                            2.0,
                            Color32::from_black_alpha(20),
                        );
                        painter.rect_filled(rect, 1.0, Color32::WHITE);
                        painter.rect_stroke(
                            rect,
                            1.0,
                            Stroke::new(1.0_f32, Color32::from_gray(218)),
                            egui::StrokeKind::Outside,
                        );
                        let origin = rect.min;
                        let page_text_font = FontId::proportional(11.0 * zoom);
                        let page_text_color = Color32::from_gray(95);
                        if !document.header.is_empty() {
                            painter.text(
                                Pos2::new(origin.x + layout.margin_left, origin.y + 32.0 * zoom),
                                egui::Align2::LEFT_CENTER,
                                &document.header,
                                page_text_font.clone(),
                                page_text_color,
                            );
                        }
                        if !document.footer.is_empty() {
                            painter.text(
                                Pos2::new(
                                    origin.x + layout.margin_left,
                                    origin.y + layout.height - 34.0 * zoom,
                                ),
                                egui::Align2::LEFT_CENTER,
                                &document.footer,
                                page_text_font.clone(),
                                page_text_color,
                            );
                        }
                        if document.page_numbers {
                            painter.text(
                                Pos2::new(
                                    origin.x + layout.width - layout.margin_right,
                                    origin.y + layout.height - 34.0 * zoom,
                                ),
                                egui::Align2::RIGHT_CENTER,
                                format!("Page {}", page + 1),
                                page_text_font,
                                page_text_color,
                            );
                        }
                        if layout.columns > 1 {
                            let column_area_height =
                                layout.height - layout.margin_top - layout.margin_bottom;
                            for column in 1..layout.columns {
                                let x = layout.margin_left
                                    + column as f32 * layout.column_width
                                    + (column as f32 - 0.5) * layout.column_gap;
                                painter.line_segment(
                                    [
                                        Pos2::new(origin.x + x, origin.y + layout.margin_top),
                                        Pos2::new(
                                            origin.x + x,
                                            origin.y + layout.margin_top + column_area_height,
                                        ),
                                    ],
                                    Stroke::new(1.0_f32, Color32::from_gray(232)),
                                );
                            }
                        }

                        for glyph in layout.glyphs.iter().filter(|glyph| glyph.page == page) {
                            if let Some(highlight) = glyph.highlight {
                                let line = &layout.lines[glyph.line];
                                painter.rect_filled(
                                    Rect::from_min_max(
                                        Pos2::new(
                                            origin.x + glyph.rect.left(),
                                            origin.y + line.y + 2.0,
                                        ),
                                        Pos2::new(
                                            origin.x + glyph.rect.right(),
                                            origin.y + line.y + line.height - 2.0,
                                        ),
                                    ),
                                    0.0,
                                    highlight,
                                );
                            }
                        }
                        if has_selection {
                            for glyph in layout.glyphs.iter().filter(|glyph| {
                                glyph.page == page
                                    && glyph.position != usize::MAX
                                    && glyph.position >= selection.0
                                    && glyph.position < selection.1
                            }) {
                                let line = &layout.lines[glyph.line];
                                painter.rect_filled(
                                    Rect::from_min_max(
                                        Pos2::new(origin.x + glyph.rect.left(), origin.y + line.y),
                                        Pos2::new(
                                            origin.x + glyph.rect.right(),
                                            origin.y + line.y + line.height,
                                        ),
                                    ),
                                    0.0,
                                    Color32::from_rgba_unmultiplied(45, 110, 210, 55),
                                );
                            }
                            for line in layout.lines.iter().filter(|line| line.page == page) {
                                if line.end >= selection.0 && line.end < selection.1 {
                                    painter.rect_filled(
                                        Rect::from_min_size(
                                            Pos2::new(origin.x + line.right, origin.y + line.y),
                                            Vec2::new(7.0 * zoom, line.height),
                                        ),
                                        0.0,
                                        Color32::from_rgba_unmultiplied(45, 110, 210, 55),
                                    );
                                }
                            }
                        }
                        for glyph in layout.glyphs.iter().filter(|glyph| glyph.page == page) {
                            let screen_rect = glyph.rect.translate(origin.to_vec2());
                            if let Some(element) = &glyph.element {
                                paint_inline_element(
                                    &painter,
                                    screen_rect,
                                    element,
                                    &glyph.galley,
                                    zoom,
                                    texture_cache,
                                    ui.ctx(),
                                );
                                if let InlineElement::Table {
                                    cells,
                                    style,
                                    header_row,
                                    first_column,
                                    cell_width_pt,
                                    row_height_pt,
                                    column_widths_pt,
                                    row_heights_pt,
                                    merged_cells,
                                    cell_formats,
                                    ..
                                } = element
                                {
                                    let row_count = cells.len().max(1);
                                    let column_count = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
                                    let table_scale = 96.0 / 72.0 * zoom;
                                    let mut col_widths: Vec<f32> = (0..column_count).map(|column| {
                                        column_widths_pt.get(column).copied().unwrap_or(*cell_width_pt).clamp(30.0, 600.0) * table_scale
                                    }).collect();
                                    let mut row_heights: Vec<f32> = (0..row_count).map(|row| {
                                        row_heights_pt.get(row).copied().unwrap_or(*row_height_pt).clamp(16.0, 180.0) * table_scale
                                    }).collect();
                                    let responsive_x = (screen_rect.width() / col_widths.iter().sum::<f32>().max(1.0)).min(1.0);
                                    let responsive_y = (screen_rect.height() / row_heights.iter().sum::<f32>().max(1.0)).min(1.0);
                                    for width in &mut col_widths { *width *= responsive_x; }
                                    for height in &mut row_heights { *height *= responsive_y; }
                                    for row in 0..row_count {
                                        let row_top = screen_rect.top() + row_heights.iter().take(row).sum::<f32>();
                                        for column in 0..column_count {
                                            let merged = merged_cells.iter().find(|merged| {
                                                row >= merged.row && row < merged.row + merged.row_span
                                                    && column >= merged.column && column < merged.column + merged.column_span
                                            });
                                            if merged.is_some_and(|merged| merged.row != row || merged.column != column) { continue; }
                                            let row_span = merged.map_or(1, |merged| merged.row_span);
                                            let column_span = merged.map_or(1, |merged| merged.column_span);
                                            let column_left = screen_rect.left() + col_widths.iter().take(column).sum::<f32>();
                                            let cell = Rect::from_min_size(
                                                Pos2::new(column_left, row_top),
                                                Vec2::new(col_widths.iter().skip(column).take(column_span).sum(), row_heights.iter().skip(row).take(row_span).sum()),
                                            );
                                            if selected_block == Some(glyph.position) {
                                                if let Some((anchor_row, anchor_column)) = table_cell_anchor {
                                                    if row >= anchor_row.min(selected_table_cell.map_or(anchor_row, |cell| cell.0))
                                                        && row <= anchor_row.max(selected_table_cell.map_or(anchor_row, |cell| cell.0))
                                                        && column >= anchor_column.min(selected_table_cell.map_or(anchor_column, |cell| cell.1))
                                                        && column <= anchor_column.max(selected_table_cell.map_or(anchor_column, |cell| cell.1))
                                                    {
                                                        painter.rect_filled(cell.shrink(1.0 * zoom), 0.0, Color32::from_rgba_unmultiplied(35, 93, 171, 34));
                                                        painter.rect_stroke(cell, 0.0, Stroke::new(1.2 * zoom, Color32::from_rgb(35, 93, 171)), egui::StrokeKind::Inside);
                                                    }
                                                }
                                            }
                                            let mut value = cells
                                                .get(row)
                                                .and_then(|row| row.get(column))
                                                .cloned()
                                                .unwrap_or_default();
                                            let cell_format = cell_formats.get(row).and_then(|row| row.get(column)).cloned().unwrap_or_default();
                                            if let Some(highlight) = cell_format.highlight {
                                                painter.rect_filled(
                                                    cell.shrink(3.0 * zoom),
                                                    0.0,
                                                    Color32::from_rgb(highlight[0], highlight[1], highlight[2]),
                                                );
                                            }
                                            let text_color = cell_format.text_color
                                                .map(|rgb| Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                                .unwrap_or_else(|| if *style == TableStyle::Accent
                                                && ((*header_row && row == 0) || (*first_column && column == 0))
                                            {
                                                Color32::WHITE
                                            } else {
                                                ui.visuals().text_color()
                                            });
                                            let font_style = TextStyle {
                                                font: cell_format.font,
                                                size: cell_format.font_size,
                                                bold: cell_format.bold,
                                                italic: cell_format.italic,
                                                underline: cell_format.underline,
                                                strikethrough: cell_format.strikethrough,
                                                color: cell_format.text_color.unwrap_or([34, 40, 49]),
                                                highlight: cell_format.highlight,
                                            };
                                            let horizontal_align = match cell_format.alignment {
                                                crate::document::TableCellAlignment::Left => egui::Align::LEFT,
                                                crate::document::TableCellAlignment::Center => egui::Align::Center,
                                                crate::document::TableCellAlignment::Right => egui::Align::RIGHT,
                                            };
                                            let line_count = value.lines().count().max(1);
                                            let text_height = (cell_format.font_size.clamp(7.0, 40.0) * 1.45 * zoom
                                                * cell_format.line_spacing.clamp(1.0, 2.0) * line_count as f32)
                                                .min((cell.height() - 6.0 * zoom).max(12.0));
                                            let indent = cell_format.indent.min(8) as f32 * 14.0 * zoom;
                                            let before = cell_format.space_before.clamp(0.0, 24.0) * zoom;
                                            let after = cell_format.space_after.clamp(0.0, 24.0) * zoom;
                                            let text_top = match cell_format.vertical_alignment {
                                                crate::document::TableCellVerticalAlignment::Top => cell.top() + 3.0 * zoom + before,
                                                crate::document::TableCellVerticalAlignment::Center => cell.center().y - (text_height + before + after) * 0.5 + before,
                                                crate::document::TableCellVerticalAlignment::Bottom => cell.bottom() - text_height - 3.0 * zoom - after,
                                            };
                                            let text_rect = Rect::from_min_size(
                                                Pos2::new(cell.left() + 3.0 * zoom + indent, text_top),
                                                Vec2::new((cell.width() - 6.0 * zoom - indent).max(12.0), text_height.max(12.0)),
                                            );
                                            let cell_id = egui::Id::new(("document-table-cell", glyph.position, row, column));
                                            let tab_pressed = ui.memory(|memory| memory.has_focus(cell_id))
                                                && !ui.memory(|memory| memory.any_popup_open())
                                                && ui.input(|input| input.key_pressed(egui::Key::Tab));
                                            if tab_pressed {
                                                let reverse = ui.input(|input| input.modifiers.shift);
                                                ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
                                                let (next_row, next_column) = if reverse {
                                                    if column > 0 { (row, column - 1) }
                                                    else if row > 0 { (row - 1, column_count - 1) }
                                                    else { (0, 0) }
                                                } else if column + 1 < column_count {
                                                    (row, column + 1)
                                                } else {
                                                    (row + 1, 0)
                                                };
                                                if !reverse && next_row >= row_count {
                                                    actions.push(EditorAction::AddTableRowForTab(glyph.position));
                                                }
                                                ui.ctx().data_mut(|data| data.insert_temp(
                                                    egui::Id::new("table-tab-focus"),
                                                    (glyph.position, next_row, next_column),
                                                ));
                                            }
                                            let pending_focus = ui.ctx().data(|data| {
                                                data.get_temp::<(usize, usize, usize)>(egui::Id::new("table-tab-focus"))
                                                    == Some((glyph.position, row, column))
                                            });
                                            let response = ui.put(
                                                text_rect,
                                                egui::TextEdit::multiline(&mut value)
                                                    .desired_rows(line_count)
                                                    .id(cell_id)
                                                    .frame(false)
                                                    .desired_width((cell.width() - 6.0 * zoom).max(12.0))
                                                    .font(font_id(font_style, zoom))
                                                    .horizontal_align(horizontal_align)
                                                    .text_color(text_color),
                                            );
                                            if cell_format.underline || cell_format.strikethrough {
                                                let paint = ui.painter();
                                                let line_height = cell_format.font_size.clamp(7.0, 40.0) * zoom
                                                    * cell_format.line_spacing.clamp(1.0, 2.0) * 1.2;
                                                for (line_index, line) in value.lines().enumerate() {
                                                    if line.is_empty() { continue; }
                                                    let galley = paint.layout_no_wrap(line.to_owned(), font_id(font_style, zoom), text_color);
                                                    let width = galley.size().x.min(text_rect.width());
                                                    let left = match horizontal_align {
                                                        egui::Align::Center => text_rect.center().x - width * 0.5,
                                                        egui::Align::RIGHT => text_rect.right() - width,
                                                        _ => text_rect.left(),
                                                    };
                                                    let top = text_rect.top() + line_index as f32 * line_height;
                                                    if cell_format.strikethrough {
                                                        let y = top + line_height * 0.52;
                                                        paint.line_segment([Pos2::new(left, y), Pos2::new(left + width, y)], Stroke::new(1.0 * zoom, text_color));
                                                    }
                                                    if cell_format.underline {
                                                        let y = top + line_height * 0.9;
                                                        paint.line_segment([Pos2::new(left, y), Pos2::new(left + width, y)], Stroke::new(1.0 * zoom, text_color));
                                                    }
                                                }
                                            }
                                            if pending_focus {
                                                response.request_focus();
                                                ui.ctx().data_mut(|data| data.remove::<(usize, usize, usize)>(egui::Id::new("table-tab-focus")));
                                            }
                                            if response.gained_focus() || response.clicked() {
                                                actions.push(EditorAction::SelectTableCell {
                                                    position: glyph.position,
                                                    row,
                                                    column,
                                                    extend: ui.input(|input| input.modifiers.shift),
                                                });
                                            }
                                            if response.changed() {
                                                actions.push(EditorAction::EditTableCell {
                                                    position: glyph.position,
                                                    row,
                                                    column,
                                                    value,
                                                });
                                            }
                                        }
                                    }
                                    for column in 0..column_count.saturating_sub(1) {
                                        let edge_x = screen_rect.left() + col_widths.iter().take(column + 1).sum::<f32>();
                                        let edge = Rect::from_min_max(
                                            Pos2::new(edge_x - 4.0 * zoom, screen_rect.top()),
                                            Pos2::new(edge_x + 4.0 * zoom, screen_rect.bottom()),
                                        );
                                        let resize = ui.interact(edge, egui::Id::new(("table-column-edge", glyph.position, column)), egui::Sense::drag())
                                            .on_hover_cursor(egui::CursorIcon::ResizeColumn)
                                            .on_hover_text("Drag to resize this column");
                                        if resize.hovered() || resize.dragged() {
                                            painter.line_segment([Pos2::new(edge_x, screen_rect.top()), Pos2::new(edge_x, screen_rect.bottom())], Stroke::new(2.0 * zoom, Color32::from_rgb(35, 93, 171)));
                                        }
                                        let base_id = egui::Id::new(("table-column-base", glyph.position, column));
                                        let base_width = column_widths_pt.get(column).copied().unwrap_or(*cell_width_pt);
                                        if resize.drag_started() {
                                            if let Some(pointer) = resize.interact_pointer_pos() {
                                                ui.ctx().data_mut(|data| data.insert_temp(base_id, (base_width, pointer.x)));
                                            }
                                            actions.push(EditorAction::StartTableResize(glyph.position));
                                        }
                                        if resize.dragged() {
                                            let (base, start_x) = ui.ctx().data(|data| data.get_temp::<(f32, f32)>(base_id)).unwrap_or((base_width, 0.0));
                                            let pointer_x = resize.interact_pointer_pos().map_or(start_x, |pointer| pointer.x);
                                            actions.push(EditorAction::ResizeTableColumn {
                                                position: glyph.position,
                                                column,
                                                width_pt: (base + (pointer_x - start_x) / (table_scale * responsive_x)).clamp(30.0, 600.0),
                                            });
                                        }
                                    }
                                    for row in 0..row_count.saturating_sub(1) {
                                        let edge_y = screen_rect.top() + row_heights.iter().take(row + 1).sum::<f32>();
                                        let edge = Rect::from_min_max(
                                            Pos2::new(screen_rect.left(), edge_y - 4.0 * zoom),
                                            Pos2::new(screen_rect.right(), edge_y + 4.0 * zoom),
                                        );
                                        let resize = ui.interact(edge, egui::Id::new(("table-row-edge", glyph.position, row)), egui::Sense::drag())
                                            .on_hover_cursor(egui::CursorIcon::ResizeRow)
                                            .on_hover_text("Drag to resize this row");
                                        if resize.hovered() || resize.dragged() {
                                            painter.line_segment([Pos2::new(screen_rect.left(), edge_y), Pos2::new(screen_rect.right(), edge_y)], Stroke::new(2.0 * zoom, Color32::from_rgb(35, 93, 171)));
                                        }
                                        let base_id = egui::Id::new(("table-row-base", glyph.position, row));
                                        let base_height = row_heights_pt.get(row).copied().unwrap_or(*row_height_pt);
                                        if resize.drag_started() {
                                            if let Some(pointer) = resize.interact_pointer_pos() {
                                                ui.ctx().data_mut(|data| data.insert_temp(base_id, (base_height, pointer.y)));
                                            }
                                            actions.push(EditorAction::StartTableResize(glyph.position));
                                        }
                                        if resize.dragged() {
                                            let (base, start_y) = ui.ctx().data(|data| data.get_temp::<(f32, f32)>(base_id)).unwrap_or((base_height, 0.0));
                                            let pointer_y = resize.interact_pointer_pos().map_or(start_y, |pointer| pointer.y);
                                            actions.push(EditorAction::ResizeTableRow {
                                                position: glyph.position,
                                                row,
                                                height_pt: (base + (pointer_y - start_y) / (table_scale * responsive_y)).clamp(16.0, 180.0),
                                            });
                                        }
                                    }
                                    let handle_rect = Rect::from_min_size(
                                        Pos2::new(screen_rect.right() - 4.0 * zoom, screen_rect.bottom() - 4.0 * zoom),
                                        Vec2::splat(12.0 * zoom),
                                    );
                                    let handle = ui.interact(
                                        handle_rect,
                                        egui::Id::new(("table-resize-handle", glyph.position)),
                                        egui::Sense::drag(),
                                    ).on_hover_text("Drag to resize table");
                                    if selected_block == Some(glyph.position) || handle.hovered() || handle.dragged() {
                                        painter.rect_filled(handle_rect, 2.0 * zoom, Color32::from_rgb(35, 93, 171));
                                        painter.rect_stroke(handle_rect, 2.0 * zoom, Stroke::new(1.0_f32, Color32::WHITE), egui::StrokeKind::Inside);
                                    }
                                    let scale = 96.0 / 72.0 * zoom;
                                    let base_id = egui::Id::new(("table-resize-base", glyph.position));
                                    if handle.drag_started() {
                                        if let Some(pointer) = handle.interact_pointer_pos() {
                                            ui.ctx().data_mut(|data| data.insert_temp(base_id, (*cell_width_pt, *row_height_pt, pointer)));
                                        }
                                        actions.push(EditorAction::StartTableResize(glyph.position));
                                    }
                                    if handle.dragged() {
                                        let (base_width, base_height, start) = ui.ctx().data(|data| data.get_temp::<(f32, f32, Pos2)>(base_id))
                                            .unwrap_or((*cell_width_pt, *row_height_pt, Pos2::ZERO));
                                        let pointer = handle.interact_pointer_pos().unwrap_or(start);
                                        actions.push(EditorAction::ResizeTable {
                                            position: glyph.position,
                                            cell_width_pt: (base_width + (pointer.x - start.x) / (scale * column_count as f32)).clamp(30.0, 600.0),
                                            row_height_pt: (base_height + (pointer.y - start.y) / (scale * row_count as f32)).clamp(16.0, 180.0),
                                        });
                                    }
                                    if selected_block == Some(glyph.position) {
                                        let move_rect = Rect::from_min_size(
                                            Pos2::new(screen_rect.left() - 13.0 * zoom, screen_rect.top() - 13.0 * zoom),
                                            Vec2::splat(16.0 * zoom),
                                        );
                                        let mover = ui.interact(
                                            move_rect,
                                            egui::Id::new(("table-move-handle", glyph.position)),
                                            egui::Sense::click_and_drag(),
                                        ).on_hover_text("Click to insert a row above; drag to move the table");
                                        painter.rect_filled(move_rect, 3.0 * zoom, Color32::from_rgb(35, 93, 171));
                                        let center = move_rect.center();
                                        let ink = Stroke::new(1.2 * zoom, Color32::WHITE);
                                        painter.line_segment([Pos2::new(center.x, move_rect.top() + 3.0 * zoom), Pos2::new(center.x, move_rect.bottom() - 3.0 * zoom)], ink);
                                        painter.line_segment([Pos2::new(move_rect.left() + 3.0 * zoom, center.y), Pos2::new(move_rect.right() - 3.0 * zoom, center.y)], ink);
                                        if mover.clicked() {
                                            actions.push(EditorAction::InsertTableRow { position: glyph.position, row: 0 });
                                        }
                                        if mover.drag_stopped() {
                                            if let Some(pointer) = mover.interact_pointer_pos() {
                                                let target = layout.position_at(page, pointer - origin).min(document.len());
                                                actions.push(EditorAction::MoveTable { position: glyph.position, target });
                                            }
                                        }
                                    }
                                }
                            } else {
                                painter.galley(
                                    origin + glyph.rect.min.to_vec2(),
                                    glyph.galley.clone(),
                                    glyph.color,
                                );
                            }
                            if glyph.commented {
                                let y = origin.y + glyph.rect.bottom() - 2.5 * zoom;
                                painter.line_segment(
                                    [Pos2::new(origin.x + glyph.rect.left(), y), Pos2::new(origin.x + glyph.rect.right(), y)],
                                    Stroke::new(2.0 * zoom, Color32::from_rgb(224, 145, 35)),
                                );
                            }
                            if glyph.element.is_none() && (glyph.underline || glyph.strikethrough)
                            {
                                let underline_y = origin.y + glyph.rect.bottom() - 1.5 * zoom;
                                let strike_y = origin.y + glyph.rect.center().y;
                                if glyph.underline {
                                    painter.line_segment(
                                        [
                                            Pos2::new(origin.x + glyph.rect.left(), underline_y),
                                            Pos2::new(origin.x + glyph.rect.right(), underline_y),
                                        ],
                                        Stroke::new(1.0 * zoom, glyph.color),
                                    );
                                }
                                if glyph.strikethrough {
                                    painter.line_segment(
                                        [
                                            Pos2::new(origin.x + glyph.rect.left(), strike_y),
                                            Pos2::new(origin.x + glyph.rect.right(), strike_y),
                                        ],
                                        Stroke::new(1.0 * zoom, glyph.color),
                                    );
                                }
                            }
                            if glyph.element.is_none() && misspellings.iter().any(|(start, end)| {
                                glyph.position >= *start && glyph.position < *end
                            }) {
                                let y = origin.y + glyph.rect.bottom() - 1.0 * zoom;
                                let x1 = origin.x + glyph.rect.left();
                                let x2 = origin.x + glyph.rect.right();
                                painter.line_segment(
                                    [Pos2::new(x1, y), Pos2::new(x2, y)],
                                    Stroke::new(1.5 * zoom, Color32::from_rgb(220, 35, 45)),
                                );
                            }
                        }

                        let mut paragraph_start: usize = 0;
                        for paragraph in &document.paragraphs {
                            if let Some(change) = paragraph.break_change {
                                let position = paragraph_start.saturating_sub(1);
                                if paragraph_start > 0 && layout.page_for_position(position) == page {
                                    let marker = layout.caret_rect(position).translate(origin.to_vec2());
                                    let color = if change == ChangeMark::Inserted {
                                        Color32::from_rgb(20, 130, 75)
                                    } else {
                                        Color32::from_rgb(190, 45, 45)
                                    };
                                    painter.text(marker.min, egui::Align2::LEFT_TOP, "¶", FontId::proportional(10.0 * zoom), color);
                                    if change == ChangeMark::Deleted {
                                        painter.line_segment([marker.min, Pos2::new(marker.min.x + 8.0 * zoom, marker.min.y + 5.0 * zoom)], Stroke::new(1.0 * zoom, color));
                                    }
                                }
                            }
                            paragraph_start += paragraph.chars.len() + 1;
                        }
                        let display_caret = move_target.unwrap_or(caret);
                        let local_caret = layout.caret_rect(display_caret);
                        if local_caret.center().x.is_finite()
                            && layout.page_for_position(display_caret) == page
                        {
                            caret_screen_rect = Some(local_caret.translate(origin.to_vec2()));
                        }

                        if !has_selection && layout.page_for_position(display_caret) == page {
                            painter.rect_filled(
                                local_caret.translate(origin.to_vec2()),
                                0.0,
                                Color32::from_rgb(30, 80, 160),
                            );
                        }

                        if response.double_clicked() {
                            if let Some(pointer) = response.interact_pointer_pos() {
                                let local = pointer - origin;
                                let hit_element = layout.element_at(page, Pos2::new(local.x, local.y));
                                let is_table = hit_element.is_some_and(|position| matches!(document.inline_element_at(position), Some(InlineElement::Table { .. })));
                                if !is_table {
                                    let (start, end, element_position) = if let Some(position) = hit_element {
                                        (position, position + 1, Some(position))
                                    } else {
                                        let position = layout.position_at(page, local);
                                        let (start, end) = document.word_bounds(position);
                                        (start, end, None)
                                    };
                                    actions.push(EditorAction::Selection {
                                        caret: end,
                                        anchor: Some(start),
                                    });
                                    if let Some(position) = element_position {
                                        actions.push(EditorAction::EditInlineElement(position));
                                    }
                                    response.request_focus();
                                }
                            }
                        } else if response.drag_started() {
                            if let Some(pointer) = response.interact_pointer_pos() {
                                let position = layout.position_at(page, pointer - origin);
                                actions.push(EditorAction::Selection {
                                    caret: position,
                                    anchor: Some(position),
                                });
                                response.request_focus();
                            }
                        } else if response.dragged() {
                            if let Some(pointer) = response.interact_pointer_pos() {
                                let position = layout.position_at(page, pointer - origin);
                                actions.push(EditorAction::Selection {
                                    caret: position,
                                    anchor,
                                });
                                response.request_focus();
                            }
                        } else if response.clicked() {
                            if let Some(pointer) = response.interact_pointer_pos() {
                                let open_link = ui.input(|input| input.modifiers.command);
                                let link = if open_link {
                                    layout.hyperlink_at(
                                        page,
                                        Pos2::new(pointer.x - origin.x, pointer.y - origin.y),
                                    )
                                } else {
                                    None
                                };
                                if let Some(url) = link {
                                    actions.push(EditorAction::OpenLink(url));
                                } else if let Some(position) = layout.element_at(
                                    page,
                                    Pos2::new(pointer.x - origin.x, pointer.y - origin.y),
                                ) {
                                    if !matches!(document.inline_element_at(position), Some(InlineElement::Table { .. })) {
                                        // Select inline objects as a single document unit so the
                                        // Insert ribbon can edit or delete them after one click.
                                        actions.push(EditorAction::Selection {
                                            caret: position + 1,
                                            anchor: Some(position),
                                        });
                                        response.request_focus();
                                    }
                                } else {
                                    let position = layout.position_at(page, pointer - origin);
                                    let new_anchor = if ui.input(|input| input.modifiers.shift) {
                                        Some(anchor.unwrap_or(caret))
                                    } else {
                                        None
                                    };
                                    actions.push(EditorAction::Selection {
                                        caret: position,
                                        anchor: new_anchor,
                                    });
                                    response.request_focus();
                                }
                            }
                        }
                        if response.secondary_clicked() {
                            if let Some(pointer) = response.interact_pointer_pos() {
                                let position = layout.position_at(page, pointer - origin);
                                let bounds = crate::proofing::word_bounds(
                                    &document.plain_text(), position, proofing_language,
                                );
                                ui.ctx().data_mut(|data| {
                                    data.insert_temp(egui::Id::new("spellcheck-context-range"), bounds);
                                });
                            }
                        }
                        response.context_menu(|ui| {
                            ui.set_min_width(180.0);
                            let Some((start, end)) = ui.ctx().data(|data| {
                                data.get_temp::<(usize, usize)>(egui::Id::new("spellcheck-context-range"))
                            }) else { return; };
                            let plain_text = document.plain_text();
                            if start == end || !misspellings.iter().any(|range| *range == (start, end)) {
                                ui.label("No spelling issue here");
                                return;
                            }
                            let word: String = plain_text.chars().skip(start).take(end - start).collect();
                            ui.add(egui::Label::new(format!("Spelling: {word}")).wrap_mode(egui::TextWrapMode::Extend));
                            if ui.button("Ignore").clicked() {
                                actions.push(EditorAction::IgnoreMisspelling { start, end });
                                ui.close_menu();
                            }
                        });
                    },
                );
                ui.add_space(22.0);
            }
        });

    if focused && request_focus {
        if let Some(cursor_rect) = caret_screen_rect {
            let rect = focused_page_rect.unwrap_or(cursor_rect);
            ui.ctx().output_mut(|output| {
                output.ime = Some(egui::output::IMEOutput { rect, cursor_rect });
            });
        }
        let events = ui.input(|input| input.events.clone());
        for event in events {
            match event {
                egui::Event::Paste(text) => actions.push(EditorAction::Insert(text)),
                egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
                    actions.push(EditorAction::Insert(text));
                }
                egui::Event::Text(text) => {
                    if !text
                        .chars()
                        .any(|ch| ch == '\n' || ch == '\r' || ch.is_control())
                    {
                        actions.push(EditorAction::Insert(text));
                    }
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    handle_key(
                        ui.ctx(),
                        key,
                        modifiers,
                        document,
                        caret,
                        anchor,
                        &layout,
                        has_selection,
                        selection,
                        &mut actions,
                    );
                }
                _ => {}
            }
        }
    }

    if !actions.is_empty() || scroll_to_caret {
        if let Some(rect) = caret_screen_rect {
            ui.scroll_to_rect(rect.expand(30.0), Some(UiAlign::Center));
        }
    }

    EditorResult {
        actions,
        pages: layout.pages,
        current_page: layout.page_for_position(move_target.unwrap_or(caret)) + 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraph_spacing_and_justification_change_layout() {
        let context = egui::Context::default();
        context.set_fonts(crate::fonts::load_fonts());
        let _ = context.run(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                let mut document = Document::from_text("first\nsecond", TextStyle::default());
                document.paragraphs[0].space_after = 12.0;
                document.paragraphs[1].space_before = 6.0;
                let layout = build_layout(ui, &document, 1.0);
                let gap = layout.lines[1].y - layout.lines[0].y - layout.lines[0].height;
                assert!((gap - 24.0).abs() < 0.5);

                let mut document =
                    Document::from_text(&["word"; 20].join(" "), TextStyle::default());
                document.paragraphs[0].align = Align::Justify;
                let layout = build_layout(ui, &document, 1.0);
                assert!(layout.lines.len() > 1);
                assert!(
                    ((layout.lines[0].right - (layout.width - layout.margin_right)).abs()) < 1.0,
                    "the wrapped justified line should fill the text width"
                );
                assert!(
                    layout.lines.last().unwrap().right < layout.width - layout.margin_right - 1.0,
                    "the final line should remain naturally aligned"
                );
            });
        });
    }

    #[test]
    fn page_size_orientation_breaks_and_columns_affect_pagination() {
        let context = egui::Context::default();
        context.set_fonts(crate::fonts::load_fonts());
        let _ = context.run(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                let mut document = Document::from_text("first\nsecond", TextStyle::default());
                document.paragraphs[1].break_before = BreakBefore::Page;
                let layout = build_layout(ui, &document, 1.0);
                assert_eq!(layout.lines[0].page, 0);
                assert_eq!(layout.lines[1].page, 1);

                document.paragraphs[1].break_before = BreakBefore::Section;
                let section_layout = build_layout(ui, &document, 1.0);
                assert_eq!(section_layout.lines[1].page, 1);

                document.page_layout.size = crate::document::PageSize::Letter;
                document.page_layout.orientation = crate::document::PageOrientation::Landscape;
                document.page_layout.margin_left = 100.0;
                let landscape = build_layout(ui, &document, 1.0);
                assert!((landscape.width - 1056.0).abs() < 0.1);
                assert!((landscape.height - 816.0).abs() < 0.1);
                assert!((landscape.lines[0].left - 100.0 * 96.0 / 72.0).abs() < 0.1);

                let mut document =
                    Document::from_text(&vec!["word"; 1200].join(" "), TextStyle::default());
                document.page_layout.columns = 2;
                let layout = build_layout(ui, &document, 1.0);
                let first_page_columns: Vec<f32> = layout
                    .lines
                    .iter()
                    .filter(|line| line.page == 0)
                    .map(|line| line.left)
                    .fold(Vec::new(), |mut columns, left| {
                        if !columns.iter().any(|known| (known - left).abs() < 0.5) {
                            columns.push(left);
                        }
                        columns
                    });
                assert_eq!(first_page_columns.len(), 2);
                assert!(layout.lines.iter().any(|line| line.page > 0));
            });
        });
    }

    #[test]
    fn inline_elements_are_laid_out_at_their_full_requested_size() {
        let context = egui::Context::default();
        context.set_fonts(crate::fonts::load_fonts());
        let _ = context.run(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                let mut document = Document::from_text("before after", TextStyle::default());
                document.insert_element(
                    7,
                    InlineElement::Shape {
                        kind: ShapeKind::Rectangle,
                        fill: [10, 20, 30],
                        width_pt: 120.0,
                        height_pt: 56.0,
                    },
                    TextStyle::default(),
                );
                let layout = build_layout(ui, &document, 1.0);
                let glyph = layout
                    .glyphs
                    .iter()
                    .find(|glyph| glyph.position == 7)
                    .expect("shape glyph");
                let scale = 96.0 / 72.0;
                assert!((glyph.rect.width() - 120.0 * scale).abs() < 0.5);
                assert!((glyph.rect.height() - 56.0 * scale).abs() < 0.5);
                assert!(
                    layout.lines[0].height >= 56.0 * scale,
                    "the line should reserve the full element height"
                );
                let center = glyph.rect.center();
                assert_eq!(layout.element_at(0, center), Some(7));
                assert_eq!(layout.element_at(0, Pos2::new(1.0, 1.0)), None);
            });
        });
    }

    #[test]
    fn image_glyphs_are_painted_with_unit_uvs() {
        let context = egui::Context::default();
        context.set_fonts(crate::fonts::load_fonts());
        let mut document = Document::from_text("x", TextStyle::default());
        document.insert_element(
            1,
            InlineElement::Image {
                pixel_width: 2,
                pixel_height: 2,
                rgba: Arc::new([255, 0, 0, 255].repeat(4)),
                width_pt: 120.0,
                height_pt: 80.0,
            },
            TextStyle::default(),
        );
        let mut cache = HashMap::new();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0)));
        let full = context.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                show(ui, &document, 0, None, 1.0, None, &mut cache, false, false, &[], crate::proofing::Language::EnglishUs, None, None, None);
            });
        });
        let mut image_meshes = 0;
        for clipped in &full.shapes {
            let egui::Shape::Mesh(mesh) = &clipped.shape else {
                continue;
            };
            if mesh.texture_id == egui::TextureId::Managed(0) {
                continue;
            }
            image_meshes += 1;
            assert!(mesh.is_valid(), "the image mesh should be valid");
            for vertex in &mesh.vertices {
                assert!(
                    vertex.uv.x.is_finite()
                        && vertex.uv.y.is_finite()
                        && (0.0..=1.0).contains(&vertex.uv.x)
                        && (0.0..=1.0).contains(&vertex.uv.y),
                    "image UVs must stay inside the texture: {:?}",
                    vertex.uv
                );
            }
            for expected in [0.0_f32, 1.0_f32] {
                assert!(
                    mesh.vertices.iter().any(|vertex| (vertex.uv.x - expected).abs() < 1e-6),
                    "the image quad should span the full texture horizontally"
                );
                assert!(
                    mesh.vertices.iter().any(|vertex| (vertex.uv.y - expected).abs() < 1e-6),
                    "the image quad should span the full texture vertically"
                );
            }
        }
        assert_eq!(image_meshes, 1, "the image should paint one textured quad");
    }

    #[test]
    fn wide_inline_elements_shrink_to_fit_the_text_column() {
        let context = egui::Context::default();
        context.set_fonts(crate::fonts::load_fonts());
        let _ = context.run(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                let mut document = Document::from_text("a", TextStyle::default());
                document.insert_element(
                    1,
                    InlineElement::Shape {
                        kind: ShapeKind::Rectangle,
                        fill: [10, 20, 30],
                        width_pt: 1440.0,
                        height_pt: 720.0,
                    },
                    TextStyle::default(),
                );
                let layout = build_layout(ui, &document, 1.0);
                let glyph = layout
                    .glyphs
                    .iter()
                    .find(|glyph| glyph.position == 1)
                    .expect("shape glyph");
                let column_width =
                    layout.width - layout.margin_left - layout.margin_right;
                assert!(glyph.rect.width() <= column_width + 0.5);
                assert!((glyph.rect.width() / glyph.rect.height() - 2.0).abs() < 0.01);
            });
        });
    }

    #[test]
    fn a_break_before_the_first_paragraph_is_honoured() {
        let context = egui::Context::default();
        context.set_fonts(crate::fonts::load_fonts());
        let _ = context.run(Default::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                let mut document = Document::from_text("Content", TextStyle::default());
                document.paragraphs[0].break_before = BreakBefore::Page;
                let layout = build_layout(ui, &document, 1.0);
                assert_eq!(layout.lines[0].page, 1);
                assert_eq!(layout.pages, 2);
            });
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_key(
    ctx: &egui::Context,
    key: Key,
    modifiers: Modifiers,
    document: &Document,
    caret: usize,
    anchor: Option<usize>,
    layout: &Layout,
    has_selection: bool,
    selection: (usize, usize),
    actions: &mut Vec<EditorAction>,
) {
    let command = modifiers.command;
    let shift = modifiers.shift;
    let move_to = |position: usize, actions: &mut Vec<EditorAction>| {
        actions.push(EditorAction::Selection {
            caret: position,
            anchor: if shift {
                Some(anchor.unwrap_or(caret))
            } else {
                None
            },
        });
    };
    match key {
        Key::A if command => actions.push(EditorAction::SelectAll),
        Key::B if command => actions.push(EditorAction::ToggleBold),
        Key::I if command => actions.push(EditorAction::ToggleItalic),
        Key::U if command => actions.push(EditorAction::ToggleUnderline),
        Key::C if command => {
            if has_selection {
                ctx.copy_text(document.selected_text(selection.0, selection.1));
            }
        }
        Key::X if command => {
            if has_selection {
                ctx.copy_text(document.selected_text(selection.0, selection.1));
                actions.push(EditorAction::DeleteSelection);
            }
        }
        Key::ArrowLeft => {
            let position = if has_selection && !shift {
                selection.0
            } else if command {
                document.previous_word(caret)
            } else {
                caret.saturating_sub(1)
            };
            move_to(position, actions);
        }
        Key::ArrowRight => {
            let position = if has_selection && !shift {
                selection.1
            } else if command {
                document.next_word(caret)
            } else {
                (caret + 1).min(document.len())
            };
            move_to(position, actions);
        }
        Key::ArrowUp => move_to(layout.vertical(caret, false), actions),
        Key::ArrowDown => move_to(layout.vertical(caret, true), actions),
        Key::Home => move_to(layout.line_edge(caret, false), actions),
        Key::End => move_to(layout.line_edge(caret, true), actions),
        Key::Backspace => actions.push(EditorAction::Backspace),
        Key::Delete => actions.push(EditorAction::Delete),
        Key::Enter => actions.push(EditorAction::Insert("\n".to_string())),
        Key::Tab => actions.push(EditorAction::Insert("\t".to_string())),
        _ => {}
    }
}

use crate::document::{Align, BreakBefore, Document, TextStyle, ordered};
use eframe::egui::{
    self, Align as UiAlign, Color32, FontId, Galley, Key, Modifiers, Pos2, Rect, Sense, Stroke,
    Vec2,
};
use std::sync::Arc;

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
            if paragraph_index > 0 && paragraph.break_before != BreakBefore::None {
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
                let display = match styled.ch {
                    '\t' => "    ".to_string(),
                    ch => ch.to_string(),
                };
                let galley = fonts.layout_no_wrap(display, id.clone(), color32(styled.style.color));
                let width = if styled.ch == '\t' {
                    galley.size().x.max(24.0 * zoom)
                } else {
                    galley.size().x
                };
                let height = (styled.style.size * 96.0 / 72.0 * zoom * 1.18).max(galley.size().y);
                items.push(Item {
                    position: paragraph_start + local,
                    ch: styled.ch,
                    style: styled.style,
                    galley,
                    width,
                    height,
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
                    });
                }
                let mut x = left;
                for item in line_items {
                    let item_height = item.galley.size().y;
                    let rect = Rect::from_min_size(
                        Pos2::new(x, y + (line_height - item_height) / 2.0),
                        Vec2::new(item.width, item_height),
                    );
                    glyphs.push(Glyph {
                        position: item.position,
                        rect,
                        color: color32(item.style.color),
                        highlight: item.style.highlight.map(color32),
                        galley: item.galley,
                        underline: item.style.underline,
                        strikethrough: item.style.strikethrough,
                        page,
                        line: line_index,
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

pub fn show(
    ui: &mut egui::Ui,
    document: &Document,
    caret: usize,
    anchor: Option<usize>,
    zoom: f32,
    cursor_move: Option<CursorMove>,
) -> EditorResult {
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

    egui::ScrollArea::vertical()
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
                        let moved_here = move_target
                            .is_some_and(|position| layout.page_for_position(position) == page);
                        if moved_here {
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
                        focused |= response.has_focus() || moved_here;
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
                            let position = origin + glyph.rect.min.to_vec2();
                            painter.galley(position, glyph.galley.clone(), glyph.color);
                            if glyph.underline || glyph.strikethrough {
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
                                let position = layout.position_at(page, pointer - origin);
                                let (start, end) = document.word_bounds(position);
                                actions.push(EditorAction::Selection {
                                    caret: end,
                                    anchor: Some(start),
                                });
                                response.request_focus();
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
                    },
                );
                ui.add_space(22.0);
            }
        });

    if focused {
        let events = ui.input(|input| input.events.clone());
        for event in events {
            match event {
                egui::Event::Paste(text) => actions.push(EditorAction::Insert(text)),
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

    if !actions.is_empty() {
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

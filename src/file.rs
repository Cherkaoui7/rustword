use crate::document::{
    Align, BreakBefore, Document, FontFamily, PageOrientation, PageSize, Paragraph, TextStyle,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Serialize, Deserialize)]
struct NativeDocument {
    format: String,
    version: u32,
    document: Document,
}

pub fn load(path: &Path) -> Result<Document, String> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase();
    match extension.as_str() {
        "rwd" => {
            let data = fs::read_to_string(path).map_err(io_error)?;
            let native: NativeDocument = serde_json::from_str(&data)
                .map_err(|e| format!("This RustWord document is damaged or incompatible: {e}"))?;
            if native.format != "rustword" {
                return Err("This is not a RustWord document.".to_string());
            }
            let mut document = native.document;
            document.sanitize();
            Ok(document)
        }
        "rtf" => {
            let data = fs::read_to_string(path).map_err(io_error)?;
            let mut document = import_rtf(&data)?;
            document.sanitize();
            Ok(document)
        }
        "txt" | "md" => {
            let text = fs::read_to_string(path).map_err(io_error)?;
            Ok(Document::from_text(&text, TextStyle::default()))
        }
        _ => Err("Choose a .rwd, .rtf, .txt, or .md document.".to_string()),
    }
}

pub fn save(path: &Path, document: &Document) -> Result<(), String> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let data = match extension.as_str() {
        "rwd" => serde_json::to_string_pretty(&NativeDocument {
            format: "rustword".to_string(),
            version: 1,
            document: document.clone(),
        })
        .map_err(|e| e.to_string())?,
        "rtf" => export_rtf(document),
        "txt" | "md" => document.plain_text_with_markers(true),
        "html" | "htm" => export_html(document),
        _ => return Err("Use .rwd, .rtf, .txt, or .html when saving.".to_string()),
    };
    fs::write(path, data).map_err(io_error)
}

fn io_error(error: std::io::Error) -> String {
    format!("The file could not be accessed: {error}")
}

pub fn export_rtf(document: &Document) -> String {
    let mut colors: Vec<[u8; 3]> = Vec::new();
    for paragraph in &document.paragraphs {
        for c in &paragraph.chars {
            if !colors.contains(&c.style.color) {
                colors.push(c.style.color);
            }
            if let Some(highlight) = c.style.highlight {
                if !colors.contains(&highlight) {
                    colors.push(highlight);
                }
            }
        }
    }
    let color_index = |color: [u8; 3]| {
        colors
            .iter()
            .position(|candidate| *candidate == color)
            .map(|index| index + 1)
            .unwrap_or(0)
    };

    let mut out = String::from("{\\rtf1\\ansi\\deff0\n{\\fonttbl\n");
    for (index, font) in FontFamily::ALL.iter().enumerate() {
        out.push_str(&format!("{{\\f{index}\\fnil {} ;}}\n", font.name()));
    }
    out.push_str("}\n{\\colortbl ;\n");
    for color in &colors {
        out.push_str(&format!(
            "\\red{}\\green{}\\blue{};\n",
            color[0], color[1], color[2]
        ));
    }
    out.push_str("}\n\\viewkind4\\uc1\n");
    let layout = document.page_layout;
    let (page_width, page_height) = layout.dimensions_pt();
    out.push_str(&format!(
        "\\paperw{}\\paperh{}\\margl{}\\margr{}\\margt{}\\margb{}\\cols{}\n",
        (page_width * 20.0).round() as i32,
        (page_height * 20.0).round() as i32,
        (layout.margin_left * 20.0).round() as i32,
        (layout.margin_right * 20.0).round() as i32,
        (layout.margin_top * 20.0).round() as i32,
        (layout.margin_bottom * 20.0).round() as i32,
        layout.columns.clamp(1, 3),
    ));
    if !document.header.is_empty() {
        out.push_str("{\\header ");
        out.push_str(&rtf_escape(&document.header));
        out.push_str("}\n");
    }
    if !document.footer.is_empty() || document.page_numbers {
        out.push_str("{\\footer ");
        if !document.footer.is_empty() {
            out.push_str(&rtf_escape(&document.footer));
            if document.page_numbers {
                out.push_str("\\tab ");
            }
        }
        if document.page_numbers {
            out.push_str("{\\field{\\*\\fldinst PAGE}{\\fldrslt 1}}");
        }
        out.push_str("}\n");
    }

    for (index, paragraph) in document.paragraphs.iter().enumerate() {
        match paragraph.break_before {
            BreakBefore::None => {}
            BreakBefore::Page => out.push_str("\\page\n"),
            BreakBefore::Section => {
                out.push_str(&format!(
                    "\\sect\\sectd\\cols{}\\paperw{}\\paperh{}\\margl{}\\margr{}\\margt{}\\margb{}\n",
                    layout.columns.clamp(1, 3),
                    (page_width * 20.0).round() as i32,
                    (page_height * 20.0).round() as i32,
                    (layout.margin_left * 20.0).round() as i32,
                    (layout.margin_right * 20.0).round() as i32,
                    (layout.margin_top * 20.0).round() as i32,
                    (layout.margin_bottom * 20.0).round() as i32,
                ));
            }
        }
        out.push_str("\\pard");
        out.push_str(match paragraph.align {
            Align::Left => "\\ql",
            Align::Center => "\\qc",
            Align::Right => "\\qr",
            Align::Justify => "\\qj",
        });
        if paragraph.indent > 0 {
            out.push_str(&format!("\\li{}", paragraph.indent as i32 * 360));
        }
        out.push_str(&format!(
            "\\sb{}\\sa{}\\sl{}\\slmult1 ",
            (paragraph.space_before.max(0.0) * 20.0).round() as i32,
            (paragraph.space_after.max(0.0) * 20.0).round() as i32,
            (paragraph.line_spacing * 240.0).round() as i32,
        ));
        if let Some(marker) = document.list_marker(index) {
            out.push_str(&rtf_escape(&format!("{marker}\\tab ")));
        }
        if paragraph.chars.is_empty() {
            out.push_str("\\f0\\fs22");
        }
        for styled in &paragraph.chars {
            let style = styled.style;
            let font = FontFamily::ALL
                .iter()
                .position(|candidate| *candidate == style.font)
                .unwrap_or(0);
            out.push_str(&format!(
                "{{\\f{font}\\fs{}\\b{}\\i{}\\ul{}\\strike{}\\cf{}",
                (style.size * 2.0).round() as i32,
                u8::from(style.bold),
                u8::from(style.italic),
                u8::from(style.underline),
                u8::from(style.strikethrough),
                color_index(style.color)
            ));
            if let Some(highlight) = style.highlight {
                out.push_str(&format!("\\highlight{}", color_index(highlight)));
            }
            out.push(' ');
            out.push_str(&rtf_escape(&styled.ch.to_string()));
            out.push('}');
        }
        if index + 1 < document.paragraphs.len() {
            out.push_str("\\par\n");
        }
    }
    out.push('}');
    out
}

fn rtf_escape(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\t' => out.push_str("\\tab "),
            '\n' => out.push_str("\\line "),
            c if c.is_ascii() => out.push(c),
            c => {
                let mut encoded = [0u16; 2];
                for unit in c.encode_utf16(&mut encoded) {
                    let signed = *unit as i16;
                    out.push_str(&format!("\\u{signed}?"));
                }
            }
        }
    }
    out
}

#[derive(Clone)]
struct RtfState {
    style: TextStyle,
    skip: bool,
    destination: RtfDestination,
    unicode_fallback: usize,
    skip_fallback: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RtfDestination {
    Body,
    Header,
    Footer,
}

pub fn import_rtf(source: &str) -> Result<Document, String> {
    if !source.trim_start().starts_with("{\\rtf") {
        return Err("The RTF header is missing or invalid.".to_string());
    }
    let fonts = parse_fonts(source);
    let colors = parse_colors(source);
    let mut document = Document::default();
    document.paragraphs.clear();
    document.paragraphs.push(Paragraph::default());
    document.page_numbers = Regex::new(r"\\fldinst PAGE")
        .expect("valid regex")
        .is_match(source);

    let mut state = RtfState {
        style: TextStyle::default(),
        skip: false,
        destination: RtfDestination::Body,
        unicode_fallback: 1,
        skip_fallback: 0,
    };
    let mut stack: Vec<RtfState> = Vec::new();
    let chars: Vec<char> = source.chars().collect();
    let mut i = 0;
    let mut page_width_pt = None;
    let mut page_height_pt = None;

    while i < chars.len() {
        match chars[i] {
            '{' => {
                stack.push(state.clone());
                i += 1;
            }
            '}' => {
                if let Some(previous) = stack.pop() {
                    state = previous;
                }
                i += 1;
            }
            '\\' => {
                i += 1;
                if i >= chars.len() {
                    break;
                }
                if !chars[i].is_ascii_alphabetic() {
                    match chars[i] {
                        '\\' | '{' | '}' => append_char(&mut document, &mut state, chars[i]),
                        '~' => append_char(&mut document, &mut state, '\u{00a0}'),
                        '_' => append_char(&mut document, &mut state, '\u{2011}'),
                        '*' => state.skip = true,
                        '\'' => {
                            if i + 2 < chars.len() {
                                let hex: String = chars[i + 1..=i + 2].iter().collect();
                                if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                                    append_char(
                                        &mut document,
                                        &mut state,
                                        decode_windows_1252(byte),
                                    );
                                }
                                i += 2;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                    continue;
                }
                let start = i;
                while i < chars.len() && chars[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                let number_start = i;
                if i < chars.len() && chars[i] == '-' {
                    i += 1;
                }
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
                let number: String = chars[number_start..i].iter().collect();
                let value = number.parse::<i32>().ok();
                if i < chars.len() && chars[i] == ' ' {
                    i += 1;
                }

                match word.as_str() {
                    "header" | "headerl" | "headerr" => {
                        state.destination = RtfDestination::Header;
                        state.skip = false;
                    }
                    "footer" | "footerl" | "footerr" => {
                        state.destination = RtfDestination::Footer;
                        state.skip = false;
                    }
                    "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "object"
                    | "footnote" | "annotation" | "fldinst" | "fldrslt" => state.skip = true,
                    "uc" => state.unicode_fallback = value.unwrap_or(1).max(0) as usize,
                    "u" => {
                        if let Some(value) = value {
                            let code = value as i16 as u16 as u32;
                            if let Some(ch) = char::from_u32(code) {
                                append_char(&mut document, &mut state, ch);
                                state.skip_fallback = state.unicode_fallback;
                            }
                        }
                    }
                    "par" | "line" => {
                        if !state.skip {
                            match state.destination {
                                RtfDestination::Body => {
                                    document.paragraphs.push(Paragraph::default());
                                }
                                RtfDestination::Header => document.header.push('\n'),
                                RtfDestination::Footer => document.footer.push('\n'),
                            }
                        }
                    }
                    "page" => {
                        if let Some(paragraph) = document.paragraphs.last_mut() {
                            paragraph.break_before = BreakBefore::Page;
                        }
                    }
                    "sect" => {
                        if let Some(paragraph) = document.paragraphs.last_mut() {
                            paragraph.break_before = BreakBefore::Section;
                        }
                    }
                    "tab" => append_char(&mut document, &mut state, '\t'),
                    "emdash" => append_char(&mut document, &mut state, '—'),
                    "endash" => append_char(&mut document, &mut state, '–'),
                    "bullet" => append_char(&mut document, &mut state, '•'),
                    "lquote" => append_char(&mut document, &mut state, '‘'),
                    "rquote" => append_char(&mut document, &mut state, '’'),
                    "ldblquote" => append_char(&mut document, &mut state, '“'),
                    "rdblquote" => append_char(&mut document, &mut state, '”'),
                    "plain" => state.style = TextStyle::default(),
                    "b" => state.style.bold = value.unwrap_or(1) != 0,
                    "i" => state.style.italic = value.unwrap_or(1) != 0,
                    "ul" => state.style.underline = value.unwrap_or(1) != 0,
                    "ulnone" => state.style.underline = false,
                    "strike" => state.style.strikethrough = value.unwrap_or(1) != 0,
                    "fs" => {
                        if let Some(value) = value {
                            state.style.size = (value as f32 / 2.0).clamp(1.0, 512.0);
                        }
                    }
                    "f" => {
                        if let Some(value) = value {
                            state.style.font =
                                fonts.get(&value).copied().unwrap_or(FontFamily::SegoeUI);
                        }
                    }
                    "cf" => {
                        if let Some(color) = value.and_then(|v| colors.get(&(v as usize))) {
                            state.style.color = *color;
                        }
                    }
                    "highlight" => {
                        state.style.highlight =
                            value.and_then(|v| colors.get(&(v as usize))).copied();
                    }
                    "qc" => set_alignment(&mut document, Align::Center),
                    "qr" => set_alignment(&mut document, Align::Right),
                    "qj" => set_alignment(&mut document, Align::Justify),
                    "ql" => set_alignment(&mut document, Align::Left),
                    "pard" => {
                        if let Some(p) = document.paragraphs.last_mut() {
                            p.align = Align::Left;
                            p.indent = 0;
                            p.line_spacing = 1.25;
                            p.space_before = 0.0;
                            p.space_after = 0.0;
                        }
                    }
                    "li" => {
                        if let Some(p) = document.paragraphs.last_mut() {
                            p.indent = (value.unwrap_or(0).max(0) / 360).min(8) as u8;
                        }
                    }
                    "sl" => {
                        if let Some(p) = document.paragraphs.last_mut() {
                            if let Some(value) = value {
                                if value > 0 {
                                    p.line_spacing = value as f32 / 240.0;
                                }
                            }
                        }
                    }
                    "sb" | "sa" => {
                        if let Some(p) = document.paragraphs.last_mut() {
                            if let Some(value) = value {
                                let spacing = value.max(0) as f32 / 20.0;
                                if word == "sb" {
                                    p.space_before = spacing;
                                } else {
                                    p.space_after = spacing;
                                }
                            }
                        }
                    }
                    "paperw" => page_width_pt = value.map(|value| value as f32 / 20.0),
                    "paperh" => page_height_pt = value.map(|value| value as f32 / 20.0),
                    "margt" => {
                        if let Some(value) = value {
                            document.page_layout.margin_top = value.max(0) as f32 / 20.0;
                        }
                    }
                    "margb" => {
                        if let Some(value) = value {
                            document.page_layout.margin_bottom = value.max(0) as f32 / 20.0;
                        }
                    }
                    "margl" => {
                        if let Some(value) = value {
                            document.page_layout.margin_left = value.max(0) as f32 / 20.0;
                        }
                    }
                    "margr" => {
                        if let Some(value) = value {
                            document.page_layout.margin_right = value.max(0) as f32 / 20.0;
                        }
                    }
                    "cols" => {
                        if let Some(value) = value {
                            document.page_layout.columns = value.clamp(1, 3) as u8;
                        }
                    }
                    _ => {}
                }
            }
            '\r' | '\n' => i += 1,
            ch => {
                append_char(&mut document, &mut state, ch);
                i += 1;
            }
        }
    }
    if document.paragraphs.is_empty() {
        document.paragraphs.push(Paragraph::default());
    }
    if document.page_numbers {
        document.footer = document.footer.trim_end_matches('\t').to_string();
    }
    if let (Some(width), Some(height)) = (page_width_pt, page_height_pt) {
        let landscape = width > height;
        let (portrait_width, portrait_height) = if landscape {
            (height, width)
        } else {
            (width, height)
        };
        document.page_layout.size = [
            (PageSize::A4, 595.28, 841.89),
            (PageSize::Letter, 612.0, 792.0),
            (PageSize::Legal, 612.0, 1008.0),
        ]
        .into_iter()
        .find(|(_, preset_width, preset_height)| {
            (portrait_width - preset_width).abs() < 1.0
                && (portrait_height - preset_height).abs() < 1.0
        })
        .map(|(size, _, _)| size)
        .unwrap_or(PageSize::Custom {
            width_pt: portrait_width,
            height_pt: portrait_height,
        });
        document.page_layout.orientation = if landscape {
            PageOrientation::Landscape
        } else {
            PageOrientation::Portrait
        };
    }
    Ok(document)
}

fn append_char(document: &mut Document, state: &mut RtfState, ch: char) {
    if state.skip_fallback > 0 {
        state.skip_fallback -= 1;
    } else if !state.skip {
        match state.destination {
            RtfDestination::Body => document.push_styled_char(ch, state.style),
            RtfDestination::Header => document.header.push(ch),
            RtfDestination::Footer => document.footer.push(ch),
        }
    }
}

fn set_alignment(document: &mut Document, align: Align) {
    if let Some(paragraph) = document.paragraphs.last_mut() {
        paragraph.align = align;
    }
}

fn parse_fonts(source: &str) -> HashMap<i32, FontFamily> {
    let mut result = HashMap::new();
    let Some(section) = control_group(source, "fonttbl") else {
        return result;
    };
    let font_re = Regex::new(r"\{\\f(\d+)([^{}]*)\}").expect("valid regex");
    let control_re = Regex::new(r"\\[a-zA-Z]+-?\d* ?").expect("valid regex");
    for captures in font_re.captures_iter(section) {
        let Ok(index) = captures[1].parse::<i32>() else {
            continue;
        };
        let name = control_re.replace_all(&captures[2], "");
        result.insert(
            index,
            FontFamily::from_name(name.trim().trim_end_matches(';')),
        );
    }
    result
}

fn parse_colors(source: &str) -> HashMap<usize, [u8; 3]> {
    let mut result = HashMap::new();
    let Some(section) = control_group(source, "colortbl") else {
        return result;
    };
    let re = Regex::new(r"\\red(\d+)\\green(\d+)\\blue(\d+);").expect("valid regex");
    for (index, captures) in re.captures_iter(section).enumerate() {
        let parse = |at: usize| captures[at].parse::<u8>().unwrap_or(0);
        result.insert(index + 1, [parse(1), parse(2), parse(3)]);
    }
    result
}

fn control_group<'a>(source: &'a str, control: &str) -> Option<&'a str> {
    let at = source.find(&format!("\\{control}"))?;
    let start = source[..at].rfind('{')?;
    let bytes = source.as_bytes();
    let mut depth = 0;
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
        } else if bytes[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(&source[start..=i]);
            }
        }
        i += 1;
    }
    None
}

fn decode_windows_1252(byte: u8) -> char {
    const SPECIAL: [char; 32] = [
        '€', '\u{0081}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{008d}', 'Ž',
        '\u{008f}', '\u{0090}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ',
        '\u{009d}', 'ž', 'Ÿ',
    ];
    if (0x80..=0x9f).contains(&byte) {
        SPECIAL[(byte - 0x80) as usize]
    } else {
        char::from(byte)
    }
}

pub fn export_html(document: &Document) -> String {
    let (page_width, page_height) = document.page_layout.dimensions_pt();
    let mut body = String::new();
    for (index, paragraph) in document.paragraphs.iter().enumerate() {
        let align = match paragraph.align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "justify",
        };
        let break_before = match paragraph.break_before {
            BreakBefore::None => "",
            BreakBefore::Page | BreakBefore::Section => "break-before:page;",
        };
        body.push_str(&format!(
            "<p style=\"text-align:{align};margin-left:{}em;margin-top:{}pt;margin-bottom:{}pt;line-height:{};{}\">",
            paragraph.indent,
            paragraph.space_before.max(0.0),
            paragraph.space_after.max(0.0),
            paragraph.line_spacing,
            break_before,
        ));
        if let Some(marker) = document.list_marker(index) {
            body.push_str(&format!("{}&nbsp;&nbsp;", html_escape(&marker)));
        }
        if paragraph.chars.is_empty() {
            body.push_str("<br>");
        }
        for styled in &paragraph.chars {
            let s = styled.style;
            let color = format!("#{:02x}{:02x}{:02x}", s.color[0], s.color[1], s.color[2]);
            let background = s.highlight.map_or(String::new(), |c| {
                format!("background-color:#{:02x}{:02x}{:02x};", c[0], c[1], c[2])
            });
            let decoration = match (s.underline, s.strikethrough) {
                (true, true) => "underline line-through",
                (true, false) => "underline",
                (false, true) => "line-through",
                _ => "none",
            };
            body.push_str(&format!(
                "<span style=\"font-family:'{}';font-size:{}pt;font-weight:{};font-style:{};text-decoration:{};color:{};{}\">{}</span>",
                s.font.name(),
                s.size,
                if s.bold { "700" } else { "400" },
                if s.italic { "italic" } else { "normal" },
                decoration,
                color,
                background,
                html_escape(&styled.ch.to_string())
            ));
        }
        body.push_str("</p>\n");
    }
    let header = if document.header.is_empty() {
        String::new()
    } else {
        format!(
            "<header class=\"document-header\">{}</header>\n",
            html_escape(&document.header)
        )
    };
    let footer_text = html_escape(&document.footer);
    let page_number = if document.page_numbers {
        "<span class=\"page-number\">Page <span class=\"page-number-value\">1</span></span>"
    } else {
        ""
    };
    let footer = if !document.footer.is_empty() || document.page_numbers {
        format!(
            "<footer class=\"document-footer\"><span>{footer_text}</span>{page_number}</footer>\n"
        )
    } else {
        String::new()
    };
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n<title>RustWord Document</title>\n<style>@page{{size:{page_width}pt {page_height}pt;margin:{}pt {}pt {}pt {}pt}}body{{background:#eceff4;margin:0;padding:40px;font-family:'Segoe UI',sans-serif}}main{{box-sizing:border-box;display:block;width:{page_width}pt;min-height:{page_height}pt;margin:auto;background:white;padding:{}pt {}pt {}pt {}pt;column-count:{};column-gap:24pt;box-shadow:0 4px 24px #0002}}.document-header{{margin-bottom:28px;padding-bottom:8px;border-bottom:1px solid #d8dee8;color:#5a6573;font-size:10pt;column-span:all}}.document-footer{{display:flex;justify-content:space-between;margin-top:12pt;padding-top:12px;border-top:1px solid #d8dee8;color:#5a6573;font-size:10pt;column-span:all}}@media print{{body{{background:white;padding:0}}main{{box-shadow:none;margin:0}}.page-number-value{{font-size:0}}.page-number-value::after{{content:counter(page);font-size:10pt}}}}</style>\n</head>\n<body><main>\n{header}{body}{footer}</main></body>\n</html>\n",
        document.page_layout.margin_top,
        document.page_layout.margin_right,
        document.page_layout.margin_bottom,
        document.page_layout.margin_left,
        document.page_layout.margin_top,
        document.page_layout.margin_right,
        document.page_layout.margin_bottom,
        document.page_layout.margin_left,
        document.page_layout.columns.clamp(1, 3),
    )
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\t', "&emsp;")
        .replace('\n', "<br>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::ListStyle;

    #[test]
    fn rtf_round_trip_preserves_formatting_and_unicode() {
        let mut document = Document::from_text("Hello 世界\nCentered", TextStyle::default());
        document.apply_style(0, 5, |style| {
            style.bold = true;
            style.color = [200, 30, 40];
            style.highlight = Some([255, 240, 150]);
        });
        document.paragraphs[1].align = Align::Justify;
        document.paragraphs[1].line_spacing = 1.5;
        document.paragraphs[1].space_before = 6.0;
        document.paragraphs[1].space_after = 12.0;
        document.paragraphs[1].break_before = BreakBefore::Section;
        document.paragraphs[0].break_before = BreakBefore::Page;
        document.page_layout.size = PageSize::Letter;
        document.page_layout.orientation = PageOrientation::Landscape;
        document.page_layout.margin_top = 54.0;
        document.page_layout.margin_bottom = 54.0;
        document.page_layout.margin_left = 48.0;
        document.page_layout.margin_right = 48.0;
        document.page_layout.columns = 2;
        document.header = "RustWord".to_string();
        document.footer = "Confidential".to_string();
        document.page_numbers = true;
        let imported = import_rtf(&export_rtf(&document)).unwrap();
        assert_eq!(imported.plain_text(), document.plain_text());
        assert!(imported.paragraphs[0].chars[0].style.bold);
        assert_eq!(imported.paragraphs[0].chars[0].style.color, [200, 30, 40]);
        assert_eq!(imported.paragraphs[1].align, Align::Justify);
        assert_eq!(imported.paragraphs[1].line_spacing, 1.5);
        assert_eq!(imported.paragraphs[1].space_before, 6.0);
        assert_eq!(imported.paragraphs[1].space_after, 12.0);
        assert_eq!(imported.paragraphs[1].break_before, BreakBefore::Section);
        assert_eq!(imported.paragraphs[0].break_before, BreakBefore::Page);
        assert_eq!(imported.page_layout.size, PageSize::Letter);
        assert_eq!(imported.page_layout.orientation, PageOrientation::Landscape);
        assert_eq!(imported.page_layout.columns, 2);
        assert_eq!(imported.page_layout.margin_top, 54.0);
        assert_eq!(imported.page_layout.margin_left, 48.0);
        assert_eq!(imported.header, document.header);
        assert_eq!(imported.footer, document.footer);
        assert!(imported.page_numbers);
    }

    #[test]
    fn html_escapes_markup() {
        let document = Document::from_text("<safe> & sound", TextStyle::default());
        let html = export_html(&document);
        assert!(html.contains("&lt;"));
        assert!(html.contains("&gt;"));
        assert!(html.contains("&amp;"));
    }

    #[test]
    fn html_exports_headers_footers_and_page_numbers() {
        let mut document = Document::from_text("Page content", TextStyle::default());
        document.paragraphs[0].align = Align::Justify;
        document.paragraphs[0].line_spacing = 1.5;
        document.paragraphs[0].space_before = 4.0;
        document.paragraphs[0].space_after = 8.0;
        document.paragraphs[0].break_before = BreakBefore::Page;
        document.page_layout.size = PageSize::Legal;
        document.page_layout.orientation = PageOrientation::Landscape;
        document.page_layout.columns = 3;
        document.header = "Company name".to_string();
        document.footer = "Confidential".to_string();
        document.page_numbers = true;

        let html = export_html(&document);

        assert!(html.contains("<header class=\"document-header\">Company name</header>"));
        assert!(html.contains("<footer class=\"document-footer\">"));
        assert!(html.contains("Confidential"));
        assert!(html.contains("Page <span class=\"page-number-value\">1</span>"));
        assert!(html.contains("text-align:justify"));
        assert!(html.contains("margin-top:4pt;margin-bottom:8pt;line-height:1.5"));
        assert!(html.contains("@page{size:1008pt 612pt"));
        assert!(html.contains("column-count:3"));
        assert!(html.contains("break-before:page"));
    }

    #[test]
    fn rtf_exports_list_markers() {
        let mut document = Document::from_text("item", TextStyle::default());
        document.paragraphs[0].list = ListStyle::Bullet;
        assert!(export_rtf(&document).contains("\\u8226?"));
    }
}

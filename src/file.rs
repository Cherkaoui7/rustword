use crate::document::{
    Align, BreakBefore, ChangeMark, Document, FontFamily, InlineElement, ListStyle,
    PageOrientation, PageSize, Paragraph, PasswordVerifier, TextStyle,
};
use base64::Engine;
use regex::Regex;
use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::num::NonZeroU32;
use std::path::Path;

const PROTECTED_MAGIC: &[u8] = b"RUSTWORD-PROTECTED\x01";
const PASSWORD_ITERATIONS: u32 = 210_000;
const PASSWORD_SALT_LEN: usize = 16;
const PASSWORD_HASH_LEN: usize = 32;
const FILE_NONCE_LEN: usize = 12;
const PASSWORD_AAD: &[u8] = b"RustWord protected document v1";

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
        "docx" => {
            let data = fs::read(path).map_err(io_error)?;
            let mut archive = zip::ZipArchive::new(Cursor::new(data))
                .map_err(|error| format!("This DOCX file is damaged: {error}"))?;
            let mut part = archive
                .by_name("word/document.xml")
                .map_err(|_| "This DOCX file has no document body.".to_owned())?;
            let mut xml = String::new();
            part.read_to_string(&mut xml).map_err(io_error)?;
            Ok(Document::from_text(&docx_text(&xml), TextStyle::default()))
        }
        "txt" | "md" => {
            let text = fs::read_to_string(path).map_err(io_error)?;
            Ok(Document::from_text(&text, TextStyle::default()))
        }
        _ => Err("Choose a .rwd, .docx, .rtf, .txt, or .md document.".to_string()),
    }
}

pub fn is_password_protected(path: &Path) -> bool {
    let Ok(data) = fs::read(path) else {
        return false;
    };
    data.starts_with(PROTECTED_MAGIC)
}

pub fn load_with_password(path: &Path, password: &str) -> Result<Document, String> {
    let data = fs::read(path).map_err(io_error)?;
    let header_len = PROTECTED_MAGIC.len() + PASSWORD_SALT_LEN + FILE_NONCE_LEN;
    if data.len() < header_len || !data.starts_with(PROTECTED_MAGIC) {
        return Err("This file is not a password-protected RustWord document.".into());
    }
    let mut at = PROTECTED_MAGIC.len();
    let salt = &data[at..at + PASSWORD_SALT_LEN];
    at += PASSWORD_SALT_LEN;
    let nonce_bytes: [u8; FILE_NONCE_LEN] = data[at..at + FILE_NONCE_LEN]
        .try_into()
        .map_err(|_| "Invalid protected document header".to_owned())?;
    at += FILE_NONCE_LEN;
    let key = derive_password_key(password, salt);
    let unbound = UnboundKey::new(&aead::AES_256_GCM, &key)
        .map_err(|_| "Could not initialize document encryption.".to_owned())?;
    let key = LessSafeKey::new(unbound);
    let mut ciphertext = data[at..].to_vec();
    let plaintext = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(PASSWORD_AAD),
            &mut ciphertext,
        )
        .map_err(|_| {
            "The password is incorrect or this protected document is damaged.".to_owned()
        })?;
    let native: NativeDocument = serde_json::from_slice(plaintext)
        .map_err(|error| format!("This RustWord document is damaged or incompatible: {error}"))?;
    if native.format != "rustword" {
        return Err("This is not a RustWord document.".into());
    }
    let mut document = native.document;
    document.sanitize();
    Ok(document)
}

pub fn save(path: &Path, document: &Document) -> Result<(), String> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase();
    if extension == "docx" {
        return fs::write(path, export_docx(document)?).map_err(io_error);
    }
    if extension == "pdf" {
        return fs::write(path, export_pdf(document)?).map_err(io_error);
    }
    let data = match extension.as_str() {
        "rwd" => serde_json::to_string_pretty(&NativeDocument {
            format: "rustword".to_string(),
            version: 1,
            document: document.clone(),
        })
        .map_err(|e| e.to_string())?,
        "rtf" => export_rtf(document),
        "txt" | "md" => export_plain_text(document),
        "html" | "htm" => export_html(document),
        _ => {
            return Err("Use .rwd, .docx, .rtf, .txt, .md, .html, or .pdf when saving.".to_string());
        }
    };
    fs::write(path, data).map_err(io_error)
}

pub fn export_docx(document: &Document) -> Result<Vec<u8>, String> {
    let mut body = String::new();
    for paragraph in &document.paragraphs {
        if paragraph.break_before == BreakBefore::Page {
            body.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
        }
        let alignment = match paragraph.align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "both",
        };
        body.push_str("<w:p><w:pPr>");
        body.push_str(&format!("<w:jc w:val=\"{alignment}\"/>"));
        if let Some(level) = paragraph.heading_level {
            body.push_str(&format!(
                "<w:pStyle w:val=\"Heading{}\"/>",
                level.clamp(1, 3)
            ));
        }
        let before = (paragraph.space_before.max(0.0) * 20.0) as u32;
        let after = (paragraph.space_after.max(0.0) * 20.0) as u32;
        let line = (paragraph.line_spacing.clamp(0.5, 4.0) * 240.0) as u32;
        body.push_str(&format!("<w:spacing w:before=\"{before}\" w:after=\"{after}\" w:line=\"{line}\" w:lineRule=\"auto\"/>"));
        body.push_str("</w:pPr>");
        if paragraph.list == ListStyle::Bullet {
            body.push_str(&docx_run("• ", &TextStyle::default()));
        } else if paragraph.list == ListStyle::Numbered {
            body.push_str(&docx_run("1. ", &TextStyle::default()));
        }
        for styled in &paragraph.chars {
            if styled.change == Some(ChangeMark::Deleted) {
                continue;
            }
            if let Some(element) = &styled.element {
                if matches!(element, InlineElement::Table { .. }) {
                    body.push_str("</w:p>");
                    body.push_str(&docx_element(element));
                    body.push_str("<w:p>");
                } else {
                    body.push_str(&docx_element(element));
                }
            } else {
                body.push_str(&docx_run(&styled.ch.to_string(), &styled.style));
            }
        }
        body.push_str("</w:p>");
    }
    let (page_width, page_height) = document.page_layout.dimensions_pt();
    let page_width = (page_width * 20.0) as u32;
    let page_height = (page_height * 20.0) as u32;
    let margins = &document.page_layout;
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}<w:sectPr><w:pgSz w:w=\"{page_width}\" w:h=\"{page_height}\"/><w:pgMar w:top=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:right=\"{}\"/></w:sectPr></w:body></w:document>",
        (margins.margin_top * 20.0) as u32,
        (margins.margin_bottom * 20.0) as u32,
        (margins.margin_left * 20.0) as u32,
        (margins.margin_right * 20.0) as u32,
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>";
    let relationships = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"word/styles.xml\"/></Relationships>";
    let styles = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style><w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/><w:rPr><w:b/><w:sz w:val=\"32\"/></w:rPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"Heading2\"><w:name w:val=\"heading 2\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/><w:rPr><w:b/><w:sz w:val=\"28\"/></w:rPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"Heading3\"><w:name w:val=\"heading 3\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/><w:rPr><w:b/><w:sz w:val=\"26\"/></w:rPr></w:style></w:styles>";
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, contents) in [
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", relationships),
        ("word/document.xml", xml.as_str()),
        ("word/styles.xml", styles),
    ] {
        writer
            .start_file(name, options)
            .map_err(|error| error.to_string())?;
        writer
            .write_all(contents.as_bytes())
            .map_err(|error| error.to_string())?;
    }
    writer
        .finish()
        .map(|cursor| cursor.into_inner())
        .map_err(|error| error.to_string())
}

fn docx_run(text: &str, style: &TextStyle) -> String {
    let mut properties = format!(
        "<w:rFonts w:ascii=\"{}\" w:hAnsi=\"{}\"/><w:sz w:val=\"{}\"/><w:color w:val=\"{:02X}{:02X}{:02X}\"/>",
        xml_escape(style.font.name()),
        xml_escape(style.font.name()),
        (style.size.max(1.0) * 2.0) as u32,
        style.color[0],
        style.color[1],
        style.color[2]
    );
    if style.bold {
        properties.push_str("<w:b/>");
    }
    if style.italic {
        properties.push_str("<w:i/>");
    }
    if style.underline {
        properties.push_str("<w:u w:val=\"single\"/>");
    }
    if style.strikethrough {
        properties.push_str("<w:strike/>");
    }
    format!(
        "<w:r><w:rPr>{properties}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
        xml_escape(text)
    )
}

fn docx_element(element: &InlineElement) -> String {
    match element {
        InlineElement::Table {
            cells,
            border_width_pt,
            border_color,
            ..
        } => {
            let border_size = (border_width_pt.clamp(0.0, 6.0) * 8.0) as u32;
            let color = format!(
                "{:02X}{:02X}{:02X}",
                border_color[0], border_color[1], border_color[2]
            );
            let mut table = format!(
                "<w:tbl><w:tblPr><w:tblBorders><w:top w:val=\"single\" w:sz=\"{border_size}\" w:color=\"{color}\"/><w:left w:val=\"single\" w:sz=\"{border_size}\" w:color=\"{color}\"/><w:bottom w:val=\"single\" w:sz=\"{border_size}\" w:color=\"{color}\"/><w:right w:val=\"single\" w:sz=\"{border_size}\" w:color=\"{color}\"/><w:insideH w:val=\"single\" w:sz=\"{border_size}\" w:color=\"{color}\"/><w:insideV w:val=\"single\" w:sz=\"{border_size}\" w:color=\"{color}\"/></w:tblBorders></w:tblPr>"
            );
            for row in cells {
                table.push_str("<w:tr>");
                for cell in row {
                    table.push_str(&format!(
                        "<w:tc><w:tcPr/><w:p>{}</w:p></w:tc>",
                        docx_run(cell, &TextStyle::default())
                    ));
                }
                table.push_str("</w:tr>");
            }
            table.push_str("</w:tbl>");
            table
        }
        other => docx_run(&other.plain_text(), &TextStyle::default()),
    }
}

fn xml_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

fn docx_text(xml: &str) -> String {
    let mut text = String::new();
    let mut remaining = xml;
    let mut table_depth = 0usize;
    while !remaining.is_empty() {
        let Some(open) = remaining.find('<') else {
            break;
        };
        remaining = &remaining[open..];
        if remaining.starts_with("<w:t") {
            let Some(tag_end) = remaining.find('>') else {
                break;
            };
            remaining = &remaining[tag_end + 1..];
            let Some(text_end) = remaining.find("</w:t>") else {
                break;
            };
            text.push_str(&xml_unescape(&remaining[..text_end]));
            remaining = &remaining[text_end + 6..];
        } else if remaining.starts_with("<w:tbl>") || remaining.starts_with("<w:tbl ") {
            table_depth += 1;
            remaining = &remaining[remaining.find('>').unwrap_or(remaining.len()) + 1..];
        } else if remaining.starts_with("</w:tbl>") {
            table_depth = table_depth.saturating_sub(1);
            remaining = &remaining[8..];
        } else if remaining.starts_with("</w:tc>") {
            text.push('\t');
            remaining = &remaining[7..];
        } else if remaining.starts_with("</w:tr>") {
            if text.ends_with('\t') {
                text.pop();
            }
            text.push('\n');
            remaining = &remaining[7..];
        } else if remaining.starts_with("</w:p>") {
            if table_depth == 0 {
                text.push('\n');
            }
            remaining = &remaining[6..];
        } else if remaining.starts_with("<w:tab") {
            text.push('\t');
            remaining = &remaining[remaining.find('>').unwrap_or(remaining.len()) + 1..];
        } else if remaining.starts_with("<w:br") {
            text.push('\n');
            remaining = &remaining[remaining.find('>').unwrap_or(remaining.len()) + 1..];
        } else {
            let Some(tag_end) = remaining.find('>') else {
                break;
            };
            remaining = &remaining[tag_end + 1..];
        }
    }
    while text.ends_with('\n') {
        text.pop();
    }
    text
}

fn xml_unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

pub fn export_pdf(document: &Document) -> Result<Vec<u8>, String> {
    let (page_width, page_height) = document.page_layout.dimensions_pt();
    let left = document.page_layout.margin_left.max(24.0);
    let right = document.page_layout.margin_right.max(24.0);
    let top = document.page_layout.margin_top.max(24.0);
    let bottom = document.page_layout.margin_bottom.max(24.0);
    let font_size = 11.0f32;
    let line_height = 15.0f32;
    let max_chars = (((page_width - left - right) / 6.0).floor() as usize).max(20);
    let lines_per_page = (((page_height - top - bottom) / line_height).floor() as usize).max(1);
    let mut pages: Vec<Vec<String>> = vec![Vec::new()];
    for paragraph in &document.paragraphs {
        if paragraph.break_before == BreakBefore::Page && !pages.last().is_some_and(Vec::is_empty) {
            pages.push(Vec::new());
        }
        let mut text = String::new();
        for styled in &paragraph.chars {
            if styled.change == Some(ChangeMark::Deleted) {
                continue;
            }
            if let Some(element) = &styled.element {
                text.push_str(&element.plain_text());
            } else {
                text.push(styled.ch);
            }
        }
        if paragraph.list == ListStyle::Bullet {
            text.insert_str(0, "• ");
        }
        if paragraph.list == ListStyle::Numbered {
            text.insert_str(0, "1. ");
        }
        let wrapped = text
            .split('\n')
            .flat_map(|line| wrap_pdf_line(line, max_chars))
            .collect::<Vec<_>>();
        for line in wrapped {
            if pages
                .last()
                .is_some_and(|page| page.len() >= lines_per_page)
            {
                pages.push(Vec::new());
            }
            pages.last_mut().unwrap().push(line);
        }
        if paragraph.chars.is_empty() {
            if pages
                .last()
                .is_some_and(|page| page.len() >= lines_per_page)
            {
                pages.push(Vec::new());
            }
            pages.last_mut().unwrap().push(String::new());
        }
    }
    if pages.is_empty() {
        pages.push(Vec::new());
    }

    let mut objects: Vec<Vec<u8>> = Vec::new();
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    let kids = (0..pages.len())
        .map(|index| format!("{} 0 R", 4 + index * 2))
        .collect::<Vec<_>>()
        .join(" ");
    objects.push(format!("<< /Type /Pages /Count {} /Kids [{kids}] >>", pages.len()).into_bytes());
    objects.push(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    );
    for (page_index, lines) in pages.iter().enumerate() {
        let mut stream = String::from("BT\n/F1 11 Tf\n");
        let mut line_number = 0usize;
        let mut add_line = |text: &str, size: f32, x: f32, y: f32| {
            stream.push_str(&format!(
                "/F1 {size:.1} Tf\n1 0 0 1 {x:.2} {y:.2} Tm\n<{}> Tj\n",
                pdf_hex_text(text)
            ));
        };
        if !document.header.is_empty() {
            add_line(&document.header, 9.0, left, page_height - top + 14.0);
        }
        for line in lines {
            let y = page_height - top - line_number as f32 * line_height;
            add_line(line, font_size, left, y);
            line_number += 1;
        }
        if !document.footer.is_empty() {
            add_line(&document.footer, 9.0, left, bottom - 14.0);
        }
        if document.page_numbers {
            add_line(
                &format!("Page {}", page_index + 1),
                9.0,
                page_width - right - 42.0,
                bottom - 14.0,
            );
        }
        stream.push_str("ET\n");
        let page_id = 4 + page_index * 2;
        let content_id = page_id + 1;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_width:.2} {page_height:.2}] /Resources << /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>"
        ).into_bytes());
        objects.push(
            format!(
                "<< /Length {} >>\nstream\n{}endstream",
                stream.len(),
                stream
            )
            .into_bytes(),
        );
    }

    let mut pdf = b"%PDF-1.4\n%RustWord\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(object);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref_offset = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    Ok(pdf)
}

fn wrap_pdf_line(text: &str, max_chars: usize) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word.chars().count() <= max_chars {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            if word.chars().count() <= max_chars {
                current.push_str(word);
            } else {
                for chunk in word.chars().collect::<Vec<_>>().chunks(max_chars) {
                    let part: String = chunk.iter().collect();
                    if chunk.len() == max_chars {
                        lines.push(part);
                    } else {
                        current = part;
                    }
                }
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn pdf_hex_text(text: &str) -> String {
    text.chars()
        .map(|character| format!("{:02X}", win_ansi_byte(character)))
        .collect()
}

fn win_ansi_byte(character: char) -> u8 {
    match character {
        '\u{20ac}' => 0x80,
        '\u{201a}' => 0x82,
        '\u{0192}' => 0x83,
        '\u{201e}' => 0x84,
        '\u{2026}' => 0x85,
        '\u{2020}' => 0x86,
        '\u{2021}' => 0x87,
        '\u{02c6}' => 0x88,
        '\u{2030}' => 0x89,
        '\u{0160}' => 0x8a,
        '\u{2039}' => 0x8b,
        '\u{0152}' => 0x8c,
        '\u{017d}' => 0x8e,
        '\u{2018}' => 0x91,
        '\u{2019}' => 0x92,
        '\u{201c}' => 0x93,
        '\u{201d}' => 0x94,
        '\u{2022}' => 0x95,
        '\u{2013}' => 0x96,
        '\u{2014}' => 0x97,
        '\u{02dc}' => 0x98,
        '\u{2122}' => 0x99,
        '\u{0161}' => 0x9a,
        '\u{203a}' => 0x9b,
        '\u{0153}' => 0x9c,
        '\u{017e}' => 0x9e,
        '\u{0178}' => 0x9f,
        value if value.is_ascii() => value as u8,
        value if ('\u{00a0}'..='\u{00ff}').contains(&value) => value as u8,
        _ => b'?',
    }
}

pub fn save_with_password(path: &Path, document: &Document, password: &str) -> Result<(), String> {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_none_or(|extension| !extension.eq_ignore_ascii_case("rwd"))
    {
        return Err("Password protection is available for native .rwd documents only.".into());
    }
    let native = NativeDocument {
        format: "rustword".into(),
        version: 1,
        document: document.clone(),
    };
    let mut plaintext = serde_json::to_vec(&native).map_err(|error| error.to_string())?;
    let random = SystemRandom::new();
    let mut salt = [0u8; PASSWORD_SALT_LEN];
    let mut nonce_bytes = [0u8; FILE_NONCE_LEN];
    random
        .fill(&mut salt)
        .map_err(|_| "Could not generate encryption salt.".to_owned())?;
    random
        .fill(&mut nonce_bytes)
        .map_err(|_| "Could not generate encryption nonce.".to_owned())?;
    let key_bytes = derive_password_key(password, &salt);
    let unbound = UnboundKey::new(&aead::AES_256_GCM, &key_bytes)
        .map_err(|_| "Could not initialize document encryption.".to_owned())?;
    LessSafeKey::new(unbound)
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(PASSWORD_AAD),
            &mut plaintext,
        )
        .map_err(|_| "Could not encrypt this document.".to_owned())?;
    let mut data = Vec::with_capacity(
        PROTECTED_MAGIC.len() + salt.len() + nonce_bytes.len() + plaintext.len(),
    );
    data.extend_from_slice(PROTECTED_MAGIC);
    data.extend_from_slice(&salt);
    data.extend_from_slice(&nonce_bytes);
    data.extend_from_slice(&plaintext);
    fs::write(path, data).map_err(io_error)
}

pub fn create_password_verifier(password: &str) -> Result<PasswordVerifier, String> {
    let random = SystemRandom::new();
    let mut salt = vec![0u8; PASSWORD_SALT_LEN];
    random
        .fill(&mut salt)
        .map_err(|_| "Could not generate password salt.".to_owned())?;
    let mut hash = vec![0u8; PASSWORD_HASH_LEN];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PASSWORD_ITERATIONS).unwrap(),
        &salt,
        password.as_bytes(),
        &mut hash,
    );
    Ok(PasswordVerifier { salt, hash })
}

pub fn verify_password(password: &str, verifier: &PasswordVerifier) -> bool {
    if verifier.salt.len() != PASSWORD_SALT_LEN || verifier.hash.len() != PASSWORD_HASH_LEN {
        return false;
    }
    pbkdf2::verify(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PASSWORD_ITERATIONS).unwrap(),
        &verifier.salt,
        password.as_bytes(),
        &verifier.hash,
    )
    .is_ok()
}

fn derive_password_key(password: &str, salt: &[u8]) -> [u8; PASSWORD_HASH_LEN] {
    let mut key = [0u8; PASSWORD_HASH_LEN];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PASSWORD_ITERATIONS).unwrap(),
        salt,
        password.as_bytes(),
        &mut key,
    );
    key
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
            if c.hyperlink.is_some() && !colors.contains(&[35, 93, 171]) {
                colors.push([35, 93, 171]);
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
            out.push_str(&rtf_escape(&marker));
            out.push_str("\\tab ");
        }
        if paragraph.chars.is_empty() {
            out.push_str("\\f0\\fs22");
        }
        for styled in &paragraph.chars {
            if styled.change == Some(ChangeMark::Deleted) {
                continue;
            }
            if let Some(element) = &styled.element {
                if let InlineElement::Image {
                    pixel_width,
                    pixel_height,
                    rgba,
                    width_pt,
                    height_pt,
                    ..
                } = element
                    && let Some(png) = image_png(*pixel_width, *pixel_height, rgba.as_slice())
                {
                    out.push_str(&format!(
                        "{{\\pict\\pngblip\\picw{pixel_width}\\pich{pixel_height}\\picwgoal{}\\pichgoal{} ",
                        (width_pt * 20.0).round() as i32,
                        (height_pt * 20.0).round() as i32,
                    ));
                    for byte in png {
                        out.push_str(&format!("{byte:02x}"));
                    }
                    out.push('}');
                } else {
                    out.push_str(&rtf_escape(&element.plain_text()));
                }
                continue;
            }
            let style = styled.style;
            let font = FontFamily::ALL
                .iter()
                .position(|candidate| *candidate == style.font)
                .unwrap_or(0);
            let link_color = styled
                .hyperlink
                .as_ref()
                .map(|_| color_index([35, 93, 171]))
                .unwrap_or_else(|| color_index(style.color));
            out.push_str(&format!(
                "{{\\f{font}\\fs{}\\b{}\\i{}\\ul{}\\strike{}\\cf{}",
                (style.size * 2.0).round() as i32,
                u8::from(style.bold),
                u8::from(style.italic),
                u8::from(style.underline || styled.hyperlink.is_some()),
                u8::from(style.strikethrough),
                link_color
            ));
            if let Some(highlight) = style.highlight {
                out.push_str(&format!("\\highlight{}", color_index(highlight)));
            }
            out.push(' ');
            out.push_str(&rtf_escape(&styled.ch.to_string()));
            out.push('}');
        }
        if index + 1 < document.paragraphs.len()
            && document.paragraphs[index + 1].break_change != Some(ChangeMark::Deleted)
        {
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
                    "pict" => {
                        let (group, next) = take_rtf_group(&chars, i);
                        if !state.skip {
                            import_rtf_picture(&mut document, &state, &group);
                        }
                        stack.pop();
                        i = next;
                    }
                    "fonttbl" | "colortbl" | "stylesheet" | "info" | "object" | "footnote"
                    | "annotation" | "fldinst" | "fldrslt" => state.skip = true,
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
    recover_list_styles(&mut document);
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

fn take_rtf_group(chars: &[char], start: usize) -> (String, usize) {
    let mut depth = 0usize;
    let mut content = String::new();
    let mut index = start;
    while index < chars.len() {
        let ch = chars[index];
        index += 1;
        match ch {
            '{' => {
                depth += 1;
                content.push(ch);
            }
            '}' if depth == 0 => break,
            '}' => {
                depth -= 1;
                content.push(ch);
            }
            _ => content.push(ch),
        }
    }
    (content, index)
}

fn import_rtf_picture(document: &mut Document, state: &RtfState, group: &str) {
    let number = |pattern: &str| -> Option<f32> {
        Regex::new(pattern)
            .ok()?
            .captures(group)?
            .get(1)?
            .as_str()
            .parse::<f32>()
            .ok()
            .filter(|value| value.is_finite() && *value > 0.0)
    };
    let pixel_width = number(r"\\picw(\d+)");
    let pixel_height = number(r"\\pich(\d+)");
    let goal_width = number(r"\\picwgoal(\d+)");
    let goal_height = number(r"\\pichgoal(\d+)");
    let payload = group.rsplit_once('}').map_or(group, |(_, after)| after);
    let payload = Regex::new(r"\\[a-zA-Z]+-?\d* ?")
        .expect("valid regex")
        .replace_all(payload, "");
    let hex: Vec<u8> = payload
        .chars()
        .filter(|ch| ch.is_ascii_hexdigit())
        .map(|ch| ch as u8)
        .collect();
    if hex.len() < 2 {
        return;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for pair in hex.chunks_exact(2) {
        let text = std::str::from_utf8(pair).expect("ascii hex digits");
        if let Ok(byte) = u8::from_str_radix(text, 16) {
            bytes.push(byte);
        } else {
            return;
        }
    }
    let Ok(image) = image::load_from_memory(&bytes) else {
        return;
    };
    let rgba = image.to_rgba8();
    let (actual_width, actual_height) = rgba.dimensions();
    if actual_width == 0 || actual_height == 0 {
        return;
    }
    let width_pt = goal_width
        .map(|points| points / 20.0)
        .or_else(|| pixel_width.map(|pixels| pixels * 0.75))
        .unwrap_or(actual_width as f32 * 0.75)
        .clamp(24.0, 1440.0);
    let height_pt = goal_height
        .map(|points| points / 20.0)
        .or_else(|| pixel_height.map(|pixels| pixels * 0.75))
        .unwrap_or(actual_height as f32 * 0.75)
        .clamp(20.0, 1440.0);
    let position = document.len();
    document.insert_element(
        position,
        InlineElement::Image {
            pixel_width: actual_width,
            pixel_height: actual_height,
            rgba: std::sync::Arc::new(rgba.into_raw()),
            width_pt,
            height_pt,
        },
        state.style,
    );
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

fn recover_list_styles(document: &mut Document) {
    for paragraph in &mut document.paragraphs {
        let text: String = paragraph.chars.iter().map(|styled| styled.ch).collect();
        if let Some(rest) = text.strip_prefix("•\t") {
            paragraph.list = ListStyle::Bullet;
            paragraph
                .chars
                .drain(..text.chars().count() - rest.chars().count());
            continue;
        }
        if let Some(dot) = text.find(".\t") {
            if dot > 0 && dot <= 4 && text[..dot].chars().all(|ch| ch.is_ascii_digit()) {
                paragraph.list = ListStyle::Numbered;
                paragraph.chars.drain(..dot + 2);
            }
        }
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
        let paragraph_style = format!(
            "text-align:{align};margin-left:{}em;margin-top:{}pt;margin-bottom:{}pt;line-height:{};{}",
            paragraph.indent,
            paragraph.space_before.max(0.0),
            paragraph.space_after.max(0.0),
            paragraph.line_spacing,
            break_before,
        );
        let paragraph_tag = format!("<p style=\"{paragraph_style}\">");
        let mut paragraph_open = false;
        if let Some(marker) = document.list_marker(index) {
            body.push_str(&paragraph_tag);
            body.push_str(&format!("{}&nbsp;&nbsp;", html_escape(&marker)));
            paragraph_open = true;
        }
        for styled in &paragraph.chars {
            if styled.change == Some(ChangeMark::Deleted) {
                continue;
            }
            if let Some(element) = &styled.element {
                if matches!(
                    element,
                    InlineElement::Table { .. }
                        | InlineElement::Chart { .. }
                        | InlineElement::SmartArt { .. }
                        | InlineElement::TextBox { .. }
                ) {
                    if paragraph_open {
                        body.push_str("</p>\n");
                        paragraph_open = false;
                    }
                    // Keep paragraph-level layout (page breaks, spacing, alignment)
                    // on block objects such as tables, charts, and text boxes.
                    body.push_str(&format!(
                        "<div style=\"{paragraph_style}\">{}</div>\n",
                        inline_element_html(element)
                    ));
                    continue;
                } else if !paragraph_open {
                    body.push_str(&paragraph_tag);
                    paragraph_open = true;
                }
                body.push_str(&inline_element_html(element));
                continue;
            }
            if !paragraph_open {
                body.push_str(&paragraph_tag);
                paragraph_open = true;
            }
            let s = styled.style;
            let color = format!("#{:02x}{:02x}{:02x}", s.color[0], s.color[1], s.color[2]);
            let color = if styled.hyperlink.is_some() {
                "#235dab".to_string()
            } else {
                color
            };
            let background = s.highlight.map_or(String::new(), |c| {
                format!("background-color:#{:02x}{:02x}{:02x};", c[0], c[1], c[2])
            });
            let decoration = match (s.underline, s.strikethrough) {
                (true, true) => "underline line-through",
                (true, false) => "underline",
                (false, true) => "line-through",
                _ => "none",
            };
            let span = format!(
                "<span style=\"font-family:'{}';font-size:{}pt;font-weight:{};font-style:{};text-decoration:{};color:{};{}\">{}</span>",
                s.font.name(),
                s.size,
                if s.bold { "700" } else { "400" },
                if s.italic { "italic" } else { "normal" },
                decoration,
                color,
                background,
                html_escape(&styled.ch.to_string())
            );
            if let Some(url) = &styled.hyperlink {
                body.push_str(&format!("<a href=\"{}\">{span}</a>", html_escape(url)));
            } else {
                body.push_str(&span);
            }
        }
        if paragraph.chars.is_empty() {
            if !paragraph_open {
                body.push_str(&paragraph_tag);
            }
            body.push_str("<br></p>\n");
        } else if paragraph_open {
            body.push_str("</p>\n");
        } else {
            body.push('\n');
        }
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
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n<title>RustWord Document</title>\n<style>@page{{size:{page_width}pt {page_height}pt;margin:{}pt {}pt {}pt {}pt}}body{{background:#eceff4;margin:0;padding:40px;font-family:'Segoe UI',sans-serif}}main{{box-sizing:border-box;display:block;width:{page_width}pt;min-height:{page_height}pt;margin:auto;background:white;padding:{}pt {}pt {}pt {}pt;column-count:{};column-gap:24pt;box-shadow:0 4px 24px #0002}}.document-header{{margin-bottom:28px;padding-bottom:8px;border-bottom:1px solid #d8dee8;color:#5a6573;font-size:10pt;column-span:all}}.document-footer{{display:flex;justify-content:space-between;margin-top:12pt;padding-top:12px;border-top:1px solid #d8dee8;color:#5a6573;font-size:10pt;column-span:all}}@media print{{body{{background:white;padding:0}}main{{box-shadow:none;margin:0}}}}</style>\n</head>\n<body><main>\n{header}{body}{footer}</main></body>\n</html>\n",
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

fn export_plain_text(document: &Document) -> String {
    let mut output = String::new();
    for (index, paragraph) in document.paragraphs.iter().enumerate() {
        if index > 0 && paragraph.break_change != Some(ChangeMark::Deleted) {
            output.push('\n');
        }
        if let Some(marker) = document.list_marker(index) {
            output.push_str(&marker);
            output.push('\t');
        }
        for styled in &paragraph.chars {
            if styled.change == Some(ChangeMark::Deleted) {
                continue;
            }
            if let Some(element) = &styled.element {
                output.push_str(&element.plain_text());
            } else {
                output.push(styled.ch);
            }
        }
    }
    output
}

fn image_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    if width == 0 || height == 0 || expected != Some(rgba.len()) {
        return None;
    }
    let image = image::RgbaImage::from_raw(width, height, rgba.to_vec())?;
    let mut output = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut output, image::ImageFormat::Png)
        .ok()?;
    Some(output.into_inner())
}

fn inline_element_html(element: &InlineElement) -> String {
    match element {
        InlineElement::Image {
            pixel_width,
            pixel_height,
            rgba,
            width_pt,
            height_pt,
        } => image_png(*pixel_width, *pixel_height, rgba.as_slice()).map_or_else(
            || "<span>[Image unavailable]</span>".to_string(),
            |png| {
                let encoded = base64::engine::general_purpose::STANDARD.encode(png);
                format!(
                    "<img alt=\"Inserted image\" style=\"width:{}pt;height:{}pt\" src=\"data:image/png;base64,{encoded}\">",
                    width_pt, height_pt
                )
            },
        ),
        InlineElement::Shape {
            kind,
            fill,
            width_pt,
            height_pt,
        } => {
            let fill = format!("#{:02x}{:02x}{:02x}", fill[0], fill[1], fill[2]);
            let shape = match kind {
                crate::document::ShapeKind::Rectangle => {
                    format!("<rect x=\"2\" y=\"2\" width=\"96\" height=\"56\" rx=\"4\" fill=\"{fill}\"/>")
                }
                crate::document::ShapeKind::Ellipse => {
                    format!("<ellipse cx=\"50\" cy=\"30\" rx=\"48\" ry=\"28\" fill=\"{fill}\"/>")
                }
                crate::document::ShapeKind::Arrow => {
                    format!("<path d=\"M2 20h60V2l36 28-36 28V40H2z\" fill=\"{fill}\"/>")
                }
            };
            format!("<svg width=\"{width_pt}pt\" height=\"{height_pt}pt\" viewBox=\"0 0 100 60\" role=\"img\">{shape}</svg>")
        }
        InlineElement::Table { cells, style, cell_width_pt, row_height_pt, border_width_pt, border_color, .. } => {
            let border = format!("{}px solid rgb({},{},{})", border_width_pt.max(0.0), border_color[0], border_color[1], border_color[2]);
            let mut table = String::from("<table style=\"border-collapse:collapse\">");
            for (row_index, row) in cells.iter().enumerate() {
                table.push_str("<tr>");
                for cell in row {
                    let dimensions = format!("width:{cell_width_pt}pt;height:{row_height_pt}pt;");
                    if row_index == 0 && *style != crate::document::TableStyle::Plain {
                        let background = if *style == crate::document::TableStyle::Accent { "#235dab" } else { "#e2ecf9" };
                        let color = if *style == crate::document::TableStyle::Accent { "color:white;" } else { "" };
                        table.push_str(&format!(
                            "<th style=\"border:{border};{dimensions}padding:5px;background:{background};{color}\">{}</th>", html_escape(cell)
                        ));
                    } else {
                        let background = if *style == crate::document::TableStyle::Banded && row_index % 2 == 0 { "background:#eff4fb;" } else { "" };
                        let cell_border = if *border_width_pt <= 0.0 || *style == crate::document::TableStyle::Plain { String::new() } else { format!("border:{border};") };
                        table.push_str(&format!(
                            "<td style=\"{cell_border}{dimensions}padding:5px;{background}\">{}</td>", html_escape(cell)
                        ));
                    }
                }
                table.push_str("</tr>");
            }
            table.push_str("</table>");
            table
        }
        InlineElement::Chart {
            title,
            labels,
            values,
            ..
        } => {
            let min_value = values.iter().copied().fold(0.0_f32, f32::min);
            let max_value = values.iter().copied().fold(0.0_f32, f32::max);
            let span = (max_value - min_value).max(1.0e-6);
            let y_at = |value: f32| 124.0 - (value - min_value) / span * 90.0;
            let zero_y = y_at(0.0);
            let count = values.len().max(1) as f32;
            let slot = (244.0 - 24.0) / count;
            let bar_width = (slot * 0.6).clamp(1.5, 36.0);
            let bars = values
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    let x = 24.0 + index as f32 * slot + (slot - bar_width) / 2.0;
                    let top = y_at(value.max(0.0));
                    let bottom = y_at(value.min(0.0));
                    let height = (bottom - top).max(0.0);
                    let label = labels.get(index).map_or("", String::as_str);
                    format!(
                        "<rect x=\"{x:.2}\" y=\"{top:.2}\" width=\"{bar_width:.2}\" height=\"{height:.2}\" fill=\"#235dab\"/><text x=\"{:.2}\" y=\"138\" text-anchor=\"middle\">{}</text>",
                        x + bar_width / 2.0,
                        html_escape(label)
                    )
                })
                .collect::<String>();
            format!(
                "<svg width=\"250\" height=\"150\" viewBox=\"0 0 250 150\" role=\"img\" aria-label=\"{}\"><text x=\"125\" y=\"16\" text-anchor=\"middle\">{}</text><path d=\"M18 28V124H244M18 {zero_y}H244\" fill=\"none\" stroke=\"#555\"/>{bars}</svg>",
                html_escape(title),
                html_escape(title)
            )
        }
        InlineElement::SmartArt { title, items, layout } => {
            let flex_direction = match layout {
                crate::document::DiagramLayout::VerticalProcess => "column",
                crate::document::DiagramLayout::HorizontalProcess => "row",
                crate::document::DiagramLayout::Cycle => "row",
            };
            let nodes = items
                .iter()
                .map(|item| {
                    format!(
                        "<span style=\"display:inline-block;margin:4px;padding:8px 12px;border:1px solid #235dab;background:#e2ecf9;border-radius:4px\">{}</span>",
                        html_escape(item)
                    )
                })
                .collect::<String>();
            format!("<div><strong>{}</strong><div style=\"display:flex;flex-direction:{flex_direction};flex-wrap:wrap\">{nodes}</div></div>", html_escape(title))
        }
        InlineElement::Equation { text } => {
            format!("<span style=\"font-family:serif;font-size:14pt\">{}</span>", html_escape(text))
        }
        InlineElement::Icon { kind } => {
            let (path, color) = match kind {
                crate::document::IconKind::Star => {
                    ("M50 2 61 36 97 36 68 57 79 92 50 70 21 92 32 57 3 36 39 36z", "#e7ae29")
                }
                crate::document::IconKind::Check => {
                    ("M8 52 34 78 92 18", "none")
                }
                crate::document::IconKind::Heart => {
                    ("M50 90 12 52C-8 26 24 2 50 30 76 2 108 26 88 52z", "#cd374b")
                }
            };
            format!("<svg width=\"24\" height=\"24\" viewBox=\"0 0 100 100\" role=\"img\"><path d=\"{path}\" fill=\"{color}\" stroke=\"#235dab\" stroke-width=\"6\"/></svg>")
        }
        InlineElement::TextBox { text } => format!(
            "<div style=\"display:inline-block;min-width:220px;min-height:60px;padding:8px;border:1px solid #235dab;border-radius:3px\">{}</div>",
            html_escape(text)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docx_export_is_a_valid_package_and_text_round_trips() {
        let document = Document::from_text("Café <draft>\nSecond paragraph", TextStyle::default());
        let bytes = export_docx(&document).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut body = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut body)
            .unwrap();
        assert!(body.contains("&lt;</w:t>"));
        assert!(body.contains("&gt;</w:t>"));
        let imported = Document::from_text(&docx_text(&body), TextStyle::default());
        assert_eq!(imported.plain_text(), document.plain_text());
    }

    #[test]
    fn pdf_export_has_a_page_tree_and_keeps_common_latin_characters() {
        let document = Document::from_text("Café — résumé", TextStyle::default());
        let pdf = export_pdf(&document).unwrap();
        let pdf = String::from_utf8_lossy(&pdf);
        assert!(pdf.starts_with("%PDF-1.4"));
        assert!(pdf.contains("/Type /Pages /Count 1"));
        assert!(pdf.contains("<436166E920972072E973756DE9>"));
        assert!(pdf.contains("%%EOF"));
    }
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
    fn rtf_round_trip_preserves_bullet_and_numbered_lists() {
        let mut document = Document::from_text("first\nsecond\nplain\nthird", TextStyle::default());
        document.paragraphs[0].list = ListStyle::Bullet;
        document.paragraphs[1].list = ListStyle::Numbered;
        document.paragraphs[3].list = ListStyle::Numbered;
        let exported = export_rtf(&document);
        let imported = import_rtf(&exported).unwrap();
        assert_eq!(imported.paragraphs[0].list, ListStyle::Bullet);
        assert_eq!(imported.paragraphs[1].list, ListStyle::Numbered);
        assert_eq!(imported.paragraphs[2].list, ListStyle::None);
        assert_eq!(imported.paragraphs[3].list, ListStyle::Numbered);
        assert_eq!(imported.plain_text(), "first\nsecond\nplain\nthird");
        assert_eq!(imported.list_marker(3).as_deref(), Some("1."));
    }

    #[test]
    fn html_page_number_is_visible_on_screen() {
        let mut document = Document::from_text("Page", TextStyle::default());
        document.page_numbers = true;
        let html = export_html(&document);
        assert!(html.contains("Page <span class=\"page-number-value\">1</span>"));
        assert!(!html.contains("page-number-value{font-size:0}"));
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

    #[test]
    fn exports_inline_elements_and_hyperlinks_without_placeholders() {
        let mut document = Document::from_text("Open", TextStyle::default());
        document.apply_hyperlink(0, 4, Some("https://example.com?a=1&b=2".into()));
        document.insert_element(
            4,
            InlineElement::Table {
                cells: vec![
                    vec!["Name".into(), "Value".into()],
                    vec!["A".into(), "1".into()],
                ],
                style: crate::document::TableStyle::Grid,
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

        let html = export_html(&document);
        assert!(html.contains("href=\"https://example.com?a=1&amp;b=2\""));
        assert!(html.contains("<th"));
        assert!(html.contains("Name"));
        assert!(html.contains("</p>"));
        assert!(html.contains("<div style=\""));
        assert!(html.contains("<table"));

        let plain_text = export_plain_text(&document);
        assert!(plain_text.contains("Open"));
        assert!(plain_text.contains("Name | Value"));
        assert!(!plain_text.contains('\u{fffc}'));
    }

    #[test]
    fn exports_embedded_images_as_html_data_uris() {
        let mut document = Document::default();
        document.insert_element(
            0,
            InlineElement::Image {
                pixel_width: 1,
                pixel_height: 1,
                rgba: std::sync::Arc::new(vec![255, 0, 0, 255]),
                width_pt: 24.0,
                height_pt: 24.0,
            },
            TextStyle::default(),
        );

        assert!(export_html(&document).contains("src=\"data:image/png;base64,"));
    }

    #[test]
    fn password_protected_documents_round_trip_and_reject_wrong_passwords() {
        let mut document = Document::from_text("Private draft", TextStyle::default());
        document.properties.author = "A. Writer".to_owned();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "rustword-protected-{}-{unique}.rwd",
            std::process::id()
        ));

        save_with_password(&path, &document, "long test password").unwrap();
        assert!(is_password_protected(&path));
        assert!(load_with_password(&path, "incorrect password").is_err());
        assert_eq!(
            load_with_password(&path, "long test password").unwrap(),
            document
        );

        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn rtf_round_trip_preserves_embedded_images() {
        let mut document = Document::from_text("Before after", TextStyle::default());
        document.insert_element(
            7,
            InlineElement::Image {
                pixel_width: 1,
                pixel_height: 1,
                rgba: std::sync::Arc::new(vec![255, 0, 0, 255]),
                width_pt: 72.0,
                height_pt: 36.0,
            },
            TextStyle::default(),
        );
        let exported = export_rtf(&document);
        let imported = import_rtf(&exported).unwrap();
        let image = imported
            .paragraphs
            .iter()
            .flat_map(|paragraph| &paragraph.chars)
            .find_map(|styled| styled.element.as_ref())
            .expect("imported image element");
        let InlineElement::Image {
            pixel_width,
            pixel_height,
            rgba,
            width_pt,
            height_pt,
        } = image
        else {
            panic!("expected image, found {image:?}");
        };
        assert_eq!((*pixel_width, *pixel_height), (1, 1));
        assert_eq!(rgba.as_slice(), &[255, 0, 0, 255]);
        assert!((*width_pt - 72.0).abs() < 0.1);
        assert!((*height_pt - 36.0).abs() < 0.1);
        assert_eq!(imported.plain_text(), "Before \u{fffc}after");
    }
}

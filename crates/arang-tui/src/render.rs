//! Painting a `ViewData` with ratatui.

use arang_core::util::{char_width, paint_char};
use arang_core::{ColorSpec, StyleSpec};
use arang_lua::render::{Align, DrawOp, RenderLine, Segment, ViewData};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

pub fn draw(frame: &mut Frame, view: &ViewData) {
    let area = frame.area();
    let base = Style::default();
    frame.render_widget(Block::default().style(base), area);

    if area.width == 0 || area.height == 0 {
        return;
    }

    let main_height = view.main_height.min(area.height);
    let main_area = Rect::new(area.x, area.y, area.width, main_height);

    // Text ---------------------------------------------------------------
    let gutter_width = view.gutter_width.min(main_area.width);
    if gutter_width > 0 {
        let gutter_area = Rect::new(main_area.x, main_area.y, gutter_width, main_area.height);
        let lines: Vec<Line> = view
            .gutter
            .iter()
            .map(|text| {
                Line::from(Span::styled(
                    text.clone(),
                    Style::default().fg(Color::Indexed(242)).bg(Color::Reset),
                ))
            })
            .collect();
        frame.render_widget(Paragraph::new(Text::from(lines)), gutter_area);
    }

    let text_width = main_area.width.saturating_sub(gutter_width);
    if text_width > 0 {
        let text_area = Rect::new(
            main_area.x + gutter_width,
            main_area.y,
            text_width,
            main_area.height,
        );
        let lines: Vec<Line> = view
            .lines
            .iter()
            .map(|line| build_line(line, view.tab_width, view.scroll_left, text_width as usize))
            .collect();
        frame.render_widget(Paragraph::new(Text::from(lines)), text_area);
    }

    // Statusline ---------------------------------------------------------
    if area.height >= 2 {
        let y = area.height - 2;
        let line = compose_segments(&view.statusline, area.width, view.tab_width);
        frame.render_widget(
            Paragraph::new(line),
            Rect::new(area.x, area.y + y, area.width, 1),
        );
    }

    // Command line -------------------------------------------------------
    let cmdline_y = area.height - 1;
    let line = compose_segments(&view.cmdline, area.width, view.tab_width);
    frame.render_widget(
        Paragraph::new(line),
        Rect::new(area.x, area.y + cmdline_y, area.width, 1),
    );

    // Overlays -----------------------------------------------------------
    if !view.overlays.is_empty() {
        let buffer = frame.buffer_mut();
        apply_ops(buffer, area, &view.overlays);
    }

    if let Some((x, y)) = view.overlay_cursor.or(view.cursor) {
        if x < area.width && y < area.height {
            frame.set_cursor_position((area.x + x, area.y + y));
        }
    }
}

fn build_line(
    line: &RenderLine,
    tab_width: usize,
    scroll_left: usize,
    width: usize,
) -> Line<'static> {
    let chars: Vec<char> = line.text.chars().collect();
    if chars.is_empty() {
        return Line::default();
    }

    let mut styles = vec![StyleSpec::default(); chars.len()];
    for span in &line.spans {
        let start = span.start.min(chars.len());
        let end = span.end.min(chars.len());
        for style in styles.iter_mut().take(end).skip(start) {
            *style = span.style;
        }
    }
    if let Some((start, end)) = line.selection {
        for style in styles
            .iter_mut()
            .take(end.min(chars.len()))
            .skip(start.min(chars.len()))
        {
            style.reversed = true;
        }
    }

    let mut cells: Vec<(char, StyleSpec)> = Vec::new();
    let mut col = 0usize;
    let limit = scroll_left.saturating_add(width);
    for (index, ch) in chars.iter().enumerate() {
        let style = styles[index];
        let cell_width = char_width(*ch, tab_width, col);
        if cell_width == 0 {
            continue;
        }
        if *ch == '\t' {
            let next = col + cell_width;
            for position in col..next {
                if position >= scroll_left && position < limit {
                    cells.push((' ', style));
                }
            }
            col = next;
        } else {
            if col >= scroll_left {
                cells.push((paint_char(*ch), style));
            } else if col + cell_width > scroll_left {
                for position in col..col + cell_width {
                    if position >= scroll_left && position < limit {
                        cells.push((' ', style));
                    }
                }
            }
            col += cell_width;
        }
        if col >= limit {
            break;
        }
    }

    let mut spans: Vec<Span> = Vec::new();
    let mut current = String::new();
    let mut current_style = cells.first().map(|(_, style)| *style).unwrap_or_default();
    for (ch, style) in cells {
        if style != current_style {
            if !current.is_empty() {
                spans.push(Span::styled(current, to_style(current_style)));
                current = String::new();
            }
            current_style = style;
        }
        current.push(ch);
    }
    if !current.is_empty() {
        spans.push(Span::styled(current, to_style(current_style)));
    }
    Line::from(spans)
}

fn compose_segments(segments: &[Segment], width: u16, tab_width: usize) -> Line<'static> {
    if segments.is_empty() || width == 0 {
        return Line::default();
    }
    let width = width as usize;
    let left: Vec<&Segment> = segments.iter().filter(|s| s.align == Align::Left).collect();
    let right: Vec<&Segment> = segments
        .iter()
        .filter(|s| s.align == Align::Right)
        .collect();

    let left_width = left
        .iter()
        .map(|segment| display_width(&segment.text, tab_width))
        .sum::<usize>();
    let _ = left_width;
    let right_width = right
        .iter()
        .map(|segment| display_width(&segment.text, tab_width))
        .sum::<usize>();

    let mut spans: Vec<Span> = Vec::new();
    let mut used = 0usize;

    for segment in &left {
        if used >= width {
            break;
        }
        let text = clip_text(&segment.text, width - used, tab_width);
        used += display_width(&text, tab_width);
        if !text.is_empty() {
            spans.push(Span::styled(text, to_style(segment.style)));
        }
    }

    if right_width > 0 && used < width {
        let right_room = width - used;
        let padding = right_room.saturating_sub(right_width);
        if padding > 0 {
            spans.push(Span::raw(" ".repeat(padding)));
            used += padding;
        }
        for segment in &right {
            if used >= width {
                break;
            }
            let text = clip_text(&segment.text, width - used, tab_width);
            used += display_width(&text, tab_width);
            if !text.is_empty() {
                spans.push(Span::styled(text, to_style(segment.style)));
            }
        }
    }

    Line::from(spans)
}

fn clip_text(text: &str, max: usize, tab_width: usize) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let width = char_width(ch, tab_width, used);
        if used + width > max {
            break;
        }
        if ch == '\t' {
            out.push_str(&" ".repeat(width));
        } else {
            out.push(ch);
        }
        used += width;
    }
    out
}

fn display_width(text: &str, tab_width: usize) -> usize {
    arang_core::util::display_width(text, tab_width)
}

fn apply_ops(buffer: &mut Buffer, area: Rect, ops: &[DrawOp]) {
    for op in ops {
        match op {
            DrawOp::Text { x, y, text, style } => {
                draw_text(buffer, area, *x, *y, text, to_style(*style))
            }
            DrawOp::Fill {
                x,
                y,
                w,
                h,
                ch,
                style,
            } => draw_fill(buffer, area, *x, *y, *w, *h, *ch, to_style(*style)),
            DrawOp::Box {
                x,
                y,
                w,
                h,
                title,
                style,
                border,
            } => draw_box(
                buffer,
                area,
                *x,
                *y,
                *w,
                *h,
                title.as_deref(),
                to_style(*style),
                to_style(*border),
            ),
            DrawOp::Cursor { .. } => {}
        }
    }
}

fn draw_fill(
    buffer: &mut Buffer,
    area: Rect,
    x: i64,
    y: i64,
    w: i64,
    h: i64,
    ch: Option<char>,
    style: Style,
) {
    let symbol = ch.unwrap_or(' ').to_string();
    for row in y..y + h {
        for col in x..x + w {
            if col < 0 || row < 0 || col >= area.width as i64 || row >= area.height as i64 {
                continue;
            }
            let cell = &mut buffer[(area.x + col as u16, area.y + row as u16)];
            cell.set_symbol(&symbol).set_style(style);
        }
    }
}

fn draw_text(buffer: &mut Buffer, area: Rect, x: i64, y: i64, text: &str, style: Style) {
    if y < 0 || y >= area.height as i64 {
        return;
    }
    let mut col = x;
    for ch in text.chars() {
        let width = if ch == '\t' {
            4
        } else {
            unicode_width::UnicodeWidthChar::width(ch)
                .unwrap_or(1)
                .max(1) as i64
        };
        if ch == '\t' {
            for _ in 0..width {
                put_char(buffer, area, col, y, ' ', style);
                col += 1;
            }
            continue;
        }
        if col < 0 {
            col += width;
            continue;
        }
        if col >= area.width as i64 {
            break;
        }
        put_char(buffer, area, col, y, ch, style);
        if width > 1 {
            for offset in 1..width {
                put_char(buffer, area, col + offset, y, ' ', style);
            }
        }
        col += width;
    }
}

fn put_char(buffer: &mut Buffer, area: Rect, x: i64, y: i64, ch: char, style: Style) {
    if x < 0 || y < 0 || x >= area.width as i64 || y >= area.height as i64 {
        return;
    }
    let mut encoded = [0u8; 4];
    let symbol = ch.encode_utf8(&mut encoded);
    let cell = &mut buffer[(area.x + x as u16, area.y + y as u16)];
    cell.set_symbol(symbol).set_style(style);
}

#[allow(clippy::too_many_arguments)]
fn draw_box(
    buffer: &mut Buffer,
    area: Rect,
    x: i64,
    y: i64,
    w: i64,
    h: i64,
    title: Option<&str>,
    style: Style,
    border: Style,
) {
    draw_fill(buffer, area, x, y, w, h, None, style);
    if w < 2 || h < 2 {
        return;
    }
    let right = x + w - 1;
    let bottom = y + h - 1;
    for col in x + 1..right {
        put_char(buffer, area, col, y, '─', border);
        put_char(buffer, area, col, bottom, '─', border);
    }
    for row in y + 1..bottom {
        put_char(buffer, area, x, row, '│', border);
        put_char(buffer, area, right, row, '│', border);
    }
    put_char(buffer, area, x, y, '┌', border);
    put_char(buffer, area, right, y, '┐', border);
    put_char(buffer, area, x, bottom, '└', border);
    put_char(buffer, area, right, bottom, '┘', border);
    if let Some(title) = title {
        draw_text(buffer, area, x + 2, y, title, border);
    }
}

fn to_style(style: StyleSpec) -> Style {
    let mut out = Style::default();
    if style.fg != ColorSpec::Default {
        out = out.fg(to_color(style.fg));
    }
    if style.bg != ColorSpec::Default {
        out = out.bg(to_color(style.bg));
    }
    let mut modifier = Modifier::empty();
    if style.bold {
        modifier |= Modifier::BOLD;
    }
    if style.italic {
        modifier |= Modifier::ITALIC;
    }
    if style.underline {
        modifier |= Modifier::UNDERLINED;
    }
    if style.dim {
        modifier |= Modifier::DIM;
    }
    if style.reversed {
        modifier |= Modifier::REVERSED;
    }
    if style.strikethrough {
        modifier |= Modifier::CROSSED_OUT;
    }
    out.add_modifier(modifier)
}

fn to_color(color: ColorSpec) -> Color {
    match color {
        ColorSpec::Default => Color::Reset,
        ColorSpec::Indexed(index) => Color::Indexed(index),
        ColorSpec::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph, Widget},
};

use crate::engine;
use crate::input::editor::Editor;
use crate::ui::theme;

pub struct TestInput<'a> {
    pub editor: &'a Editor,
    pub focused: bool,
    pub matches: &'a [engine::Match],
    pub show_whitespace: bool,
    pub border_type: BorderType,
}

impl<'a> Widget for TestInput<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let border_style = if self.focused {
            Style::default().fg(theme::BLUE)
        } else {
            Style::default().fg(theme::OVERLAY)
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(self.border_type)
            .border_style(border_style)
            .title(Span::styled(
                " Test String ",
                Style::default().fg(theme::TEXT),
            ));

        let content = self.editor.content();
        let flat_spans = build_highlighted_spans(content, self.matches);
        let flat_spans = if self.show_whitespace {
            visualize_whitespace(flat_spans)
        } else {
            flat_spans
        };
        let lines = split_spans_into_lines(super::tabs_as_spaces(flat_spans));

        // Apply vertical scroll
        let v_scroll = self.editor.vertical_scroll();
        let inner_height = (area.height as usize).saturating_sub(2); // borders
        let visible_lines: Vec<Line> = lines
            .into_iter()
            .skip(v_scroll)
            .take(inner_height)
            .collect();

        let paragraph = Paragraph::new(visible_lines)
            .block(block)
            .style(Style::default().bg(theme::BASE))
            .scroll((0, self.editor.scroll_offset() as u16));

        paragraph.render(area, buf);

        // Render cursor
        if self.focused {
            let (cursor_line, cursor_col) = self.editor.cursor_line_col();
            let visual_col = cursor_col.saturating_sub(self.editor.scroll_offset());
            let visual_row = cursor_line.saturating_sub(v_scroll);
            let cursor_x = area.x + 1 + visual_col as u16;
            let cursor_y = area.y + 1 + visual_row as u16;
            if cursor_x < area.x + area.width.saturating_sub(1)
                && cursor_y < area.y + area.height.saturating_sub(1)
            {
                if let Some(cell) = buf.cell_mut((cursor_x, cursor_y)) {
                    cell.set_style(
                        Style::default()
                            .fg(theme::BASE)
                            .bg(theme::TEXT)
                            .add_modifier(Modifier::BOLD),
                    );
                }
            }
        }
    }
}

/// Split a flat list of spans at newline characters into multiple Lines.
pub fn split_spans_into_lines<'a>(spans: Vec<Span<'a>>) -> Vec<Line<'a>> {
    let mut lines: Vec<Line<'a>> = Vec::new();
    let mut current_spans: Vec<Span<'a>> = Vec::new();

    for span in spans {
        let style = span.style;
        let text: &str = span.content.as_ref();

        let mut remaining = text;
        while let Some(nl_pos) = remaining.find('\n') {
            let before = &remaining[..nl_pos];
            if !before.is_empty() {
                current_spans.push(Span::styled(before.to_string(), style));
            }
            lines.push(Line::from(std::mem::take(&mut current_spans)));
            remaining = &remaining[nl_pos + 1..];
        }
        if !remaining.is_empty() {
            current_spans.push(Span::styled(remaining.to_string(), style));
        }
    }

    // Final line (even if empty — this ensures we always have at least one line)
    lines.push(Line::from(current_spans));
    lines
}

/// Replace spaces with `·` and insert `↵` before newlines for whitespace visualization.
fn visualize_whitespace<'a>(spans: Vec<Span<'a>>) -> Vec<Span<'a>> {
    let mut result = Vec::new();
    for span in spans {
        let style = span.style;
        let text: &str = span.content.as_ref();
        let ws_style = Style::default().fg(theme::OVERLAY);
        let mut segment = String::new();

        let flush = |segment: &mut String, result: &mut Vec<Span<'a>>| {
            if !segment.is_empty() {
                result.push(Span::styled(std::mem::take(segment), style));
            }
        };

        for c in text.chars() {
            match c {
                ' ' => {
                    flush(&mut segment, &mut result);
                    result.push(Span::styled("\u{00b7}", ws_style)); // ·
                }
                '\n' => {
                    flush(&mut segment, &mut result);
                    result.push(Span::styled("\u{21b5}\n", ws_style)); // ↵ + actual newline
                }
                '\t' => {
                    flush(&mut segment, &mut result);
                    result.push(Span::styled("\u{2192}", ws_style)); // →
                }
                _ => {
                    segment.push(c);
                }
            }
        }
        if !segment.is_empty() {
            result.push(Span::styled(segment, style));
        }
    }
    result
}

fn build_highlighted_spans<'a>(text: &'a str, matches: &[engine::Match]) -> Vec<Span<'a>> {
    if matches.is_empty() || text.is_empty() {
        return vec![Span::styled(text, Style::default().fg(theme::TEXT))];
    }

    let mut spans = Vec::new();
    let mut pos = 0;

    for (match_index, m) in matches.iter().enumerate() {
        let bg = theme::match_bg(match_index);

        if m.start > pos {
            spans.push(Span::styled(
                &text[pos..m.start],
                Style::default().fg(theme::TEXT),
            ));
        }

        push_match_spans(&mut spans, text, m, bg);
        pos = pos.max(m.end);
    }

    if pos < text.len() {
        spans.push(Span::styled(&text[pos..], Style::default().fg(theme::TEXT)));
    }

    spans
}

/// Pushes the spans for one match. Captures may nest (`((a)b)`) or reach
/// outside the match (a group inside a lookaround), so each capture is
/// clipped to the match and every byte range is colored by the innermost
/// capture covering it: the shortest one, then the highest group index.
fn push_match_spans<'a>(spans: &mut Vec<Span<'a>>, text: &'a str, m: &engine::Match, bg: Color) {
    let match_style = Style::default()
        .fg(theme::TEXT)
        .bg(bg)
        .add_modifier(Modifier::BOLD);

    let caps: Vec<(usize, usize, usize)> = m
        .captures
        .iter()
        .map(|c| (c.start.max(m.start), c.end.min(m.end), c.index))
        .filter(|&(s, e, _)| s < e)
        .collect();

    let mut bounds: Vec<usize> = vec![m.start, m.end];
    bounds.extend(caps.iter().flat_map(|&(s, e, _)| [s, e]));
    bounds.sort_unstable();
    bounds.dedup();

    let mut run_start = m.start;
    let mut run_owner: Option<usize> = None;
    for seg in bounds.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let owner = caps
            .iter()
            .filter(|&&(s, e, _)| s <= a && b <= e)
            .min_by_key(|&&(s, e, idx)| (e - s, std::cmp::Reverse(idx)))
            .map(|&(_, _, idx)| idx);
        if owner != run_owner && a > run_start {
            spans.push(Span::styled(
                &text[run_start..a],
                capture_style(run_owner, match_style),
            ));
            run_start = a;
        }
        run_owner = owner;
    }
    if m.end > run_start {
        spans.push(Span::styled(
            &text[run_start..m.end],
            capture_style(run_owner, match_style),
        ));
    }
}

fn capture_style(owner: Option<usize>, match_style: Style) -> Style {
    match owner {
        Some(index) => Style::default()
            .fg(theme::BASE)
            .bg(theme::capture_color(index.saturating_sub(1)))
            .add_modifier(Modifier::BOLD),
        None => match_style,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{CaptureGroup, Match};

    fn cap(index: usize, text: &str, start: usize, end: usize) -> CaptureGroup {
        CaptureGroup {
            index,
            name: None,
            text: text[start..end].to_string(),
            start,
            end,
        }
    }

    fn rendered(spans: &[Span]) -> String {
        spans.iter().map(|s| s.content.as_ref()).collect()
    }

    fn bg_at(spans: &[Span], byte: usize) -> Option<ratatui::style::Color> {
        let mut pos = 0;
        for s in spans {
            let len = s.content.len();
            if byte < pos + len {
                return s.style.bg;
            }
            pos += len;
        }
        None
    }

    #[test]
    fn nested_captures_do_not_duplicate_text() {
        // ((a)b) on "abX": group 1 = [0,2), group 2 = [0,1)
        let text = "abX";
        let m = Match {
            text: "ab".into(),
            start: 0,
            end: 2,
            captures: vec![cap(1, text, 0, 2), cap(2, text, 0, 1)],
        };
        let spans = build_highlighted_spans(text, &[m]);
        assert_eq!(rendered(&spans), text);
        // innermost group wins where groups overlap
        assert_eq!(bg_at(&spans, 0), Some(theme::capture_color(1)));
        assert_eq!(bg_at(&spans, 1), Some(theme::capture_color(0)));
        assert_eq!(bg_at(&spans, 2), None);
    }

    #[test]
    fn capture_outside_match_is_clipped() {
        // a(?=(b)) on "abX": match = [0,1), group 1 = [1,2) lies in the lookahead
        let text = "abX";
        let m = Match {
            text: "a".into(),
            start: 0,
            end: 1,
            captures: vec![cap(1, text, 1, 2)],
        };
        let spans = build_highlighted_spans(text, &[m]);
        assert_eq!(rendered(&spans), text);
        assert_eq!(bg_at(&spans, 0), Some(theme::match_bg(0)));
        assert_eq!(bg_at(&spans, 1), None);
    }

    #[test]
    fn sequential_captures_keep_gaps_highlighted() {
        // (\w)-(\w) on "a-b!": gap '-' keeps the match background
        let text = "a-b!";
        let m = Match {
            text: "a-b".into(),
            start: 0,
            end: 3,
            captures: vec![cap(1, text, 0, 1), cap(2, text, 2, 3)],
        };
        let spans = build_highlighted_spans(text, &[m]);
        assert_eq!(rendered(&spans), text);
        assert_eq!(bg_at(&spans, 0), Some(theme::capture_color(0)));
        assert_eq!(bg_at(&spans, 1), Some(theme::match_bg(0)));
        assert_eq!(bg_at(&spans, 2), Some(theme::capture_color(1)));
        assert_eq!(bg_at(&spans, 3), None);
    }

    #[test]
    fn multibyte_text_round_trips() {
        let text = "héllo wörld";
        let m = Match {
            text: "héllo".into(),
            start: 0,
            end: 6,
            captures: vec![cap(1, text, 0, 6), cap(2, text, 1, 3)],
        };
        let spans = build_highlighted_spans(text, &[m]);
        assert_eq!(rendered(&spans), text);
    }
}

//! The right-hand page outline: a heading scanner over the editor's source
//! text and the TOC panel rendered beside a page.

use gpui::{
    ClickEvent, Context, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use gpui_component::scroll::Scrollbar;
use rust_i18n::t;

use crate::app::AppView;
use crate::theme;

/// One heading line in source order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// ATX depth (1–6).
    pub level: u8,
    /// Source byte offset of the heading line's start.
    pub offset: usize,
    /// Display text: markers, `{#id}` attributes and `^block` anchors stripped.
    pub text: String,
}

/// Collect the ATX headings of `source`: a `# Heading` (indented at most
/// three spaces, so four-space code blocks are not headings) and a heading
/// behind a list marker (`- ### Notes`). Fenced code (``` / ~~~) is skipped.
pub fn scan(source: &str) -> Vec<Heading> {
    let mut out = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    let mut line_off = 0;
    for line in source.split('\n') {
        let start = line_off;
        line_off += line.len() + 1;
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        // ≥4-space indent is an indented code block — not a fence, not a heading.
        let shallow = indent <= 3 && !line[..indent].contains('\t');
        if let Some((ch, len)) = fence {
            let run = trimmed.bytes().take_while(|&b| b == ch).count();
            if shallow && run >= len && trimmed[run..].trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if shallow && let Some((ch, len)) = fence_open(trimmed) {
            fence = Some((ch, len));
            continue;
        }
        let head = if shallow {
            heading_level(trimmed).map(|l| (l, 0))
        } else {
            None
        }
        .or_else(|| {
            let p = list_marker_len(trimmed)?;
            heading_level(&trimmed[p..]).map(|l| (l, p))
        });
        let Some((level, marker)) = head else {
            continue;
        };
        let text = heading_text(&trimmed[marker + level as usize..]);
        if text.is_empty() {
            continue;
        }
        out.push(Heading {
            level,
            offset: start,
            text,
        });
    }
    out
}

/// Index of the heading the caret at byte `offset` sits in: the last heading
/// at or above it, or `None` when the caret precedes every heading.
pub fn active_index(headings: &[Heading], offset: usize) -> Option<usize> {
    headings
        .partition_point(|h| h.offset <= offset)
        .checked_sub(1)
}

/// A fence opening at the line start: three or more backticks or tildes,
/// paired with the run length that a closing fence must reach.
fn fence_open(line: &str) -> Option<(u8, usize)> {
    let ch = *line.as_bytes().first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let n = line.bytes().take_while(|&b| b == ch).count();
    // A backtick fence's info string may not contain backticks (CommonMark);
    // tilde fences have no such restriction.
    if ch == b'`' && line[n..].contains('`') {
        return None;
    }
    (n >= 3).then_some((ch, n))
}

/// ATX depth (1–6) if `line` begins with as many `#` followed by a space, tab
/// or end-of-line.
fn heading_level(line: &str) -> Option<u8> {
    let b = line.as_bytes();
    let n = b.iter().take_while(|&&c| c == b'#').count();
    ((1..=6).contains(&n) && (n == b.len() || matches!(b[n], b' ' | b'\t'))).then_some(n as u8)
}

/// Length of a leading list marker (`- `, `1. `, `2) `), if any — the editor's
/// `list_prefix` shape.
fn list_marker_len(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    if b.len() >= 2 && matches!(b[0], b'-' | b'*' | b'+') && b[1] == b' ' {
        return Some(2);
    }
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && matches!(b.get(digits), Some(b'.' | b')')) && b.get(digits + 1) == Some(&b' ')
    {
        return Some(digits + 2);
    }
    None
}

/// The heading's visible text: drop the leading space, a trailing block anchor
/// (` ^id`) and a trailing attribute block (`{#id .cls}`).
fn heading_text(body: &str) -> String {
    let mut s = body.trim_end();
    let anchor = zorite_markdown::syntax::block_id(s).map(|(at, _)| at);
    if let Some(at) = anchor {
        s = s[..at].trim_end();
    }
    strip_attributes(s).trim().to_string()
}

/// Where a heading's trailing attribute block starts (`Title {#id .cls}` →
/// `Title`), mirroring the editor's `heading_attributes_start`.
fn strip_attributes(s: &str) -> &str {
    let trimmed = s.trim_end();
    if !trimmed.ends_with('}') {
        return s;
    }
    match trimmed.rfind('{') {
        Some(open) if !trimmed[open + 1..trimmed.len() - 1].contains(['{', '}']) => {
            &trimmed[..open]
        }
        _ => s,
    }
}

/// The right-hand outline column: one clickable row per heading, indented by
/// depth, with the caret's current heading highlighted. The scrollbar hangs
/// over the list's right edge, like the page's own.
pub fn panel(
    scroll: &ScrollHandle,
    headings: &[Heading],
    active: Option<usize>,
    cx: &mut Context<AppView>,
) -> impl IntoElement {
    div()
        .relative()
        .flex_shrink_0()
        .w(px(280.0))
        .h_full()
        .border_l_1()
        .border_color(theme::border_subtle())
        .bg(theme::bg_sidebar())
        .child(
            div()
                .id("page-outline-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .pb_1()
                        .text_size(px(11.0))
                        .text_color(theme::text_tertiary())
                        .child(t!("page_view.outline")),
                )
                .children(headings.iter().enumerate().map(|(i, h)| {
                    let offset = h.offset;
                    let indent = 10.0 + f32::from(h.level.saturating_sub(1)) * 14.0;
                    div()
                        .id(("outline-row", i))
                        .flex()
                        .items_center()
                        .w_full()
                        .pl(px(indent))
                        .pr(px(8.0))
                        .py(px(4.0))
                        .rounded(px(5.0))
                        .cursor_pointer()
                        .when(active == Some(i), |d| d.bg(theme::accent_tint()))
                        .hover(|h| h.bg(theme::hover()))
                        .on_click(cx.listener(
                            move |this: &mut AppView, _: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.jump_to_outline(i, offset, window, cx);
                            },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.0))
                                .text_color(if active == Some(i) {
                                    theme::accent()
                                } else {
                                    theme::text_secondary()
                                })
                                .child(h.text.clone()),
                        )
                })),
        )
        // A visible scrollbar over the outline's right edge (same overlay as
        // the page's).
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .child(Scrollbar::vertical(scroll).id("outline-scrollbar")),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_atx_headings_in_source_order() {
        let src = "# One\n\ntext\n### Three\n";
        let hs = scan(src);
        assert_eq!(hs.len(), 2);
        assert_eq!(
            (hs[0].level, hs[0].text.as_str(), hs[0].offset),
            (1, "One", 0)
        );
        assert_eq!(hs[1].level, 3);
        assert_eq!(hs[1].text.as_str(), "Three");
        assert_eq!(hs[1].offset, src.find("###").unwrap());
    }

    #[test]
    fn skips_fenced_code() {
        let src = "# A\n```\n# not a heading\n```\n## B\n~~~\n## nope\n~~~\n### C\n";
        let texts: Vec<_> = scan(src).into_iter().map(|h| h.text).collect();
        assert_eq!(texts, ["A", "B", "C"]);
    }

    #[test]
    fn matches_headings_behind_list_markers() {
        let hs = scan("- ### Notes\n1. ## Step\n");
        assert_eq!(hs.len(), 2);
        assert_eq!((hs[0].level, hs[0].text.as_str()), (3, "Notes"));
        assert_eq!((hs[1].level, hs[1].text.as_str()), (2, "Step"));
    }

    #[test]
    fn strips_attributes_and_block_anchors() {
        let hs = scan("## Goals {#goals .cls}\n### Notes ^n1\n");
        assert_eq!(hs.len(), 2);
        assert_eq!(hs[0].text.as_str(), "Goals");
        assert_eq!(hs[1].text.as_str(), "Notes");
    }

    #[test]
    fn ignores_non_headings() {
        assert!(scan("#tag\n#\n####### deep\nnot # a heading\n*italic*\n").is_empty());
    }

    #[test]
    fn skips_indented_code_and_handles_crlf() {
        let src = "    # code block\r\n\t# also code\r\n# Real\r\n";
        let hs = scan(src);
        assert_eq!(hs.len(), 1);
        assert_eq!(hs[0].text, "Real");
        assert_eq!(hs[0].offset, src.find("# Real").unwrap());
    }

    #[test]
    fn nested_fences_keep_inner_markers_out() {
        let src = "````md\n```rust\n# still code\n```\n````\n## After\n";
        let texts: Vec<_> = scan(src).into_iter().map(|h| h.text).collect();
        assert_eq!(texts, ["After"]);
    }

    #[test]
    fn anchor_only_heading_has_no_text() {
        assert!(scan("## ^id\n### \n").is_empty());
    }

    #[test]
    fn indented_fence_is_code_not_a_fence() {
        let hs = scan("    ```\n# Real\n    ```\n");
        assert_eq!(hs.len(), 1);
        assert_eq!(hs[0].text, "Real");
    }

    #[test]
    fn deeply_indented_close_does_not_end_fence() {
        let hs = scan("```\n# hidden\n    ```\n# also hidden\n```\n# After\n");
        let texts: Vec<_> = hs.iter().map(|h| h.text.as_str()).collect();
        assert_eq!(texts, ["After"]);
    }

    #[test]
    fn backtick_info_string_is_not_a_fence() {
        let hs = scan("```foo`bar\n# Heading\n");
        assert_eq!(hs.len(), 1);
        assert_eq!(hs[0].text, "Heading");
    }

    #[test]
    fn active_index_tracks_the_caret() {
        let hs = scan("# One\n\n## Two\n");
        assert_eq!(active_index(&hs, 0), Some(0));
        assert_eq!(active_index(&hs, hs[1].offset + 3), Some(1));
        assert_eq!(active_index(&[], 5), None);
        let hs = scan("preamble\n# One\n");
        assert_eq!(active_index(&hs, 0), None);
    }
}

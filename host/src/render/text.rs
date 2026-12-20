//! Text: paragraphs gathered from nested `g-text` runs, with what they inherit.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Div, FontWeight, Hsla, IntoElement, Rgba, SharedString, StyledText, div, px, size};

use super::Painter;
use super::field::SELECTION;
use super::inline::{InlineBox, InlineFlow};
use super::select::{Selectable, Source, highlight_runs, within};
use crate::style::{Dimension, SANS, Style};
use crate::tree::{Kind, Node, NodeId};
use crate::workbench::Workbench;

/// What text inherits from the elements above it.
#[derive(Clone, PartialEq)]
pub struct Inherited {
    pub(super) font_size: f32,
    pub(super) colour: Rgba,
    pub(super) weight: f32,
    pub(super) family: SharedString,
    pub(super) italic: bool,
    pub(super) underline: bool,
    pub(super) strikethrough: bool,
    pub(super) uppercase: bool,
    /// A line height in pixels set above, or none for the window's 1.4 times the font size.
    pub(super) line_height: Option<f32>,
    /// The zoom everything here is under. A cached view whose zoom changed is drawn again.
    pub(super) zoom: f32,
    /// Whether the pointer can select the text here (`selectable` in a style).
    pub(super) selectable: bool,
    /// What selected text is highlighted with (`selectionColor`).
    pub(super) selection: Rgba,
}

impl Inherited {
    pub fn root() -> Self {
        Inherited {
            font_size: DEFAULT_FONT_SIZE,
            colour: DEFAULT_TEXT,
            weight: 400.0,
            family: SharedString::from(SANS),
            italic: false,
            underline: false,
            strikethrough: false,
            uppercase: false,
            line_height: None,
            zoom: 1.0,
            selectable: false,
            selection: SELECTION,
        }
    }

    /// What the children of an element with `style` inherit. The style is already zoomed; a font
    /// size or line height that comes from above is multiplied by the element's own zoom here.
    pub(super) fn under(&self, style: &Style) -> Self {
        let own_zoom = style.zoom.unwrap_or(1.0);
        Inherited {
            font_size: style.font_size.unwrap_or(self.font_size * own_zoom),
            colour: style.color.unwrap_or(self.colour),
            weight: style.font_weight.unwrap_or(self.weight),
            family: style.font_family.clone().unwrap_or_else(|| self.family.clone()),
            italic: style.italic.unwrap_or(self.italic),
            underline: style.underline.unwrap_or(self.underline),
            strikethrough: style.strikethrough.unwrap_or(self.strikethrough),
            uppercase: style.uppercase.unwrap_or(self.uppercase),
            line_height: style.line_height.or(self.line_height.map(|height| height * own_zoom)),
            zoom: self.zoom * own_zoom,
            selectable: style.selectable.unwrap_or(self.selectable),
            selection: style.selection_color.unwrap_or(self.selection),
        }
    }
}

/// Sets the font size and line height GPUI passes down on an element with a `zoom`, when they
/// come from above it and so were not multiplied by its zoom. `inherited` is what its children get.
pub(super) fn zoom_text<T: Styled>(mut element: T, style: &Style, inherited: &Inherited) -> T {
    if style.zoom.is_none() {
        return element;
    }
    if style.font_size.is_none() {
        element = element.text_size(px(inherited.font_size));
    }
    if let (None, Some(height)) = (style.line_height, inherited.line_height) {
        element = element.line_height(px(height));
    }
    element
}

pub(super) const DEFAULT_FONT_SIZE: f32 = 14.0;

pub(super) const DEFAULT_TEXT: Rgba = Rgba { r: 0.957, g: 0.957, b: 0.961, a: 1.0 };

/// A paragraph as it is gathered: its text, the runs that style it, and the elements in it.
#[derive(Default)]
struct Paragraph {
    text: String,
    runs: Vec<gpui::TextRun>,
    boxes: Vec<InlineBox>,
}

impl Painter<'_> {
    /// Text and nested `g-text` elements drawn as one wrapping paragraph, each nested
    /// element's weight, colour and font applied to its stretch of the text. Any other element
    /// in it sits in the lines as a box.
    pub(super) fn text_content(
        &self,
        element: Div,
        id: NodeId,
        node: &Node,
        style: &Style,
        inherited: &Inherited,
        cx: &mut Context<Workbench>,
    ) -> Div {
        let preserve = node.attributes.contains_key("pre");
        let mut paragraph = Paragraph::default();
        self.flow(id, inherited, preserve, &mut paragraph, cx);
        let Paragraph { mut text, mut runs, mut boxes } = paragraph;
        if !preserve {
            // Whitespace at the ends of the paragraph is template indentation.
            let trimmed_start = text.len() - text.trim_start().len();
            let trimmed_end = text.trim_end().len();
            trim_runs(&mut text, &mut runs, trimmed_start, trimmed_end);
            for inline in &mut boxes {
                inline.at = inline.at.clamp(trimmed_start, trimmed_end.max(trimmed_start)) - trimmed_start;
            }
        }
        // What is selected of a paragraph that can be, as a stretch of its current text.
        let selectable = inherited.selectable;
        let selected = if selectable {
            let selection = self.interaction.text_selection.borrow();
            selection.as_ref().and_then(|selection| selection.range_in(id)).map(|range| within(&text, range.clone()))
        } else {
            None
        }
        .filter(|range| !range.is_empty());
        if !selectable && self.interaction.texts.borrow().contains_key(&id) {
            // It was selectable and is not now.
            self.interaction.texts.borrow_mut().remove(&id);
        }
        if !boxes.is_empty() {
            let widest = boxes.iter().map(|inline| f32::from(inline.size.width)).fold(0.0, f32::max);
            let longest = text.split_whitespace().map(|word| word.chars().count()).max().unwrap_or(0);
            let narrowest = widest.max(longest as f32 * inherited.font_size * 0.6);
            let copies: Vec<(usize, String)> = boxes.iter().map(|inline| (inline.at, inline.copy.clone())).collect();
            let mut flow = InlineFlow::new(text.clone(), runs, boxes);
            if let Some(range) = selected {
                flow = flow.selected(range, inherited.selection);
            }
            if selectable {
                let source = Source::Flow(flow.layout_handle());
                self.interaction.texts.borrow_mut().insert(id, Selectable { text, source, copies });
            }
            return element.min_w(px(narrowest)).child(flow);
        }
        if text.is_empty() {
            self.interaction.texts.borrow_mut().remove(&id);
            return element;
        }
        let single_line = style.nowrap == Some(true) || style.truncate == Some(true);
        let anywhere = style.wrap_anywhere == Some(true);
        let mut element = element;
        if !single_line && !preserve && !anywhere {
            // Text may shrink and wrap, but not below its longest word, which GPUI cannot work
            // out for itself and would otherwise break between letters.
            let longest = text.split_whitespace().map(|word| word.chars().count()).max().unwrap_or(0);
            if text.chars().any(char::is_whitespace) {
                element = element.min_w(px(longest as f32 * inherited.font_size * 0.6));
            } else {
                element = element.whitespace_nowrap();
            }
        }
        if !single_line && !preserve && anywhere {
            // Down to nothing: in a row the text's own minimum would be its unwrapped width.
            element = element.min_w(px(0.));
        }
        if preserve {
            element = element.whitespace_nowrap();
        }
        let runs = match selected {
            Some(range) => highlight_runs(&runs, range, inherited.selection),
            None => runs,
        };
        let styled = StyledText::new(SharedString::from(text.clone())).with_runs(runs);
        if selectable {
            let source = Source::Plain(styled.layout().clone());
            self.interaction.texts.borrow_mut().insert(id, Selectable { text, source, copies: Vec::new() });
        }
        element.child(styled)
    }

    fn flow(
        &self,
        id: NodeId,
        inherited: &Inherited,
        preserve: bool,
        paragraph: &mut Paragraph,
        cx: &mut Context<Workbench>,
    ) {
        let Some(node) = self.tree.nodes.get(&id) else {
            return;
        };
        for child in &node.children {
            let Some(child_node) = self.tree.nodes.get(child) else {
                continue;
            };
            match &child_node.kind {
                Kind::Text { data } => {
                    let piece = if preserve { data.clone() } else { collapse(data) };
                    // Collapsing continues across pieces, as it would in one string. A box counts
                    // as a word, so the space after one stays.
                    let box_last = paragraph.boxes.last().is_some_and(|inline| inline.at == paragraph.text.len());
                    let after_space = paragraph.text.ends_with(' ') && !box_last;
                    let piece = if !preserve && after_space { piece.trim_start().to_string() } else { piece };
                    push_run(&mut paragraph.text, &mut paragraph.runs, &transform(&piece, inherited), inherited, None);
                }
                Kind::Element { tag } if tag == "g-text" => {
                    let computed = self.computed(*child);
                    if computed.style.hidden == Some(true) {
                        continue;
                    }
                    let here = inherited.under(&computed.style);
                    let before = paragraph.runs.len();
                    self.flow(*child, &here, preserve, paragraph, cx);
                    if let Some(background) = computed.style.background.and_then(|fill| fill.solid()) {
                        for run in &mut paragraph.runs[before..] {
                            run.background_color = Some(Hsla::from(background));
                        }
                    }
                }
                Kind::Element { .. } => {
                    let Some(element) = self.element(*child, inherited, cx) else {
                        continue;
                    };
                    // Lines are broken before the box is laid out, so its size comes from its
                    // style, or is the font size, as an icon's is.
                    let style = &self.computed(*child).style;
                    let side = inherited.under(style).font_size;
                    let fixed = |dimension: Option<Dimension>| match dimension {
                        Some(Dimension::Px(length)) => length,
                        _ => side,
                    };
                    let copy = self.tree.nodes.get(child).and_then(|node| node.attributes.get("copytext"));
                    paragraph.boxes.push(InlineBox {
                        at: paragraph.text.len(),
                        copy: copy.cloned().unwrap_or_default(),
                        element,
                        size: size(px(fixed(style.width)), px(fixed(style.height))),
                        raise: style.vertical_align.unwrap_or(0.0),
                    });
                }
            }
        }
    }
}

pub(super) fn push_run(
    text: &mut String,
    runs: &mut Vec<gpui::TextRun>,
    piece: &str,
    inherited: &Inherited,
    background: Option<Rgba>,
) {
    if piece.is_empty() {
        return;
    }
    let mut font = gpui::font(inherited.family.clone());
    font.weight = FontWeight(inherited.weight);
    if inherited.italic {
        font.style = gpui::FontStyle::Italic;
    }
    let line = |on: bool| {
        on.then(|| gpui::UnderlineStyle { thickness: px(1.0), color: Some(inherited.colour.into()), wavy: false })
    };
    text.push_str(piece);
    runs.push(gpui::TextRun {
        len: piece.len(),
        font,
        color: inherited.colour.into(),
        background_color: background.map(Hsla::from),
        underline: line(inherited.underline),
        strikethrough: inherited
            .strikethrough
            .then(|| gpui::StrikethroughStyle { thickness: px(1.0), color: Some(inherited.colour.into()) }),
    });
}

/// Cuts a paragraph down to `start..end`, shortening the runs to match.
pub(super) fn trim_runs(text: &mut String, runs: &mut Vec<gpui::TextRun>, start: usize, end: usize) {
    if start == 0 && end == text.len() {
        return;
    }
    let mut kept = Vec::new();
    let mut offset = 0;
    for run in runs.drain(..) {
        let run_start = offset.max(start);
        let run_end = (offset + run.len).min(end);
        offset += run.len;
        if run_end > run_start {
            kept.push(gpui::TextRun { len: run_end - run_start, ..run });
        }
    }
    *runs = kept;
    *text = text[start..end.max(start)].to_string();
}

pub(super) fn transform(text: &str, inherited: &Inherited) -> String {
    if inherited.uppercase { text.to_uppercase() } else { text.to_string() }
}

/// A run of text that can shrink and wrap, but not below its longest word.
pub(super) fn text_box(shown: String, font_size: f32) -> AnyElement {
    let longest = shown.split_whitespace().map(|word| word.chars().count()).max().unwrap_or(0);
    let mut text = div();
    if shown.chars().any(char::is_whitespace) {
        text = text.min_w(px(longest as f32 * font_size * 0.6));
    } else {
        text = text.whitespace_nowrap();
    }
    text.child(SharedString::from(shown)).into_any_element()
}

/// Collapses runs of whitespace to one space.
pub(super) fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous_space = false;
    for character in text.chars() {
        if character.is_whitespace() {
            if !previous_space {
                out.push(' ');
            }
            previous_space = true;
            continue;
        }
        out.push(character);
        previous_space = false;
    }
    out
}

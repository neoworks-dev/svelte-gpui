//! What a primitive looks like. The app passes a style object, which crosses as JSON
//! and is parsed here once per distinct string, then put onto GPUI elements through the
//! `Styled` trait. The same parse serves `hover`, `active` and `focus`, which GPUI takes
//! as refinements: only what such a patch sets is applied.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{CursorStyle, Rgba, SharedString};
use serde_json::Value;

mod apply;
mod fill;
mod parse;

pub use apply::apply;
pub use fill::{Fill, mix};
pub use parse::parse_colour;

/// A size: pixels, a share of the parent, or `auto`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dimension {
    Px(f32),
    Percent(f32),
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Align {
    Start,
    End,
    Center,
    Stretch,
    Baseline,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Justify {
    Start,
    End,
    Center,
    Between,
    Around,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// The four sides: top, right, bottom, left.
pub type Sides<T> = [T; 4];

/// A timing function: a cubic Bezier through (0,0) and (1,1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Easing(pub f32, pub f32, pub f32, pub f32);

impl Easing {
    pub const EASE: Easing = Easing(0.25, 0.1, 0.25, 1.0);
    pub const LINEAR: Easing = Easing(0.0, 0.0, 1.0, 1.0);

    /// The eased progress for linear progress `time`, between 0 and 1.
    pub fn at(&self, time: f32) -> f32 {
        if *self == Easing::LINEAR {
            return time;
        }
        let Easing(x1, y1, x2, y2) = *self;
        let curve = |a: f32, b: f32, t: f32| 3.0 * a * (1.0 - t).powi(2) * t + 3.0 * b * (1.0 - t) * t * t + t.powi(3);
        let mut t = time;
        for _ in 0..8 {
            let error = curve(x1, x2, t) - time;
            let slope = (curve(x1, x2, t + 1e-3) - curve(x1, x2, t - 1e-3)) / 2e-3;
            if slope.abs() < 1e-6 {
                break;
            }
            t = (t - error / slope).clamp(0.0, 1.0);
        }
        curve(y1, y2, t)
    }
}

/// How changes to colours, opacity and scale ease: `transition: 150` or `{ duration, delay, easing, scale }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    pub duration_ms: f32,
    pub delay_ms: f32,
    pub easing: Easing,
    /// `easing: "spring"`: the scale overshoots and settles; colours and opacity use `ease`.
    pub spring: bool,
    /// The scale's own timing, when it has one: a hover colour wants 120 ms, a springy press 400.
    pub scale: Option<Timing>,
}

/// How long and along which curve one property eases.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    pub duration_ms: f32,
    pub easing: Easing,
    pub spring: bool,
}

impl Transition {
    /// How the scale eases: its own timing if it has one, else the transition's.
    pub fn scale_timing(&self) -> Timing {
        match self.scale {
            Some(timing) => timing,
            None => Timing { duration_ms: self.duration_ms, easing: self.easing, spring: self.spring },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Rgba,
}

/// A parsed style object. Every field is optional, so a patch applies only what it names.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Style {
    pub hidden: Option<bool>,
    pub row: Option<bool>,
    pub wrap: Option<bool>,
    pub grow: Option<f32>,
    pub shrink: Option<f32>,
    pub basis: Option<Dimension>,
    pub align_items: Option<Align>,
    pub align_self: Option<Align>,
    pub justify: Option<Justify>,
    pub row_gap: Option<f32>,
    pub column_gap: Option<f32>,
    pub padding: Sides<Option<f32>>,
    pub margin: Sides<Option<Dimension>>,
    pub width: Option<Dimension>,
    pub height: Option<Dimension>,
    pub min_width: Option<Dimension>,
    pub min_height: Option<Dimension>,
    pub max_width: Option<Dimension>,
    pub max_height: Option<Dimension>,
    pub aspect_ratio: Option<f32>,
    pub absolute: Option<bool>,
    pub inset: Sides<Option<Dimension>>,
    pub clip: Option<bool>,
    /// An offset from where layout put the element, in pixels.
    pub translate: Option<(f32, f32)>,
    /// A factor the element and everything in it are painted at, around its centre. Layout and hit
    /// testing keep its real size, so a press or a pop moves nothing around it.
    pub scale: Option<f32>,
    pub transition: Option<Transition>,
    pub background: Option<Fill>,
    pub opacity: Option<f32>,
    pub border_width: Sides<Option<f32>>,
    pub border_color: Option<Rgba>,
    /// Corner radii: top left, top right, bottom right, bottom left.
    pub radius: [Option<f32>; 4],
    pub shadow: Option<Vec<Shadow>>,
    pub color: Option<Rgba>,
    pub font_size: Option<f32>,
    pub font_weight: Option<f32>,
    pub font_family: Option<SharedString>,
    pub line_height: Option<f32>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strikethrough: Option<bool>,
    pub text_align: Option<TextAlign>,
    pub nowrap: Option<bool>,
    /// `overflowWrap: "anywhere"`: a word longer than the line breaks between letters, and the
    /// text no longer keeps its box at least as wide as its longest word.
    pub wrap_anywhere: Option<bool>,
    pub truncate: Option<bool>,
    pub max_lines: Option<usize>,
    pub uppercase: Option<bool>,
    /// How far an element in a paragraph's lines sits above the baseline, in pixels.
    pub vertical_align: Option<f32>,
    pub cursor: Option<CursorStyle>,
    /// Whether the pointer can select the text under this element. Inherited.
    pub selectable: Option<bool>,
    /// The highlight behind selected text. Inherited.
    pub selection_color: Option<Rgba>,
    /// A factor every length under this element is multiplied by, its own included.
    pub zoom: Option<f32>,
}

pub const SANS: &str = "Geist";
pub const MONO: &str = "JetBrainsMono Nerd Font Mono";

thread_local! {
    static PARSED: RefCell<HashMap<String, Rc<Style>>> = RefCell::new(HashMap::new());
}

/// The style a JSON string describes, parsed once however many elements share it.
pub fn parsed(json: &str) -> Rc<Style> {
    if let Some(found) = PARSED.with(|cache| cache.borrow().get(json).cloned()) {
        return found;
    }
    let style = Rc::new(match serde_json::from_str::<Value>(json) {
        Ok(Value::Object(fields)) => {
            let mut style = Style::default();
            for (name, value) in &fields {
                if !style.set(name, value) {
                    eprintln!("svelte-gpui: style property {name}: {value} is not understood");
                }
            }
            style
        }
        _ => {
            eprintln!("svelte-gpui: a style is not an object: {json}");
            Style::default()
        }
    });
    PARSED.with(|cache| {
        let mut cache = cache.borrow_mut();
        // Styles that animate a position make a new string every frame; forgetting them all
        // now and then keeps memory flat, and the ones still in use are parsed again.
        if cache.len() >= 4096 {
            cache.clear();
        }
        cache.insert(json.to_string(), style.clone());
    });
    style
}

impl Style {
    /// Lays `other` over this style: whatever `other` sets wins.
    pub fn overlay(&mut self, other: &Style) {
        macro_rules! take {
            ($($field:ident),*) => {
                $(if other.$field.is_some() { self.$field = other.$field.clone(); })*
            };
        }
        take!(
            hidden,
            row,
            wrap,
            grow,
            shrink,
            basis,
            align_items,
            align_self,
            justify,
            row_gap,
            column_gap,
            width,
            height,
            min_width,
            min_height,
            max_width,
            max_height,
            aspect_ratio,
            absolute,
            clip,
            translate,
            scale,
            transition,
            background,
            opacity,
            border_color,
            shadow,
            color,
            font_size,
            font_weight,
            font_family,
            line_height,
            italic,
            underline,
            strikethrough,
            text_align,
            nowrap,
            wrap_anywhere,
            truncate,
            max_lines,
            uppercase,
            vertical_align,
            cursor,
            selectable,
            selection_color,
            zoom
        );
        for side in 0..4 {
            if other.padding[side].is_some() {
                self.padding[side] = other.padding[side];
            }
            if other.margin[side].is_some() {
                self.margin[side] = other.margin[side];
            }
            if other.inset[side].is_some() {
                self.inset[side] = other.inset[side];
            }
            if other.border_width[side].is_some() {
                self.border_width[side] = other.border_width[side];
            }
            if other.radius[side].is_some() {
                self.radius[side] = other.radius[side];
            }
        }
    }

    /// This style with every length in pixels multiplied by `factor`, as it is laid out under
    /// a zoom. Shares of the parent, ratios and `zoom` itself stay as they are.
    pub fn zoomed(&self, factor: f32) -> Style {
        let length = |value: Option<f32>| value.map(|pixels| pixels * factor);
        let dimension = |value: Option<Dimension>| match value {
            Some(Dimension::Px(pixels)) => Some(Dimension::Px(pixels * factor)),
            other => other,
        };
        let shadow = |shadow: &Shadow| Shadow {
            x: shadow.x * factor,
            y: shadow.y * factor,
            blur: shadow.blur * factor,
            spread: shadow.spread * factor,
            color: shadow.color,
        };
        Style {
            basis: dimension(self.basis),
            row_gap: length(self.row_gap),
            column_gap: length(self.column_gap),
            padding: self.padding.map(length),
            margin: self.margin.map(dimension),
            width: dimension(self.width),
            height: dimension(self.height),
            min_width: dimension(self.min_width),
            min_height: dimension(self.min_height),
            max_width: dimension(self.max_width),
            max_height: dimension(self.max_height),
            inset: self.inset.map(dimension),
            translate: self.translate.map(|(x, y)| (x * factor, y * factor)),
            border_width: self.border_width.map(length),
            radius: self.radius.map(length),
            shadow: self.shadow.as_ref().map(|shadows| shadows.iter().map(shadow).collect()),
            font_size: length(self.font_size),
            line_height: length(self.line_height),
            vertical_align: length(self.vertical_align),
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Dimension, Shadow, Style};

    #[test]
    fn a_zoom_multiplies_lengths_in_pixels() {
        let style = Style {
            width: Some(Dimension::Px(100.0)),
            height: Some(Dimension::Percent(50.0)),
            padding: [Some(4.0), None, Some(8.0), None],
            font_size: Some(14.0),
            radius: [Some(6.0); 4],
            shadow: Some(vec![Shadow { x: 0.0, y: 2.0, blur: 4.0, spread: 0.0, color: Default::default() }]),
            opacity: Some(0.5),
            ..Style::default()
        };
        let zoomed = style.zoomed(2.0);
        assert_eq!(zoomed.width, Some(Dimension::Px(200.0)));
        assert_eq!(zoomed.height, Some(Dimension::Percent(50.0)));
        assert_eq!(zoomed.padding, [Some(8.0), None, Some(16.0), None]);
        assert_eq!(zoomed.font_size, Some(28.0));
        assert_eq!(zoomed.radius, [Some(12.0); 4]);
        assert_eq!(zoomed.shadow.unwrap()[0].blur, 8.0);
        assert_eq!(zoomed.opacity, Some(0.5));
    }

    #[test]
    fn the_diagonal_resize_cursors_are_gpuis() {
        let mut style = Style::default();
        assert!(style.set("cursor", &serde_json::json!("nwse-resize")));
        assert_eq!(style.cursor, Some(gpui::CursorStyle::ResizeUpLeftDownRight));
        assert!(style.set("cursor", &serde_json::json!("nesw-resize")));
        assert_eq!(style.cursor, Some(gpui::CursorStyle::ResizeUpRightDownLeft));
    }
}

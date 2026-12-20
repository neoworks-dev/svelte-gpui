// The style object a primitive takes. It crosses to the host as JSON, which parses
// each distinct string once; host/src/style.rs reads exactly these names.

/** Pixels, a share of the parent (`"50%"`, `"full"`), or `"auto"`. */
export type Size = number | `${number}%` | "full" | "auto";

/** `"#rgb"`, `"#rrggbb"`, `"#rrggbbaa"`, `"rgb(…)"`, `"rgba(…)"` or `"transparent"`. */
export type Color = string;

/** One value for every side, `[vertical, horizontal]`, or `[top, right, bottom, left]`. */
export type Sides<T> = T | [T, T] | [T, T, T, T];

export type Align = "start" | "center" | "end" | "stretch" | "baseline";

export interface Shadow {
  x?: number;
  y?: number;
  blur?: number;
  spread?: number;
  color?: Color;
}

/** How a canvas stroke or line is drawn. */
export interface Pen {
  color?: Color;
  width?: number;
}

/** How a scroller's overlay scrollbar looks. `scrollbar={false}` hides it. */
export interface Scrollbar {
  /** The thumb's colour. Without one it is the text colour around the scroller, translucent. */
  color?: Color;
  /** The thumb's colour while the pointer is near it or holds it. */
  activeColor?: Color;
  /** The thumb's thickness in pixels while idle; it is a little thicker while the pointer is near. The default is 6. */
  width?: number;
}

/** One end of a gradient: a colour, or a colour and where it sits along the gradient line. */
export type GradientStop = Color | { color: Color; at?: number };

/**
 * A linear gradient between two colours. The renderer draws exactly two stops; a gradient
 * with more bands is two boxes, or a box over a box.
 */
export interface LinearGradient {
  /**
   * Degrees as in CSS: 0 points up and a larger angle turns clockwise, so 180 runs downwards.
   * Or a side: `"to top"`, `"to right"`, `"to bottom"` or `"to left"`. The default is `"to bottom"`.
   */
  angle?: number | "to top" | "to right" | "to bottom" | "to left";
  /** The colour at the start. Its `at` is 0 unless it says otherwise. */
  from: GradientStop;
  /** The colour at the end. Its `at` is 1 unless it says otherwise. */
  to: GradientStop;
}

export interface Transition {
  duration?: number;
  delay?: number;
  /** `"spring"`: `scale` overshoots and settles, for presses and pops; colours and opacity ease as `"ease"`. */
  easing?: "linear" | "ease" | "ease-in" | "ease-out" | "ease-in-out" | "spring";
  /**
   * The scale's own timing, so a hover colour can take 120 ms while a press springs over 400:
   * `{ duration: 120, scale: { duration: 400, easing: "spring" } }`. Without it the scale eases like the rest.
   */
  scale?: number | { duration?: number; easing?: Transition["easing"] };
}

export interface Style {
  // Layout. Every primitive is a flex container; views stack their children.
  display?: "flex" | "none";
  direction?: "row" | "column";
  wrap?: boolean;
  /** Grow from nothing to fill what is left, as React Native's `flex: 1`. */
  flex?: number;
  grow?: number;
  shrink?: number;
  basis?: Size;
  align?: Align;
  alignSelf?: Align;
  justify?: "start" | "center" | "end" | "between" | "around";
  gap?: number;
  rowGap?: number;
  columnGap?: number;
  padding?: Sides<number>;
  paddingX?: number;
  paddingY?: number;
  paddingTop?: number;
  paddingRight?: number;
  paddingBottom?: number;
  paddingLeft?: number;
  margin?: Sides<Size>;
  marginX?: Size;
  marginY?: Size;
  marginTop?: Size;
  marginRight?: Size;
  marginBottom?: Size;
  marginLeft?: Size;

  // Size and position.
  width?: Size;
  height?: Size;
  /** Width and height at once. */
  size?: Size;
  minWidth?: Size;
  minHeight?: Size;
  maxWidth?: Size;
  maxHeight?: Size;
  aspectRatio?: number;
  position?: "relative" | "absolute";
  inset?: Sides<Size>;
  top?: Size;
  right?: Size;
  bottom?: Size;
  left?: Size;
  overflow?: "visible" | "hidden";
  /** Moves the element from where layout put it, in pixels: `[x, y]`. */
  translate?: [number, number];
  /**
   * Paints the element and everything in it larger or smaller around its centre: `0.94` while a
   * button is held, `1.25` for a pop. Layout and hit testing keep the real box, so nothing around it
   * moves. It eases under `transition`, and springs with `easing: "spring"`. In `active`, it needs a
   * `transition` on the element: the host then lays the pressed style over the style itself.
   */
  scale?: number;
  /**
   * Multiplies every length in the element and everything inside it, as CSS's `zoom` does:
   * sizes, positions, padding, gaps, borders, radii, shadows and text. Zooms inside multiply.
   */
  zoom?: number;

  // Paint.
  /** A colour, or a linear gradient. */
  background?: Color | LinearGradient;
  opacity?: number;
  borderWidth?: Sides<number>;
  borderTopWidth?: number;
  borderRightWidth?: number;
  borderBottomWidth?: number;
  borderLeftWidth?: number;
  borderColor?: Color;
  /** All corners, or `[topLeft, topRight, bottomRight, bottomLeft]`. */
  radius?: number | [number, number, number, number];
  shadow?: Shadow | Shadow[] | null;
  cursor?: "default" | "pointer" | "text" | "grab" | "grabbing" | "crosshair" | "col-resize" | "row-resize" | "nwse-resize" | "nesw-resize" | "not-allowed";
  /** Eases changes of colour, gradient, opacity and scale, including hover and press: a duration in milliseconds, or the details. */
  transition?: number | Transition;

  // Text. Children inherit these.
  color?: Color;
  fontSize?: number;
  fontWeight?: number | "normal" | "medium" | "semibold" | "bold";
  /** `"sans"`, `"mono"`, or the name of an installed font. */
  fontFamily?: string;
  /** In pixels. */
  lineHeight?: number;
  italic?: boolean;
  underline?: boolean;
  strikethrough?: boolean;
  textAlign?: "left" | "center" | "right";
  nowrap?: boolean;
  /**
   * `"anywhere"` breaks a word longer than the line between letters, as CSS does, so a long URL
   * or path wraps inside its box instead of widening it. By default (`"normal"`) a text is never
   * narrower than its longest word.
   */
  overflowWrap?: "normal" | "anywhere";
  /** One line, cut off with an ellipsis. */
  truncate?: boolean;
  maxLines?: number;
  uppercase?: boolean;
  /**
   * Lets the pointer select the text under this element, as on a web page: drag, double-click a word,
   * triple-click a paragraph, Ctrl+C. A button, a field, an overlay and a view that listens for `onpress`
   * or `ondown` stop it for what is inside them unless their own style says `selectable: true`.
   */
  selectable?: boolean;
  /** The highlight behind selected text. */
  selectionColor?: Color;
  /**
   * For an element inside a `Text`, which sits on the line's baseline: how far up it moves, in
   * pixels, as in CSS. A negative value lowers it, so a formula's depth hangs below the line.
   */
  verticalAlign?: number;
}

/** A style as the host reads it, or nothing. */
export function encode(style: Style | null | undefined): string | undefined {
  if (style === null || style === undefined) {
    return undefined;
  }
  return JSON.stringify(style);
}

/** Lays styles over each other, later ones winning, skipping the ones that are off. */
export function merge(...styles: (Style | null | undefined | false)[]): Style {
  const out: Style = {};
  for (const style of styles) {
    if (style) {
      Object.assign(out, style);
    }
  }
  return out;
}

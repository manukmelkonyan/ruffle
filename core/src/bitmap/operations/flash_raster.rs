//! Flash Player's 4x4 anti-aliased rasterization of vector content, used by `BitmapData.draw()`
//! at HIGH and BEST quality so that drawn pixels (e.g. collision masks) match Flash exactly.
//!
//! This is a port of a black-box model fitted against Flash Player 32 captures. Coordinates are
//! integer sub-pixels ("su", 1/4 pixel = 5 twips): sub-row `j` samples at `y = j`, and sample `i`
//! at `x = i + 0.5`. Where an edge crosses a sub-row it toggles the parity of its two fills (or,
//! for the non-zero fills strokes are drawn as, changes their winding); each covered sample blends
//! its active fills from the topmost down (see [`Pass::color`]), and each pixel averages its 16
//! samples.
//!
//! Content is drawn in passes onto a premultiplied buffer. Colour transforms, `clipDepth` masks
//! and blend modes are resolved per sample within a pass. An object with colour matrix filters is
//! drawn into a layer of its own, filtered and composited (see [`Layer`]).
//!
//! Anything else makes [`draw`] return `None`, and the caller falls back to the GPU.

use crate::bitmap::bitmap_data::{BitmapData, Color};
use crate::context::UpdateContext;
use crate::display_object::scaling_grid::{ScalingGridMapping, sliced_content_bounds};
use crate::display_object::{Depth, DisplayObject, TDisplayObject, TDisplayObjectContainer};
use ruffle_render::bitmap::PixelRegion;
use ruffle_render::blend::ExtendedBlendMode;
use ruffle_render::filters::Filter;
use ruffle_render::matrix::Matrix;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
use std::ops::Range;
use swf::{
    ColorTransform, FillStyle, Gradient, GradientInterpolation, GradientSpread, LineCapStyle,
    LineJoinStyle, LineStyle, ShapeFlag, ShapeRecord, Twips,
};

/// Content reaching further than this (in su) is left to the GPU, which keeps every coordinate
/// exact in `f32`, as the model requires, and the integer arithmetic far from overflowing.
const MAX_COORD: f64 = (1 << 22) as f64;

type Point = [i32; 2];

/// Premultiplied (A, R, G, B).
type Argb = [u32; 4];

/// Draws `object`'s content, transformed by `matrix` (its own transform is not applied), onto
/// `target`. Returns `None`, leaving `target` untouched, if the content isn't supported.
pub(super) fn draw<'gc>(
    context: &mut UpdateContext<'gc>,
    target: BitmapData<'gc>,
    object: DisplayObject<'gc>,
    matrix: Matrix,
) -> Option<()> {
    let root = Transform::root(Affine::from(matrix));
    let mut builder = Builder::default();
    if builder.add_root(object, root).is_none() {
        tracing::debug!(
            "flash_raster: unsupported content in {:?}, using the GPU path",
            object.name()
        );
        return None;
    }
    let content = builder.finish();
    let frame = Frame {
        width: target.width() as i32,
        height: target.height() as i32,
        root_frac: root.origin.map(|o| (o as i32).rem_euclid(4)),
    };
    let Some(region) = content.extent(&frame).and_then(|r| r.clamp(&frame)) else {
        return Some(());
    };

    let target = target.sync(context.renderer);
    let mut write = target.borrow_mut(context.gc());
    let opaque = !write.transparency();
    let mut buffer = Buffer::new(region);
    for (i, (x, y)) in region.pixels().enumerate() {
        let c = write.get_pixel32_raw(x as u32, y as u32);
        buffer.px[i] = [c.alpha(), c.red(), c.green(), c.blue()];
    }
    let original = buffer.px.clone();
    content.render(&mut buffer, &frame);
    for (i, (x, y)) in region.pixels().enumerate() {
        if buffer.px[i] != original[i] {
            let [a, r, g, b] = buffer.px[i];
            let a = if opaque { 255 } else { a };
            write.set_pixel32_raw(x as u32, y as u32, Color::rgba(r, g, b, a));
        }
    }
    write.set_cpu_dirty(
        context.gc(),
        PixelRegion {
            x_min: region.x0 as u32,
            y_min: region.y0 as u32,
            x_max: region.x1 as u32,
            y_max: region.y1 as u32,
        },
    );
    Some(())
}

/// The drawn target's size, and the sub-pixel part of the draw translation.
struct Frame {
    width: i32,
    height: i32,
    root_frac: [i32; 2],
}

impl Frame {
    /// The pixels of a layer whose content spans `bounds` (in su). Flash measures them without the
    /// sub-pixel part of the draw translation, and keeps a sub-pixel more on the right and bottom.
    fn layer_rect(&self, [x0, y0, x1, y1]: [i32; 4]) -> Rect {
        let [fx, fy] = self.root_frac;
        Rect {
            x0: (x0 - fx).div_euclid(4),
            y0: (y0 - fy).div_euclid(4),
            x1: (x1 - fx + 1).div_euclid(4) + 1,
            y1: (y1 - fy + 1).div_euclid(4) + 1,
        }
    }
}

/// A rectangle of pixels, `x1` and `y1` exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl Rect {
    fn union(self, other: Rect) -> Rect {
        Rect {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    fn clamp(self, frame: &Frame) -> Option<Rect> {
        let r = Rect {
            x0: self.x0.max(0),
            y0: self.y0.max(0),
            x1: self.x1.min(frame.width),
            y1: self.y1.min(frame.height),
        };
        (r.x0 < r.x1 && r.y0 < r.y1).then_some(r)
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        (self.x0..self.x1).contains(&x) && (self.y0..self.y1).contains(&y)
    }

    fn pixels(self) -> impl Iterator<Item = (i32, i32)> {
        (self.y0..self.y1).flat_map(move |y| (self.x0..self.x1).map(move |x| (x, y)))
    }
}

/// Premultiplied (A, R, G, B) pixels of a region of the target.
struct Buffer {
    rect: Rect,
    px: Vec<[u8; 4]>,
}

impl Buffer {
    fn new(rect: Rect) -> Self {
        let len = ((rect.x1 - rect.x0) * (rect.y1 - rect.y0)) as usize;
        Self {
            rect,
            px: vec![[0; 4]; len],
        }
    }

    fn index(&self, x: i32, y: i32) -> usize {
        ((y - self.rect.y0) * (self.rect.x1 - self.rect.x0) + x - self.rect.x0) as usize
    }
}

#[derive(Default)]
struct Content {
    ops: Vec<Op>,
}

enum Op {
    Pass(Pass),
    Layer(Box<Layer>),
}

impl Content {
    /// The pixels that drawing this content may change.
    fn extent(&self, frame: &Frame) -> Option<Rect> {
        self.ops
            .iter()
            .filter_map(|op| match op {
                Op::Pass(pass) => pass.extent(),
                Op::Layer(layer) => {
                    let rect = frame.layer_rect(layer.bounds);
                    Some(match layer.content.extent(frame) {
                        Some(content) => content.union(rect),
                        None => rect,
                    })
                }
            })
            .reduce(Rect::union)
    }

    fn render(&self, buffer: &mut Buffer, frame: &Frame) {
        for op in &self.ops {
            match op {
                Op::Pass(pass) => pass.rasterize(buffer),
                Op::Layer(layer) => layer.render(buffer, frame),
            }
        }
    }
}

/// An object with colour matrix filters: its content is drawn on its own, clipped to its bounds,
/// filtered, and composited onto what is below it.
struct Layer {
    content: Content,
    /// Quantized colour matrices, see [`quantize_color_matrix`].
    filters: Vec<[i64; 20]>,
    /// The bounds in su of the content's shape points.
    bounds: [i32; 4],
    blend: Option<Blend>,
}

impl Layer {
    fn render(&self, buffer: &mut Buffer, frame: &Frame) {
        let mut own = Buffer::new(buffer.rect);
        self.content.render(&mut own, frame);
        let rect = frame.layer_rect(self.bounds);
        for (px, (x, y)) in own.px.iter_mut().zip(own.rect.pixels()) {
            if !rect.contains(x, y) {
                *px = [0; 4];
            }
        }
        for matrix in &self.filters {
            color_matrix(&mut own, matrix, rect, frame);
        }
        for (dst, src) in buffer.px.iter_mut().zip(&own.px) {
            if *src != [0; 4] {
                let (s, d) = (src.map(u32::from), dst.map(u32::from));
                let color = match self.blend {
                    None => over(s, d),
                    Some(blend) => blend.apply(s, d),
                };
                *dst = color.map(|c| c.min(255) as u8);
            }
        }
    }
}

/// How a pixel is unpremultiplied before a colour matrix applies.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unmultiply {
    /// One of a pair of opaque pixels: as it is.
    Opaque,
    /// One of any other pair: through an 8.8 reciprocal of its alpha.
    Pair,
    /// A pixel on its own: through Flash's usual unpremultiply.
    Single,
}

/// Applies a colour matrix filter that keeps alpha to the pixels of `rect`. In each row, pixels go
/// in pairs from the left, and the last `width % 4` of them one by one. Fitted against Flash's
/// output for every alpha, coefficient and offset range, and for layers at every sub-pixel offset;
/// about 1 in 2000 translucent pixels is a step off.
fn color_matrix(buffer: &mut Buffer, matrix: &[i64; 20], rect: Rect, frame: &Frame) {
    let tail = rect.x1 - (rect.x1 - rect.x0).rem_euclid(4);
    let in_target = |x: i32| (0..frame.width).contains(&x);
    for y in rect.y0.max(buffer.rect.y0)..rect.y1.min(buffer.rect.y1) {
        let mut x = rect.x0;
        while x < rect.x1 {
            let n = if x < tail { 2 } else { 1 };
            let pixels = [x, x + 1];
            let pixels = &pixels[..n];
            let mode = if n == 1 {
                Unmultiply::Single
            } else if pixels
                .iter()
                .all(|&x| in_target(x) && buffer.px[buffer.index(x, y)][0] == 255)
            {
                Unmultiply::Opaque
            } else {
                Unmultiply::Pair
            };
            for &x in pixels.iter().filter(|&&x| in_target(x)) {
                let i = buffer.index(x, y);
                buffer.px[i] = filter_pixel(buffer.px[i], matrix, mode);
            }
            x += n as i32;
        }
    }
}

fn filter_pixel([a, r, g, b]: [u8; 4], matrix: &[i64; 20], mode: Unmultiply) -> [u8; 4] {
    let alpha = i64::from(a);
    let input: [i64; 4] = if mode == Unmultiply::Opaque || a == 255 && mode == Unmultiply::Single
    {
        [r, g, b, a].map(|c| 256 * i64::from(c))
    } else if mode == Unmultiply::Single {
        let c = Color::rgba(r, g, b, a).to_un_multiplied_alpha();
        [c.red(), c.green(), c.blue(), a].map(|c| 256 * i64::from(c))
    } else {
        let reciprocal = if a > 0 { 65280 / alpha } else { 0 };
        let [r, g, b] = [r, g, b].map(|c| i64::from(c) * reciprocal + 126);
        [r, g, b, 256 * alpha]
    };
    let out: [i64; 4] = std::array::from_fn(|row| {
        let m = &matrix[row * 5..row * 5 + 5];
        let sum = m[4]
            + (0..4)
                .filter(|&k| m[k] != 0)
                .map(|k| (input[k] * m[k]) >> 17)
                .sum::<i64>();
        ((sum + 2) >> 2).clamp(0, 255)
    });
    let a = out[3];
    let color = |c: i64| (if a == 255 { c } else { c * a / 255 }) as u8;
    [a as u8, color(out[0]), color(out[1]), color(out[2])]
}

/// Flash's colour matrix: 11-bit fractional coefficients and offsets in quarters.
fn quantize_color_matrix(matrix: &[f32; 20]) -> [i64; 20] {
    std::array::from_fn(|i| {
        let scale = if i % 5 == 4 { 4.0 } else { 2048.0 };
        js_round(f64::from(matrix[i]) * scale) as i64
    })
}

/// `src` over `dst`, both premultiplied.
fn over(src: Argb, dst: Argb) -> Argb {
    std::array::from_fn(|i| src[i] + ((dst[i] * (256 - src[0])) >> 8))
}

/// The separable blend modes, on premultiplied colours. Fitted against Flash's output for
/// translucent sources and destinations.
#[derive(Clone, Copy, Debug)]
enum Blend {
    Multiply,
    Screen,
    Lighten,
    Darken,
    Difference,
    Add,
    Subtract,
    Overlay,
    HardLight,
}

impl Blend {
    /// `Some(None)` for normal blending, `None` for an unsupported mode.
    fn from_mode(mode: ExtendedBlendMode) -> Option<Option<Self>> {
        Some(Some(match mode {
            ExtendedBlendMode::Normal => return Some(None),
            ExtendedBlendMode::Multiply => Blend::Multiply,
            ExtendedBlendMode::Screen => Blend::Screen,
            ExtendedBlendMode::Lighten => Blend::Lighten,
            ExtendedBlendMode::Darken => Blend::Darken,
            ExtendedBlendMode::Difference => Blend::Difference,
            ExtendedBlendMode::Add => Blend::Add,
            ExtendedBlendMode::Subtract => Blend::Subtract,
            ExtendedBlendMode::Overlay => Blend::Overlay,
            ExtendedBlendMode::HardLight => Blend::HardLight,
            ExtendedBlendMode::Layer
            | ExtendedBlendMode::Invert
            | ExtendedBlendMode::Alpha
            | ExtendedBlendMode::Erase
            | ExtendedBlendMode::Shader => return None,
        }))
    }

    fn apply(self, src: Argb, dst: Argb) -> Argb {
        let (s, d) = (src.map(|c| c as i32), dst.map(|c| c as i32));
        let (sa, da) = (s[0], d[0]);
        let out: [i32; 4] = match self {
            Blend::Add => std::array::from_fn(|i| s[i] + d[i]),
            Blend::Subtract => [sa + da, d[1] - s[1], d[2] - s[2], d[3] - s[3]],
            _ => {
                let screen = |x: i32, y: i32| x * da + y * sa - x * y;
                let term = |x: i32, y: i32| match self {
                    Blend::Multiply => x * y,
                    Blend::Screen => screen(x, y),
                    Blend::Lighten => (x * da).max(y * sa),
                    Blend::Darken => (x * da).min(y * sa),
                    Blend::Difference => (x * da - y * sa).abs(),
                    Blend::Overlay if 2 * y <= da => 2 * x * y,
                    Blend::HardLight if 2 * x <= sa => 2 * x * y,
                    _ => sa * da - 2 * (da - y) * (sa - x) - 1,
                };
                let channel =
                    |i: usize| (s[i] * (255 - da) + d[i] * (255 - sa) + term(s[i], d[i])).div_euclid(255);
                [sa + da * (255 - sa) / 255, channel(1), channel(2), channel(3)]
            }
        };
        out.map(|c| c.clamp(0, 255) as u32)
    }
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    a: Point,
    b: Point,
    /// The control point of a quadratic curve.
    c: Option<Point>,
    f0: u32,
    f1: u32,
}

impl Edge {
    fn points(&self) -> impl Iterator<Item = Point> {
        [self.a, self.b].into_iter().chain(self.c)
    }
}

/// At sample `k`, the parity of fills `f0` and `f1` toggles (fill 0 is no fill). The winding of a
/// non-zero fill changes by `dir` for `f0` and by `-dir` for `f1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Crossing {
    k: i32,
    f0: u32,
    f1: u32,
    /// 1 if the edge goes down (to greater y), -1 if it goes up.
    dir: i8,
}

/// Calls `add` with every crossing of `edges` in the sub-rows `rows`, edge by edge.
fn crossings(edges: &[Edge], rows: &Range<i32>, mut add: impl FnMut(i32, Crossing)) {
    for edge in edges {
        let mut add = |j: i32, k: i32, dir: i8| {
            add(
                j,
                Crossing {
                    k,
                    f0: edge.f0,
                    f1: edge.f1,
                    dir,
                },
            )
        };
        match edge.c {
            None => line(edge.a, edge.b, rows, &mut add),
            Some(c) => curve_pieces(edge.a, c, edge.b, &mut |[a, c, p]| {
                curve_piece(a, c, p, rows, &mut add)
            }),
        }
    }
}

fn line(a: Point, b: Point, rows: &Range<i32>, add: &mut impl FnMut(i32, i32, i8)) {
    let (a, b, dir) = if a[1] <= b[1] { (a, b, 1) } else { (b, a, -1) };
    let (dx, dy) = (i64::from(b[0] - a[0]), i64::from(b[1] - a[1]));
    for j in a[1].max(rows.start)..b[1].min(rows.end) {
        let x = (i64::from(a[0]) * dy + dx * i64::from(j - a[1])) as f64 / dy as f64;
        add(j, rint(x), dir);
    }
}

/// Whether the control point lies at most 2 sub-rows outside the end points' rows.
fn near_rows(a: Point, c: Point, p: Point) -> bool {
    let (lo, hi) = (a[1].min(p[1]), a[1].max(p[1]));
    (c[1] < lo && lo - c[1] < 3) || (c[1] > hi && c[1] - hi < 3)
}

/// Splits a curve into the pieces that are stepped separately.
fn curve_pieces(a: Point, c: Point, p: Point, out: &mut impl FnMut([Point; 3])) {
    // A long curve whose control point lies just outside its end points' rows is halved first,
    // and every half is then treated as a curve of its own.
    if near_rows(a, c, p) {
        halve([a, c, p], 0, &mut |[a, c, p]| {
            short_curve_pieces(a, c, p, out)
        });
    } else {
        short_curve_pieces(a, c, p, out);
    }
}

fn short_curve_pieces(a: Point, mut c: Point, p: Point, out: &mut impl FnMut([Point; 3])) {
    // A control point at most 2 sub-rows outside the end points' rows is pulled back into them.
    if near_rows(a, c, p) {
        c[1] = c[1].clamp(a[1].min(p[1]), a[1].max(p[1]));
    }
    // Split at the y extremum, whose parameter is rounded to 16.16 fixed point.
    let den = a[1] - 2 * c[1] + p[1];
    let t = if den != 0 {
        js_round(f64::from(a[1] - c[1]) / f64::from(den) * 65536.0) / 65536.0
    } else {
        0.0
    };
    if t > 0.0 && t < 1.0 {
        let lerp = |a: i32, c: i32| f64::from(a) + f64::from(c - a) * t;
        let [l, r] = split([a, c, p], lerp, js_round);
        halve(l, 0, out);
        halve(r, 0, out);
    } else {
        halve([a, c, p], 0, out);
    }
}

/// Halves (rounding down) while the chord spans more than 256 su in x or y.
fn halve(piece: [Point; 3], depth: u32, out: &mut impl FnMut([Point; 3])) {
    let [a, _, p] = piece;
    if (p[0] - a[0]).abs().max((p[1] - a[1]).abs()) > 256 && depth < 16 {
        let lerp = |a: i32, c: i32| f64::from(a as f32 + (c - a) as f32 * 0.5);
        let [l, r] = split(piece, lerp, f64::floor);
        halve(l, depth + 1, out);
        halve(r, depth + 1, out);
    } else {
        out(piece);
    }
}

/// De Casteljau split with the interpolation `lerp`: the new control points are rounded with
/// `round`, and the split point is interpolated between the rounded control points, then rounded
/// the same way.
fn split(
    [a, c, p]: [Point; 3],
    lerp: impl Fn(i32, i32) -> f64,
    round: fn(f64) -> f64,
) -> [[Point; 3]; 2] {
    let at = |a: Point, c: Point| -> Point { [0, 1].map(|i| round(lerp(a[i], c[i])) as i32) };
    let (ac, cp) = (at(a, c), at(c, p));
    let m = at(ac, cp);
    [[a, ac, m], [m, cp, p]]
}

fn curve_piece(
    mut a: Point,
    c: Point,
    mut p: Point,
    rows: &Range<i32>,
    add: &mut impl FnMut(i32, i32, i8),
) {
    if a[1] == p[1] {
        return;
    }
    // Nearly straight pieces are drawn as their chord.
    let flatness =
        ((a[0] + p[0]).div_euclid(2) - c[0]).abs() + ((a[1] + p[1]).div_euclid(2) - c[1]).abs();
    if flatness <= 1 {
        return line(a, p, rows, add);
    }
    let dir = if a[1] > p[1] {
        std::mem::swap(&mut a, &mut p);
        -1
    } else {
        1
    };
    if p[1] <= rows.start || a[1] >= rows.end {
        return;
    }
    // Forward differencing in `f32` with 2 steps per sub-row; the first difference omits the
    // `b * h^2` term. Each sub-row takes x of the first step at or below it.
    let n = 2 * (p[1] - a[1]);
    let h = (1.0 / f64::from(n)) as f32;
    let hh = h * h;
    let mut d1 = [0, 1].map(|i| (2 * (c[i] - a[i])) as f32 * h);
    let d2 = [0, 1].map(|i| (2 * (a[i] - 2 * c[i] + p[i])) as f32 * hh);
    let (mut x, mut y) = (a[0] as f32, a[1] as f32);
    let mut i = 0;
    for j in a[1]..p[1].min(rows.end) {
        while i < n && y < j as f32 {
            x += d1[0];
            y += d1[1];
            d1[0] += d2[0];
            d1[1] += d2[1];
            i += 1;
        }
        if j >= rows.start {
            add(j, rint(f64::from(x)), dir);
        }
    }
}

/// Rounds half to even.
fn rint(x: f64) -> i32 {
    x.round_ties_even() as i32
}

/// Rounds half up, like JavaScript's `Math.round`.
fn js_round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// The fills covering the samples between two crossings, and the windings of the non-zero ones.
#[derive(Default)]
struct Active {
    fills: Vec<u32>,
    windings: Vec<(u32, i32)>,
}

impl Active {
    fn clear(&mut self) {
        self.fills.clear();
        self.windings.clear();
    }

    /// Crosses an edge of `fill`, which is non-zero if `nonzero[fill]` is set.
    fn cross(&mut self, fill: u32, dir: i32, nonzero: &[bool]) {
        if !nonzero.get(fill as usize).copied().unwrap_or(false) {
            match self.fills.iter().position(|&f| f == fill) {
                Some(i) => {
                    self.fills.swap_remove(i);
                }
                None => self.fills.push(fill),
            }
            return;
        }
        match self.windings.iter().position(|&(f, _)| f == fill) {
            Some(i) => {
                self.windings[i].1 += dir;
                if self.windings[i].1 == 0 {
                    self.windings.swap_remove(i);
                    if let Some(i) = self.fills.iter().position(|&f| f == fill) {
                        self.fills.swap_remove(i);
                    }
                }
            }
            None => {
                self.windings.push((fill, dir));
                self.fills.push(fill);
            }
        }
    }
}

/// Adds the premultiplied (A, R, G, B) samples of one sub-row's sorted crossings `row` to the
/// per-pixel `sums` of pixel row `py`, which cover `columns`. `nonzero[fill]` is set for the
/// fills that cover by non-zero winding rather than parity. `color` gives the colour of a pixel's
/// samples covered by the given fills, topmost first.
fn accumulate(
    row: &[Crossing],
    columns: Range<u32>,
    py: u32,
    sums: &mut [[u32; 4]],
    active: &mut Active,
    nonzero: &[bool],
    color: &mut impl FnMut(&[u32], u32, u32) -> Argb,
) {
    // Crossings outside the columns are clamped to them: they still toggle parity.
    let (lo, hi) = (4 * columns.start as i32, 4 * columns.end as i32);
    active.clear();
    let mut prev = lo;
    for i in 0..=row.len() {
        let k = row.get(i).map_or(hi, |crossing| crossing.k.clamp(lo, hi));
        if k > prev && !active.fills.is_empty() {
            let active = &mut active.fills;
            active.sort_unstable_by(|a, b| b.cmp(a));
            let mut s = prev;
            while s < k {
                let px = s >> 2;
                let end = k.min((px + 1) << 2);
                let color = color(active, px as u32, py);
                let sum = &mut sums[(px - (lo >> 2)) as usize];
                for (sum, color) in sum.iter_mut().zip(color) {
                    *sum += color * (end - s) as u32;
                }
                s = end;
            }
        }
        prev = prev.max(k);
        let Some(crossing) = row.get(i) else {
            break;
        };
        let dir = i32::from(crossing.dir);
        for (fill, dir) in [(crossing.f0, dir), (crossing.f1, -dir)] {
            if fill != 0 {
                active.cross(fill, dir, nonzero);
            }
        }
    }
}

/// The premultiplied colour of a sample covered by `fills`, topmost first: a translucent fill shows
/// the ones below it through as `src + ((dst * (256 - src_alpha)) >> 8)` per channel. Fitted
/// against a map whose ground has a translucent style layer over opaque ones.
fn composite(
    fills: &[u32],
    px: u32,
    py: u32,
    paint: &mut impl FnMut(u32, u32, u32) -> [u32; 4],
) -> [u32; 4] {
    let top = paint(fills[0], px, py);
    if top[0] >= 255 || fills.len() == 1 {
        return top;
    }
    let below = composite(&fills[1..], px, py, paint);
    std::array::from_fn(|i| top[i] + ((below[i] * (256 - top[0])) >> 8))
}

#[derive(Clone, Copy, Debug)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
}

impl Affine {
    fn concat(&self, other: &Affine) -> Affine {
        Affine {
            a: self.a * other.a + self.c * other.b,
            b: self.b * other.a + self.d * other.b,
            c: self.a * other.c + self.c * other.d,
            d: self.b * other.c + self.d * other.d,
            tx: self.a * other.tx + self.c * other.ty + self.tx,
            ty: self.b * other.tx + self.d * other.ty + self.ty,
        }
    }

    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.tx,
            self.b * x + self.d * y + self.ty,
        )
    }

    fn inverse(&self) -> Option<Affine> {
        let det = self.a * self.d - self.b * self.c;
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Affine {
            a,
            b,
            c,
            d,
            tx: -(a * self.tx + c * self.ty),
            ty: -(b * self.tx + d * self.ty),
        })
    }
}

impl From<Matrix> for Affine {
    fn from(m: Matrix) -> Self {
        Affine {
            a: m.a.into(),
            b: m.b.into(),
            c: m.c.into(),
            d: m.d.into(),
            tx: m.tx.get().into(),
            ty: m.ty.get().into(),
        }
    }
}

impl From<&swf::Matrix> for Affine {
    fn from(m: &swf::Matrix) -> Self {
        Affine {
            a: m.a.to_f64(),
            b: m.b.to_f64(),
            c: m.c.to_f64(),
            d: m.d.to_f64(),
            tx: m.tx.get().into(),
            ty: m.ty.get().into(),
        }
    }
}

/// Where content lands on the target. Flash keeps translations in whole sub-pixels: the drawn
/// object's translation is truncated toward zero (so 6171 twips move it by 1234 sub-pixels), and
/// every nested object's offset, transformed by its parent, is rounded on its own, halves to even.
#[derive(Clone, Copy, Debug)]
struct Transform {
    /// From the content's twips to the target's twips, for fill paints.
    matrix: Affine,
    /// The translation in whole sub-pixels.
    origin: [f64; 2],
}

impl Transform {
    fn root(matrix: Affine) -> Self {
        Self {
            matrix,
            origin: [(matrix.tx / 5.0).trunc(), (matrix.ty / 5.0).trunc()],
        }
    }

    fn child(&self, local: &Affine) -> Self {
        let (dx, dy) = self.linear(local.tx, local.ty);
        Self {
            matrix: self.matrix.concat(local),
            origin: [
                self.origin[0] + (dx / 5.0).round_ties_even(),
                self.origin[1] + (dy / 5.0).round_ties_even(),
            ],
        }
    }

    fn linear(&self, x: f64, y: f64) -> (f64, f64) {
        let m = &self.matrix;
        (m.a * x + m.c * y, m.b * x + m.d * y)
    }

    /// Snaps a point in the content's twips to sub-pixels, rounding the linear part to the nearest
    /// sub-pixel with halves to even.
    fn snap(&self, x: f64, y: f64) -> Option<Point> {
        let (lx, ly) = self.linear(x, y);
        let snap = |linear: f64, origin: f64| {
            let su = (linear / 5.0).round_ties_even() + origin;
            (su.abs() <= MAX_COORD).then_some(su as i32)
        };
        Some([snap(lx, self.origin[0])?, snap(ly, self.origin[1])?])
    }
}

/// The content of a sprite with an active scaling grid. Flash maps its shapes' points into the
/// sprite's parent space (through the slices, then by the sprite's offset, in whole twips) and
/// transforms them from there with the parent's transform.
struct Slicing {
    mapping: ScalingGridMapping,
    /// The sprite's offset in its parent, in twips.
    offset: (f64, f64),
    parent: Transform,
}

impl Slicing {
    fn new(owner: DisplayObject<'_>, parent: &Transform) -> Option<Self> {
        if !owner.scaling_grid().is_valid() {
            return None;
        }
        let matrix = owner.base().matrix();
        let mapping =
            ScalingGridMapping::new(owner.scaling_grid(), sliced_content_bounds(owner), &matrix)?;
        Some(Self {
            mapping,
            offset: (matrix.tx.get().into(), matrix.ty.get().into()),
            parent: *parent,
        })
    }
}

/// How the points of a shape are placed.
enum Placement<'a> {
    Plain(&'a Transform),
    /// A shape in a sliced sprite, `local` being the shape's matrix in the sprite.
    Sliced {
        slicing: &'a Slicing,
        local: Affine,
    },
}

impl Placement<'_> {
    fn snap(&self, point: swf::Point<Twips>) -> Option<Point> {
        let (x, y) = (f64::from(point.x.get()), f64::from(point.y.get()));
        match self {
            Placement::Plain(transform) => transform.snap(x, y),
            Placement::Sliced { slicing, local } => {
                let (x, y) = slicing.mapping.map_exact(local.apply(x, y));
                slicing.parent.snap(
                    (x + slicing.offset.0).round(),
                    (y + slicing.offset.1).round(),
                )
            }
        }
    }

    /// Whether the slices map a segment through `points` exactly, which holds unless it crosses
    /// a grid line other than along it. Flash's handling of the other segments isn't modelled.
    fn maps_exactly(&self, points: &[swf::Point<Twips>]) -> bool {
        let Placement::Sliced { slicing, local } = self else {
            return true;
        };
        let points: Vec<(f64, f64)> = points
            .iter()
            .map(|p| local.apply(p.x.get().into(), p.y.get().into()))
            .collect();
        let grid = slicing.mapping.grid_lines();
        (0..2).all(|axis| {
            let coord = |p: &(f64, f64)| if axis == 0 { p.0 } else { p.1 };
            let other = |p: &(f64, f64)| if axis == 0 { p.1 } else { p.0 };
            let (lo, hi) = points
                .iter()
                .map(coord)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(v), hi.max(v))
                });
            let crosses = grid[axis].iter().any(|&line| lo < line && line < hi);
            !crosses || (points.len() == 2 && other(&points[0]) == other(&points[1]))
        })
    }
}

/// Edges in sub-pixels and their fills, drawn together: fill `n` is `fills[n - 1]`, and a higher
/// fill is drawn above a lower one.
#[derive(Default)]
struct Pass {
    edges: Vec<Edge>,
    fills: Vec<Fill>,
    /// Objects with a blend mode, whose fills are composited on their own in each sample.
    groups: Vec<Group>,
    /// Sets of masks, all of which must cover a sample for a fill clipped by the set to show.
    clips: Vec<Vec<u32>>,
    masks: u32,
}

struct Fill {
    paint: Paint,
    role: Role,
    /// Whether the fill covers by non-zero winding, as strokes do, rather than by parity.
    nonzero: bool,
}

#[derive(Clone, Copy)]
enum Role {
    Paint {
        clip: Option<u32>,
        group: Option<u32>,
    },
    /// A fill of the mask with this index, which isn't drawn.
    Mask(u32),
}

struct Group {
    blend: Blend,
    parent: Option<u32>,
}

#[derive(Default)]
struct Scratch {
    masks: Vec<u32>,
    visible: Vec<u32>,
    stack: Vec<(Option<u32>, Option<Argb>)>,
}

impl Pass {
    fn add_group(&mut self, blend: Blend, parent: Option<u32>) -> u32 {
        self.groups.push(Group { blend, parent });
        self.groups.len() as u32 - 1
    }

    fn add_mask(&mut self) -> u32 {
        self.masks += 1;
        self.masks - 1
    }

    fn add_clip(&mut self, outer: Option<u32>, masks: impl Iterator<Item = u32>) -> u32 {
        let mut set = outer.map_or_else(Vec::new, |c| self.clips[c as usize].clone());
        set.extend(masks);
        self.clips.push(set);
        self.clips.len() as u32 - 1
    }

    fn extent(&self) -> Option<Rect> {
        let mut points = self.edges.iter().flat_map(Edge::points);
        let first = points.next()?;
        let [x0, y0, x1, y1] = points.fold([first[0], first[1], first[0], first[1]], |b, p| {
            [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
        });
        Some(Rect {
            x0: x0.div_euclid(4),
            y0: y0.div_euclid(4),
            x1: x1.div_euclid(4) + 1,
            y1: y1.div_euclid(4) + 1,
        })
    }

    fn rasterize(&self, buffer: &mut Buffer) {
        let region = buffer.rect;
        let (y_min, y_max) = self
            .edges
            .iter()
            .flat_map(Edge::points)
            .fold((i32::MAX, i32::MIN), |(lo, hi), p| {
                (lo.min(p[1]), hi.max(p[1]))
            });
        let sub_rows = y_min.max(4 * region.y0)..y_max.min(4 * region.y1);
        if sub_rows.is_empty() {
            return;
        }

        let mut rows = vec![Vec::new(); sub_rows.len()];
        crossings(&self.edges, &sub_rows, |j, crossing| {
            rows[(j - sub_rows.start) as usize].push(crossing)
        });
        for row in &mut rows {
            row.sort_by_key(|crossing| crossing.k);
        }

        let (lo, hi) = (4 * region.x0, 4 * region.x1);
        let Some((k_min, k_max)) = rows
            .iter()
            .flatten()
            .map(|crossing| crossing.k.clamp(lo, hi))
            .fold(None, |bounds, k| match bounds {
                None => Some((k, k)),
                Some((a, b)) => Some((k.min(a), k.max(b))),
            })
        else {
            return;
        };
        let columns = (k_min >> 2) as u32..((k_max + 3) >> 2) as u32;
        let pixel_rows = (sub_rows.start >> 2) as u32..((sub_rows.end + 3) >> 2) as u32;
        if columns.is_empty() {
            return;
        }

        let nonzero: Vec<bool> = if self.fills.iter().any(|fill| fill.nonzero) {
            std::iter::once(false)
                .chain(self.fills.iter().map(|fill| fill.nonzero))
                .collect()
        } else {
            Vec::new()
        };
        let mut scratch = Scratch::default();
        let mut color = |fills: &[u32], px: u32, py: u32| self.color(fills, px, py, &mut scratch);
        let mut sums = vec![[0; 4]; columns.len()];
        let mut active = Active::default();
        for py in pixel_rows {
            sums.fill([0; 4]);
            for j in 4 * py as i32..4 * py as i32 + 4 {
                if let Some(row) = usize::try_from(j - sub_rows.start)
                    .ok()
                    .and_then(|i| rows.get(i))
                {
                    accumulate(
                        row,
                        columns.clone(),
                        py,
                        &mut sums,
                        &mut active,
                        &nonzero,
                        &mut color,
                    );
                }
            }
            for (x, sum) in columns.clone().zip(&sums) {
                let pixel = sum.map(|v| v >> 4);
                if pixel == [0; 4] {
                    continue;
                }
                let i = buffer.index(x as i32, py as i32);
                buffer.px[i] = over(pixel, buffer.px[i].map(u32::from)).map(|c| c.min(255) as u8);
            }
        }
    }

    /// The colour of a sample covered by the fills `active`, topmost first. Fills of a mask aren't
    /// drawn, and a clipped fill shows only where all its masks cover the sample.
    fn color(&self, active: &[u32], px: u32, py: u32, scratch: &mut Scratch) -> Argb {
        let mut paint = |fill: u32, px: u32, py: u32| self.fills[fill as usize - 1].paint.color_at(px, py);
        if self.groups.is_empty() && self.masks == 0 {
            return composite(active, px, py, &mut paint);
        }
        let Scratch {
            masks,
            visible,
            stack,
        } = scratch;
        masks.clear();
        masks.extend(active.iter().filter_map(|&f| match self.fills[f as usize - 1].role {
            Role::Mask(mask) => Some(mask),
            Role::Paint { .. } => None,
        }));
        visible.clear();
        visible.extend(active.iter().copied().filter(|&f| {
            match self.fills[f as usize - 1].role {
                Role::Mask(_) => false,
                Role::Paint { clip, .. } => clip
                    .is_none_or(|clip| self.clips[clip as usize].iter().all(|m| masks.contains(m))),
            }
        }));
        if visible.is_empty() {
            [0; 4]
        } else if self.groups.is_empty() {
            composite(visible, px, py, &mut paint)
        } else {
            self.composite_groups(visible, px, py, stack)
        }
    }

    /// Composites `fills`, topmost first, from the bottom up. The fills of an object with a blend
    /// mode are composited on their own, and the result blended onto the fills below them.
    fn composite_groups(
        &self,
        fills: &[u32],
        px: u32,
        py: u32,
        stack: &mut Vec<(Option<u32>, Option<Argb>)>,
    ) -> Argb {
        stack.clear();
        stack.push((None, None));
        for &f in fills.iter().rev() {
            let fill = &self.fills[f as usize - 1];
            let Role::Paint { group, .. } = fill.role else {
                continue;
            };
            while stack.len() > 1 && !self.within(group, stack.last().unwrap().0) {
                self.pop_group(stack);
            }
            let (top, depth) = (stack.last().unwrap().0, stack.len());
            let mut g = group;
            while g != top {
                let id = g.unwrap();
                stack.insert(depth, (Some(id), None));
                g = self.groups[id as usize].parent;
            }
            let color = fill.paint.color_at(px, py);
            let acc = &mut stack.last_mut().unwrap().1;
            *acc = Some(match *acc {
                None => color,
                Some(below) => over(color, below),
            });
        }
        while stack.len() > 1 {
            self.pop_group(stack);
        }
        stack[0].1.unwrap_or([0; 4])
    }

    /// Whether `group` is `ancestor` or nested in it.
    fn within(&self, mut group: Option<u32>, ancestor: Option<u32>) -> bool {
        while let Some(id) = group {
            if Some(id) == ancestor {
                return true;
            }
            group = self.groups[id as usize].parent;
        }
        false
    }

    fn pop_group(&self, stack: &mut Vec<(Option<u32>, Option<Argb>)>) {
        let Some((Some(group), Some(color))) = stack.pop() else {
            return;
        };
        if color == [0; 4] {
            return;
        }
        let below = &mut stack.last_mut().unwrap().1;
        *below = Some(self.groups[group as usize].blend.apply(color, below.unwrap_or([0; 4])));
    }
}

/// A colour transform as 8.8 multipliers and adds, (R, G, B, A).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cx {
    mult: [i32; 4],
    add: [i32; 4],
}

impl Cx {
    const IDENTITY: Cx = Cx {
        mult: [256; 4],
        add: [0; 4],
    };

    /// Flash concatenates nested colour transforms in integers, and applies the result once.
    fn concat(&self, child: &ColorTransform) -> Cx {
        let mult = [
            child.r_multiply,
            child.g_multiply,
            child.b_multiply,
            child.a_multiply,
        ]
        .map(|m| i32::from(m.get()));
        let add = [child.r_add, child.g_add, child.b_add, child.a_add].map(i32::from);
        Cx {
            mult: std::array::from_fn(|i| (self.mult[i] * mult[i]) >> 8),
            add: std::array::from_fn(|i| ((self.mult[i] * add[i]) >> 8) + self.add[i]),
        }
    }

    fn apply(&self, color: swf::Color) -> swf::Color {
        let c = |i: usize, v: u8| ((i32::from(v) * self.mult[i]) >> 8) + self.add[i];
        let c = |i: usize, v: u8| c(i, v).clamp(0, 255) as u8;
        swf::Color {
            r: c(0, color.r),
            g: c(1, color.g),
            b: c(2, color.b),
            a: c(3, color.a),
        }
    }
}

/// Collects drawing operations: fills go into the current pass until a layer interrupts it.
#[derive(Default)]
struct Builder {
    ops: Vec<Op>,
    pass: Pass,
    /// The bounds in su of every shape point added, masks excepted.
    bounds: Option<[i32; 4]>,
}

fn unsupported<T>(object: DisplayObject<'_>, what: impl std::fmt::Debug) -> Option<T> {
    tracing::debug!("flash_raster: unsupported {:?}: {:?}", object.name(), what);
    None
}

impl Builder {
    fn finish(mut self) -> Content {
        self.flush();
        Content { ops: self.ops }
    }

    fn flush(&mut self) {
        let pass = std::mem::take(&mut self.pass);
        if !pass.edges.is_empty() {
            self.ops.push(Op::Pass(pass));
        }
    }

    fn extend_bounds(&mut self, [x0, y0, x1, y1]: [i32; 4]) {
        self.bounds = Some(match self.bounds {
            None => [x0, y0, x1, y1],
            Some(b) => [b[0].min(x0), b[1].min(y0), b[2].max(x1), b[3].max(y1)],
        });
    }

    /// The drawn object's own colour transform doesn't apply; its blend mode and filters aren't
    /// modelled.
    fn add_root(&mut self, object: DisplayObject<'_>, transform: Transform) -> Option<()> {
        if !object.filters().is_empty() || object.blend_mode() != ExtendedBlendMode::Normal {
            return unsupported(object, "filters or blend mode on the drawn object");
        }
        self.add_object(object, transform, Cx::IDENTITY, None, None, None)
    }

    /// Adds `object`, whose colour transform `ct` already includes its own. `clip` and `group`
    /// are the masks and blend group it is in. `slicing` is set for a sprite whose scaling grid
    /// applies, and for the shapes in it.
    fn add_object(
        &mut self,
        object: DisplayObject<'_>,
        transform: Transform,
        ct: Cx,
        clip: Option<u32>,
        group: Option<u32>,
        slicing: Option<&Slicing>,
    ) -> Option<()> {
        if object.maskee().is_some() || object.masker().is_some() {
            return unsupported(object, "mask property");
        }
        if object.is_bitmap_cached_preference()
            || object.scroll_rect().is_some()
            || object.has_scroll_rect()
            || object.opaque_background().is_some()
        {
            return unsupported(object, "cacheAsBitmap, scrollRect or opaqueBackground");
        }
        let Some(blend) = Blend::from_mode(object.blend_mode()) else {
            return unsupported(object, object.blend_mode());
        };
        let mut filters = Vec::new();
        for filter in object.filters().iter() {
            let Filter::ColorMatrixFilter(filter) = filter else {
                return unsupported(object, filter);
            };
            // Flash's arithmetic for a matrix that changes alpha isn't modelled.
            if filter.matrix[15..] != [0.0, 0.0, 0.0, 1.0, 0.0] {
                return unsupported(object, filter);
            }
            // An identity matrix leaves the pixels alone, but the object is still drawn as a layer.
            if filter.matrix != swf::ColorMatrixFilter::default().matrix {
                filters.push(quantize_color_matrix(&filter.matrix));
            }
        }

        if object.filters().is_empty() {
            let group = match blend {
                Some(blend) => Some(self.pass.add_group(blend, group)),
                None => group,
            };
            return self.add_content(object, transform, ct, clip, group, slicing);
        }
        if clip.is_some() || group.is_some() {
            return unsupported(object, "filters under a mask or a blend mode");
        }
        self.flush();
        let mut layer = Builder::default();
        layer.add_content(object, transform, ct, None, None, slicing)?;
        let Some(bounds) = layer.bounds else {
            return Some(());
        };
        self.extend_bounds(bounds);
        self.ops.push(Op::Layer(Box::new(Layer {
            content: layer.finish(),
            filters,
            bounds,
            blend,
        })));
        Some(())
    }

    fn add_content(
        &mut self,
        object: DisplayObject<'_>,
        transform: Transform,
        ct: Cx,
        clip: Option<u32>,
        group: Option<u32>,
        slicing: Option<&Slicing>,
    ) -> Option<()> {
        match object {
            DisplayObject::Graphic(graphic) => match graphic.drawing() {
                Some(drawing) if drawing.is_empty() => Some(()),
                Some(_) => unsupported(object, "drawing"),
                None => {
                    let placement = match slicing {
                        Some(slicing) => Placement::Sliced {
                            slicing,
                            local: Affine::from(graphic.base().matrix()),
                        },
                        None => Placement::Plain(&transform),
                    };
                    let role = Role::Paint { clip, group };
                    self.add_shape(graphic.swf_shape(), &transform.matrix, &placement, ct, role)
                }
            },
            DisplayObject::MovieClip(movie_clip) => {
                if movie_clip.drawing().is_some_and(|drawing| !drawing.is_empty()) {
                    return unsupported(object, "drawing");
                }
                // Masks in effect: the depth up to which each masks, and its index.
                let mut masks: Vec<(Depth, u32)> = Vec::new();
                for child in movie_clip.iter_render_list() {
                    let depth = child.depth();
                    while masks.last().is_some_and(|&(until, _)| depth > until) {
                        masks.pop();
                    }
                    let child_transform = transform.child(&Affine::from(child.base().matrix()));
                    if child.clip_depth() > 0 && child.allow_as_mask() {
                        if slicing.is_some() {
                            return unsupported(child, "mask in a sliced sprite");
                        }
                        let mask = self.pass.add_mask();
                        self.add_mask(child, child_transform, mask)?;
                        masks.push((child.clip_depth(), mask));
                        continue;
                    }
                    if !child.visible() {
                        continue;
                    }
                    if child.z() != 0.0 {
                        return unsupported(child, "z");
                    }
                    let child_ct = ct.concat(&child.base().color_transform());
                    let child_clip = if masks.is_empty() {
                        clip
                    } else {
                        Some(self.pass.add_clip(clip, masks.iter().map(|&(_, m)| m)))
                    };
                    if let Some(slicing) = slicing {
                        // Only the shapes of a sliced sprite are modelled.
                        if !matches!(child, DisplayObject::Graphic(_)) {
                            return unsupported(child, "non-shape in a sliced sprite");
                        }
                        self.add_object(child, child_transform, child_ct, child_clip, group, Some(slicing))?;
                    } else if let Some(slicing) = Slicing::new(child, &transform) {
                        self.add_object(child, child_transform, child_ct, child_clip, group, Some(&slicing))?;
                    } else {
                        self.add_object(child, child_transform, child_ct, child_clip, group, None)?;
                    }
                }
                Some(())
            }
            _ => unsupported(object, "object type"),
        }
    }

    /// Adds the fills of the mask `object` as fills of mask `mask`. As in Ruffle's renderer, the
    /// visibility of a mask's descendants is ignored.
    fn add_mask(&mut self, object: DisplayObject<'_>, transform: Transform, mask: u32) -> Option<()> {
        match object {
            DisplayObject::Graphic(graphic) => match graphic.drawing() {
                Some(drawing) if drawing.is_empty() => Some(()),
                Some(_) => unsupported(object, "drawing in a mask"),
                None => self.add_shape(
                    graphic.swf_shape(),
                    &transform.matrix,
                    &Placement::Plain(&transform),
                    Cx::IDENTITY,
                    Role::Mask(mask),
                ),
            },
            DisplayObject::MovieClip(movie_clip) => {
                if movie_clip.drawing().is_some_and(|drawing| !drawing.is_empty()) {
                    return unsupported(object, "drawing in a mask");
                }
                for child in movie_clip.iter_render_list() {
                    if child.clip_depth() > 0 || child.z() != 0.0 || child.scaling_grid().is_valid() {
                        return unsupported(child, "mask content");
                    }
                    self.add_mask(child, transform.child(&Affine::from(child.base().matrix())), mask)?;
                }
                Some(())
            }
            _ => unsupported(object, "mask type"),
        }
    }

    fn add_shape(
        &mut self,
        shape: &swf::Shape,
        matrix: &Affine,
        placement: &Placement<'_>,
        ct: Cx,
        role: Role,
    ) -> Option<()> {
        if shape.flags.contains(ShapeFlag::NON_ZERO_WINDING_RULE) {
            return None;
        }
        // Gradients in sliced sprites are stretched in ways that aren't modelled.
        let sliced = matches!(placement, Placement::Sliced { .. });
        // Masks are drawn without their strokes.
        let paints = matches!(role, Role::Paint { .. });
        let mut styles = &shape.styles;
        let mut base = self.add_styles(styles, matrix, sliced, ct, role);
        let (mut fill0, mut fill1, mut line) = (0, 0, 0);
        let mut cursor = swf::Point::ZERO;
        let mut path = StrokePath::default();
        for record in &shape.shape {
            let (control, to) = match record {
                ShapeRecord::StyleChange(change) => {
                    let new_line = change.line_style.unwrap_or(line);
                    if change.move_to.is_some() || change.new_styles.is_some() || new_line != line {
                        self.add_stroke(&mut path, matrix)?;
                    }
                    if let Some(move_to) = change.move_to {
                        cursor = move_to;
                    }
                    // New styles start a new layer, drawn above the previous ones.
                    if let Some(new_styles) = &change.new_styles {
                        styles = new_styles;
                        base = self.add_styles(styles, matrix, sliced, ct, role);
                    }
                    fill0 = change.fill_style_0.unwrap_or(fill0);
                    fill1 = change.fill_style_1.unwrap_or(fill1);
                    line = new_line;
                    continue;
                }
                ShapeRecord::StraightEdge { delta } => (None, cursor + *delta),
                ShapeRecord::CurvedEdge {
                    control_delta,
                    anchor_delta,
                } => {
                    let control = cursor + *control_delta;
                    (Some(control), control + *anchor_delta)
                }
            };
            let fill_count = styles.fill_styles.len() as u32;
            let global = |id: u32| {
                if id == 0 || id > fill_count {
                    0
                } else {
                    base + id
                }
            };
            self.add_edge(placement, cursor, control, to, global(fill0), global(fill1), paints)?;
            if let Some(style) = styles.line_styles.get((line as usize).wrapping_sub(1))
                && paints
            {
                // The outlines of strokes in sliced sprites aren't modelled.
                if sliced {
                    return None;
                }
                let fill = base + fill_count + line;
                if matches!(self.pass.fills[fill as usize - 1].paint, Paint::Unsupported) {
                    return None;
                }
                path.push(style, fill, placement, cursor, control, to)?;
            }
            cursor = to;
        }
        self.add_stroke(&mut path, matrix)
    }

    /// Adds the fills of a layer's fill styles, then a non-zero fill for each of its line styles,
    /// which Flash draws above the layer's fills. Returns the number of fills below them.
    fn add_styles(
        &mut self,
        styles: &swf::ShapeStyles,
        matrix: &Affine,
        solid_only: bool,
        ct: Cx,
        role: Role,
    ) -> u32 {
        let base = self.pass.fills.len() as u32;
        self.pass.fills.extend(styles.fill_styles.iter().map(|style| Fill {
            paint: match role {
                Role::Mask(_) => Paint::Solid([0; 4]),
                Role::Paint { .. } if solid_only && !matches!(style, FillStyle::Color(_)) => {
                    Paint::Unsupported
                }
                Role::Paint { .. } => Paint::new(style, matrix, ct),
            },
            role,
            nonzero: false,
        }));
        if let Role::Paint { .. } = role {
            self.pass.fills.extend(styles.line_styles.iter().map(|style| Fill {
                paint: match style.fill_style() {
                    FillStyle::Color(color) => Paint::Solid(premultiply(ct.apply(*color))),
                    _ => Paint::Unsupported,
                },
                role,
                nonzero: true,
            }));
        }
        base
    }

    /// Adds the outline of the stroked `path`, if any, and empties it.
    fn add_stroke(&mut self, path: &mut StrokePath<'_>, matrix: &Affine) -> Option<()> {
        let Some((style, fill)) = path.style.take() else {
            return Some(());
        };
        let closed = path.start == path.end && style.allow_close();
        let mut outline = Outline::new(fill);
        outline.path(&path.edges, closed, &StrokeStyle::new(style, matrix));
        path.edges.clear();
        for edge in &outline.edges {
            for p in edge.points() {
                if p[0].unsigned_abs().max(p[1].unsigned_abs()) as f64 > MAX_COORD {
                    return None;
                }
                self.extend_bounds([p[0], p[1], p[0], p[1]]);
            }
        }
        self.pass.edges.append(&mut outline.edges);
        Some(())
    }

    #[expect(clippy::too_many_arguments)]
    fn add_edge(
        &mut self,
        placement: &Placement<'_>,
        from: swf::Point<Twips>,
        control: Option<swf::Point<Twips>>,
        to: swf::Point<Twips>,
        f0: u32,
        f1: u32,
        bounds: bool,
    ) -> Option<()> {
        if f0 == f1 && !bounds {
            return Some(());
        }
        let a = placement.snap(from)?;
        let b = placement.snap(to)?;
        let c = match control {
            Some(control) => Some(placement.snap(control)?),
            None => None,
        };
        if bounds {
            for p in [Some(a), Some(b), c].into_iter().flatten() {
                self.extend_bounds([p[0], p[1], p[0], p[1]]);
            }
        }
        if f0 == f1 {
            return Some(());
        }
        for fill in [f0, f1] {
            if fill != 0 && matches!(self.pass.fills[fill as usize - 1].paint, Paint::Unsupported) {
                return None;
            }
        }
        let points: &[_] = match control {
            Some(control) => &[from, control, to],
            None => &[from, to],
        };
        if !placement.maps_exactly(points) {
            return None;
        }
        self.pass.edges.push(Edge { a, b, c, f0, f1 });
        Some(())
    }
}

/// An edge of a stroked path, snapped to su.
#[derive(Clone, Copy, Debug)]
struct PathEdge {
    from: Point,
    control: Option<Point>,
    to: Point,
}

/// The edges of a stroked path as they are added: a run of edges of one line style with no move
/// between them.
#[derive(Default)]
struct StrokePath<'a> {
    /// The line style and the fill it is drawn as.
    style: Option<(&'a LineStyle, u32)>,
    edges: Vec<PathEdge>,
    start: swf::Point<Twips>,
    end: swf::Point<Twips>,
}

impl<'a> StrokePath<'a> {
    fn push(
        &mut self,
        style: &'a LineStyle,
        fill: u32,
        placement: &Placement<'_>,
        from: swf::Point<Twips>,
        control: Option<swf::Point<Twips>>,
        to: swf::Point<Twips>,
    ) -> Option<()> {
        if self.style.is_none() {
            self.style = Some((style, fill));
            self.start = from;
        }
        self.end = to;
        self.edges.push(PathEdge {
            from: placement.snap(from)?,
            control: match control {
                Some(control) => Some(placement.snap(control)?),
                None => None,
            },
            to: placement.snap(to)?,
        });
        Some(())
    }
}

/// How an element of a stroke's outline ends: at a cap, or where it joins the next element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// A half circle.
    Round,
    /// Straight across.
    Butt,
    /// Straight across, `r` beyond the end.
    Square,
}

impl From<LineCapStyle> for End {
    fn from(cap: LineCapStyle) -> Self {
        match cap {
            LineCapStyle::Round => End::Round,
            LineCapStyle::None => End::Butt,
            LineCapStyle::Square => End::Square,
        }
    }
}

struct StrokeStyle {
    /// Half the width in su.
    r: f64,
    start_cap: End,
    end_cap: End,
    join: LineJoinStyle,
}

impl StrokeStyle {
    /// Flash draws every stroke thinner than a pixel, hairlines included, as a 1 px one. How the
    /// width of a stroke that scales along one axis only follows the matrix isn't verified.
    fn new(style: &LineStyle, m: &Affine) -> Self {
        let scale = match (style.allow_scale_x(), style.allow_scale_y()) {
            (true, true) => (m.a * m.d - m.b * m.c).abs().sqrt(),
            (true, false) => m.a.hypot(m.b),
            (false, true) => m.c.hypot(m.d),
            (false, false) => 1.0,
        };
        let width = f64::from(style.width().get()) / 5.0;
        Self {
            r: (width * scale / 2.0).max(2.0),
            start_cap: style.start_cap().into(),
            end_cap: style.end_cap().into(),
            join: style.join_style(),
        }
    }

    /// How elements end where they join: butt, with the join filling the gap outside the bend.
    /// Drawing round joins as the union of round ends instead lets the end arcs, rounded to whole
    /// su, poke out past the neighbouring element's side.
    fn join_end(&self) -> End {
        End::Butt
    }
}

/// A point or vector in su, before it is rounded.
type Vec2 = [f64; 2];

/// `p + v * k`.
fn offset(p: Vec2, v: Vec2, k: f64) -> Vec2 {
    [p[0] + v[0] * k, p[1] + v[1] * k]
}

fn sub(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn mid(a: Vec2, b: Vec2) -> Vec2 {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn perp(v: Vec2) -> Vec2 {
    [-v[1], v[0]]
}

fn unit(v: Vec2) -> Option<Vec2> {
    let len = v[0].hypot(v[1]);
    (len != 0.0).then(|| [v[0] / len, v[1] / len])
}

fn angle(v: Vec2) -> f64 {
    v[1].atan2(v[0])
}

fn round_point(p: Vec2) -> Point {
    p.map(rint)
}

/// Where the line through `p0` along `d0` meets the line through `p1` along `d1`.
fn intersect(p0: Vec2, d0: Vec2, p1: Vec2, d1: Vec2) -> Option<Vec2> {
    let den = d0[0] * d1[1] - d0[1] * d1[0];
    if den.abs() < 1e-12 {
        return None;
    }
    let t = ((p1[0] - p0[0]) * d1[1] - (p1[1] - p0[1]) * d1[0]) / den;
    Some(offset(p0, d0, t))
}

/// A quadratic piece and its unit tangents at both ends.
type Piece = ([Vec2; 3], Vec2, Vec2);

/// Halves a quadratic curve until no piece turns by more than 90 degrees. Like the halving of long
/// fill curves, every new point is rounded down to whole sub-pixels.
fn quad_pieces([a, c, p]: [Vec2; 3], depth: u32, out: &mut Vec<Piece>) {
    let (t0, t1) = (unit(sub(c, a)), unit(sub(p, c)));
    if let (Some(t0), Some(t1)) = (t0, t1) {
        let turn = (t0[0] * t1[0] + t0[1] * t1[1]).clamp(-1.0, 1.0).acos();
        if turn > FRAC_PI_2 + 1e-9 && depth < 16 {
            let floor_mid = |a: Vec2, b: Vec2| mid(a, b).map(f64::floor);
            let (ac, cp) = (floor_mid(a, c), floor_mid(c, p));
            let m = floor_mid(ac, cp);
            quad_pieces([a, ac, m], depth + 1, out);
            quad_pieces([m, cp, p], depth + 1, out);
            return;
        }
    }
    // A control point on an end point leaves the chord's direction there.
    if let Some(ta) = t0.or_else(|| unit(sub(p, a))) {
        out.push(([a, c, p], ta, t1.unwrap_or(ta)));
    }
}

/// Offsets a quadratic piece by `r` along (`side` 1) or against (`side` -1) the normals (`perp` of
/// the tangents) at its ends. The control point sits on the offset line of the longer leg: the
/// control moved by the rounded normal of that leg, then slid along it to where the offset tangents
/// meet (`r tan(θ/2)` from the control's foot) plus `2/3 r sin(θ/2) (1 - short / long)`, toward
/// the shorter leg on the outside of the bend and toward the far end on the inside. Fitted against
/// Flash's outlines of curves and of a map's ground stroke.
fn offset_piece(&([a, c, p], ta, tp): &Piece, r: f64, side: f64) -> (Vec2, Vec2, Vec2) {
    let k = r * side;
    let (a1, p1) = (offset(a, perp(ta), k), offset(p, perp(tp), k));
    let (l1, l2) = (sub(c, a), sub(p, c));
    let (l1, l2) = (l1[0].hypot(l1[1]), l2[0].hypot(l2[1]));
    let turn = ta[0] * tp[1] - ta[1] * tp[0];
    let theta = (ta[0] * tp[0] + ta[1] * tp[1]).clamp(-1.0, 1.0).acos();
    let outer = if turn * side < 0.0 { 1.0 } else { -1.0 };
    let (long, toward) = if l2 >= l1 { (tp, -outer) } else { (ta, outer) };
    let normal = round_point(perp(long).map(|v| v * k)).map(f64::from);
    let leg = 2.0 / 3.0 * (theta / 2.0).sin() * (1.0 - l1.min(l2) / l1.max(l2));
    let slide = round_point(long.map(|v| v * toward * r * ((theta / 2.0).tan() + leg))).map(f64::from);
    let control = [c[0] + normal[0] + slide[0], c[1] + normal[1] + slide[1]];
    (a1, control, p1)
}

/// A path edge prepared for stroking.
struct Segment {
    from: Vec2,
    to: Vec2,
    /// The pieces a curve is offset in; empty for a straight edge.
    pieces: Vec<Piece>,
    /// Unit tangents at both ends.
    start: Vec2,
    end: Vec2,
}

impl Segment {
    /// `None` for an edge of zero length, which isn't drawn.
    fn new(edge: &PathEdge) -> Option<Self> {
        let [from, to] = [edge.from, edge.to].map(|p| p.map(f64::from));
        let mut pieces = Vec::new();
        let (start, end) = match edge.control {
            None => {
                let d = unit(sub(to, from))?;
                (d, d)
            }
            Some(control) => {
                quad_pieces([from, control.map(f64::from), to], 0, &mut pieces);
                (pieces.first()?.1, pieces.last()?.2)
            }
        };
        Some(Self {
            from,
            to,
            pieces,
            start,
            end,
        })
    }
}

/// The closed contours of a stroke's outline, as edges of its non-zero fill. All contours wind
/// the same way, so that they add up wherever they overlap.
struct Outline {
    fill: u32,
    edges: Vec<Edge>,
    first: Option<Point>,
    last: Option<Point>,
}

impl Outline {
    fn new(fill: u32) -> Self {
        Self {
            fill,
            edges: Vec::new(),
            first: None,
            last: None,
        }
    }

    fn edge(&mut self, a: Point, c: Option<Point>, b: Point) {
        if a != b {
            self.edges.push(Edge {
                a,
                b,
                c,
                f0: self.fill,
                f1: 0,
            });
        }
        self.last = Some(b);
    }

    /// Adds a piece of the current contour, its points rounded. A piece starting off the end of
    /// the previous one is joined to it by a line, which keeps the contour closed.
    fn piece(&mut self, a: Vec2, c: Option<Vec2>, b: Vec2) {
        let a = round_point(a);
        match self.last {
            None => self.first = Some(a),
            Some(last) if last != a => self.edge(last, None, a),
            Some(_) => {}
        }
        self.edge(a, c.map(round_point), round_point(b));
    }

    fn close(&mut self) {
        if let (Some(first), Some(last)) = (self.first.take(), self.last) {
            self.edge(last, None, first);
        }
        self.last = None;
    }

    /// Adds the outline of a path, closed if it ends where it starts. Every element is a contour
    /// of its own: one side, the end, the other side backwards, and the start.
    fn path(&mut self, edges: &[PathEdge], closed: bool, style: &StrokeStyle) {
        let segments: Vec<Segment> = edges.iter().filter_map(Segment::new).collect();
        let n = segments.len();
        for (i, segment) in segments.iter().enumerate() {
            let start = if i > 0 || closed {
                style.join_end()
            } else {
                style.start_cap
            };
            let end = if i + 1 < n || closed {
                style.join_end()
            } else {
                style.end_cap
            };
            self.segment(segment, style.r, start, end);
            if i + 1 < n || closed {
                let next = &segments[(i + 1) % n];
                self.join(segment.to, segment.end, next.start, style);
            }
        }
    }

    fn segment(&mut self, segment: &Segment, r: f64, start: End, end: End) {
        let Segment { from, to, .. } = *segment;
        if segment.pieces.is_empty() {
            let n = perp(segment.start);
            self.piece(offset(from, n, r), None, offset(to, n, r));
            self.end(to, segment.end, angle(segment.end) + FRAC_PI_2, r, end);
            self.piece(offset(to, n, -r), None, offset(from, n, -r));
        } else {
            for piece in &segment.pieces {
                let (a, c, p) = offset_piece(piece, r, 1.0);
                self.piece(a, Some(c), p);
            }
            self.end(to, segment.end, angle(segment.end) + FRAC_PI_2, r, end);
            for piece in segment.pieces.iter().rev() {
                let (a, c, p) = offset_piece(piece, r, -1.0);
                self.piece(p, Some(c), a);
            }
        }
        let back = [-segment.start[0], -segment.start[1]];
        self.end(from, back, angle(segment.start) - FRAC_PI_2, r, start);
        self.close();
    }

    /// The end of an element at `q`, facing `u`, from the corner at `q + perp(u) * r` (at angle
    /// `a0` around `q`) to the one at `q - perp(u) * r`.
    fn end(&mut self, q: Vec2, u: Vec2, a0: f64, r: f64, end: End) {
        let n = perp(u);
        match end {
            End::Round => {
                // Four quadratic arcs, their control points where the arc's tangents meet.
                let step = -PI / 4.0;
                let rc = r / (step / 2.0).cos();
                let at = |t: f64, r: f64| [q[0] + r * t.cos(), q[1] + r * t.sin()];
                for k in 0..4 {
                    let t0 = a0 + f64::from(k) * step;
                    let t1 = t0 + step;
                    self.piece(at(t0, r), Some(at((t0 + t1) / 2.0, rc)), at(t1, r));
                }
            }
            End::Butt => self.piece(offset(q, n, r), None, offset(q, n, -r)),
            End::Square => {
                let beyond = offset(q, u, r);
                self.piece(offset(q, n, r), None, offset(beyond, n, r));
                self.piece(offset(beyond, n, r), None, offset(beyond, n, -r));
                self.piece(offset(beyond, n, -r), None, offset(q, n, -r));
            }
        }
    }

    /// Fills the outside of the join at `q`, from an element ending in direction `t_in` to one
    /// starting in direction `t_out`: a pie slice for round joins, a triangle (or a quadrilateral up
    /// to the miter point) for the others.
    fn join(&mut self, q: Vec2, t_in: Vec2, t_out: Vec2, style: &StrokeStyle) {
        let turn = t_in[0] * t_out[1] - t_in[1] * t_out[0];
        let dot = t_in[0] * t_out[0] + t_in[1] * t_out[1];
        // A path doubling back turns by half a circle, which only a round join fills.
        let reverses = turn == 0.0 && dot < 0.0 && style.join == LineJoinStyle::Round;
        if turn == 0.0 && !reverses {
            return;
        }
        let side = if reverses { 1.0 } else { turn.signum() };
        // The outer corners are against the normals when the path turns towards them.
        let k = -side * style.r;
        let (a, b) = (offset(q, perp(t_in), k), offset(q, perp(t_out), k));
        let mut corners = vec![q, a];
        let mut arcs = Vec::new();
        match style.join {
            LineJoinStyle::Round => {
                // Quadratic arcs of at most 45 degrees, like the arcs of round caps.
                let sweep = dot.clamp(-1.0, 1.0).acos() * side;
                let count = (sweep.abs() / FRAC_PI_4 - 1e-9).ceil().max(1.0);
                let step = sweep / count;
                let rc = style.r / (step / 2.0).cos();
                let at = |t: f64, r: f64| [q[0] + r * t.cos(), q[1] + r * t.sin()];
                let a0 = angle(sub(a, q));
                for i in 0..count as u32 {
                    let t0 = a0 + f64::from(i) * step;
                    let t1 = t0 + step;
                    arcs.push((at(t0, style.r), at((t0 + t1) / 2.0, rc), at(t1, style.r)));
                }
            }
            LineJoinStyle::Miter(limit) => corners.extend(intersect(a, t_in, b, t_out).filter(|m| {
                let d = sub(*m, q);
                d[0].hypot(d[1]) <= limit.to_f64() * style.r
            })),
            LineJoinStyle::Bevel => {}
        }
        let mut contour: Vec<(Point, Option<Point>)> = Vec::new();
        let mut push = |p: Vec2, c: Option<Vec2>| {
            let p = round_point(p);
            if contour.last().is_none_or(|&(last, _)| last != p) {
                contour.push((p, c.map(round_point)));
            }
        };
        for p in corners {
            push(p, None);
        }
        for (a0, c, b0) in arcs {
            push(a0, None);
            push(b0, Some(c));
        }
        push(b, None);
        // Each vertex carries the control of the curve that ends at it.
        if contour.len() > 1 && contour.last().map(|v| v.0) == contour.first().map(|v| v.0) {
            let (_, c) = contour.pop().unwrap();
            contour[0].1 = c;
        }
        let len = contour.len();
        // Wind as the elements' contours do; control points stand in for their arcs.
        let area: i64 = (0..len)
            .flat_map(|i| {
                let (p, c) = contour[i];
                let prev = contour[(i + len - 1) % len].0;
                match c {
                    Some(c) => [(prev, c), (c, p)],
                    None => [(prev, p), (p, p)],
                }
            })
            .map(|(p, n)| i64::from(p[0]) * i64::from(n[1]) - i64::from(n[0]) * i64::from(p[1]))
            .sum();
        if len < 3 || area == 0 {
            return;
        }
        for i in 0..len {
            let (from, to) = (contour[(i + len - 1) % len].0, contour[i]);
            if area > 0 {
                self.edge(to.0, to.1, from);
            } else {
                self.edge(from, to.1, to.0);
            }
        }
        self.last = None;
    }
}

enum Paint {
    Solid(Argb),
    Gradient(Box<GradientPaint>),
    Unsupported,
}

impl Paint {
    fn new(style: &FillStyle, matrix: &Affine, ct: Cx) -> Self {
        let gradient = |gradient: &Gradient, radial: bool| {
            GradientPaint::new(gradient, radial, matrix, ct)
                .map_or(Paint::Unsupported, |paint| Paint::Gradient(Box::new(paint)))
        };
        match style {
            FillStyle::Color(color) => Paint::Solid(premultiply(ct.apply(*color))),
            FillStyle::LinearGradient(g) => gradient(g, false),
            // Focal gradients are approximated by radial ones.
            FillStyle::RadialGradient(g) | FillStyle::FocalGradient { gradient: g, .. } => {
                gradient(g, true)
            }
            FillStyle::Bitmap { .. } => Paint::Unsupported,
        }
    }

    fn color_at(&self, px: u32, py: u32) -> Argb {
        match self {
            Paint::Solid(color) => *color,
            Paint::Gradient(gradient) => gradient.color_at(px, py),
            Paint::Unsupported => [0; 4],
        }
    }
}

/// A gradient evaluated once per pixel. Fitted against Flash's output for linear gradients in any
/// direction, with translucent stops and colour transforms; radial gradients and the repeat and
/// reflect spreads are off by one step in places.
struct GradientPaint {
    /// Maps target twips to gradient space (-16384..16384).
    to_gradient: Affine,
    radial: bool,
    spread: GradientSpread,
    /// Premultiplied colours by ramp index.
    colors: [Argb; 256],
}

impl GradientPaint {
    fn new(gradient: &Gradient, radial: bool, matrix: &Affine, ct: Cx) -> Option<Self> {
        if gradient.interpolation != GradientInterpolation::Rgb {
            return None;
        }
        // The colour transform applies to the stops, which are then interpolated with the
        // fraction rounded down.
        let stops: Vec<(u8, swf::Color)> = gradient
            .records
            .iter()
            .map(|r| (r.ratio, ct.apply(r.color)))
            .collect();
        let last = *stops.last()?;
        let to_gradient = matrix.concat(&Affine::from(&gradient.matrix)).inverse()?;
        let colors = std::array::from_fn(|index| {
            let color = match stops.iter().position(|&(ratio, _)| usize::from(ratio) > index) {
                None => last.1,
                Some(0) => stops[0].1,
                Some(n) => {
                    let ((r0, from), (r1, to)) = (stops[n - 1], stops[n]);
                    let f = (index as f64 - f64::from(r0)) / (f64::from(r1) - f64::from(r0));
                    let mix =
                        |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * f).floor() as u8;
                    swf::Color {
                        r: mix(from.r, to.r),
                        g: mix(from.g, to.g),
                        b: mix(from.b, to.b),
                        a: mix(from.a, to.a),
                    }
                }
            };
            premultiply(color)
        });
        Some(GradientPaint {
            to_gradient,
            radial,
            spread: gradient.spread,
            colors,
        })
    }

    /// Flash steps along a row from its left edge in 16.16 fixed point, the step rounded down.
    fn color_at(&self, px: u32, py: u32) -> Argb {
        const ONE: f64 = 65536.0;
        let m = &self.to_gradient;
        let row = f64::from(py) * 20.0;
        let start = |v: f64| (v * ONE).round() / ONE;
        let step = |v: f64| (v * 20.0 * ONE).floor() / ONE;
        let x = start(m.c * row + m.tx) + f64::from(px) * step(m.a);
        let y = start(m.d * row + m.ty) + f64::from(px) * step(m.b);
        let index = if self.radial {
            (x.hypot(y) / 64.0).round()
        } else {
            ((x + 16384.0) / 128.0).floor()
        };
        let index = index.clamp(-1e9, 1e9) as i64;
        let index = match self.spread {
            GradientSpread::Pad => index.clamp(0, 255),
            GradientSpread::Repeat => index & 255,
            GradientSpread::Reflect => {
                let i = index & 511;
                if i > 255 { 511 - i } else { i }
            }
        };
        self.colors[index as usize]
    }
}

/// Flash premultiplies fill colours as `c * (a + 1) >> 8`.
fn premultiply(color: swf::Color) -> Argb {
    let a = u32::from(color.a);
    let mul = |c: u8| (u32::from(c) * (a + 1)) >> 8;
    [a, mul(color.r), mul(color.g), mul(color.b)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::BTreeMap;
    use swf::StyleChangeData;

    /// Reference output of `tools/flash-raster-model/reference.mjs`, see `gen-fixture.mjs` there.
    const FIXTURE: &str = include_str!("flash_raster_fixture.json");

    fn ints(value: &Value) -> Vec<i64> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect()
    }

    fn edge(v: &[i64], f0: u32, f1: u32) -> Edge {
        let p = |i: usize| [v[i] as i32, v[i + 1] as i32];
        Edge {
            a: p(0),
            b: p(2),
            c: (v.len() == 6).then(|| p(4)),
            f0,
            f1,
        }
    }

    /// All crossings of `edges`, by row, in the reference's order.
    fn crossing_rows(edges: &[Edge]) -> BTreeMap<i32, Vec<Crossing>> {
        let mut rows: BTreeMap<i32, Vec<Crossing>> = BTreeMap::new();
        crossings(edges, &(i32::MIN..i32::MAX), |j, crossing| {
            rows.entry(j).or_default().push(crossing)
        });
        for row in rows.values_mut() {
            row.sort_by_key(|crossing| crossing.k);
        }
        rows
    }

    /// Crossing count and FNV-1a hash of (j, k, f0, f1) in row order, as the fixture stores them.
    fn digest(rows: &BTreeMap<i32, Vec<Crossing>>) -> (i64, i64) {
        let mut hash = 0x811c9dc5_u32;
        let mut count = 0;
        for (&j, row) in rows {
            for crossing in row {
                for v in [j, crossing.k, crossing.f0 as i32, crossing.f1 as i32] {
                    for byte in v.to_le_bytes() {
                        hash = (hash ^ u32::from(byte)).wrapping_mul(0x01000193);
                    }
                }
                count += 1;
            }
        }
        (count, i64::from(hash))
    }

    fn round_style(r: f64) -> StrokeStyle {
        StrokeStyle {
            r,
            start_cap: End::Round,
            end_cap: End::Round,
            join: LineJoinStyle::Round,
        }
    }

    /// The outline of the open paths `paths`, each a polyline in su, as edges of fill 1.
    fn outline(paths: &[&[Point]], style: &StrokeStyle) -> Vec<Edge> {
        let mut outline = Outline::new(1);
        for path in paths {
            let edges: Vec<PathEdge> = path
                .windows(2)
                .map(|w| PathEdge {
                    from: w[0],
                    control: None,
                    to: w[1],
                })
                .collect();
            outline.path(&edges, false, style);
        }
        outline.edges
    }

    /// The number of covered samples (0..=16) of each pixel, row by row, with fill 1 non-zero.
    fn coverage(edges: &[Edge], width: u32, height: u32) -> Vec<u32> {
        let rows = crossing_rows(edges);
        let mut out = Vec::new();
        let mut sums = vec![[0; 4]; width as usize];
        let mut active = Active::default();
        for py in 0..height {
            sums.fill([0; 4]);
            for j in 4 * py as i32..4 * py as i32 + 4 {
                if let Some(row) = rows.get(&j) {
                    accumulate(
                        row,
                        0..width,
                        py,
                        &mut sums,
                        &mut active,
                        &[false, true],
                        &mut |_, _, _| [1, 0, 0, 0],
                    );
                }
            }
            out.extend(sums.iter().map(|sum| sum[0]));
        }
        out
    }

    #[test]
    fn flash_raster_stroke_horizontal_line() {
        // A 1 px line along the middle of pixel row 2, from x = 2 px to x = 10 px.
        let edges = outline(&[&[[8, 10], [40, 10]]], &round_style(2.0));
        let cov = coverage(&edges, 16, 6);
        for (i, &c) in cov.iter().enumerate() {
            let (x, y) = (i % 16, i / 16);
            match (x, y) {
                (2..=9, 2) => assert_eq!(c, 16, "pixel ({x}, {y})"),
                (1 | 10, 2) => assert!(c > 0 && c < 16, "cap pixel ({x}, {y}): {c}"),
                _ => assert_eq!(c, 0, "pixel ({x}, {y})"),
            }
        }
    }

    #[test]
    fn flash_raster_stroke_round_capped_diagonal() {
        // A 2 px line with round caps: a capsule, up to the samples next to its boundary.
        let (from, to, r) = ([10.0, 10.0], [50.0, 37.0], 4.0);
        let edges = outline(&[&[[10, 10], [50, 37]]], &round_style(r));
        let cov = coverage(&edges, 16, 14);
        let distance = |x: f64, y: f64| {
            let (d, v) = (sub(to, from), sub([x, y], from));
            let t = ((v[0] * d[0] + v[1] * d[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
            let q = sub([x, y], offset(from, d, t));
            q[0].hypot(q[1])
        };
        let mut total = 0;
        for (i, &c) in cov.iter().enumerate() {
            let (px, py) = ((i % 16) as i32, (i / 16) as i32);
            let (mut inside, mut near) = (0, 0);
            for j in 4 * py..4 * py + 4 {
                for s in 4 * px..4 * px + 4 {
                    let dist = distance(f64::from(s) + 0.5, f64::from(j));
                    if (dist - r).abs() <= 1.0 {
                        near += 1;
                    } else if dist < r {
                        inside += 1;
                    }
                }
            }
            assert!(
                (inside..=inside + near).contains(&c),
                "pixel ({px}, {py}): {c} not in {inside}..={}",
                inside + near
            );
            total += c;
        }
        // The rounded corners make this line about 1.4 su narrower across a sub-row.
        let area = 2.0 * r * 40.0_f64.hypot(27.0) + PI * r * r;
        assert!(
            (f64::from(total) - area).abs() < 0.15 * area,
            "{total} samples, {area} expected"
        );
    }

    #[test]
    fn flash_raster_overlapping_strokes_add_up() {
        let style = round_style(2.0);
        let line: &[Point] = &[[8, 30], [72, 30]];
        let single = coverage(&outline(&[line], &style), 24, 12);
        // The same line twice, and crossed by another: the overlaps stay covered.
        assert_eq!(coverage(&outline(&[line, line], &style), 24, 12), single);
        let crossed = coverage(&outline(&[line, &[[40, 4], [40, 44]]], &style), 24, 12);
        assert_eq!(crossed[7 * 24 + 10], 16);
        assert!(crossed.iter().zip(&single).all(|(c, s)| c >= s));
        // A path doubling back on itself.
        let back = coverage(&outline(&[&[[8, 30], [72, 30], [8, 30]]], &style), 24, 12);
        assert_eq!(back, single);
    }

    #[test]
    fn flash_raster_strokes_between_layers() {
        let style_change = |data: StyleChangeData| ShapeRecord::StyleChange(Box::new(data));
        let edge = |dx: i32, dy: i32| ShapeRecord::StraightEdge {
            delta: swf::PointDelta::new(Twips::new(dx), Twips::new(dy)),
        };
        let square = |records: &mut Vec<ShapeRecord>, size: i32| {
            records.extend([edge(size, 0), edge(0, size), edge(-size, 0), edge(0, -size)]);
        };
        // Layer 1: a red square from 5 to 25 px, outlined in blue 2 px wide. Layer 2: a green
        // square from 8 to 12 px.
        let mut records = vec![style_change(StyleChangeData {
            move_to: Some(swf::Point::new(Twips::new(100), Twips::new(100))),
            fill_style_0: None,
            fill_style_1: Some(1),
            line_style: Some(1),
            new_styles: None,
        })];
        square(&mut records, 400);
        records.push(style_change(StyleChangeData {
            move_to: Some(swf::Point::new(Twips::new(160), Twips::new(160))),
            fill_style_0: None,
            fill_style_1: Some(1),
            line_style: Some(0),
            new_styles: Some(swf::ShapeStyles {
                fill_styles: vec![FillStyle::Color(swf::Color::GREEN)],
                line_styles: vec![],
            }),
        }));
        square(&mut records, 80);
        let shape = swf::Shape {
            version: 4,
            id: 1,
            shape_bounds: Default::default(),
            edge_bounds: Default::default(),
            flags: ShapeFlag::empty(),
            styles: swf::ShapeStyles {
                fill_styles: vec![FillStyle::Color(swf::Color::RED)],
                line_styles: vec![
                    LineStyle::new()
                        .with_width(Twips::new(40))
                        .with_color(swf::Color::BLUE),
                ],
            },
            shape: records,
        };
        let transform = Transform::root(Affine {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            tx: 0.0,
            ty: 0.0,
        });
        let mut builder = Builder::default();
        builder
            .add_shape(
                &shape,
                &transform.matrix,
                &Placement::Plain(&transform),
                Cx::IDENTITY,
                Role::Paint {
                    clip: None,
                    group: None,
                },
            )
            .unwrap();
        assert_eq!(builder.bounds, Some([16, 16, 104, 104]));
        let content = builder.finish();
        let frame = Frame {
            width: 30,
            height: 30,
            root_frac: [0, 0],
        };
        let mut buffer = Buffer::new(Rect {
            x0: 0,
            y0: 0,
            x1: 30,
            y1: 30,
        });
        content.render(&mut buffer, &frame);
        let px = |x: i32, y: i32| buffer.px[buffer.index(x, y)];
        let (red, green, blue) = ([255, 255, 0, 0], [255, 0, 255, 0], [255, 0, 0, 255]);
        assert_eq!(px(15, 15), red);
        assert_eq!(px(15, 4), blue);
        assert_eq!(px(4, 15), blue);
        assert_eq!(px(15, 3), [0; 4]);
        assert_eq!(px(9, 9), green);
    }

    #[test]
    fn flash_raster_crossings_match_reference() {
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        let edges = fixture["edges"].as_array().unwrap();
        let digests = fixture["digests"].as_array().unwrap();
        assert_eq!(edges.len(), digests.len());
        let mut failures = Vec::new();
        for (i, (e, expected)) in edges.iter().zip(digests).enumerate() {
            let e = edge(&ints(e), 1, 0);
            let expected = ints(expected);
            let actual = digest(&crossing_rows(&[e]));
            if actual != (expected[0], expected[1]) {
                failures.push(format!("#{i} {e:?}: {actual:?} != {expected:?}"));
            }
        }
        assert!(
            failures.is_empty(),
            "{} of {} edges differ:\n{}",
            failures.len(),
            edges.len(),
            failures[..failures.len().min(20)].join("\n")
        );
    }

    #[test]
    fn flash_raster_pixels_match_reference() {
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        for (i, scene) in fixture["scenes"].as_array().unwrap().iter().enumerate() {
            let width = scene["w"].as_u64().unwrap() as u32;
            let height = scene["h"].as_u64().unwrap() as u32;
            let edges: Vec<Edge> = scene["edges"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| {
                    let e = ints(e);
                    edge(&e[2..], e[0] as u32, e[1] as u32)
                })
                .collect();
            let colors = scene["colors"].as_object().unwrap();
            let mut paint = |fill: u32, px: u32, py: u32| match &colors[&fill.to_string()] {
                Value::String(_) => [
                    255,
                    (px * 37 + py * 11 + fill) & 255,
                    (px * 5 + fill * 3) & 255,
                    (py * 9) & 255,
                ],
                color => ints(color)
                    .into_iter()
                    .map(|c| c as u32)
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap(),
            };

            let rows = crossing_rows(&edges);
            let expected = ints(&scene["digest"]);
            assert_eq!(
                digest(&rows),
                (expected[0], expected[1]),
                "scene {i} crossings"
            );

            let mut pixels = Vec::new();
            let mut sums = vec![[0; 4]; width as usize];
            let mut active = Active::default();
            for py in 0..height {
                sums.fill([0; 4]);
                for j in 4 * py as i32..4 * py as i32 + 4 {
                    if let Some(row) = rows.get(&j) {
                        accumulate(
                            row,
                            0..width,
                            py,
                            &mut sums,
                            &mut active,
                            &[],
                            &mut |fills, px, py| composite(fills, px, py, &mut paint),
                        );
                    }
                }
                pixels.extend(sums.iter().flat_map(|sum| sum.map(|v| (v >> 4) as u8)));
            }
            let expected: Vec<u8> = (0..scene["pixels"].as_str().unwrap().len())
                .step_by(2)
                .map(|i| {
                    u8::from_str_radix(&scene["pixels"].as_str().unwrap()[i..i + 2], 16).unwrap()
                })
                .collect();
            let differing = pixels
                .chunks(4)
                .zip(expected.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(
                differing,
                0,
                "scene {i}: {differing} of {} pixels differ",
                width * height
            );
        }
    }
}

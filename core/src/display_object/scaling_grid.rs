//! 9-slice scaling (`DisplayObject.scale9Grid` / `DefineScalingGrid`).
//!
//! Like Flash Player, this transforms the outlines of the vector shapes drawn directly in the
//! object (its own drawing and its direct shape children) with a piecewise-linear mapping, while
//! fills (gradients and bitmaps) are only stretched to fit the bounding box of their transformed
//! outline. Lines and curves are split where they cross the grid, so that the outlines are mapped
//! exactly. Nested display objects scale normally.

use crate::context::RenderContext;
use crate::display_object::{BoundsMode, DisplayObject, TDisplayObject, TDisplayObjectContainer};
use crate::tessellation_cache::RETESSELLATION_SCALE_THRESHOLD;
use ruffle_render::backend::{RenderBackend, ShapeHandle};
use ruffle_render::bitmap::BitmapSource;
use ruffle_render::matrix::Matrix;
use ruffle_render::shape_utils::{DistilledShape, DrawCommand, DrawPath, FillRule};
use std::cell::Cell;
use std::fmt;
use swf::{FillStyle, Gradient, LineStyle, Point, Rectangle, Twips};

/// Flash still applies the grid to objects rotated by less than this.
const MAX_ROTATION_TANGENT: f32 = 0.000_349_066; // tan(0.02°)

const MIN_SCALE: f32 = 1e-6;

/// The mapping of one axis: the fixed slices keep their size and the center slice takes up the
/// rest of the scaled size. If the fixed slices don't fit, they shrink and the center vanishes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AxisMapping {
    bounds_min: f64,
    grid_min: f64,
    grid_max: f64,
    bounds_max: f64,
    /// The object's (signed) scale along this axis.
    scale: f64,
    edge_scale: f64,
    center_scale: f64,
}

impl AxisMapping {
    fn new(bounds_min: f64, bounds_max: f64, grid_min: f64, grid_max: f64, scale: f64) -> Self {
        let grid_min = grid_min.clamp(bounds_min, bounds_max);
        let grid_max = grid_max.clamp(grid_min, bounds_max);
        let fixed_size = (grid_min - bounds_min) + (bounds_max - grid_max);
        let scaled_size = scale.abs() * (bounds_max - bounds_min);
        let (edge_scale, center_scale) = if scaled_size >= fixed_size {
            let center_size = grid_max - grid_min;
            let center_scale = if center_size > 0.0 {
                (scaled_size - fixed_size) / center_size
            } else {
                0.0
            };
            (1.0, center_scale)
        } else {
            (scaled_size / fixed_size, 0.0)
        };
        Self {
            bounds_min,
            grid_min,
            grid_max,
            bounds_max,
            scale,
            edge_scale,
            center_scale,
        }
    }

    /// Returns the affine map `(scale, offset)` of the slice containing `value`, from the
    /// object's local space to its parent's space without the object's translation.
    fn slice_at(&self, value: f64) -> (f64, f64) {
        let scale = self.scale.abs();
        let (slice_scale, offset) = if value <= self.grid_min {
            (self.edge_scale, (scale - self.edge_scale) * self.bounds_min)
        } else if value >= self.grid_max {
            (self.edge_scale, (scale - self.edge_scale) * self.bounds_max)
        } else {
            (
                self.center_scale,
                scale * self.bounds_min + (self.grid_min - self.bounds_min) * self.edge_scale
                    - self.grid_min * self.center_scale,
            )
        };
        if self.scale < 0.0 {
            (-slice_scale, -offset)
        } else {
            (slice_scale, offset)
        }
    }

    fn map(&self, value: f64) -> f64 {
        let (scale, offset) = self.slice_at(value);
        scale * value + offset
    }

    /// Returns the scale and offset of the affine map that sends `[min, max]` to its mapped range.
    fn fit(&self, min: f64, max: f64) -> (f64, f64) {
        let mapped_min = self.map(min);
        let scale = if max > min {
            (self.map(max) - mapped_min) / (max - min)
        } else {
            self.scale
        };
        (scale, mapped_min - scale * min)
    }
}

/// Describes how the vector content of an object with an active scaling grid is mapped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScalingGridMapping {
    x: AxisMapping,
    y: AxisMapping,
}

impl ScalingGridMapping {
    /// Creates the mapping for an object with the given grid, content bounds and matrix.
    ///
    /// Returns `None` when the grid has no effect, i.e. when it's invalid, when the
    /// object isn't scaled, or when the object is rotated or skewed.
    pub fn new(grid: Rectangle<Twips>, bounds: Rectangle<Twips>, matrix: &Matrix) -> Option<Self> {
        let is_ordered =
            |rect: &Rectangle<Twips>| rect.x_min <= rect.x_max && rect.y_min <= rect.y_max;
        if !grid.is_valid() || !bounds.is_valid() || !is_ordered(&grid) || !is_ordered(&bounds) {
            return None;
        }

        if matrix.b.abs() > matrix.a.abs() * MAX_ROTATION_TANGENT
            || matrix.c.abs() > matrix.d.abs() * MAX_ROTATION_TANGENT
            || matrix.a.abs() < MIN_SCALE
            || matrix.d.abs() < MIN_SCALE
            || (matrix.a.abs() == 1.0 && matrix.d.abs() == 1.0)
        {
            return None;
        }

        let axis = |b_min: Twips, b_max: Twips, g_min: Twips, g_max: Twips, scale: f32| {
            AxisMapping::new(
                b_min.get().into(),
                b_max.get().into(),
                g_min.get().into(),
                g_max.get().into(),
                scale.into(),
            )
        };
        Some(Self {
            x: axis(bounds.x_min, bounds.x_max, grid.x_min, grid.x_max, matrix.a),
            y: axis(bounds.y_min, bounds.y_max, grid.y_min, grid.y_max, matrix.d),
        })
    }

    /// The matrix to render content sliced with this mapping with.
    ///
    /// `current` is the current transform of the rendered object, and `local_matrix` is the
    /// matrix from its space to the space of the object owning the grid.
    pub fn render_matrix(&self, current: Matrix, local_matrix: Matrix) -> Option<Matrix> {
        let unscale = Matrix::scale(1.0 / self.x.scale as f32, 1.0 / self.y.scale as f32);
        if local_matrix == Matrix::IDENTITY {
            Some(current * unscale)
        } else {
            Some(current * local_matrix.inverse()? * unscale)
        }
    }

    fn stroke_scale(&self) -> f64 {
        self.x.edge_scale.min(self.y.edge_scale)
    }

    /// Maps a point of the owner's space to its parent's space, without the owner's translation
    /// and without rounding.
    #[cfg(feature = "bitmap_draw_flash_raster")]
    pub(crate) fn map_exact(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (self.x.map(x), self.y.map(y))
    }

    /// The grid lines of the x and y axes, where the slices meet, in the owner's space.
    #[cfg(feature = "bitmap_draw_flash_raster")]
    pub(crate) fn grid_lines(&self) -> [[f64; 2]; 2] {
        [
            [self.x.grid_min, self.x.grid_max],
            [self.y.grid_min, self.y.grid_max],
        ]
    }

    fn map(&self, (x, y): (f64, f64)) -> Point<Twips> {
        Point::new(
            Twips::new(self.x.map(x).round() as i32),
            Twips::new(self.y.map(y).round() as i32),
        )
    }

    /// Maps a segment lying in a single slice, returning the command drawing it.
    fn map_piece(&self, piece: &Segment) -> DrawCommand {
        let (coords_x, len) = piece.coords(|p| p.0);
        let (coords_y, _) = piece.coords(|p| p.1);
        let (scale_x, offset_x) = self.x.slice_at(bezier_at(&coords_x[..len], 0.5));
        let (scale_y, offset_y) = self.y.slice_at(bezier_at(&coords_y[..len], 0.5));
        let map = |(x, y): (f64, f64)| {
            Point::new(
                Twips::new((scale_x * x + offset_x).round() as i32),
                Twips::new((scale_y * y + offset_y).round() as i32),
            )
        };
        match *piece.points() {
            [_, anchor] => DrawCommand::LineTo(map(anchor)),
            [_, control, anchor] => DrawCommand::QuadraticCurveTo {
                control: map(control),
                anchor: map(anchor),
            },
            [_, control_a, control_b, anchor] => DrawCommand::CubicCurveTo {
                control_a: map(control_a),
                control_b: map(control_b),
                anchor: map(anchor),
            },
            _ => unreachable!("segments have 2 to 4 points"),
        }
    }
}

/// The scaling grid applied to the current part of the display list.
#[derive(Clone, Copy, Debug)]
pub struct ScalingGridState<'gc> {
    owner: DisplayObject<'gc>,
    mapping: ScalingGridMapping,
}

impl<'gc> ScalingGridState<'gc> {
    /// Returns the state for rendering `owner`, if its scaling grid has any effect.
    ///
    /// `matrix_applied` tells whether the owner's matrix is part of the current transform.
    pub fn new(owner: DisplayObject<'gc>, matrix_applied: bool) -> Option<Self> {
        if !matrix_applied || is_mask(owner) {
            return None;
        }

        let grid = owner.scaling_grid();
        let bounds = sliced_content_bounds(owner);
        let mapping = ScalingGridMapping::new(grid, bounds, &owner.base().matrix())?;
        Some(Self { owner, mapping })
    }
}

fn is_mask(object: DisplayObject<'_>) -> bool {
    object.maskee().is_some() || object.clip_depth() > 0
}

/// Shape children used as masks are sliced too, so that they keep matching the shapes they're
/// usually copies of.
fn is_sliced_child(object: DisplayObject<'_>) -> bool {
    matches!(
        object,
        DisplayObject::Graphic(_) | DisplayObject::MorphShape(_)
    )
}

/// The bounds of everything the grid of `owner` applies to, in its own space.
pub(crate) fn sliced_content_bounds(owner: DisplayObject<'_>) -> Rectangle<Twips> {
    let mut bounds = match owner {
        DisplayObject::MovieClip(_) | DisplayObject::Graphic(_) | DisplayObject::MorphShape(_) => {
            owner.self_bounds(BoundsMode::Engine)
        }
        _ => Rectangle::INVALID,
    };

    let mut add_child = |child: DisplayObject<'_>| {
        if is_sliced_child(child) {
            bounds = bounds.union(&(child.base().matrix() * child.self_bounds(BoundsMode::Engine)));
        }
    };

    if let Some(container) = owner.as_container() {
        for child in container.iter_render_list() {
            add_child(child);
        }
    } else if let Some(button) = owner.as_avm2_button()
        && let Some(state) = button.get_state_child(button.state().into())
    {
        add_child(state);
    }

    bounds
}

/// Returns the mapping to apply to the vector content of `object` and the matrix from its
/// space to the space of the grid's owner.
///
/// `include_parent` allows the grid of the parent to apply, which is the case for shapes.
pub fn active_mapping<'gc>(
    context: &RenderContext<'_, 'gc>,
    object: DisplayObject<'gc>,
    include_parent: bool,
) -> Option<(ScalingGridMapping, Matrix)> {
    let state = context.scaling_grid.as_ref()?;
    if DisplayObject::ptr_eq(state.owner, object) {
        return Some((state.mapping, Matrix::IDENTITY));
    }
    if include_parent
        && object
            .parent()
            .is_some_and(|parent| DisplayObject::ptr_eq(parent, state.owner))
        && is_sliced_child(object)
    {
        return Some((state.mapping, object.base().matrix()));
    }
    None
}

/// The scale to tessellate shapes rendered with `matrix` at.
pub fn tessellation_scale(matrix: &Matrix) -> f32 {
    let scale_x = f32::abs(matrix.a + matrix.c);
    let scale_y = f32::abs(matrix.b + matrix.d);
    ((scale_x * scale_x + scale_y * scale_y) / 2.0).sqrt()
}

/// Identifies a 9-sliced tessellation of a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlicedShapeKey {
    /// Distinguishes different contents of the same object, such as the frames of a morph shape.
    pub content: u16,
    pub mapping: ScalingGridMapping,
    /// The matrix from the shape's space to the space of the grid's owner.
    pub local_matrix: Matrix,
}

struct SlicedShape {
    key: SlicedShapeKey,
    scale: f32,
    handle: ShapeHandle,
}

/// Caches the most recent 9-sliced tessellation of a shape.
#[derive(Default)]
pub struct SlicedShapeCache(Cell<Option<Box<SlicedShape>>>);

impl SlicedShapeCache {
    pub fn clear(&self) {
        self.0.set(None);
    }

    /// Returns a handle to the shape returned by `shape`, mapped as described by `key`.
    pub fn get_or_register<'a>(
        &self,
        renderer: &mut dyn RenderBackend,
        bitmap_source: &dyn BitmapSource,
        key: SlicedShapeKey,
        scale: f32,
        shape: impl FnOnce() -> DistilledShape<'a>,
    ) -> ShapeHandle {
        if let Some(cached) = self.0.take() {
            let ratio = (scale / cached.scale).abs();
            if cached.key == key
                && ratio <= RETESSELLATION_SCALE_THRESHOLD
                && ratio >= 1.0 / RETESSELLATION_SCALE_THRESHOLD
            {
                let handle = cached.handle.clone();
                self.0.set(Some(cached));
                return handle;
            }
        }

        let shape = shape();
        let sliced = SlicedPaths::new(&shape, &key.mapping, &key.local_matrix);
        let handle = renderer.register_shape_with_scale(
            sliced.to_distilled(&shape, &key.mapping, &key.local_matrix),
            bitmap_source,
            scale,
        );
        self.0.set(Some(Box::new(SlicedShape {
            key,
            scale,
            handle: handle.clone(),
        })));
        handle
    }
}

impl Clone for SlicedShapeCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl fmt::Debug for SlicedShapeCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlicedShapeCache").finish_non_exhaustive()
    }
}

enum SlicedStyle {
    Fill(FillStyle, FillRule),
    Stroke(LineStyle, bool),
}

/// The paths of a shape, with every point mapped through a scaling grid.
struct SlicedPaths {
    styles: Vec<SlicedStyle>,
    commands: Vec<Vec<DrawCommand>>,
}

impl SlicedPaths {
    fn new(
        shape: &DistilledShape<'_>,
        mapping: &ScalingGridMapping,
        local_matrix: &Matrix,
    ) -> Self {
        let mut styles = Vec::with_capacity(shape.paths.len());
        let mut commands = Vec::with_capacity(shape.paths.len());
        let local_scale = f64::from(local_matrix.determinant()).abs().sqrt();
        for path in &shape.paths {
            let (path_commands, path_bounds) = match path {
                DrawPath::Fill { commands, .. } | DrawPath::Stroke { commands, .. } => {
                    map_commands(commands, mapping, local_matrix)
                }
            };
            let fill_matrix = path_bounds.map(|bounds| {
                let (a, tx) = mapping.x.fit(bounds.x_min, bounds.x_max);
                let (d, ty) = mapping.y.fit(bounds.y_min, bounds.y_max);
                Matrix {
                    a: a as f32,
                    b: 0.0,
                    c: 0.0,
                    d: d as f32,
                    tx: Twips::new(tx.round() as i32),
                    ty: Twips::new(ty.round() as i32),
                } * *local_matrix
            });
            styles.push(match path {
                DrawPath::Fill {
                    style,
                    winding_rule,
                    ..
                } => SlicedStyle::Fill(transform_fill(style, fill_matrix), *winding_rule),
                DrawPath::Stroke {
                    style, is_closed, ..
                } => {
                    let width =
                        f64::from(style.width().get()) * local_scale * mapping.stroke_scale();
                    let style = (*style)
                        .clone()
                        .with_width(Twips::new(width.round() as i32))
                        .with_fill_style(transform_fill(style.fill_style(), fill_matrix));
                    SlicedStyle::Stroke(style, *is_closed)
                }
            });
            commands.push(path_commands);
        }
        Self { styles, commands }
    }

    fn to_distilled<'a>(
        &'a self,
        shape: &DistilledShape<'_>,
        mapping: &ScalingGridMapping,
        local_matrix: &Matrix,
    ) -> DistilledShape<'a> {
        let map_bounds = |bounds: Rectangle<Twips>| {
            if !bounds.is_valid() {
                return bounds;
            }
            let p0 = map_point(
                Point::new(bounds.x_min, bounds.y_min),
                mapping,
                local_matrix,
            );
            let p1 = map_point(
                Point::new(bounds.x_max, bounds.y_max),
                mapping,
                local_matrix,
            );
            Rectangle {
                x_min: p0.x.min(p1.x),
                x_max: p0.x.max(p1.x),
                y_min: p0.y.min(p1.y),
                y_max: p0.y.max(p1.y),
            }
        };
        let paths = self
            .styles
            .iter()
            .zip(&self.commands)
            .map(|(style, commands)| match style {
                SlicedStyle::Fill(style, winding_rule) => DrawPath::Fill {
                    style,
                    commands: commands.clone(),
                    winding_rule: *winding_rule,
                },
                SlicedStyle::Stroke(style, is_closed) => DrawPath::Stroke {
                    style,
                    commands: commands.clone(),
                    is_closed: *is_closed,
                },
            })
            .collect();
        DistilledShape {
            paths,
            shape_bounds: map_bounds(shape.shape_bounds),
            edge_bounds: map_bounds(shape.edge_bounds),
            id: shape.id,
        }
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    x_min: f64,
    x_max: f64,
    y_min: f64,
    y_max: f64,
}

fn to_owner_space(point: Point<Twips>, local_matrix: &Matrix) -> (f64, f64) {
    let x = f64::from(point.x.get());
    let y = f64::from(point.y.get());
    (
        f64::from(local_matrix.a) * x
            + f64::from(local_matrix.c) * y
            + f64::from(local_matrix.tx.get()),
        f64::from(local_matrix.b) * x
            + f64::from(local_matrix.d) * y
            + f64::from(local_matrix.ty.get()),
    )
}

fn map_point(
    point: Point<Twips>,
    mapping: &ScalingGridMapping,
    local_matrix: &Matrix,
) -> Point<Twips> {
    mapping.map(to_owner_space(point, local_matrix))
}

/// Maps all points of the commands, also returning their bounds in the owner's space.
fn map_commands(
    commands: &[DrawCommand],
    mapping: &ScalingGridMapping,
    local_matrix: &Matrix,
) -> (Vec<DrawCommand>, Option<Bounds>) {
    let mut bounds: Option<Bounds> = None;
    let mut to_owner = |point: Point<Twips>| {
        let point @ (x, y) = to_owner_space(point, local_matrix);
        bounds = Some(match bounds {
            None => Bounds {
                x_min: x,
                x_max: x,
                y_min: y,
                y_max: y,
            },
            Some(b) => Bounds {
                x_min: b.x_min.min(x),
                x_max: b.x_max.max(x),
                y_min: b.y_min.min(y),
                y_max: b.y_max.max(y),
            },
        });
        point
    };

    let mut mapped = Vec::with_capacity(commands.len());
    let mut current = to_owner_space(Point::ZERO, local_matrix);
    for command in commands {
        let segment = match *command {
            DrawCommand::MoveTo(point) => {
                current = to_owner(point);
                mapped.push(DrawCommand::MoveTo(mapping.map(current)));
                continue;
            }
            DrawCommand::LineTo(anchor) => Segment::new(&[current, to_owner(anchor)]),
            DrawCommand::QuadraticCurveTo { control, anchor } => {
                Segment::new(&[current, to_owner(control), to_owner(anchor)])
            }
            DrawCommand::CubicCurveTo {
                control_a,
                control_b,
                anchor,
            } => Segment::new(&[
                current,
                to_owner(control_a),
                to_owner(control_b),
                to_owner(anchor),
            ]),
        };
        current = segment.end();
        map_segment(segment, mapping, &mut mapped);
    }
    (mapped, bounds)
}

/// A line or a Bézier curve, in the owner's space.
#[derive(Clone, Copy)]
struct Segment {
    points: [(f64, f64); 4],
    len: usize,
}

impl Segment {
    fn new(points: &[(f64, f64)]) -> Self {
        let mut segment = Self {
            points: [(0.0, 0.0); 4],
            len: points.len(),
        };
        segment.points[..points.len()].copy_from_slice(points);
        segment
    }

    fn points(&self) -> &[(f64, f64)] {
        &self.points[..self.len]
    }

    fn end(&self) -> (f64, f64) {
        self.points[self.len - 1]
    }

    fn coords(&self, axis: impl Fn((f64, f64)) -> f64) -> ([f64; 4], usize) {
        let mut coords = [0.0; 4];
        for (coord, point) in coords.iter_mut().zip(self.points()) {
            *coord = axis(*point);
        }
        (coords, self.len)
    }

    /// Splits this segment at `t` using de Casteljau's algorithm.
    fn split(&self, t: f64) -> (Self, Self) {
        let lerp = |a: (f64, f64), b: (f64, f64)| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let n = self.len;
        let mut work = self.points;
        let mut left = *self;
        let mut right = *self;
        for level in 1..n {
            for i in 0..n - level {
                work[i] = lerp(work[i], work[i + 1]);
            }
            left.points[level] = work[0];
            right.points[n - 1 - level] = work[n - 1 - level];
        }
        (left, right)
    }
}

/// Evaluates a one-dimensional Bézier curve of degree 1 to 3.
fn bezier_at(coords: &[f64], t: f64) -> f64 {
    let mut work = [0.0; 4];
    work[..coords.len()].copy_from_slice(coords);
    for level in 1..coords.len() {
        for i in 0..coords.len() - level {
            work[i] += (work[i + 1] - work[i]) * t;
        }
    }
    work[0]
}

/// Returns the parameters in `(0, 1)` at which a one-dimensional Bézier curve of degree 1 to 3
/// has a local extremum, in ascending order.
fn bezier_extrema(coords: &[f64]) -> ([f64; 2], usize) {
    let mut roots = [0.0; 2];
    let mut len = 0;
    let mut add = |t: f64| {
        if t > 0.0 && t < 1.0 && t.is_finite() {
            roots[len] = t;
            len += 1;
        }
    };
    match *coords {
        [p0, p1, p2] => add((p0 - p1) / (p0 - 2.0 * p1 + p2)),
        [p0, p1, p2, p3] => {
            // The derivative, as a polynomial `a*t^2 + b*t + c`.
            let (d0, d1, d2) = (p1 - p0, p2 - p1, p3 - p2);
            let (a, b, c) = (d0 - 2.0 * d1 + d2, 2.0 * (d1 - d0), d0);
            if a.abs() < 1e-12 {
                add(-c / b);
            } else {
                let discriminant = b * b - 4.0 * a * c;
                if discriminant >= 0.0 {
                    let sqrt = discriminant.sqrt();
                    add((-b - sqrt) / (2.0 * a));
                    add((-b + sqrt) / (2.0 * a));
                }
            }
        }
        _ => {}
    }
    roots[..len].sort_by(f64::total_cmp);
    (roots, len)
}

/// Appends the parameters in `(0, 1)` at which a one-dimensional Bézier curve crosses `value`.
fn add_crossings(coords: &[f64], value: f64, out: &mut Vec<f64>) {
    let (extrema, extrema_len) = bezier_extrema(coords);
    let mut previous = 0.0;
    for end in extrema[..extrema_len].iter().copied().chain([1.0]) {
        // The curve is monotonic between `previous` and `end`, so there's at most one crossing.
        let (mut low, mut high) = (previous, end);
        previous = end;
        let low_sign = bezier_at(coords, low) - value;
        if low_sign * (bezier_at(coords, high) - value) >= 0.0 {
            continue;
        }
        for _ in 0..60 {
            let middle = 0.5 * (low + high);
            if (bezier_at(coords, middle) - value) * low_sign > 0.0 {
                low = middle;
            } else {
                high = middle;
            }
        }
        out.push(0.5 * (low + high));
    }
}

/// Maps a segment, splitting it where it crosses the grid so that every piece lies in a single
/// slice and is mapped exactly by that slice's affine map.
fn map_segment(segment: Segment, mapping: &ScalingGridMapping, out: &mut Vec<DrawCommand>) {
    let mut splits = Vec::new();
    for (axis_mapping, (coords, len)) in [
        (&mapping.x, segment.coords(|p| p.0)),
        (&mapping.y, segment.coords(|p| p.1)),
    ] {
        add_crossings(&coords[..len], axis_mapping.grid_min, &mut splits);
        if axis_mapping.grid_max != axis_mapping.grid_min {
            add_crossings(&coords[..len], axis_mapping.grid_max, &mut splits);
        }
    }
    splits.sort_by(f64::total_cmp);

    const MIN_PIECE: f64 = 1e-9;
    let mut rest = segment;
    let mut start = 0.0;
    for t in splits {
        let local_t = (t - start) / (1.0 - start);
        if local_t > MIN_PIECE && local_t < 1.0 - MIN_PIECE {
            let (piece, remainder) = rest.split(local_t);
            out.push(mapping.map_piece(&piece));
            rest = remainder;
            start = t;
        }
    }
    out.push(mapping.map_piece(&rest));
}

/// Applies `matrix` to the gradient or bitmap matrix of a fill.
fn transform_fill(style: &FillStyle, matrix: Option<Matrix>) -> FillStyle {
    let Some(matrix) = matrix else {
        return style.clone();
    };
    let transform = |m: swf::Matrix| (matrix * Matrix::from(m)).into();
    let transform_gradient = |gradient: &Gradient| Gradient {
        matrix: transform(gradient.matrix),
        ..gradient.clone()
    };
    match style {
        FillStyle::Color(_) => style.clone(),
        FillStyle::LinearGradient(gradient) => {
            FillStyle::LinearGradient(transform_gradient(gradient))
        }
        FillStyle::RadialGradient(gradient) => {
            FillStyle::RadialGradient(transform_gradient(gradient))
        }
        FillStyle::FocalGradient {
            gradient,
            focal_point,
        } => FillStyle::FocalGradient {
            gradient: transform_gradient(gradient),
            focal_point: *focal_point,
        },
        FillStyle::Bitmap {
            id,
            matrix: bitmap_matrix,
            is_smoothed,
            is_repeating,
        } => FillStyle::Bitmap {
            id: *id,
            matrix: transform(*bitmap_matrix),
            is_smoothed: *is_smoothed,
            is_repeating: *is_repeating,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapping(scale: f64) -> AxisMapping {
        // Bounds 0..100, grid 10..80: fixed slices of 10 and 20.
        AxisMapping::new(0.0, 100.0, 10.0, 80.0, scale)
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "{actual} is not close to {expected}"
        );
    }

    #[test]
    fn fixed_slices_keep_their_size() {
        let m = mapping(3.0);
        assert_close(m.map(0.0), 0.0);
        assert_close(m.map(10.0), 10.0);
        assert_close(m.map(80.0), 280.0);
        assert_close(m.map(100.0), 300.0);
        assert_close(m.map(45.0), 10.0 + 35.0 * (270.0 / 70.0));
    }

    #[test]
    fn fixed_slices_shrink_when_too_small() {
        let m = mapping(0.15);
        assert_close(m.map(0.0), 0.0);
        assert_close(m.map(100.0), 15.0);
        assert_close(m.map(10.0), 5.0);
        assert_close(m.map(50.0), 5.0);
        assert_close(m.map(80.0), 5.0);
        assert_close(m.map(90.0), 10.0);
    }

    #[test]
    fn negative_scale_flips() {
        let m = mapping(-2.0);
        assert_close(m.map(0.0), 0.0);
        assert_close(m.map(10.0), -10.0);
        assert_close(m.map(100.0), -200.0);
    }

    #[test]
    fn bounds_offset_and_grid_clamping() {
        let m = AxisMapping::new(-50.0, 50.0, -100.0, 40.0, 2.0);
        assert_close(m.map(-50.0), -100.0);
        assert_close(m.map(40.0), 90.0);
        assert_close(m.map(50.0), 100.0);
    }

    #[test]
    fn fit_matches_mapped_range() {
        let m = mapping(3.0);
        let (scale, offset) = m.fit(0.0, 100.0);
        assert_close(scale, 3.0);
        assert_close(offset, 0.0);
        let (scale, offset) = m.fit(0.0, 10.0);
        assert_close(scale, 1.0);
        assert_close(offset, 0.0);
    }

    fn grid_mapping() -> ScalingGridMapping {
        // In twips: bounds 0..2000, grid 200..1600 on both axes, scaled 3x horizontally and 2x
        // vertically.
        ScalingGridMapping {
            x: AxisMapping::new(0.0, 2000.0, 200.0, 1600.0, 3.0),
            y: AxisMapping::new(0.0, 2000.0, 200.0, 1600.0, 2.0),
        }
    }

    fn anchors(commands: &[DrawCommand]) -> Vec<(i32, i32)> {
        commands
            .iter()
            .map(|command| {
                let point = match *command {
                    DrawCommand::MoveTo(anchor)
                    | DrawCommand::LineTo(anchor)
                    | DrawCommand::QuadraticCurveTo { anchor, .. }
                    | DrawCommand::CubicCurveTo { anchor, .. } => anchor,
                };
                (point.x.get(), point.y.get())
            })
            .collect()
    }

    #[test]
    fn lines_are_split_at_the_grid() {
        let mut commands = Vec::new();
        map_segment(
            Segment::new(&[(0.0, 100.0), (2000.0, 100.0)]),
            &grid_mapping(),
            &mut commands,
        );
        assert_eq!(
            anchors(&commands),
            vec![(200, 100), (5600, 100), (6000, 100)]
        );
    }

    #[test]
    fn curves_are_mapped_exactly() {
        let mapping = grid_mapping();
        let curves: [&[(f64, f64)]; 2] = [
            &[(0.0, 1000.0), (0.0, 0.0), (1000.0, 0.0)],
            &[
                (100.0, 1900.0),
                (-500.0, 300.0),
                (2500.0, 1700.0),
                (1900.0, 100.0),
            ],
        ];
        for points in curves {
            let segment = Segment::new(points);
            let mut commands = Vec::new();
            map_segment(segment, &mapping, &mut commands);
            assert!(commands.len() > 1);

            // Every point of the original curve, mapped, must lie on the mapped pieces.
            let mut start = mapping.map(segment.points()[0]);
            let mapped_points: Vec<(f64, f64)> = commands
                .iter()
                .flat_map(|command| {
                    let piece_points = match *command {
                        DrawCommand::QuadraticCurveTo { control, anchor } => {
                            vec![start, control, anchor]
                        }
                        DrawCommand::CubicCurveTo {
                            control_a,
                            control_b,
                            anchor,
                        } => vec![start, control_a, control_b, anchor],
                        _ => unreachable!(),
                    };
                    start = *piece_points.last().unwrap();
                    let piece = Segment::new(
                        &piece_points
                            .iter()
                            .map(|p| (f64::from(p.x.get()), f64::from(p.y.get())))
                            .collect::<Vec<_>>(),
                    );
                    (0..=1000).map(move |i| {
                        let t = f64::from(i) / 1000.0;
                        let (x, _) = piece.coords(|p| p.0);
                        let (y, _) = piece.coords(|p| p.1);
                        (bezier_at(&x[..piece.len], t), bezier_at(&y[..piece.len], t))
                    })
                })
                .collect();
            let (xs, len) = segment.coords(|p| p.0);
            let (ys, _) = segment.coords(|p| p.1);
            for i in 0..=100 {
                let t = f64::from(i) / 100.0;
                let (x, y) = (bezier_at(&xs[..len], t), bezier_at(&ys[..len], t));
                let expected = (mapping.x.map(x), mapping.y.map(y));
                let distance = mapped_points
                    .iter()
                    .map(|p| (p.0 - expected.0).hypot(p.1 - expected.1))
                    .fold(f64::INFINITY, f64::min);
                assert!(distance < 10.0, "{expected:?} is {distance} twips off");
            }
        }
    }
}

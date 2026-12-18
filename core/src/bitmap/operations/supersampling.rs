//! Anti-aliasing of `BitmapData.draw()` by ordered-grid supersampling.
//!
//! Flash anti-aliases on a 2x2 grid of sub-pixels at MEDIUM quality, and on a 4x4 grid
//! at HIGH and BEST. Multisampling takes fewer samples at driver-defined positions, so
//! which pixels end up partially covered (and so non-zero, e.g. in collision masks)
//! differs from Flash and between GPUs. Instead, the drawing is rendered `N` times larger
//! with one sample per pixel, and each `N`×`N` block is averaged back into one pixel,
//! which samples every pixel at the centres of an `N`×`N` grid.

use ruffle_render::backend::RenderBackend;
use ruffle_render::bitmap::{PixelRegion, PixelSnapping};
use ruffle_render::commands::{Command, CommandHandler, CommandList, RenderBlendMode};
use ruffle_render::matrix::Matrix;
use ruffle_render::quality::StageQuality;
use ruffle_render::transform::Transform;
use std::num::NonZeroU32;
use swf::{BlendMode, Rectangle, Twips};

/// The largest side of a supersampled tile, in pixels. Larger draws are split into tiles.
const MAX_SUPERSAMPLED_SIZE: u32 = 2048;

/// Draws needing more tiles than this are multisampled instead.
const MAX_TILES: u32 = 64;

fn supersampling_factor(quality: StageQuality) -> Option<u32> {
    match quality {
        StageQuality::Medium => Some(2),
        StageQuality::High | StageQuality::Best => Some(4),
        _ => None,
    }
}

/// Renders `commands`, which draw in the target's pixel space, supersampled over the part of
/// `dirty_region` inside `clip_rect`. Returns commands compositing the result onto the target,
/// which must be rendered with [`StageQuality::Low`] in place of `commands`.
///
/// Returns `None` when supersampling would change more than the anti-aliasing,
/// or isn't supported.
pub fn supersample(
    renderer: &mut dyn RenderBackend,
    commands: &CommandList,
    quality: StageQuality,
    dirty_region: PixelRegion,
    clip_rect: Option<Rectangle<Twips>>,
) -> Option<CommandList> {
    let factor = supersampling_factor(quality)?;
    if !renderer.is_offscreen_supported() || !can_supersample(commands, false) {
        return None;
    }

    // `commands` already clip to `clip_rect`, so this only skips pixels left untouched.
    let mut region = dirty_region;
    if let Some(clip_rect) = clip_rect.filter(Rectangle::is_valid) {
        let clip = PixelRegion::from(clip_rect);
        region.x_min = region.x_min.max(clip.x_min);
        region.y_min = region.y_min.max(clip.y_min);
        region.x_max = region.x_max.min(clip.x_max);
        region.y_max = region.y_max.min(clip.y_max);
    }

    let mut composite = CommandList::new();
    if region.is_empty() {
        return Some(composite);
    }

    let tile_size = MAX_SUPERSAMPLED_SIZE / factor;
    let columns = region.width().div_ceil(tile_size);
    let rows = region.height().div_ceil(tile_size);
    if columns * rows > MAX_TILES {
        return None;
    }

    for row in 0..rows {
        for column in 0..columns {
            let x = region.x_min + column * tile_size;
            let y = region.y_min + row * tile_size;
            let width = tile_size.min(region.x_max - x);
            let height = tile_size.min(region.y_max - y);

            let mut tile_commands = commands.clone();
            transform_commands(
                &mut tile_commands,
                Matrix::scale(factor as f32, factor as f32)
                    * Matrix::translate(
                        Twips::from_pixels_i32(-(x as i32)),
                        Twips::from_pixels_i32(-(y as i32)),
                    ),
            );
            let tile = renderer.render_offscreen_supersampled(
                tile_commands,
                NonZeroU32::new(width)?,
                NonZeroU32::new(height)?,
                NonZeroU32::new(factor)?,
            )?;

            composite.render_bitmap(
                tile,
                Transform {
                    matrix: Matrix::translate(
                        Twips::from_pixels_i32(x as i32),
                        Twips::from_pixels_i32(y as i32),
                    ),
                    ..Default::default()
                },
                false,
                PixelSnapping::Never,
                PixelRegion::for_whole_size(width, height),
            );
        }
    }

    Some(composite)
}

/// Whether rendering `commands` at a larger scale and averaging it back down only changes
/// their anti-aliasing. `in_layer` is whether they're drawn into a fresh layer rather than
/// onto the target bitmap.
fn can_supersample(commands: &CommandList, in_layer: bool) -> bool {
    commands.commands.iter().all(|command| match command {
        Command::RenderShape { transform, .. }
        | Command::RenderBitmap { transform, .. }
        | Command::RenderStage3D { transform, .. } => transform.tz == 0.0,
        // These are hairlines, one device pixel wide at any scale.
        Command::DrawLine { .. } | Command::DrawLineRect { .. } => false,
        Command::DrawRect { .. }
        | Command::PushMask
        | Command::ActivateMask
        | Command::DeactivateMask
        | Command::PopMask => true,
        Command::Blend(commands, RenderBlendMode::Builtin(BlendMode::Normal)) => {
            can_supersample(commands, in_layer)
        }
        Command::Blend(commands, RenderBlendMode::Builtin(BlendMode::Layer)) => {
            can_supersample(commands, true)
        }
        // Outside a layer, these blend with the target's pixels, which the supersampled
        // surface doesn't contain.
        Command::Blend(commands, RenderBlendMode::Builtin(_)) => {
            in_layer && can_supersample(commands, in_layer)
        }
        Command::Blend(_, RenderBlendMode::Shader(_)) => false,
        Command::RenderAlphaMask {
            maskee_commands,
            mask_commands,
        } => can_supersample(maskee_commands, true) && can_supersample(mask_commands, true),
    })
}

fn transform_commands(commands: &mut CommandList, matrix: Matrix) {
    for command in &mut commands.commands {
        match command {
            Command::RenderShape { transform, .. }
            | Command::RenderBitmap { transform, .. }
            | Command::RenderStage3D { transform, .. } => {
                transform.matrix = matrix * transform.matrix;
            }
            Command::DrawRect {
                matrix: command_matrix,
                ..
            }
            | Command::DrawLine {
                matrix: command_matrix,
                ..
            }
            | Command::DrawLineRect {
                matrix: command_matrix,
                ..
            } => {
                *command_matrix = matrix * *command_matrix;
            }
            Command::Blend(commands, _) => transform_commands(commands, matrix),
            Command::RenderAlphaMask {
                maskee_commands,
                mask_commands,
            } => {
                transform_commands(maskee_commands, matrix);
                transform_commands(mask_commands, matrix);
            }
            Command::PushMask
            | Command::ActivateMask
            | Command::DeactivateMask
            | Command::PopMask => {}
        }
    }
}

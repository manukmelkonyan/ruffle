//! Flash Player's 16.16 fixed-point matrix for the `rotation`, `scaleX` and `scaleY` setters,
//! fitted against Flash Player 32 output.

const ONE: f64 = 65536.0;

/// Normalizes into [-180, 180], like the `rotation` getter reports.
pub fn normalize_degrees(mut degrees: f64) -> f64 {
    degrees %= 360.0;
    if degrees < -180.0 {
        degrees += 360.0
    } else if degrees > 180.0 {
        degrees -= 360.0
    }
    degrees
}

/// sin(x) * 65536 for x in [0, 90]: a quarter-degree table, linearly interpolated with the
/// remainder in degrees (not in table steps), so the curve sags between entries.
fn quarter_table(x: f64) -> f64 {
    let k = (x * 4.0).floor();
    let w = x - k / 4.0;
    let entry = |i: f64| (i / 4.0).to_radians().sin() * ONE;
    let low = entry(k);
    low + (entry(k + 1.0) - low) * w
}

/// The angle as Flash stores it: truncated to 16.16 before reducing into [0, 360).
fn fixed_angle(degrees: f64) -> f64 {
    let x = to_fixed(degrees) / ONE;
    ((x % 360.0) + 360.0) % 360.0
}

fn round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// (sin, cos) in 16.16 units.
fn sin_cos(degrees: f64) -> (f64, f64) {
    let x = fixed_angle(degrees);
    let (sin, cos) = if x < 90.0 {
        (quarter_table(x), quarter_table(90.0 - x))
    } else if x < 180.0 {
        (quarter_table(180.0 - x), -quarter_table(x - 90.0))
    } else if x < 270.0 {
        (-quarter_table(x - 180.0), -quarter_table(270.0 - x))
    } else {
        (-quarter_table(360.0 - x), quarter_table(x - 270.0))
    };
    (round(sin), round(cos))
}

/// A value in 16.16 fixed point, truncated; non-finite values become 0, as in Flash.
fn to_fixed(value: f64) -> f64 {
    let fixed = (value * ONE).trunc();
    if fixed.is_finite() { fixed } else { 0.0 }
}

/// scale * unit in 16.16 units, the scale truncated to 16.16 first.
fn scaled(scale: f64, unit: f64) -> f64 {
    round(to_fixed(scale) * unit / ONE)
}

fn to_f32(fixed: f64) -> f32 {
    // `+ 0.0` turns -0 into 0, which fixed point has no other form of.
    ((fixed + 0.0) / ONE) as f32
}

/// The x axis column (a, b).
pub fn x_axis(rotation: f64, scale_x: f64) -> (f32, f32) {
    let (sin, cos) = sin_cos(rotation);
    (to_f32(scaled(scale_x, cos)), to_f32(scaled(scale_x, sin)))
}

/// The y axis column (c, d); `rotation` includes the skew. `c` is rounded before negating.
pub fn y_axis(rotation: f64, scale_y: f64) -> (f32, f32) {
    let (sin, cos) = sin_cos(rotation);
    (to_f32(-scaled(scale_y, sin)), to_f32(scaled(scale_y, cos)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(v: f32) -> i64 {
        (f64::from(v) * ONE).round() as i64
    }

    #[test]
    fn matches_flash_player() {
        // (written rotation, scaleX, scaleY) -> Flash's a, b, c, d in 16.16 units.
        let cases: [(f64, f64, f64, [i64; 4]); 10] = [
            // c = -round(0.5 * 46341): rounded before negating.
            (45.0, 1.0, 0.5, [46341, 46341, -23171, 23171]),
            (161.598847, 1.0, 1.0, [-62158, 20565, -20565, -62158]),
            (-161.598847, 1.0, 1.0, [-62158, -20565, 20565, -62158]),
            (154.772858, 1.0, 1.0, [-59277, 27756, -27756, -59277]),
            (
                120.0,
                1.0,
                1.2195121951219512,
                [-32768, 56756, -69214, -39960],
            ),
            (37.3, 1.2195121951219512, 1.0, [63448, 48390, -39680, 52028]),
            (37.3, 0.97180176, 0.97180176, [50561, 38561, -38561, 50561]),
            (
                37.3,
                3.3333333333333335,
                1.0,
                [173426, 132266, -39680, 52028],
            ),
            (
                -225.6196130812168,
                1.0,
                1.0,
                [-45757, 46767, -46767, -45757],
            ),
            (-186.85767881385982, 1.0, 1.0, [-65052, 7733, -7733, -65052]),
        ];
        for (rotation, sx, sy, want) in cases {
            let (a, b) = x_axis(rotation, sx);
            let (c, d) = y_axis(rotation, sy);
            assert_eq!(
                [fixed(a), fixed(b), fixed(c), fixed(d)],
                want,
                "rotation {rotation}"
            );
        }
    }
}
